//! `todo knowledge` CLI contract: scan → read → save → search → history/diff → restore.
//!
//! The CLI is a thin wrapper over `todo_core::WorkspaceStore`; these tests run
//! the real binary against a temporary workspace registry so CAS, exit codes,
//! and JSON envelopes stay scriptable.

use std::{fs, process::Command};

use tempfile::TempDir;
use todo_core::WorkspaceStore;

struct Fixture {
    store_root: TempDir,
    project_dir: TempDir,
    project_id: String,
}

fn fixture() -> Fixture {
    let store_root = tempfile::tempdir().unwrap();
    let store = WorkspaceStore::new(store_root.path().join("workspace"));
    let workspace = store.create_workspace("Main", "").unwrap();
    let project_dir = tempfile::tempdir().unwrap();
    fs::write(
        project_dir.path().join("SKILL.md"),
        "---\nname: demo\ndescription: 旧说明\ntags: [a, b]\n---\n# 技能\n\n正文\n",
    )
    .unwrap();
    fs::write(
        project_dir.path().join("notes.md"),
        "# 随手记\n\n搜索词 argonaut\n",
    )
    .unwrap();
    let project = store
        .add_project(&workspace.id, project_dir.path())
        .unwrap()
        .project;
    Fixture {
        store_root,
        project_dir,
        project_id: project.id,
    }
}

fn todo(fixture: &Fixture, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_todo"))
        .env(
            "TODO_WORKSPACE_STORE",
            fixture.store_root.path().join("workspace"),
        )
        .args(args)
        .output()
        .unwrap()
}

