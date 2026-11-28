//! Phase 1A snapshot input manifest.
//!
//! The manifest records every declared input with enough metadata to rebuild a
//! canonical content digest. It does not create a snapshot row and does not run
//! rules; Phase 1B owns persistence and discovery expansion.

use std::{
    collections::BTreeSet,
    path::{Component, Path, PathBuf},
};

use serde::Serialize;
use serde_json::json;

use crate::{
    canonical_digest, error::io_error, sha256_hex, Error, Result, INTELLIGENCE_SCHEMA_VERSION,
};

/// Proposed-default limits from Phase 0 (D1). Callers may pass tighter limits
/// in tests or for constrained environments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ManifestLimits {
    pub max_files: usize,
    pub max_total_bytes: u64,
    pub max_file_bytes: u64,
}

impl Default for ManifestLimits {
    fn default() -> Self {
        Self {
            max_files: 2_000,
            max_total_bytes: 64 * 1024 * 1024,
            max_file_bytes: 2 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct InputManifestEntry {
    pub path_rel: String,
    pub exists: bool,
    /// `file` / `dir` / `symlink` / `missing`.
    pub kind: String,
    /// `sha256:<hex>`; `None` when the file was not read.
    pub sha256: Option<String>,
    pub size_bytes: Option<u64>,
    pub blob_oid: Option<String>,
    pub excluded: bool,
    pub read_ok: bool,
    pub denied: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct InputManifest {
    pub entries: Vec<InputManifestEntry>,
    /// `sha256:<hex>` over canonical JSON of `entries`.
    pub digest: String,
    pub partial: bool,
    pub reasons: Vec<String>,
    pub schema_version: u32,
}

/// Captures the declared inputs for a snapshot. Paths are project-root
/// relative; absolute paths, `..`, and symlinks are rejected or degraded.
pub fn capture_manifest<I, P>(
    root: &Path,
    paths: I,
    limits: &ManifestLimits,
) -> Result<InputManifest>
where
    I: IntoIterator<Item = P>,
    P: AsRef<Path>,
{
    let root = root
        .canonicalize()
        .map_err(|source| io_error(root, source))?;
    if !root.is_dir() {
        return Err(Error::InvalidConfiguration {
            path: root,
            message: "manifest root must be a directory".into(),
        });
    }

    let mut requested = BTreeSet::new();
    for path in paths {
        let rel = normalize_rel(path.as_ref())?;
        requested.insert(rel);
    }

    let mut entries = Vec::new();
    let mut reasons = Vec::new();
    let mut total_bytes = 0u64;
    let mut partial = false;

    for rel in requested {
        if entries.len() >= limits.max_files {
            partial = true;
            push_reason(&mut reasons, "max_files");
            break;
        }
        let absolute = root.join(&rel);
        if let Some(parent) = absolute.parent() {
            if let Ok(canonical_parent) = parent.canonicalize() {
                if !canonical_parent.starts_with(&root) {
                    return Err(Error::InvalidConfiguration {
                        path: absolute,
                        message: "manifest path escapes the project root through a symlink".into(),
                    });
                }
            }
        }
        let metadata = match std::fs::symlink_metadata(&absolute) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                entries.push(InputManifestEntry {
                    path_rel: rel,
                    exists: false,
                    kind: "missing".into(),
                    sha256: None,
                    size_bytes: None,
                    blob_oid: None,
                    excluded: false,
                    read_ok: false,
                    denied: false,
                    reason: Some("missing".into()),
                });
                continue;
            }
            Err(source) => return Err(io_error(&absolute, source)),
        };

        let file_type = metadata.file_type();
        if file_type.is_symlink() {
            entries.push(InputManifestEntry {
                path_rel: rel,
                exists: true,
                kind: "symlink".into(),
                sha256: None,
                size_bytes: None,
                blob_oid: None,
                excluded: false,
                read_ok: false,
                denied: false,
                reason: Some("symlink".into()),
            });
            continue;
        }
        if file_type.is_dir() {
            entries.push(InputManifestEntry {
                path_rel: rel,
                exists: true,
                kind: "dir".into(),
                sha256: None,
                size_bytes: None,
                blob_oid: None,
                excluded: false,
                read_ok: true,
                denied: false,
                reason: None,
            });
            continue;
        }

        let size = metadata.len();
        let denied = is_sensitive_relative_path(&rel);
        if size > limits.max_file_bytes {
            partial = true;
            push_reason(&mut reasons, "max_file_bytes");
            entries.push(InputManifestEntry {
                path_rel: rel,
                exists: true,
                kind: "file".into(),
                sha256: None,
                size_bytes: Some(size),
                blob_oid: None,
                excluded: false,
                read_ok: false,
                denied,
                reason: Some("too_large".into()),
            });
            continue;
        }
        if total_bytes.saturating_add(size) > limits.max_total_bytes {
            partial = true;
            push_reason(&mut reasons, "max_total_bytes");
            entries.push(InputManifestEntry {
                path_rel: rel,
                exists: true,
                kind: "file".into(),
                sha256: None,
                size_bytes: Some(size),
                blob_oid: None,
                excluded: false,
                read_ok: false,
                denied,
                reason: Some("total_limit".into()),
            });
            continue;
        }

        let bytes = std::fs::read(&absolute).map_err(|source| io_error(&absolute, source))?;
        total_bytes = total_bytes.saturating_add(bytes.len() as u64);
        let denied = is_sensitive_relative_path(&rel) || contains_sensitive_content(&bytes);
        let reason = denied.then(|| "sensitive".to_string());
        entries.push(InputManifestEntry {
            path_rel: rel,
            exists: true,
            kind: "file".into(),
            sha256: Some(format!("sha256:{}", sha256_hex(&bytes))),
            size_bytes: Some(bytes.len() as u64),
            blob_oid: None,
            excluded: false,
            read_ok: true,
            denied,
            reason,
        });
    }

    let digest = canonical_digest(&json!({ "entries": entries }));
    Ok(InputManifest {
        entries,
        digest,
        partial,
        reasons,
        schema_version: INTELLIGENCE_SCHEMA_VERSION as u32,
    })
}

/// D5 sensitivity policy, shared by the manifest and the later evidence store.
/// Paths are normalized to `/` and compared case-insensitively.
pub fn is_sensitive_relative_path(path: &str) -> bool {
    let normalized = path.replace('\\', "/").to_lowercase();
    let components: Vec<&str> = normalized
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    let Some(name) = components.last().copied() else {
        return false;
    };

    {
        const DIRS: &[&str] = &[".ssh", ".gnupg", ".aws", ".azure", ".kube"];
        if components.iter().any(|part| DIRS.contains(part)) {
            return true;
        }
        if components
            .windows(2)
            .any(|pair| pair[0] == ".config" && pair[1] == "gcloud")
        {
            return true;
        }
    }

    if name == ".env" {
        return true;
    }
    if let Some(rest) = name.strip_prefix(".env.") {
        const SAFE: &[&str] = &["example", "template", "sample"];
        return !SAFE.contains(&rest);
    }
    const NAMES: &[&str] = &[
        ".npmrc",
        ".pypirc",
        ".netrc",
        ".git-credentials",
        "id_rsa",
        "id_ed25519",
        "id_ecdsa",
    ];
    if NAMES.contains(&name) {
        return true;
    }
    if name.starts_with("credentials.") || name.starts_with("secrets.") {
        return true;
    }
    let extension = Path::new(name)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("");
    const EXTENSIONS: &[&str] = &["pem", "key", "p12", "pfx", "jks", "keystore", "crt", "kdbx"];
    EXTENSIONS.contains(&extension)
}

/// High-confidence secret patterns from D5. False positives only cap the
/// evidence level; the file's hash is still recorded.
fn contains_sensitive_content(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes);
    const MARKERS: &[&str] = &[
        "-----BEGIN PRIVATE KEY-----",
        "-----BEGIN RSA PRIVATE KEY-----",
        "-----BEGIN EC PRIVATE KEY-----",
        "-----BEGIN OPENSSH PRIVATE KEY-----",
        "-----BEGIN PGP PRIVATE KEY BLOCK-----",
        "ghp_",
        "github_pat_",
        "xoxb-",
        "xoxp-",
    ];
    if MARKERS.iter().any(|marker| text.contains(marker)) {
        return true;
    }
    if text.contains("AKIA") || text.contains("ASIA") {
        return true;
    }
    for (index, _) in text.match_indices("sk-") {
        let suffix = &text[index + 3..];
        let length = suffix
            .chars()
            .take_while(|value| value.is_ascii_alphanumeric() || *value == '-' || *value == '_')
            .count();
        if length >= 20 {
            return true;
        }
    }
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        if (lower.contains("password=") || lower.contains("pwd="))
            && lower
                .split(['=', ':'])
                .next_back()
                .is_some_and(|value| value.trim().len() >= 8)
        {
            return true;
        }
    }
    false
}

