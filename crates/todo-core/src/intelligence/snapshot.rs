//! Phase 1B snapshot discovery and persistence.
//!
//! A snapshot records the declared control inputs plus explicit extra paths, the
//! Git/worktree state, a canonical manifest digest, and a dedup key. It never
//! stores file bodies; `snapshot_inputs` keeps per-file metadata and hashes.

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use chrono::{SecondsFormat, Utc};
use rusqlite::{params, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};

use crate::{
    capture_manifest, sha256_hex, Error, InputManifestEntry, IntelligenceProject,
    IntelligenceStore, ManifestLimits, Result,
};

pub const SNAPSHOT_SCHEMA_VERSION: i64 = 1;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SnapshotTrigger {
    Manual,
    Session,
    Audit,
}

impl SnapshotTrigger {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Session => "session",
            Self::Audit => "audit",
        }
    }

    fn from_str(value: &str) -> Option<Self> {
        match value {
            "manual" => Some(Self::Manual),
            "session" => Some(Self::Session),
            "audit" => Some(Self::Audit),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ScanState {
    Complete,
    Partial,
    Failed,
}

impl ScanState {
    fn as_str(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Partial => "partial",
            Self::Failed => "failed",
        }
    }

    fn from_str(value: &str) -> Option<Self> {
        match value {
            "complete" => Some(Self::Complete),
            "partial" => Some(Self::Partial),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SnapshotDraft {
    pub id: String,
    pub project_key: String,
    pub canonical_path: String,
    pub contract_project_id: Option<String>,
    pub captured_at: String,
    pub trigger: SnapshotTrigger,
    pub head: Option<String>,
    pub worktree_clean: Option<bool>,
    pub dirty_paths: Vec<String>,
    pub input_manifest_digest: String,
    pub content_digest: String,
    pub scan_state: ScanState,
    pub state_reasons: Vec<String>,
    pub dedup_key: String,
    pub inputs: Vec<InputManifestEntry>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SnapshotRecord {
    pub id: String,
    pub project_key: String,
    pub canonical_path: Option<String>,
    pub contract_project_id: Option<String>,
    pub captured_at: String,
    pub trigger: SnapshotTrigger,
    pub head: Option<String>,
    pub worktree_clean: Option<bool>,
    pub dirty_paths: Vec<String>,
    pub input_manifest_digest: Option<String>,
    pub content_digest: Option<String>,
    pub scan_state: ScanState,
    pub state_reasons: Vec<String>,
    pub schema_version: i64,
    pub inputs: Vec<InputManifestEntry>,
}

/// Captures a snapshot draft. It does not write to the store; call
/// `insert_snapshot` for atomic persistence.
pub fn build_snapshot(
    project: &IntelligenceProject,
    root: &Path,
    trigger: SnapshotTrigger,
    extra_paths: &[PathBuf],
    limits: &ManifestLimits,
) -> Result<SnapshotDraft> {
    let root = root
        .canonicalize()
        .map_err(|source| crate::error::io_error(root, source))?;
    let (mut paths, mut reasons, fixed_partial) = fixed_inputs(&root)?;
    paths.extend(extra_paths.iter().cloned());
    let manifest = capture_manifest(&root, paths, limits)?;
    if manifest.partial {
        reasons.extend(manifest.reasons.clone());
    }
    let git = git_state(&root);
    if !git.available {
        push_reason(&mut reasons, "non_git");
    }
    let worktree_unknown = git.available && git.worktree_clean.is_none();
    if worktree_unknown {
        push_reason(&mut reasons, "worktree_unknown");
    }
    let scan_state = if manifest.partial || fixed_partial || worktree_unknown {
        ScanState::Partial
    } else {
        ScanState::Complete
    };
    let content_digest = manifest.digest.clone();
    let dedup_key = dedup_key(
        &project.project_key,
        git.head.as_deref(),
        git.worktree_clean,
        &content_digest,
        scan_state,
    );
    Ok(SnapshotDraft {
        id: format!("snap_{}", random_id()),
        project_key: project.project_key.clone(),
        canonical_path: root.to_string_lossy().into_owned(),
        contract_project_id: project.contract_project_id.clone(),
        captured_at: now_iso(),
        trigger,
        head: git.head,
        worktree_clean: git.worktree_clean,
        dirty_paths: git.dirty_paths,
        input_manifest_digest: content_digest.clone(),
        content_digest,
        scan_state,
        state_reasons: reasons,
        dedup_key,
        inputs: manifest.entries,
    })
}

/// Inserts a snapshot and its inputs in one transaction. If the dedup key
/// already exists, the existing snapshot is returned unchanged.
pub fn insert_snapshot(store: &IntelligenceStore, draft: &SnapshotDraft) -> Result<SnapshotRecord> {
    store.transaction(|transaction| {
        if let Some(existing) = transaction
            .query_row(
                "SELECT id FROM snapshots WHERE dedup_key = ?1",
                params![draft.dedup_key],
                |row| row.get::<_, String>(0),
            )
            .optional()?
        {
            return fetch_snapshot_tx(transaction, &existing);
        }
        transaction.execute(
            "INSERT INTO snapshots
             (id, project_key, canonical_path, contract_project_id, captured_at, trigger,
              head, worktree_clean, dirty_paths, input_manifest_digest, content_digest,
              scan_state, state_reasons, schema_version, dedup_key)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                draft.id,
                draft.project_key,
                draft.canonical_path,
                draft.contract_project_id,
                draft.captured_at,
                draft.trigger.as_str(),
                draft.head,
                draft.worktree_clean.map(|value| if value { 1 } else { 0 }),
                serde_json::to_string(&draft.dirty_paths).map_err(|source| {
                    Error::InvalidConfiguration {
                        path: PathBuf::from("snapshots.dirty_paths"),
                        message: source.to_string(),
                    }
                })?,
                draft.input_manifest_digest,
                draft.content_digest,
                draft.scan_state.as_str(),
                serde_json::to_string(&draft.state_reasons).map_err(|source| {
                    Error::InvalidConfiguration {
                        path: PathBuf::from("snapshots.state_reasons"),
                        message: source.to_string(),
                    }
                })?,
                SNAPSHOT_SCHEMA_VERSION,
                draft.dedup_key,
            ],
        )?;
        for input in &draft.inputs {
            transaction.execute(
                "INSERT INTO snapshot_inputs
                 (snapshot_id, path_rel, exists_flag, kind, sha256, size_bytes, blob_oid,
                  excluded, read_ok, denied, reason)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    draft.id,
                    input.path_rel,
                    if input.exists { 1 } else { 0 },
                    input.kind,
                    input.sha256,
                    input.size_bytes,
                    input.blob_oid,
                    if input.excluded { 1 } else { 0 },
                    if input.read_ok { 1 } else { 0 },
                    if input.denied { 1 } else { 0 },
                    input.reason,
                ],
            )?;
        }
        fetch_snapshot_tx(transaction, &draft.id)
    })
}

pub fn get_snapshot(store: &IntelligenceStore, id: &str) -> Result<Option<SnapshotRecord>> {
    store.transaction(|transaction| {
        let exists = transaction
            .query_row(
                "SELECT id FROM snapshots WHERE id = ?1",
                params![id],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        match exists {
            Some(_) => fetch_snapshot_tx(transaction, id).map(Some),
            None => Ok(None),
        }
    })
}

pub fn list_snapshots(
    store: &IntelligenceStore,
    project_key: &str,
    limit: u32,
) -> Result<Vec<SnapshotRecord>> {
    store.transaction(|transaction| {
        let ids = {
            let mut statement = transaction.prepare(
                "SELECT id FROM snapshots WHERE project_key = ?1
                 ORDER BY captured_at DESC LIMIT ?2",
            )?;
            let mapped =
                statement.query_map(params![project_key, limit], |row| row.get::<_, String>(0))?;
            mapped.collect::<std::result::Result<Vec<_>, _>>()?
        };
        let mut snapshots = Vec::with_capacity(ids.len());
        for id in ids {
            snapshots.push(fetch_snapshot_tx(transaction, &id)?);
        }
        Ok(snapshots)
    })
}

fn fetch_snapshot_tx(transaction: &Transaction<'_>, id: &str) -> Result<SnapshotRecord> {
    let row = transaction.query_row(
        "SELECT id, project_key, canonical_path, contract_project_id, captured_at, trigger,
                head, worktree_clean, dirty_paths, input_manifest_digest, content_digest,
                scan_state, state_reasons, schema_version
         FROM snapshots WHERE id = ?1",
        params![id],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<i64>>(7)?,
                row.get::<_, String>(8)?,
                row.get::<_, Option<String>>(9)?,
                row.get::<_, Option<String>>(10)?,
                row.get::<_, String>(11)?,
                row.get::<_, String>(12)?,
                row.get::<_, i64>(13)?,
            ))
        },
    )?;
    let trigger = SnapshotTrigger::from_str(&row.5).ok_or_else(|| Error::InvalidConfiguration {
        path: PathBuf::from("snapshots.trigger"),
        message: format!("invalid trigger `{}`", row.5),
    })?;
    let scan_state = ScanState::from_str(&row.11).ok_or_else(|| Error::InvalidConfiguration {
        path: PathBuf::from("snapshots.scan_state"),
        message: format!("invalid scan_state `{}`", row.11),
    })?;
    let dirty_paths: Vec<String> =
        serde_json::from_str(&row.8).map_err(|source| Error::InvalidConfiguration {
            path: PathBuf::from("snapshots.dirty_paths"),
            message: source.to_string(),
        })?;
    let state_reasons: Vec<String> =
        serde_json::from_str(&row.12).map_err(|source| Error::InvalidConfiguration {
            path: PathBuf::from("snapshots.state_reasons"),
            message: source.to_string(),
        })?;
    let inputs = {
        let mut statement = transaction.prepare(
            "SELECT path_rel, exists_flag, kind, sha256, size_bytes, blob_oid, excluded,
                    read_ok, denied, reason
             FROM snapshot_inputs WHERE snapshot_id = ?1 ORDER BY path_rel",
        )?;
        let mapped = statement.query_map(params![id], |row| {
            Ok(InputManifestEntry {
                path_rel: row.get(0)?,
                exists: row.get::<_, i64>(1)? != 0,
                kind: row.get(2)?,
                sha256: row.get(3)?,
                size_bytes: row.get(4)?,
                blob_oid: row.get(5)?,
                excluded: row.get::<_, i64>(6)? != 0,
                read_ok: row.get::<_, i64>(7)? != 0,
                denied: row.get::<_, i64>(8)? != 0,
                reason: row.get(9)?,
            })
        })?;
        mapped.collect::<std::result::Result<Vec<_>, _>>()?
    };
    Ok(SnapshotRecord {
        id: row.0,
        project_key: row.1,
        canonical_path: row.2,
        contract_project_id: row.3,
        captured_at: row.4,
        trigger,
        head: row.6,
        worktree_clean: row.7.map(|value| value != 0),
        dirty_paths,
        input_manifest_digest: row.9,
        content_digest: row.10,
        scan_state,
        state_reasons,
        schema_version: row.13,
        inputs,
    })
}

fn fixed_inputs(root: &Path) -> Result<(Vec<PathBuf>, Vec<String>, bool)> {
    const FIXED: &[&str] = &[
        ".virgo/project.yaml",
        ".virgo/acceptance.yaml",
        ".virgo/roadmap.yaml",
        "TODO.md",
        "TODO.archive.md",
    ];
    let mut paths = FIXED.iter().map(PathBuf::from).collect::<Vec<_>>();
    let mut reasons = Vec::new();
    let mut partial = false;
    let sessions = root.join(".virgo/sessions");
    if sessions.is_dir() {
        let mut session_paths = Vec::new();
        if collect_files(root, &sessions, &mut session_paths).is_err() {
            push_reason(&mut reasons, "sessions_unreadable");
            partial = true;
        } else {
            paths.extend(session_paths);
        }
    }
    Ok((paths, reasons, partial))
}

fn collect_files(root: &Path, directory: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    let mut stack = vec![directory.to_path_buf()];
    let mut seen = 0u32;
    while let Some(current) = stack.pop() {
        let entries = std::fs::read_dir(&current)
            .map_err(|source| crate::error::io_error(&current, source))?;
        for entry in entries {
            let entry = entry.map_err(|source| crate::error::io_error(&current, source))?;
            let path = entry.path();
            let file_type = entry
                .file_type()
                .map_err(|source| crate::error::io_error(&path, source))?;
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_dir() {
                stack.push(path);
                continue;
            }
            if !file_type.is_file() {
                continue;
            }
            seen += 1;
            if seen > 1_000 {
                return Err(Error::InvalidConfiguration {
                    path: current,
                    message: "too many session files".into(),
                });
            }
            let path = entry.path();
            let rel = path
                .strip_prefix(root)
                .map_err(|_| Error::InvalidConfiguration {
                    path: path.clone(),
                    message: "session path escapes project root".into(),
                })?;
            out.push(rel.to_path_buf());
        }
    }
    out.sort();
    Ok(())
}

#[derive(Debug, Default)]
struct GitState {
    head: Option<String>,
    worktree_clean: Option<bool>,
    dirty_paths: Vec<String>,
    available: bool,
}

fn git_state(root: &Path) -> GitState {
    let head = Command::new("git")
        .arg("-C")
        .arg(root)
        .arg("rev-parse")
        .arg("--verify")
        .arg("HEAD")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let status = Command::new("git")
        .arg("-C")
        .arg(root)
        .arg("status")
        .arg("--porcelain")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok());
    let available = head.is_some() || status.is_some();
    let (worktree_clean, dirty_paths) = match status {
        Some(status) => {
            let lines: Vec<&str> = status
                .lines()
                .filter(|line| !line.trim().is_empty())
                .collect();
            let dirty = lines
                .iter()
                .filter_map(|line| line.get(3..).map(str::trim))
                .map(|line| {
                    line.rsplit_once(" -> ")
                        .map(|(_, value)| value)
                        .unwrap_or(line)
                        .trim_matches('"')
                        .to_string()
                })
                .collect();
            (Some(lines.is_empty()), dirty)
        }
        None => (None, Vec::new()),
    };
    GitState {
        head,
        worktree_clean,
        dirty_paths,
        available,
    }
}

