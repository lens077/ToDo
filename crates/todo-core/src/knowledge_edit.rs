//! Explicit, single-file editing of indexed knowledge documents
//! (`docs/knowledge-editing-spec.md`, `DECISIONS.md` 决策⑫).
//!
//! The file is the source of truth. A save is a compare-and-swap over the exact
//! bytes the reader handed to the editor: re-read, verify the CAS token, write
//! the previous state to a project-scoped restore store, re-verify, then replace
//! atomically. Nothing is formatted, moved, or renamed, and the index is updated
//! in the same call so search sees the new text immediately.
//!
//! Restore points live under the application state directory
//! (`~/.todo/workspace/knowledge-history/<project_id>/`) instead of a `.todo/`
//! beside the document: skill libraries are shared with other tools and must not
//! be polluted by our recovery state.

use std::{
    collections::hash_map::DefaultHasher,
    fs,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    time::Duration,
};

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use crate::{
    error::io_error,
    history::{diff_lines, TextDiff},
    knowledge::{
        cjk_spaced, content_hash, document_from_id, now_ms, resolve_document_path, suggest_type,
        TextFormat, MAX_SCAN_FILE_BYTES,
    },
    knowledge_frontmatter::{apply_edits as apply_frontmatter_edits, KnowledgeFrontmatterEdit},
    lock::lock_at,
    Error, KnowledgeDocument, Result, WorkspaceStore,
};

/// Restore points kept per project. Oldest snapshots are pruned after a save;
/// pruning is best-effort and never fails the save itself.
pub const KNOWLEDGE_HISTORY_KEEP: usize = 100;