fn json(output: &std::process::Output) -> serde_json::Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn document_id(fixture: &Fixture, relative_path: &str) -> String {
    let listed = json(&todo(
        fixture,
        &[
            "knowledge",
            "list",
            "--project",
            &fixture.project_id,
            "--json",
        ],
    ));
    listed["data"]["documents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|document| document["relative_path"] == relative_path)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn read_document(fixture: &Fixture, id: &str) -> serde_json::Value {
    json(&todo(
        fixture,
        &["knowledge", "read", "--document", id, "--json"],
    ))["data"]
        .clone()
}

#[test]
fn scan_read_save_and_conflict_are_scriptable() {
    let fixture = fixture();

    let scan = json(&todo(
        &fixture,
        &[
            "knowledge",
            "scan",
            "--project",
            &fixture.project_id,
            "--json",
        ],
    ));
    assert_eq!(scan["data"]["scanned"], 2);
    assert_eq!(scan["data"]["indexed"], 2);

    let listed = json(&todo(
        &fixture,
        &[
            "knowledge",
            "list",
            "--project",
            &fixture.project_id,
            "--json",
        ],
    ));
    assert_eq!(listed["data"]["documents"].as_array().unwrap().len(), 2);

    let id = document_id(&fixture, "SKILL.md");
    let read = read_document(&fixture, &id);
    assert_eq!(read["relative_path"], "SKILL.md");
    assert_eq!(
        read["content"],
        "---\nname: demo\ndescription: 旧说明\ntags: [a, b]\n---\n# 技能\n\n正文\n"
    );
    assert_eq!(read["frontmatter_present"], true);
    assert_eq!(read["frontmatter"][1]["key"], "description");
    let hash = read["base_hash"].as_str().unwrap().to_string();

    let content_dir = tempfile::tempdir().unwrap();
    let content_path = content_dir.path().join("new.md");
    fs::write(
        &content_path,
        "---\nname: demo\ndescription: CLI 写入 argonaut\ntags: [a, b]\n---\n# 技能\n\n正文\n",
    )
    .unwrap();
    let saved = json(&todo(
        &fixture,
        &[
            "knowledge",
            "save",
            "--document",
            &id,
            "--base-hash",
            &hash,
            "--content",
            content_path.to_str().unwrap(),
            "--json",
        ],
    ));
    assert_eq!(saved["data"]["document"]["relative_path"], "SKILL.md");
    assert!(saved["data"]["history_version"].is_number());
    assert_eq!(
        fs::read_to_string(fixture.project_dir.path().join("SKILL.md")).unwrap(),
        "---\nname: demo\ndescription: CLI 写入 argonaut\ntags: [a, b]\n---\n# 技能\n\n正文\n"
    );

    // A stale CAS token is an optimistic conflict (exit 5) and never writes.
    let conflict = todo(
        &fixture,
        &[
            "knowledge",
            "save",
            "--document",
            &id,
            "--base-hash",
            &hash,
            "--content",
            content_path.to_str().unwrap(),
            "--json",
        ],
    );
    assert_eq!(conflict.status.code(), Some(5));
    assert_eq!(
        fs::read_to_string(fixture.project_dir.path().join("SKILL.md")).unwrap(),
        "---\nname: demo\ndescription: CLI 写入 argonaut\ntags: [a, b]\n---\n# 技能\n\n正文\n"
    );

    let hits = json(&todo(
        &fixture,
        &[
            "knowledge",
            "search",
            "--project",
            &fixture.project_id,
            "argonaut",
            "--json",
        ],
    ));
    let hits = hits["data"]["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 2);
    assert!(hits
        .iter()
        .any(|hit| hit["document"]["relative_path"] == "SKILL.md"));
}

#[test]
fn frontmatter_save_history_diff_and_restore() {
    let fixture = fixture();
    json(&todo(
        &fixture,
        &[
            "knowledge",
            "scan",
            "--project",
            &fixture.project_id,
            "--json",
        ],
    ));
    let id = document_id(&fixture, "SKILL.md");
    let read = read_document(&fixture, &id);
    let original_hash = read["base_hash"].as_str().unwrap().to_string();

    let saved = json(&todo(
        &fixture,
        &[
            "knowledge",
            "save",
            "--document",
            &id,
            "--base-hash",
            &original_hash,
            "--frontmatter",
            "description=CLI 元数据",
            "--json",
        ],
    ));
    let version = saved["data"]["history_version"].as_u64().unwrap();
    assert_eq!(
        fs::read_to_string(fixture.project_dir.path().join("SKILL.md")).unwrap(),
        "---\nname: demo\ndescription: CLI 元数据\ntags: [a, b]\n---\n# 技能\n\n正文\n"
    );

    let history = json(&todo(
        &fixture,
        &["knowledge", "history", "--document", &id, "--json"],
    ));
    assert_eq!(history["data"]["entries"][0]["op"], "knowledge-frontmatter");

    let diff = json(&todo(
        &fixture,
        &[
            "knowledge",
            "diff",
            "--document",
            &id,
            "--version",
            &version.to_string(),
            "--json",
        ],
    ));
    assert_eq!(diff["data"]["added"], 1);
    assert_eq!(diff["data"]["removed"], 1);

    // Restore without --yes previews the diff and writes nothing.
    let current = read_document(&fixture, &id);
    let current_hash = current["base_hash"].as_str().unwrap().to_string();
    let preview = todo(
        &fixture,
        &[
            "knowledge",
            "restore",
            "--document",
            &id,
            "--version",
            &version.to_string(),
            "--base-hash",
            &current_hash,
        ],
    );
    assert!(preview.status.success());
    assert!(
        String::from_utf8_lossy(&preview.stdout).contains("未写入"),
        "{}",
        String::from_utf8_lossy(&preview.stdout)
    );
    assert_eq!(
        fs::read_to_string(fixture.project_dir.path().join("SKILL.md")).unwrap(),
        "---\nname: demo\ndescription: CLI 元数据\ntags: [a, b]\n---\n# 技能\n\n正文\n"
    );

    let restored = json(&todo(
        &fixture,
        &[
            "knowledge",
            "restore",
            "--document",
            &id,
            "--version",
            &version.to_string(),
            "--base-hash",
            &current_hash,
            "--yes",
            "--json",
        ],
    ));
    assert!(restored["data"]["history_version"].is_number());
    assert_eq!(
        fs::read_to_string(fixture.project_dir.path().join("SKILL.md")).unwrap(),
        "---\nname: demo\ndescription: 旧说明\ntags: [a, b]\n---\n# 技能\n\n正文\n"
    );

    let confirmed = json(&todo(
        &fixture,
        &[
            "knowledge",
            "confirm",
            "--document",
            &id,
            "--type",
            "agent_instructions",
            "--json",
        ],
    ));
    assert_eq!(confirmed["data"]["logical_type"], "agent_instructions");
    assert_eq!(confirmed["data"]["classification_source"], "confirmed");
}

#[test]
fn project_path_selector_and_usage_errors() {
    let fixture = fixture();
    let scanned = json(&todo(
        &fixture,
        &[
            "knowledge",
            "scan",
            "--project",
            fixture.project_dir.path().to_str().unwrap(),
            "--json",
        ],
    ));
    assert_eq!(scanned["data"]["scanned"], 2);

    let id = document_id(&fixture, "SKILL.md");
    let read = read_document(&fixture, &id);
    let hash = read["base_hash"].as_str().unwrap().to_string();

    // Save requires exactly one input mode.
    let missing = todo(
        &fixture,
        &["knowledge", "save", "--document", &id, "--base-hash", &hash],
    );
    assert!(!missing.status.success());

    let unknown = todo(
        &fixture,
        &["knowledge", "list", "--project", "no-such-project"],
    );
    assert!(!unknown.status.success());
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("no-such-project"));
}
