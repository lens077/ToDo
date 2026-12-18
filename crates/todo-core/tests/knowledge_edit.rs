//! Contract tests for explicit knowledge editing (`docs/knowledge-editing-spec.md` §13).
//!
//! Each acceptance criterion in the spec maps to a test here: no-op saves are
//! silent, bytes survive the round trip (BOM and CRLF included), external edits
//! win over a stale editor buffer, and every effective save leaves exactly one
//! restore point.

use std::fs;
use std::path::Path;

use proptest::prelude::*;
use tempfile::TempDir;
use todo_core::{DiffKind, Error, KnowledgeDocument, WorkspaceStore, KNOWLEDGE_HISTORY_KEEP};

struct Fixture {
    store: WorkspaceStore,
    project: String,
    root: TempDir,
    _store_dir: TempDir,
}

impl Fixture {
    fn new(files: &[(&str, &str)]) -> Self {
        let store_dir = tempfile::tempdir().unwrap();
        let store = WorkspaceStore::new(store_dir.path().join("ws"));
        let workspace = store.create_workspace("Main", "").unwrap();
        let root = tempfile::tempdir().unwrap();
        for (name, content) in files {
            write(root.path(), name, content);
        }
        let project = store
            .add_project(&workspace.id, root.path())
            .unwrap()
            .project;
        Self {
            store,
            project: project.id,
            root,
            _store_dir: store_dir,
        }
    }

    fn document(&self, relative_path: &str) -> KnowledgeDocument {
        self.store
            .knowledge_list(&self.project)
            .unwrap()
            .into_iter()
            .find(|document| document.relative_path == relative_path)
            .unwrap_or_else(|| panic!("missing document {relative_path}"))
    }

    fn read(&self, relative_path: &str) -> todo_core::KnowledgeDocumentContent {
        self.store
            .knowledge_read(&self.document(relative_path).id)
            .unwrap()
    }

    fn disk(&self, relative_path: &str) -> Vec<u8> {
        fs::read(self.root.path().join(relative_path)).unwrap()
    }

    fn save(&self, relative_path: &str, content: &str) -> todo_core::KnowledgeSaveResult {
        let document = self.read(relative_path);
        self.store
            .knowledge_save(&document.document.id, &document.base_hash, content)
            .unwrap()
    }
}

fn write(root: &Path, name: &str, content: &str) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

const LF: &str = "# 标题\n\n第一行\n第二行\n";
const CRLF: &str = "# 标题\r\n\r\n第一行\r\n第二行\r\n";
const BOM: &str = "\u{feff}# 标题\n\n第一行\n";

fn scan(fixture: &Fixture) {
    fixture.store.knowledge_scan(&fixture.project).unwrap();
}

#[test]
fn a1_noop_save_writes_nothing_and_keeps_history_empty() {
    let fixture = Fixture::new(&[("lf.md", LF)]);
    scan(&fixture);
    let before = fixture.disk("lf.md");
    let document = fixture.document("lf.md");
    let content = fixture.read("lf.md");

    let result = fixture
        .store
        .knowledge_save(&document.id, &content.base_hash, &content.content)
        .unwrap();

    assert_eq!(result.history_version, None);
    assert!(result.indexed);
    assert_eq!(fixture.disk("lf.md"), before);
    assert!(fixture
        .store
        .knowledge_history(&document.id)
        .unwrap()
        .is_empty());
}

#[test]
fn a2_edited_line_round_trips_and_untouched_lines_stay_identical() {
    let fixture = Fixture::new(&[("lf.md", LF)]);
    scan(&fixture);
    let edited = "# 标题\n\n第一行\n第二行改了\n";

    let result = fixture.save("lf.md", edited);

    assert!(result.history_version.is_some());
    assert_eq!(fixture.disk("lf.md"), edited.as_bytes());
    // Re-reading reports the editor text and the new title.
    let read = fixture.read("lf.md");
    assert_eq!(read.content, edited);
    assert_eq!(read.document.title, "标题");
}