const HISTORY_DIR: &str = "knowledge-history";
const LOCK_DIR: &str = "knowledge-locks";
const LOCK_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct KnowledgeHistoryEntry {
    pub version: u64,
    /// RFC 3339 timestamp of when the snapshot was taken.
    pub at: String,
    pub relative_path: String,
    /// `knowledge-edit` or `knowledge-restore`.
    pub op: String,
    pub bytes: usize,
    pub blob: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct KnowledgeSaveResult {
    pub document: KnowledgeDocument,
    /// `None` when the save was a no-op (content unchanged) or the snapshot
    /// could not be created; the file itself is still authoritative.
    pub history_version: Option<u64>,
    /// `false` when the file was written but the index update failed. The next
    /// scan repairs the projection; the UI tells the user to rescan.
    pub indexed: bool,
}

impl WorkspaceStore {
    /// Writes `content` to one document, provided the file still hashes to
    /// `base_hash`. Line endings and the BOM of the file on disk are restored
    /// before the atomic replacement.
    pub fn knowledge_save(
        &self,
        document_id: &str,
        base_hash: &str,
        content: &str,
    ) -> Result<KnowledgeSaveResult> {
        if content.len() as u64 > MAX_SCAN_FILE_BYTES {
            return Err(Error::KnowledgeTooLarge {
                limit: MAX_SCAN_FILE_BYTES,
            });
        }
        self.write_knowledge(document_id, base_hash, "knowledge-edit", |current| {
            let format = TextFormat::detect(current);
            if format.line_ending == "mixed" {
                return Err(Error::KnowledgeReadOnly(
                    "混合行尾（v1 仅支持纯 LF 或纯 CRLF）".to_string(),
                ));
            }
            Ok(format.apply(content))
        })
    }

    /// Replaces the value ranges of known frontmatter scalars, leaving every
    /// other byte of the file untouched. Same CAS and restore-point contract
    /// as [`WorkspaceStore::knowledge_save`].
    pub fn knowledge_save_frontmatter(
        &self,
        document_id: &str,
        base_hash: &str,
        edits: &[KnowledgeFrontmatterEdit],
    ) -> Result<KnowledgeSaveResult> {
        self.write_knowledge(document_id, base_hash, "knowledge-frontmatter", |current| {
            if TextFormat::detect(current).line_ending == "mixed" {
                return Err(Error::KnowledgeReadOnly(
                    "混合行尾（v1 仅支持纯 LF 或纯 CRLF）".to_string(),
                ));
            }
            apply_frontmatter_edits(current, edits)
        })
    }

    fn write_knowledge<F>(
        &self,
        document_id: &str,
        base_hash: &str,
        op: &str,
        derive: F,
    ) -> Result<KnowledgeSaveResult>
    where
        F: FnOnce(&str) -> Result<String>,
    {
        let connection = self.connect()?;
        let document = document_from_id(&connection, document_id)?;
        if document.tombstone {
            return Err(Error::KnowledgeReadOnly("文件已删除".to_string()));
        }
        let root = self.project_root(&connection, &document.project_id)?;
        let path = resolve_document_path(&root, &document.relative_path)?;
        let _guard = self.knowledge_lock(&document.project_id, &document.relative_path)?;

        let current = read_text(&path)?;
        if content_hash(&current) != base_hash {
            return Err(Error::ConcurrentModification);
        }
        let updated = derive(&current)?;
        if updated.len() as u64 > MAX_SCAN_FILE_BYTES {
            return Err(Error::KnowledgeTooLarge {
                limit: MAX_SCAN_FILE_BYTES,
            });
        }
        if updated == current {
            return Ok(KnowledgeSaveResult {
                document,
                history_version: None,
                indexed: true,
            });
        }

        let history = self.knowledge_history_store(&document.project_id);
        let entry = history.record(&document.relative_path, current.as_bytes(), op)?;

        // History I/O widened the window while an external editor (which does
        // not share our advisory lock) may have written. Verify once more
        // before the atomic replacement, exactly like the task writer.
        let recheck = read_text(&path)?;
        if content_hash(&recheck) != base_hash {
            return Err(Error::ConcurrentModification);
        }
        crate::atomic_write(&path, updated.as_bytes())?;

        let indexed = self
            .refresh_knowledge_index(&connection, &document, &path, &updated)
            .is_ok();
        let document = if indexed {
            document_from_id(&connection, document_id).unwrap_or(document)
        } else {
            with_recomputed_metadata(document, &updated, &path)
        };
        let _ = history.prune(KNOWLEDGE_HISTORY_KEEP);
        Ok(KnowledgeSaveResult {
            document,
            history_version: Some(entry.version),
            indexed,
        })
    }

    /// Restores the exact bytes of a previous snapshot, with the same CAS
    /// contract as a save. The state being replaced is itself recorded first,
    /// so a restore is undoable.
    pub fn knowledge_restore(
        &self,
        document_id: &str,
        version: u64,
        base_hash: &str,
    ) -> Result<KnowledgeSaveResult> {
        let connection = self.connect()?;
        let document = document_from_id(&connection, document_id)?;
        if document.tombstone {
            return Err(Error::KnowledgeReadOnly("文件已删除".to_string()));
        }
        let root = self.project_root(&connection, &document.project_id)?;
        let path = resolve_document_path(&root, &document.relative_path)?;
        let _guard = self.knowledge_lock(&document.project_id, &document.relative_path)?;

        let current = read_text(&path)?;
        if content_hash(&current) != base_hash {
            return Err(Error::ConcurrentModification);
        }
        let history = self.knowledge_history_store(&document.project_id);
        let entry = history
            .entry_for(&document.relative_path, version)?
            .ok_or(Error::KnowledgeHistoryVersionNotFound(version))?;
        if entry.bytes as u64 > MAX_SCAN_FILE_BYTES {
            return Err(Error::KnowledgeTooLarge {
                limit: MAX_SCAN_FILE_BYTES,
            });
        }
        let snapshot = history.read(version)?;
        let snapshot_text = String::from_utf8(snapshot.clone()).map_err(|_| Error::InvalidUtf8)?;
        if snapshot == current.as_bytes() {
            return Ok(KnowledgeSaveResult {
                document,
                history_version: None,
                indexed: true,
            });
        }

        let record = history.record(
            &document.relative_path,
            current.as_bytes(),
            "knowledge-restore",
        )?;
        let recheck = read_text(&path)?;
        if content_hash(&recheck) != base_hash {
            return Err(Error::ConcurrentModification);
        }
        // Snapshots are written verbatim: a restore must not normalize the
        // line endings of the state it is bringing back.
        crate::atomic_write(&path, &snapshot)?;

        let indexed = self
            .refresh_knowledge_index(&connection, &document, &path, &snapshot_text)
            .is_ok();
        let document = if indexed {
            document_from_id(&connection, document_id).unwrap_or(document)
        } else {
            with_recomputed_metadata(document, &snapshot_text, &path)
        };
        let _ = history.prune(KNOWLEDGE_HISTORY_KEEP);
        Ok(KnowledgeSaveResult {
            document,
            history_version: Some(record.version),
            indexed,
        })
    }

    /// Restore points for one document, oldest first.
    pub fn knowledge_history(&self, document_id: &str) -> Result<Vec<KnowledgeHistoryEntry>> {
        let connection = self.connect()?;
        let document = document_from_id(&connection, document_id)?;
        self.knowledge_history_store(&document.project_id)
            .entries_for(&document.relative_path)
    }

    /// Left/right line diff between the current file and one snapshot.
    pub fn knowledge_history_diff(&self, document_id: &str, version: u64) -> Result<TextDiff> {
        let connection = self.connect()?;
        let document = document_from_id(&connection, document_id)?;
        let root = self.project_root(&connection, &document.project_id)?;
        let path = resolve_document_path(&root, &document.relative_path)?;
        let current = read_text(&path)?;
        let history = self.knowledge_history_store(&document.project_id);
        let entry = history
            .entry_for(&document.relative_path, version)?
            .ok_or(Error::KnowledgeHistoryVersionNotFound(version))?;
        if entry.bytes as u64 > MAX_SCAN_FILE_BYTES {
            return Err(Error::KnowledgeTooLarge {
                limit: MAX_SCAN_FILE_BYTES,
            });
        }
        let snapshot = history.read(version)?;
        let snapshot_text = String::from_utf8(snapshot).map_err(|_| Error::InvalidUtf8)?;
        Ok(diff_lines(&current, &snapshot_text))
    }

    /// One lock per document, kept in application state: the document itself
    /// is never accompanied by a sidecar lock file.
    fn knowledge_lock(
        &self,
        project_id: &str,
        relative_path: &str,
    ) -> Result<crate::lock::FileLockGuard> {
        let mut hasher = DefaultHasher::new();
        relative_path.hash(&mut hasher);
        let path = self
            .root()
            .join(LOCK_DIR)
            .join(safe_segment(project_id))
            .join(format!("{:016x}.lock", hasher.finish()));
        lock_at(path, LOCK_TIMEOUT)
    }

    fn knowledge_history_store(&self, project_id: &str) -> KnowledgeHistoryStore {
        KnowledgeHistoryStore {
            root: self.root().join(HISTORY_DIR).join(safe_segment(project_id)),
        }
    }

    /// Rewrites title, content hash, mtime, and the FTS row for one document.
    /// Logical type and classification source are deliberately untouched: a
    /// save edits text, not the user's confirmed mapping.
    fn refresh_knowledge_index(
        &self,
        connection: &Connection,
        document: &KnowledgeDocument,
        path: &Path,
        content: &str,
    ) -> Result<()> {
        let (_, title) = suggest_type(&document.relative_path, content);
        let modified_at = fs::metadata(path)
            .ok()
            .and_then(|metadata| metadata.modified().ok())
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_millis() as i64)
            .unwrap_or(0);
        let index = connection.unchecked_transaction()?;
        let changed = index.execute(
            "UPDATE knowledge_documents
             SET title = ?2, content_hash = ?3, modified_at = ?4, indexed_at = ?5
             WHERE id = ?1",
            params![
                document.id,
                title,
                content_hash(content),
                modified_at,
                now_ms()
            ],
        )?;
        if changed == 0 {
            return Err(Error::KnowledgeNotFound(document.id.clone()));
        }
        index.execute(
            "DELETE FROM knowledge_fts WHERE doc_id = ?1",
            params![document.id],
        )?;
        index.execute(
            "INSERT INTO knowledge_fts (doc_id, title, body) VALUES (?1, ?2, ?3)",
            params![document.id, cjk_spaced(&title), cjk_spaced(content)],
        )?;
        index.commit()?;
        Ok(())
    }
}

