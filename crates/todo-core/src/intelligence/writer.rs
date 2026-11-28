//! Generic raw-file writer for project authority files.
//!
//! The flow is deliberately explicit:
//! read → parse (caller) → preview diff → fingerprint → lock → revalidate →
//! backup → atomic write → verify → commit. The preview and the write are
//! separate calls so a UI can show the diff before the user confirms.
//!
//! The advisory lock only coordinates Virgo writers. External editors and
//! agents do not take it, so the fingerprint is re-read *after* the lock and
//! before the replacement.

use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use chrono::{SecondsFormat, Utc};
use fs2::FileExt;
use serde::{Deserialize, Serialize};

use crate::{atomic_write, diff_lines, error::io_error, sha256_hex, Error, Result, TextDiff};

const DEFAULT_LOCK_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Serialize)]
pub struct RawPreview {
    pub path_rel: String,
    pub before_sha256: Option<String>,
    pub after_sha256: String,
    pub diff: TextDiff,
    pub token: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RawCommit {
    pub path_rel: String,
    pub sha256: String,
    pub backup_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct LockedRawWriter {
    root: PathBuf,
    backup_dir: PathBuf,
    timeout: Duration,
}

impl LockedRawWriter {
    pub fn new(root: impl Into<PathBuf>) -> Result<Self> {
        let root: PathBuf = root.into();
        let root = root
            .canonicalize()
            .map_err(|source| io_error(&root, source))?;
        let backup_dir = root.join(".virgo").join("backup");
        Self::with_backup_dir(root, backup_dir)
    }

    pub fn with_backup_dir(
        root: impl Into<PathBuf>,
        backup_dir: impl Into<PathBuf>,
    ) -> Result<Self> {
        let root: PathBuf = root.into();
        let root = root
            .canonicalize()
            .map_err(|source| io_error(&root, source))?;
        let backup_dir = backup_dir.into();
        let backup_dir = if backup_dir.is_absolute() {
            backup_dir
        } else {
            root.join(backup_dir)
        };
        Ok(Self {
            root,
            backup_dir,
            timeout: DEFAULT_LOCK_TIMEOUT,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn backup_dir(&self) -> &Path {
        &self.backup_dir
    }

    /// Reads the current file and proposes new content. No write occurs.
    pub fn preview(&self, path: impl AsRef<Path>, content: &str) -> Result<RawPreview> {
        let (absolute, path_rel) = self.resolve(path.as_ref())?;
        let before = self.read_optional(&absolute)?;
        let before_text = match &before {
            Some(bytes) => String::from_utf8(bytes.clone()).map_err(|_| Error::InvalidUtf8)?,
            None => String::new(),
        };
        let before_sha256 = before
            .as_ref()
            .map(|bytes| format!("sha256:{}", sha256_hex(bytes)));
        let after_sha256 = format!("sha256:{}", sha256_hex(content.as_bytes()));
        let diff = diff_lines(&before_text, content);
        let token = format!(
            "raw-{}-{}",
            random_hex(8),
            before_sha256.as_deref().unwrap_or("absent")
        );
        Ok(RawPreview {
            path_rel,
            before_sha256,
            after_sha256,
            diff,
            token,
        })
    }

    /// Revalidates the preview fingerprint under the lock, backs up the old
    /// bytes, atomically writes, then verifies. A failed verification restores
    /// the backup before returning an error.
    pub fn commit(&self, preview: &RawPreview, content: &str) -> Result<RawCommit> {
        let after_sha256 = format!("sha256:{}", sha256_hex(content.as_bytes()));
        if after_sha256 != preview.after_sha256 {
            return Err(Error::RawPreviewMismatch {
                path: PathBuf::from(&preview.path_rel),
            });
        }
        let (absolute, path_rel) = self.resolve(Path::new(&preview.path_rel))?;
        let _guard = self.lock()?;
        let current = self.read_optional(&absolute)?;
        let current_sha = current
            .as_ref()
            .map(|bytes| format!("sha256:{}", sha256_hex(bytes)));
        if current_sha != preview.before_sha256 {
            return Err(Error::RawPreviewMismatch { path: absolute });
        }

        let Some(old_bytes) = current else {
            atomic_write(&absolute, content.as_bytes())?;
            verify_sha(&absolute, &after_sha256)?;
            return Ok(RawCommit {
                path_rel,
                sha256: after_sha256,
                backup_id: None,
            });
        };
        if old_bytes == content.as_bytes() {
            return Ok(RawCommit {
                path_rel,
                sha256: after_sha256,
                backup_id: None,
            });
        }

        let backup_id = self.backup(&path_rel, &old_bytes, preview)?;
        atomic_write(&absolute, content.as_bytes())?;
        if let Err(error) = verify_sha(&absolute, &after_sha256) {
            // Best effort: restore the exact bytes that were just replaced.
            let _ = atomic_write(&absolute, &old_bytes);
            return Err(match error {
                Error::RawWriteVerification { .. } => error,
                _ => Error::RawWriteVerification { path: absolute },
            });
        }
        Ok(RawCommit {
            path_rel,
            sha256: after_sha256,
            backup_id: Some(backup_id),
        })
    }

    /// Restores a previously created backup by id. The caller must decide
    /// whether the current file is allowed to be replaced; this method only
    /// verifies the backup's own content hash.
    pub fn restore(&self, backup_id: &str) -> Result<()> {
        if backup_id.is_empty()
            || !backup_id
                .chars()
                .all(|value| value.is_ascii_alphanumeric() || value == '-' || value == '_')
        {
            return Err(Error::RawBackupMissing {
                id: backup_id.to_string(),
            });
        }
        let directory = self.backup_dir.join(backup_id);
        let manifest_path = directory.join("manifest.json");
        let manifest = fs::read_to_string(&manifest_path).map_err(|_| Error::RawBackupMissing {
            id: backup_id.to_string(),
        })?;
        let manifest: BackupManifest =
            serde_json::from_str(&manifest).map_err(|_| Error::RawBackupMissing {
                id: backup_id.to_string(),
            })?;
        let content_path = directory.join("content");
        let content = fs::read(&content_path).map_err(|_| Error::RawBackupMissing {
            id: backup_id.to_string(),
        })?;
        let content_sha = format!("sha256:{}", sha256_hex(&content));
        if manifest.sha256 != content_sha {
            return Err(Error::RawBackupMissing {
                id: backup_id.to_string(),
            });
        }
        let (absolute, _) = self.resolve(Path::new(&manifest.path_rel))?;
        let _guard = self.lock()?;
        atomic_write(&absolute, &content)?;
        verify_sha(&absolute, &content_sha)?;
        Ok(())
    }

    fn backup(&self, path_rel: &str, old_bytes: &[u8], preview: &RawPreview) -> Result<String> {
        fs::create_dir_all(&self.backup_dir)
            .map_err(|source| io_error(&self.backup_dir, source))?;
        let id = format!("{}-{}", Utc::now().timestamp_millis(), random_hex(4));
        let directory = self.backup_dir.join(&id);
        fs::create_dir_all(&directory).map_err(|source| io_error(&directory, source))?;
        let content_path = directory.join("content");
        fs::write(&content_path, old_bytes).map_err(|source| io_error(&content_path, source))?;
        let manifest = BackupManifest {
            id: id.clone(),
            path_rel: path_rel.to_string(),
            sha256: preview
                .before_sha256
                .clone()
                .unwrap_or_else(|| format!("sha256:{}", sha256_hex(old_bytes))),
            after_sha256: preview.after_sha256.clone(),
            token: preview.token.clone(),
            at: Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
        };
        let manifest_path = directory.join("manifest.json");
        let json =
            serde_json::to_vec_pretty(&manifest).map_err(|source| Error::InvalidConfiguration {
                path: manifest_path.clone(),
                message: source.to_string(),
            })?;
        fs::write(&manifest_path, json).map_err(|source| io_error(&manifest_path, source))?;
        Ok(id)
    }

    fn read_optional(&self, path: &Path) -> Result<Option<Vec<u8>>> {
        match fs::read(path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(io_error(path, source)),
        }
    }

    fn lock(&self) -> Result<RawLockGuard> {
        fs::create_dir_all(&self.backup_dir)
            .map_err(|source| io_error(&self.backup_dir, source))?;
        let lock_path = self.backup_dir.join(".writer.lock");
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&lock_path)
            .map_err(|source| io_error(&lock_path, source))?;
        let started = Instant::now();
        loop {
            match file.try_lock_exclusive() {
                Ok(()) => {
                    return Ok(RawLockGuard { file });
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    if started.elapsed() >= self.timeout {
                        return Err(Error::LockTimeout {
                            path: lock_path,
                            timeout_ms: self.timeout.as_millis().min(u64::MAX as u128) as u64,
                        });
                    }
                    thread::sleep(Duration::from_millis(5));
                }
                Err(source) => return Err(io_error(&lock_path, source)),
            }
        }
    }

    fn resolve(&self, path: &Path) -> Result<(PathBuf, String)> {
        if path.is_absolute() {
            return Err(Error::InvalidConfiguration {
                path: path.to_path_buf(),
                message: "raw writer paths must be project-root relative".into(),
            });
        }
        let mut pieces = Vec::new();
        for component in path.components() {
            match component {
                std::path::Component::Normal(value) => {
                    let text = value.to_string_lossy();
                    if !text.is_empty() {
                        pieces.push(text.into_owned());
                    }
                }
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir
                | std::path::Component::RootDir
                | std::path::Component::Prefix(_) => {
                    return Err(Error::InvalidConfiguration {
                        path: path.to_path_buf(),
                        message: "raw writer path escapes the project root".into(),
                    });
                }
            }
        }
        if pieces.is_empty() {
            return Err(Error::InvalidConfiguration {
                path: path.to_path_buf(),
                message: "raw writer path is empty".into(),
            });
        }
        let path_rel = pieces.join("/");
        let absolute = self.root.join(&path_rel);
        let parent = absolute
            .parent()
            .ok_or_else(|| Error::InvalidConfiguration {
                path: absolute.clone(),
                message: "raw writer path has no parent".into(),
            })?;
        let parent = parent
            .canonicalize()
            .map_err(|source| io_error(parent, source))?;
        if !parent.starts_with(&self.root) {
            return Err(Error::InvalidConfiguration {
                path: absolute,
                message: "raw writer path escapes the project root".into(),
            });
        }
        let file_name = absolute
            .file_name()
            .ok_or_else(|| Error::InvalidConfiguration {
                path: absolute.clone(),
                message: "raw writer path has no file name".into(),
            })?;
        let absolute = parent.join(file_name);
        if let Ok(metadata) = fs::symlink_metadata(&absolute) {
            if metadata.file_type().is_symlink() {
                return Err(Error::InvalidConfiguration {
                    path: absolute,
                    message: "raw writer refuses symlink targets".into(),
                });
            }
            if metadata.is_dir() {
                return Err(Error::InvalidConfiguration {
                    path: absolute,
                    message: "raw writer target is a directory".into(),
                });
            }
        }
        Ok((absolute, path_rel))
    }
}

#[derive(Debug, Deserialize, Serialize)]
struct BackupManifest {
    id: String,
    path_rel: String,
    sha256: String,
    after_sha256: String,
    token: String,
    at: String,
}

struct RawLockGuard {
    file: File,
}

impl Drop for RawLockGuard {
    fn drop(&mut self) {
        let _ = fs2::FileExt::unlock(&self.file);
    }
}

fn verify_sha(path: &Path, expected: &str) -> Result<()> {
    let (actual, _) = crate::sha256_file(path)?;
    let actual = format!("sha256:{actual}");
    if actual == expected {
        Ok(())
    } else {
        Err(Error::RawWriteVerification {
            path: path.to_path_buf(),
        })
    }
}

fn random_hex(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    if getrandom::fill(&mut buffer).is_err() {
        let nanos = Utc::now().timestamp_nanos_opt().unwrap_or_default();
        for (index, byte) in buffer.iter_mut().enumerate() {
            *byte = ((nanos >> ((index % 8) * 8)) as u8).wrapping_add(index as u8);
        }
    }
    buffer.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    fn writer(root: &Path) -> LockedRawWriter {
        LockedRawWriter::new(root).unwrap()
    }

    #[test]
    fn preview_commit_backup_and_restore() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join(".virgo")).unwrap();
        fs::write(root.join(".virgo/project.yaml"), "schema_version: 1\n").unwrap();
        let writer = writer(root);

        let preview = writer
            .preview(".virgo/project.yaml", "schema_version: 1\nname: x\n")
            .unwrap();
        assert!(!preview.diff.hunks.is_empty());
        let commit = writer
            .commit(&preview, "schema_version: 1\nname: x\n")
            .unwrap();
        assert!(commit.backup_id.is_some());
        assert_eq!(
            fs::read_to_string(root.join(".virgo/project.yaml")).unwrap(),
            "schema_version: 1\nname: x\n"
        );

        writer
            .restore(commit.backup_id.as_deref().unwrap())
            .unwrap();
        assert_eq!(
            fs::read_to_string(root.join(".virgo/project.yaml")).unwrap(),
            "schema_version: 1\n"
        );
    }

    #[test]
    fn fingerprint_mismatch_blocks_write() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("acceptance.yaml"), "a: 1\n").unwrap();
        let writer = writer(root);
        let preview = writer.preview("acceptance.yaml", "a: 2\n").unwrap();
        fs::write(root.join("acceptance.yaml"), "a: 9\n").unwrap();
        let error = writer.commit(&preview, "a: 2\n").unwrap_err();
        assert!(matches!(error, Error::RawPreviewMismatch { .. }));
        assert_eq!(
            fs::read_to_string(root.join("acceptance.yaml")).unwrap(),
            "a: 9\n"
        );
    }

    #[test]
    fn rejects_paths_outside_root() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let writer = writer(root);
        assert!(writer.preview("../escape.yaml", "x").is_err());
        assert!(writer.preview("/tmp/escape.yaml", "x").is_err());
    }

    #[test]
    fn restore_rejects_unsafe_backup_ids() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let writer = writer(root);
        assert!(writer.restore("../escape").is_err());
        assert!(writer.restore("").is_err());
    }

    #[test]
    fn noop_commit_does_not_create_backup() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("roadmap.yaml"), "x: 1\n").unwrap();
        let writer = writer(root);
        let preview = writer.preview("roadmap.yaml", "x: 1\n").unwrap();
        let commit = writer.commit(&preview, "x: 1\n").unwrap();
        assert!(commit.backup_id.is_none());
    }
}
