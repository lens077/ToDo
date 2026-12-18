//! Contract tests for structured frontmatter editing (`docs/knowledge-editing-spec.md` M3).
//!
//! The value range is the only thing a save may replace: delimiters, key
//! order, comments, unknown keys, CRLF and BOM must survive byte for byte.

use std::fs;

use tempfile::TempDir;
use todo_core::{Error, KnowledgeDocumentContent, KnowledgeFrontmatterEdit, WorkspaceStore};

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
            let path = root.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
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

    fn read(&self, relative_path: &str) -> KnowledgeDocumentContent {
        let document = self
            .store
            .knowledge_list(&self.project)
            .unwrap()
            .into_iter()
            .find(|document| document.relative_path == relative_path)
            .unwrap();
        self.store.knowledge_read(&document.id).unwrap()
    }

    fn disk(&self, relative_path: &str) -> String {
        fs::read_to_string(self.root.path().join(relative_path)).unwrap()
    }

    fn save(&self, relative_path: &str, edits: &[(&str, &str)]) -> todo_core::KnowledgeSaveResult {
        let read = self.read(relative_path);
        let edits: Vec<KnowledgeFrontmatterEdit> = edits
            .iter()
            .map(|(key, value)| KnowledgeFrontmatterEdit {
                key: (*key).to_string(),
                value: (*value).to_string(),
            })
            .collect();
        self.store
            .knowledge_save_frontmatter(&read.document.id, &read.base_hash, &edits)
            .unwrap()
    }
}

const DOC: &str = "---\nname: demo\ndescription: 旧说明 # 保留这条注释\ntags: [a, b]\nunknown: keep\n---\n# 标题\n\n正文\n";

#[test]
fn read_exposes_known_scalars_and_hides_frontmatter_from_html() {
    let fixture = Fixture::new(&[("SKILL.md", DOC)]);
    fixture.store.knowledge_scan(&fixture.project).unwrap();
    let read = fixture.read("SKILL.md");

    assert!(read.frontmatter_present);
    let keys: Vec<&str> = read
        .frontmatter
        .iter()
        .map(|field| field.key.as_str())
        .collect();
    assert_eq!(keys, vec!["name", "description", "tags"]);
    let name = read
        .frontmatter
        .iter()
        .find(|field| field.key == "name")
        .unwrap();
    assert_eq!(name.value, "demo");
    assert!(name.editable);
    let tags = read
        .frontmatter
        .iter()
        .find(|field| field.key == "tags")
        .unwrap();
    assert!(!tags.editable);
    assert_eq!(tags.value_kind, "sequence");
    assert!(tags.read_only_reason.is_some());

    // The reading projection contains the body but not the metadata block.
    assert!(read.content_html.contains("<h1>标题</h1>"));
    assert!(!read.content_html.contains("name: demo"));
    assert!(!read.content_html.contains("unknown: keep"));
}

#[test]
fn save_replaces_only_the_value_range() {
    let fixture = Fixture::new(&[("SKILL.md", DOC)]);
    fixture.store.knowledge_scan(&fixture.project).unwrap();

    let result = fixture.save("SKILL.md", &[("description", "新说明")]);

    assert!(result.history_version.is_some());
    assert_eq!(
        fixture.disk("SKILL.md"),
        "---\nname: demo\ndescription: 新说明 # 保留这条注释\ntags: [a, b]\nunknown: keep\n---\n# 标题\n\n正文\n"
    );
    let read = fixture.read("SKILL.md");
    assert_eq!(
        read.frontmatter
            .iter()
            .find(|field| field.key == "description")
            .unwrap()
            .value,
        "新说明"
    );
}