/// Project-scoped restore store. One `index.jsonl` per project, one blob per
/// version; entries carry the relative path so two documents with the same
/// file name never collide.
struct KnowledgeHistoryStore {
    root: PathBuf,
}

impl KnowledgeHistoryStore {
    fn index_path(&self) -> PathBuf {
        self.root.join("index.jsonl")
    }

    fn ensure_layout(&self) -> Result<()> {
        fs::create_dir_all(&self.root).map_err(|source| io_error(&self.root, source))
    }

    fn entries(&self) -> Result<Vec<KnowledgeHistoryEntry>> {
        let Ok(text) = fs::read_to_string(self.index_path()) else {
            return Ok(Vec::new());
        };
        let mut entries = Vec::new();
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            // A truncated final line (power loss mid-append) must not make the
            // whole history unreadable.
            if let Ok(entry) = serde_json::from_str::<KnowledgeHistoryEntry>(line) {
                entries.push(entry);
            }
        }
        entries.sort_by_key(|entry| entry.version);
        Ok(entries)
    }

    fn entries_for(&self, relative_path: &str) -> Result<Vec<KnowledgeHistoryEntry>> {
        Ok(self
            .entries()?
            .into_iter()
            .filter(|entry| entry.relative_path == relative_path)
            .collect())
    }

    fn entry_for(
        &self,
        relative_path: &str,
        version: u64,
    ) -> Result<Option<KnowledgeHistoryEntry>> {
        Ok(self
            .entries()?
            .into_iter()
            .find(|entry| entry.version == version && entry.relative_path == relative_path))
    }

    /// Captures the bytes being replaced. The caller holds the document lock,
    /// so version allocation only needs to serialize against other documents
    /// in the same project.
    fn record(&self, relative_path: &str, bytes: &[u8], op: &str) -> Result<KnowledgeHistoryEntry> {
        self.ensure_layout()?;
        let _guard = lock_at(self.root.join(".index.lock"), LOCK_TIMEOUT)?;
        let version = self
            .entries()?
            .last()
            .map_or(1, |entry| entry.version.saturating_add(1));
        let blob = format!("v{version:06}.snap");
        crate::atomic_write(self.root.join(&blob), bytes)?;
        let entry = KnowledgeHistoryEntry {
            version,
            at: chrono::Local::now().to_rfc3339(),
            relative_path: relative_path.to_string(),
            op: op.to_string(),
            bytes: bytes.len(),
            blob,
        };
        self.append_index(&entry)?;
        Ok(entry)
    }

    fn read(&self, version: u64) -> Result<Vec<u8>> {
        let entry = self
            .entries()?
            .into_iter()
            .find(|entry| entry.version == version)
            .ok_or(Error::KnowledgeHistoryVersionNotFound(version))?;
        let path = self.root.join(&entry.blob);
        fs::read(&path).map_err(|source| io_error(&path, source))
    }

    /// Deletes all but the newest `keep` snapshots, oldest first.
    fn prune(&self, keep: usize) -> Result<usize> {
        self.ensure_layout()?;
        let _guard = lock_at(self.root.join(".index.lock"), LOCK_TIMEOUT)?;
        let entries = self.entries()?;
        if entries.len() <= keep {
            return Ok(0);
        }
        let (drop, kept) = entries.split_at(entries.len() - keep);
        for entry in drop {
            let _ = fs::remove_file(self.root.join(&entry.blob));
        }
        let mut rewritten = String::new();
        for entry in kept {
            rewritten.push_str(&serde_json::to_string(entry).map_err(Error::history_encode)?);
            rewritten.push('\n');
        }
        crate::atomic_write(self.index_path(), rewritten.as_bytes())?;
        Ok(drop.len())
    }

    fn append_index(&self, entry: &KnowledgeHistoryEntry) -> Result<()> {
        use std::io::Write;
        let path = self.index_path();
        let mut line = serde_json::to_string(entry).map_err(Error::history_encode)?;
        line.push('\n');
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|source| io_error(&path, source))?;
        file.write_all(line.as_bytes())
            .map_err(|source| io_error(&path, source))?;
        file.sync_all().map_err(|source| io_error(&path, source))?;
        Ok(())
    }
}

fn read_text(path: &Path) -> Result<String> {
    let bytes = fs::read(path).map_err(|source| io_error(path, source))?;
    String::from_utf8(bytes).map_err(|_| Error::InvalidUtf8)
}

/// Keeps the response useful when the index update failed: the file is already
/// written, so report its new title and mtime even though the row is stale.
fn with_recomputed_metadata(
    document: KnowledgeDocument,
    content: &str,
    path: &Path,
) -> KnowledgeDocument {
    let (_, title) = suggest_type(&document.relative_path, content);
    let modified_at = fs::metadata(path)
        .ok()
        .and_then(|metadata| metadata.modified().ok())
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(document.modified_at);
    KnowledgeDocument {
        title,
        modified_at,
        ..document
    }
}

/// Project IDs are generated UUIDs, but the history directory is persisted
/// state: sanitize the segment so a malformed ID can never escape the store.
fn safe_segment(value: &str) -> String {
    value
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect()
}