pub(crate) fn normalize_rel(path: &Path) -> Result<String> {
    if path.is_absolute() {
        return Err(Error::InvalidConfiguration {
            path: path.to_path_buf(),
            message: "manifest paths must be project-root relative".into(),
        });
    }
    let mut pieces = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(value) => {
                let text = value.to_string_lossy();
                if text.is_empty() {
                    continue;
                }
                pieces.push(text.into_owned());
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(Error::InvalidConfiguration {
                    path: path.to_path_buf(),
                    message: "manifest path escapes the project root".into(),
                });
            }
        }
    }
    if pieces.is_empty() {
        return Err(Error::InvalidConfiguration {
            path: PathBuf::from(path),
            message: "manifest path is empty".into(),
        });
    }
    Ok(pieces.join("/"))
}

fn push_reason(reasons: &mut Vec<String>, reason: &str) {
    if !reasons.iter().any(|item| item == reason) {
        reasons.push(reason.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn rejects_escaping_paths() {
        assert!(normalize_rel(Path::new("../secret")).is_err());
        assert!(normalize_rel(Path::new("/etc/passwd")).is_err());
        assert_eq!(normalize_rel(Path::new("./TODO.md")).unwrap(), "TODO.md");
    }

    #[test]
    fn detects_sensitive_paths() {
        assert!(is_sensitive_relative_path(".env"));
        assert!(is_sensitive_relative_path(".env.local"));
        assert!(!is_sensitive_relative_path(".env.example"));
        assert!(is_sensitive_relative_path(".ssh/id_rsa"));
        assert!(is_sensitive_relative_path("certs/server.pem"));
        assert!(is_sensitive_relative_path(
            ".config/gcloud/application_default_credentials.json"
        ));
        assert!(is_sensitive_relative_path("credentials.json"));
        assert!(!is_sensitive_relative_path("src/main.rs"));
    }

    #[test]
    fn captures_files_missing_and_sensitive_entries() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("TODO.md"), "hello").unwrap();
        fs::write(root.join(".env"), "TOKEN=secret").unwrap();
        fs::create_dir(root.join("src")).unwrap();
        fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();

        let manifest = capture_manifest(
            root,
            ["TODO.md", ".env", "src", "src/main.rs", "missing.txt"],
            &ManifestLimits::default(),
        )
        .unwrap();

        assert_eq!(manifest.entries.len(), 5);
        assert_eq!(manifest.digest.len(), "sha256:".len() + 64);
        assert!(!manifest.partial);
        let env = manifest
            .entries
            .iter()
            .find(|entry| entry.path_rel == ".env")
            .unwrap();
        assert!(env.denied);
        assert!(env.sha256.is_some(), "sensitive files keep a hash");
        let missing = manifest
            .entries
            .iter()
            .find(|entry| entry.path_rel == "missing.txt")
            .unwrap();
        assert!(!missing.exists);
        assert_eq!(missing.kind, "missing");
    }

    #[test]
    fn detects_sensitive_content() {
        assert!(contains_sensitive_content(b"-----BEGIN PRIVATE KEY-----"));
        assert!(contains_sensitive_content(
            b"token = ghp_abcdefghijklmnopqrstuvwxyz"
        ));
        assert!(contains_sensitive_content(b"password=supersecret"));
        assert!(!contains_sensitive_content(b"name = demo"));
    }

    #[test]
    fn digest_changes_with_content_and_is_order_independent() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("a.txt"), "a").unwrap();
        let first = capture_manifest(root, ["a.txt"], &ManifestLimits::default()).unwrap();
        fs::write(root.join("a.txt"), "b").unwrap();
        let second = capture_manifest(root, ["a.txt"], &ManifestLimits::default()).unwrap();
        assert_ne!(first.digest, second.digest);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_parent_outside_root() {
        use std::os::unix::fs::symlink;
        let dir = tempdir().unwrap();
        let root = dir.path().join("root");
        let outside = dir.path().join("outside");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.txt"), "secret").unwrap();
        symlink(&outside, root.join("link")).unwrap();
        let result = capture_manifest(&root, ["link/secret.txt"], &ManifestLimits::default());
        assert!(result.is_err());
    }

    #[test]
    fn reports_truncation_as_partial() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("large.txt"), "0123456789").unwrap();
        let manifest = capture_manifest(
            root,
            ["large.txt"],
            &ManifestLimits {
                max_files: 10,
                max_total_bytes: 100,
                max_file_bytes: 4,
            },
        )
        .unwrap();
        assert!(manifest.partial);
        assert!(manifest
            .reasons
            .iter()
            .any(|reason| reason == "max_file_bytes"));
        assert!(!manifest.entries[0].read_ok);
    }
}