#[test]
fn save_updates_search_index_and_keeps_confirmed_type() {
    let fixture = Fixture::new(&[("SKILL.md", DOC)]);
    fixture.store.knowledge_scan(&fixture.project).unwrap();
    let document = fixture.read("SKILL.md").document;
    fixture
        .store
        .knowledge_confirm(&document.id, "agent_instructions")
        .unwrap();

    fixture.save("SKILL.md", &[("description", "新的检索词 argonaut")]);

    let listed = fixture
        .store
        .knowledge_list(&fixture.project)
        .unwrap()
        .into_iter()
        .find(|candidate| candidate.id == document.id)
        .unwrap();
    assert_eq!(listed.logical_type, "agent_instructions");
    assert_eq!(listed.classification_source, "confirmed");
    let hits = fixture
        .store
        .knowledge_search(&fixture.project, "argonaut")
        .unwrap();
    assert_eq!(hits.len(), 1);
}

#[test]
fn noop_edit_writes_nothing() {
    let fixture = Fixture::new(&[("SKILL.md", DOC)]);
    fixture.store.knowledge_scan(&fixture.project).unwrap();
    let before = fixture.disk("SKILL.md");

    let result = fixture.save("SKILL.md", &[("name", "demo")]);

    assert_eq!(result.history_version, None);
    assert_eq!(fixture.disk("SKILL.md"), before);
    assert!(fixture
        .store
        .knowledge_history(&result.document.id)
        .unwrap()
        .is_empty());
}

#[test]
fn stale_base_hash_conflicts_and_keeps_external_bytes() {
    let fixture = Fixture::new(&[("SKILL.md", DOC)]);
    fixture.store.knowledge_scan(&fixture.project).unwrap();
    let read = fixture.read("SKILL.md");
    let external = DOC.replace("旧说明", "外部改过");
    fs::write(fixture.root.path().join("SKILL.md"), &external).unwrap();

    let result = fixture.store.knowledge_save_frontmatter(
        &read.document.id,
        &read.base_hash,
        &[KnowledgeFrontmatterEdit {
            key: "description".into(),
            value: "我的版本".into(),
        }],
    );

    assert!(matches!(result, Err(Error::ConcurrentModification)));
    assert_eq!(fixture.disk("SKILL.md"), external);
}

#[test]
fn non_scalar_and_unknown_keys_are_rejected() {
    let fixture = Fixture::new(&[("SKILL.md", DOC)]);
    fixture.store.knowledge_scan(&fixture.project).unwrap();
    let read = fixture.read("SKILL.md");

    for key in ["tags", "unknown", "missing"] {
        let result = fixture.store.knowledge_save_frontmatter(
            &read.document.id,
            &read.base_hash,
            &[KnowledgeFrontmatterEdit {
                key: key.into(),
                value: "x".into(),
            }],
        );
        assert!(
            matches!(result, Err(Error::KnowledgeReadOnly(_))),
            "{key} must be rejected"
        );
    }
    assert_eq!(fixture.disk("SKILL.md"), DOC);
}

#[test]
fn mixed_line_endings_are_read_only() {
    let source = "---\r\nname: demo\n---\r\n正文\n";
    let fixture = Fixture::new(&[("SKILL.md", source)]);
    fixture.store.knowledge_scan(&fixture.project).unwrap();
    let read = fixture.read("SKILL.md");
    assert!(!read.editable);

    let result = fixture.store.knowledge_save_frontmatter(
        &read.document.id,
        &read.base_hash,
        &[KnowledgeFrontmatterEdit {
            key: "name".into(),
            value: "x".into(),
        }],
    );
    assert!(matches!(result, Err(Error::KnowledgeReadOnly(_))));
}

#[test]
fn document_without_frontmatter_reports_absent() {
    let fixture = Fixture::new(&[("notes.md", "# 标题\n\n正文\n")]);
    fixture.store.knowledge_scan(&fixture.project).unwrap();
    let read = fixture.read("notes.md");
    assert!(!read.frontmatter_present);
    assert!(read.frontmatter.is_empty());
}

#[test]
fn restore_undoes_a_frontmatter_save() {
    let fixture = Fixture::new(&[("SKILL.md", DOC)]);
    fixture.store.knowledge_scan(&fixture.project).unwrap();
    let saved = fixture.save("SKILL.md", &[("name", "changed")]);
    let version = saved.history_version.unwrap();

    let current = fixture.read("SKILL.md");
    fixture
        .store
        .knowledge_restore(&current.document.id, version, &current.base_hash)
        .unwrap();

    assert_eq!(fixture.disk("SKILL.md"), DOC);
    let history = fixture
        .store
        .knowledge_history(&current.document.id)
        .unwrap();
    assert_eq!(history[0].op, "knowledge-frontmatter");
    assert_eq!(history[1].op, "knowledge-restore");
}