#[test]
fn a3_crlf_file_stays_pure_crlf_after_save() {
    let fixture = Fixture::new(&[("crlf.md", CRLF)]);
    scan(&fixture);
    let read = fixture.read("crlf.md");
    assert_eq!(read.line_ending, "crlf");
    assert!(read.content.contains("\r\n"));

    // A textarea normalizes CRLF to LF; the save path must restore it.
    let edited_lf = read
        .content
        .replace("\r\n", "\n")
        .replace("第二行", "第二行改了");
    fixture.save("crlf.md", &edited_lf);

    let disk = String::from_utf8(fixture.disk("crlf.md")).unwrap();
    assert_eq!(disk, edited_lf.replace('\n', "\r\n"));
    let without_pairs = disk.replace("\r\n", "");
    assert!(!without_pairs.contains('\n') && !without_pairs.contains('\r'));
}

#[test]
fn a4_mixed_line_endings_are_read_only() {
    let fixture = Fixture::new(&[("mixed.md", "# 标题\n\n第一行\r\n第二行\n")]);
    scan(&fixture);
    let read = fixture.read("mixed.md");
    assert_eq!(read.line_ending, "mixed");
    assert!(!read.editable);
    assert!(read.read_only_reason.unwrap().contains("混合行尾"));

    let result = fixture
        .store
        .knowledge_save(&read.document.id, &read.base_hash, &read.content);
    assert!(matches!(result, Err(Error::KnowledgeReadOnly(_))));
}

#[test]
fn a5_external_edit_after_read_fails_the_save_and_keeps_the_external_bytes() {
    let fixture = Fixture::new(&[("lf.md", LF)]);
    scan(&fixture);
    let read = fixture.read("lf.md");
    let external = "# 标题\n\n外部改过\n";
    write(fixture.root.path(), "lf.md", external);

    let result = fixture
        .store
        .knowledge_save(&read.document.id, &read.base_hash, "我的版本\n");

    assert!(matches!(result, Err(Error::ConcurrentModification)));
    assert_eq!(fixture.disk("lf.md"), external.as_bytes());
}

#[test]
fn a6_save_updates_title_hash_mtime_and_search_index() {
    let fixture = Fixture::new(&[("notes.md", "# 旧标题\n\n旧正文\n")]);
    scan(&fixture);
    let before = fixture.document("notes.md");
    fixture
        .store
        .knowledge_confirm(&before.id, "reference")
        .unwrap();

    fixture.save("notes.md", "# 新标题\n\n新正文术语 argonaut\n");

    let after = fixture.document("notes.md");
    assert_eq!(after.title, "新标题");
    assert_eq!(
        after.logical_type, "reference",
        "confirmed type must survive"
    );
    assert_eq!(after.classification_source, "confirmed");
    assert!(after.modified_at >= before.modified_at);
    assert!(after.indexed_at >= before.indexed_at);

    let hits = fixture
        .store
        .knowledge_search(&fixture.project, "argonaut")
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].document.relative_path, "notes.md");
    assert!(hits[0].snippet.contains("argonaut"));
}

#[test]
fn a7_save_creates_one_restore_point_and_restore_is_exact_and_undoable() {
    let fixture = Fixture::new(&[("lf.md", LF)]);
    scan(&fixture);
    let original = fixture.disk("lf.md");
    let document = fixture.document("lf.md");

    let saved = fixture.save("lf.md", "# 标题\n\n第一行\n第二行改了\n");
    let version = saved.history_version.unwrap();
    let history = fixture.store.knowledge_history(&document.id).unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].version, version);
    assert_eq!(history[0].op, "knowledge-edit");
    assert_eq!(history[0].bytes, original.len());

    let current = fixture.read("lf.md");
    let restored = fixture
        .store
        .knowledge_restore(&document.id, version, &current.base_hash)
        .unwrap();
    assert!(restored.history_version.is_some());
    assert_eq!(
        fixture.disk("lf.md"),
        original,
        "restore must be byte-exact"
    );

    let history = fixture.store.knowledge_history(&document.id).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[1].op, "knowledge-restore");
    assert_eq!(history[1].relative_path, "lf.md");
}

#[test]
fn a7b_restore_refuses_a_stale_base_hash() {
    let fixture = Fixture::new(&[("lf.md", LF)]);
    scan(&fixture);
    let document = fixture.document("lf.md");
    fixture.save("lf.md", "# 标题\n\n改了一行\n");
    let version = fixture.store.knowledge_history(&document.id).unwrap()[0].version;
    let read = fixture.read("lf.md");
    write(fixture.root.path(), "lf.md", "外部写入\n");

    let result = fixture
        .store
        .knowledge_restore(&document.id, version, &read.base_hash);
    assert!(matches!(result, Err(Error::ConcurrentModification)));
    assert_eq!(fixture.disk("lf.md"), "外部写入\n".as_bytes());
}