fn dedup_key(
    project_key: &str,
    head: Option<&str>,
    worktree_clean: Option<bool>,
    content_digest: &str,
    scan_state: ScanState,
) -> String {
    let clean = worktree_clean
        .map(|value| if value { "clean" } else { "dirty" })
        .unwrap_or("unknown");
    let payload = format!(
        "{project_key}|{}|{clean}|{content_digest}|{}",
        head.unwrap_or("no-head"),
        scan_state.as_str()
    );
    format!("sha256:{}", sha256_hex(payload.as_bytes()))
}

fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn random_id() -> String {
    let mut buffer = [0u8; 6];
    if getrandom::fill(&mut buffer).is_err() {
        let nanos = Utc::now().timestamp_nanos_opt().unwrap_or_default();
        for (index, byte) in buffer.iter_mut().enumerate() {
            *byte = ((nanos >> ((index % 8) * 8)) as u8).wrapping_add(index as u8);
        }
    }
    buffer.iter().map(|byte| format!("{byte:02x}")).collect()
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

    fn project(path: &Path) -> IntelligenceProject {
        IntelligenceProject {
            project_key: "p1".into(),
            canonical_path: path.to_string_lossy().into_owned(),
            contract_project_id: None,
            name: "P1".into(),
            orphaned_at: None,
        }
    }

    fn store() -> (tempfile::TempDir, IntelligenceStore) {
        let dir = tempdir().unwrap();
        let store = IntelligenceStore::new(dir.path().join("intel"));
        store.open().unwrap();
        (dir, store)
    }

    #[test]
    fn builds_and_persists_snapshot_with_inputs() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join(".virgo/sessions")).unwrap();
        fs::write(root.join("TODO.md"), "# Todo\n").unwrap();
        fs::write(
            root.join(".virgo/acceptance.yaml"),
            "schema_version: 1\nproject:\n  kind: web\n",
        )
        .unwrap();
        fs::write(root.join(".virgo/sessions/s1.md"), "session").unwrap();

        let project = project(root);
        let draft = build_snapshot(
            &project,
            root,
            SnapshotTrigger::Manual,
            &[],
            &ManifestLimits::default(),
        )
        .unwrap();
        assert_eq!(draft.scan_state, ScanState::Complete);
        assert!(draft
            .inputs
            .iter()
            .any(|input| input.path_rel == ".virgo/sessions/s1.md"));
        assert!(draft
            .inputs
            .iter()
            .any(|input| input.path_rel == "TODO.md" && input.read_ok));

        let (_dir, store) = store();
        let inserted = insert_snapshot(&store, &draft).unwrap();
        assert_eq!(inserted.inputs.len(), draft.inputs.len());
        assert_eq!(
            inserted.content_digest.as_deref(),
            Some(draft.content_digest.as_str())
        );

        let duplicate = insert_snapshot(&store, &draft).unwrap();
        assert_eq!(duplicate.id, inserted.id);
        let fetched = get_snapshot(&store, &inserted.id).unwrap().unwrap();
        assert_eq!(fetched.id, inserted.id);
        assert_eq!(list_snapshots(&store, "p1", 10).unwrap().len(), 1);
    }

    #[test]
    fn truncation_marks_partial() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("TODO.md"), "0123456789").unwrap();
        let project = project(root);
        let draft = build_snapshot(
            &project,
            root,
            SnapshotTrigger::Manual,
            &[],
            &ManifestLimits {
                max_files: 10,
                max_total_bytes: 1_000,
                max_file_bytes: 4,
            },
        )
        .unwrap();
        assert_eq!(draft.scan_state, ScanState::Partial);
        assert!(draft
            .state_reasons
            .iter()
            .any(|reason| reason == "max_file_bytes"));
    }

    #[test]
    fn non_git_is_recorded_without_faking_head() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("TODO.md"), "# Todo\n").unwrap();
        let project = project(root);
        let draft = build_snapshot(
            &project,
            root,
            SnapshotTrigger::Manual,
            &[],
            &ManifestLimits::default(),
        )
        .unwrap();
        assert!(draft.head.is_none());
        assert!(draft.worktree_clean.is_none());
        assert!(draft.state_reasons.iter().any(|reason| reason == "non_git"));
    }
}