#[test]
fn crlf_and_bom_are_preserved_end_to_end() {
    let source = "\u{feff}---\r\nname: demo\r\ndescription: 旧\r\n---\r\n# 标题\r\n";
    let fixture = Fixture::new(&[("SKILL.md", source)]);
    fixture.store.knowledge_scan(&fixture.project).unwrap();
    let read = fixture.read("SKILL.md");
    assert!(read.bom);
    assert!(read.frontmatter_present);

    fixture.save("SKILL.md", &[("description", "新")]);

    assert_eq!(
        fixture.disk("SKILL.md"),
        "\u{feff}---\r\nname: demo\r\ndescription: 新\r\n---\r\n# 标题\r\n"
    );
}

#[cfg(unix)]
#[test]
fn parent_directory_symlink_outside_the_root_is_rejected() {
    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("secret.md");
    fs::write(&secret, DOC).unwrap();

    let fixture = Fixture::new(&[("SKILL.md", DOC)]);
    fixture.store.knowledge_scan(&fixture.project).unwrap();
    let read = fixture.read("SKILL.md");
    let document = read.document.clone();
    std::os::unix::fs::symlink(outside.path(), fixture.root.path().join("docs")).unwrap();

    // White-box: the index is derived state; point it at a path whose parent
    // is a symlink that escapes the project root.
    let database = fixture.store.root().join("workspace.sqlite");
    let connection = rusqlite::Connection::open(database).unwrap();
    connection
        .execute(
            "UPDATE knowledge_documents SET relative_path = 'docs/secret.md' WHERE id = ?1",
            [&document.id],
        )
        .unwrap();

    let result = fixture.store.knowledge_save_frontmatter(
        &document.id,
        &read.base_hash,
        &[KnowledgeFrontmatterEdit {
            key: "name".into(),
            value: "pwned".into(),
        }],
    );
    assert!(matches!(result, Err(Error::KnowledgeReadOnly(_))));
    assert_eq!(fs::read_to_string(&secret).unwrap(), DOC);
}

#[test]
fn history_diff_reports_the_frontmatter_value_change() {
    let fixture = Fixture::new(&[("SKILL.md", DOC)]);
    fixture.store.knowledge_scan(&fixture.project).unwrap();
    let saved = fixture.save("SKILL.md", &[("description", "新说明")]);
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
        .any(|hunk| hunk.kind == todo_core::DiffKind::Removed
            && hunk.text.contains("description: 新说明")));
    assert!(diff
        .hunks
        .iter()
        .any(|hunk| hunk.kind == todo_core::DiffKind::Added
            && hunk.text.contains("description: 旧说明")));
}

#[test]
fn several_frontmatter_saves_are_independent_versions() {
    let fixture = Fixture::new(&[("SKILL.md", DOC)]);
    fixture.store.knowledge_scan(&fixture.project).unwrap();
    let document = fixture.read("SKILL.md").document;

    for (index, (key, value)) in [("name", "one"), ("description", "two"), ("name", "three")]
        .into_iter()
        .enumerate()
    {
        let read = fixture.read("SKILL.md");
        let result = fixture
            .store
            .knowledge_save_frontmatter(
                &document.id,
                &read.base_hash,
                &[KnowledgeFrontmatterEdit {
                    key: key.into(),
                    value: value.into(),
                }],
            )
            .unwrap();
        assert_eq!(result.history_version, Some(index as u64 + 1));
    }

    let history = fixture.store.knowledge_history(&document.id).unwrap();
    assert_eq!(history.len(), 3);
    assert!(history
        .iter()
        .all(|entry| entry.op == "knowledge-frontmatter"));
    assert_eq!(
        fixture
            .read("SKILL.md")
            .frontmatter
            .iter()
            .find(|field| field.key == "name")
            .unwrap()
            .value,
        "three"
    );
}