#[test]
fn a8_tombstone_oversize_non_utf8_and_symlink_are_rejected() {
    // Tombstone: the row survives, the save does not resurrect the file.
    let fixture = Fixture::new(&[("gone.md", LF)]);
    scan(&fixture);
    let gone = fixture.document("gone.md");
    fs::remove_file(fixture.root.path().join("gone.md")).unwrap();
    scan(&fixture);
    assert!(fixture.document("gone.md").tombstone);
    assert!(matches!(
        fixture
            .store
            .knowledge_save(&gone.id, "irrelevant", "# new\n"),
        Err(Error::KnowledgeReadOnly(_))
    ));

    // Oversized: indexed while small, grown past the scan limit afterwards.
    let fixture = Fixture::new(&[("big.md", LF)]);
    scan(&fixture);
    let big = fixture.document("big.md");
    fs::write(fixture.root.path().join("big.md"), "x".repeat(600 * 1024)).unwrap();
    assert!(matches!(
        fixture.store.knowledge_read(&big.id),
        Err(Error::KnowledgeTooLarge { .. })
    ));

    // Non-UTF-8: indexed as text first, then replaced with binary content.
    let fixture = Fixture::new(&[("binary.md", LF)]);
    scan(&fixture);
    let binary = fixture.document("binary.md");
    fs::write(fixture.root.path().join("binary.md"), [0xff, 0xfe, 0x00]).unwrap();
    assert!(matches!(
        fixture.store.knowledge_read(&binary.id),
        Err(Error::InvalidUtf8)
    ));
    assert!(matches!(
        fixture
            .store
            .knowledge_save(&binary.id, "irrelevant", "text"),
        Err(Error::InvalidUtf8) | Err(Error::KnowledgeReadOnly(_))
    ));
}

#[cfg(unix)]
#[test]
fn a8b_symlink_targets_are_rejected() {
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("target.md"), LF).unwrap();
    let fixture = Fixture::new(&[]);
    std::os::unix::fs::symlink(
        outside.path().join("target.md"),
        fixture.root.path().join("link.md"),
    )
    .unwrap();
    scan(&fixture);
    // The walker may index the symlink; whether it does or not, reading or
    // saving through it must be refused.
    let document = fixture.document("link.md");
    let read = fixture.store.knowledge_read(&document.id);
    assert!(
        matches!(read, Err(Error::KnowledgeReadOnly(_))),
        "symlink read must be refused: {read:?}"
    );
    assert!(matches!(
        fixture
            .store
            .knowledge_save(&document.id, "irrelevant", "x"),
        Err(Error::KnowledgeReadOnly(_))
    ));
}

#[test]
fn bom_is_stripped_for_the_editor_and_restored_on_save() {
    let fixture = Fixture::new(&[("bom.md", BOM)]);
    scan(&fixture);
    let read = fixture.read("bom.md");
    assert!(read.bom);
    assert!(!read.content.starts_with('\u{feff}'));

    fixture.save("bom.md", "# 标题\n\n改了\n");

    let disk = fixture.disk("bom.md");
    assert!(disk.starts_with("\u{feff}".as_bytes()));
    assert_eq!(String::from_utf8(disk).unwrap(), "\u{feff}# 标题\n\n改了\n");
}

#[test]
fn escape_paths_never_write_outside_the_project_root() {
    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("secret.md");
    fs::write(&secret, "keep\n").unwrap();
    let fixture = Fixture::new(&[("notes.md", LF)]);
    scan(&fixture);
    let document = fixture.document("notes.md");

    // White-box: the index is derived state, so a poisoned relative path is a
    // legitimate way to exercise the boundary without moving a real file.
    let connection =
        rusqlite::Connection::open(fixture.store.root().join("workspace.sqlite")).unwrap();
    connection
        .execute(
            "UPDATE knowledge_documents SET relative_path = '../secret.md' WHERE id = ?1",
            [&document.id],
        )
        .unwrap();
    let result = fixture
        .store
        .knowledge_save(&document.id, "irrelevant", "pwned\n");
    assert!(matches!(result, Err(Error::KnowledgeReadOnly(_))));
    assert_eq!(fs::read(&secret).unwrap(), b"keep\n");
}

#[test]
fn history_is_scoped_per_project_and_path() {
    let fixture = Fixture::new(&[("a/same.md", LF), ("b/same.md", LF)]);
    scan(&fixture);
    let first = fixture.document("a/same.md");
    let second = fixture.document("b/same.md");

    fixture.save("a/same.md", "# a\n\nchanged\n");

    let first_history = fixture.store.knowledge_history(&first.id).unwrap();
    let second_history = fixture.store.knowledge_history(&second.id).unwrap();
    assert_eq!(first_history.len(), 1);
    assert_eq!(first_history[0].relative_path, "a/same.md");
    assert!(second_history.is_empty());
}

#[test]
fn unknown_history_versions_are_reported_not_guessed() {
    let fixture = Fixture::new(&[("lf.md", LF)]);
    scan(&fixture);
    let read = fixture.read("lf.md");

    assert!(matches!(
        fixture.store.knowledge_history_diff(&read.document.id, 99),
        Err(Error::KnowledgeHistoryVersionNotFound(99))
    ));
    assert!(matches!(
        fixture
            .store
            .knowledge_restore(&read.document.id, 99, &read.base_hash),
        Err(Error::KnowledgeHistoryVersionNotFound(99))
    ));
}

#[test]
fn concurrent_saves_serialize_on_the_document_lock() {
    let fixture = Fixture::new(&[("lf.md", LF)]);
    scan(&fixture);
    let read = fixture.read("lf.md");
    let document_id = read.document.id.clone();
    let base_hash = read.base_hash.clone();

    let results = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..4)
            .map(|index| {
                let store = fixture.store.clone();
                let document_id = document_id.clone();
                let base_hash = base_hash.clone();
                scope.spawn(move || {
                    store.knowledge_save(
                        &document_id,
                        &base_hash,
                        &format!("# 标题\n\n并发写入 {index}\n"),
                    )
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect::<Vec<_>>()
    });

    let successes = results.iter().filter(|result| result.is_ok()).count();
    let conflicts = results
        .iter()
        .filter(|result| matches!(result, Err(Error::ConcurrentModification)))
        .count();
    assert_eq!(successes, 1, "exactly one writer may win: {results:?}");
    assert_eq!(
        conflicts, 3,
        "losers must conflict, not overwrite: {results:?}"
    );
    let disk = String::from_utf8(fixture.disk("lf.md")).unwrap();
    assert!(disk.starts_with("# 标题\n\n并发写入 "), "{disk}");
}

#[test]
fn index_failure_writes_the_file_and_reports_unindexed_until_rescan() {
    let fixture = Fixture::new(&[("lf.md", LF)]);
    scan(&fixture);
    let read = fixture.read("lf.md");

    // A trigger that aborts the FTS insert is a deterministic index failure;
    // the file write must still succeed and the restore point must exist.
    let database = fixture.store.root().join("workspace.sqlite");
    let connection = rusqlite::Connection::open(&database).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER fail_doc_update BEFORE UPDATE ON knowledge_documents
             BEGIN SELECT RAISE(ABORT, 'forced index failure'); END;",
        )
        .unwrap();

    let result = fixture
        .store
        .knowledge_save(
            &read.document.id,
            &read.base_hash,
            "# 标题\n\n索引失败也要落盘\n",
        )
        .unwrap();
    assert!(
        !result.indexed,
        "index failure must be reported, not hidden"
    );
    assert_eq!(
        fixture.disk("lf.md"),
        "# 标题\n\n索引失败也要落盘\n".as_bytes()
    );
    assert_eq!(
        fixture
            .store
            .knowledge_history(&read.document.id)
            .unwrap()
            .len(),
        1,
        "a written save always leaves a restore point"
    );

    // The next scan heals the projection; search sees the new text.
    connection
        .execute_batch("DROP TRIGGER fail_doc_update;")
        .unwrap();
    fixture.store.knowledge_scan(&fixture.project).unwrap();
    let hits = fixture
        .store
        .knowledge_search(&fixture.project, "索引失败")
        .unwrap();
    assert_eq!(hits.len(), 1);
}

#[test]
fn history_keeps_the_newest_versions_and_survives_reopen() {
    let fixture = Fixture::new(&[("lf.md", LF)]);
    scan(&fixture);
    let document = fixture.read("lf.md").document;

    for index in 0..(KNOWLEDGE_HISTORY_KEEP + 3) {
        let read = fixture.read("lf.md");
        fixture
            .store
            .knowledge_save(
                &document.id,
                &read.base_hash,
                &format!("# 标题\n\n版本 {index}\n"),
            )
            .unwrap();
    }

    let history = fixture.store.knowledge_history(&document.id).unwrap();
    assert_eq!(history.len(), KNOWLEDGE_HISTORY_KEEP);
    assert_eq!(
        history.first().unwrap().version,
        4,
        "oldest versions are pruned"
    );
    assert_eq!(
        history.last().unwrap().version,
        (KNOWLEDGE_HISTORY_KEEP + 3) as u64
    );

    // History is persisted state, not process memory.
    let reopened = WorkspaceStore::new(fixture.store.root().to_path_buf());
    assert_eq!(
        reopened.knowledge_history(&document.id).unwrap().len(),
        KNOWLEDGE_HISTORY_KEEP
    );
}

#[test]
fn size_limit_is_inclusive() {
    let limit = 512 * 1024usize;
    let big = "a".repeat(limit);
    let fixture = Fixture::new(&[("big.md", &big)]);
    scan(&fixture);
    let document = fixture.document("big.md");
    assert!(
        fixture.read("big.md").editable,
        "exactly 512 KiB is still editable"
    );

    let edited = format!("{}b", "a".repeat(limit - 1));
    fixture.save("big.md", &edited);
    assert_eq!(
        fs::metadata(fixture.root.path().join("big.md"))
            .unwrap()
            .len() as usize,
        limit
    );

    // Growing past the scan limit is refused before any read succeeds.
    fs::write(fixture.root.path().join("big.md"), "a".repeat(limit + 1)).unwrap();
    assert!(matches!(
        fixture.store.knowledge_read(&document.id),
        Err(Error::KnowledgeTooLarge { .. })
    ));
}

#[test]
fn deleting_the_file_after_read_does_not_resurrect_it() {
    let fixture = Fixture::new(&[("lf.md", LF)]);
    scan(&fixture);
    let read = fixture.read("lf.md");
    fs::remove_file(fixture.root.path().join("lf.md")).unwrap();

    let result =
        fixture
            .store
            .knowledge_save(&read.document.id, &read.base_hash, "# 标题\n\n复活\n");
    assert!(result.is_err());
    assert!(!fixture.root.path().join("lf.md").exists());
    assert!(fixture
        .store
        .knowledge_history(&read.document.id)
        .unwrap()
        .is_empty());
}

#[test]
fn history_diff_reports_the_replaced_lines() {
    let fixture = Fixture::new(&[("lf.md", LF)]);
    scan(&fixture);
    let saved = fixture.save("lf.md", "# 标题\n\n第一行\n第二行改了\n");
    let version = saved.history_version.unwrap();

    let diff = fixture
        .store
        .knowledge_history_diff(&saved.document.id, version)
        .unwrap();
    assert_eq!(diff.added, 1);
    assert_eq!(diff.removed, 1);
    assert!(diff
        .hunks
        .iter()
        .any(|hunk| hunk.kind == DiffKind::Removed && hunk.text == "第二行改了"));
    assert!(diff
        .hunks
        .iter()
        .any(|hunk| hunk.kind == DiffKind::Added && hunk.text == "第二行"));
}

proptest! {
    /// Any line replacement round-trips exactly: every other line keeps its
    /// bytes, and the edited line holds the replacement verbatim.
    #[test]
    fn arbitrary_line_replacement_round_trips(
        line_index in 0usize..3,
        replacement in "[^\\r\\n]{0,24}",
    ) {
        let fixture = Fixture::new(&[("lf.md", LF)]);
        scan(&fixture);
        let read = fixture.read("lf.md");
        let mut lines: Vec<String> = read.content.lines().map(str::to_string).collect();
        let index = line_index.min(lines.len() - 1);
        lines[index] = replacement.clone();
        let edited = lines.join("\n") + "\n";
        if edited == read.content {
            return Ok(());
        }
        fixture.save("lf.md", &edited);
        let disk = String::from_utf8(fixture.disk("lf.md")).unwrap();
        prop_assert_eq!(disk, edited);
    }
}
