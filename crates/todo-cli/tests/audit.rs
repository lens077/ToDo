use std::{fs, process::Command};
use tempfile::tempdir;

fn project() -> tempfile::TempDir {
    let dir = tempdir().unwrap();
    fs::create_dir_all(dir.path().join(".virgo/sessions")).unwrap();
    fs::write(
        dir.path().join(".virgo/project.yaml"),
        "schema_version: 1\nproject:\n  id: audit-cli\n  name: Audit CLI\n",
    )
    .unwrap();
    fs::write(
        dir.path().join(".virgo/acceptance.yaml"),
        "schema_version: 1\nproject:\n  kind: web\n  detail: CLI\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("TODO.md"),
        "---\ntodo-spec: 1\n---\n# TODO\n\n- [ ] one <!--t:t1001-->\n",
    )
    .unwrap();
    dir
}

fn audit(root: &std::path::Path, home: &std::path::Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_todo"))
        .current_dir(root)
        .env("HOME", home)
        .env("TODO_INTELLIGENCE_ROOT", home.join(".todo/intelligence"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn audit_run_history_show_and_rules_are_scriptable() {
    let dir = project();
    let home = tempdir().unwrap();
    let run = audit(
        dir.path(),
        home.path(),
        &["audit", "--root", dir.path().to_str().unwrap(), "--json"],
    );
    assert!(
        run.status.success(),
        "audit failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    let body: serde_json::Value = serde_json::from_slice(&run.stdout).unwrap();
    assert_eq!(body["schema"], "todo.audit.v1");
    assert_eq!(body["data"]["outcome"]["exit_code"], 0);
    assert_eq!(body["data"]["snapshot"]["trigger"], "manual");
    let run_id = body["data"]["outcome"]["run_id"]
        .as_str()
        .unwrap()
        .to_string();

    let history = audit(
        dir.path(),
        home.path(),
        &[
            "audit",
            "history",
            "--root",
            dir.path().to_str().unwrap(),
            "--json",
        ],
    );
    assert!(history.status.success());
    let history: serde_json::Value = serde_json::from_slice(&history.stdout).unwrap();
    assert_eq!(history["schema"], "todo.audit-history.v1");
    assert_eq!(history["data"][0]["id"], run_id);

    let show = audit(
        dir.path(),
        home.path(),
        &["audit", "show", &run_id, "--json"],
    );
    assert!(show.status.success());
    let show: serde_json::Value = serde_json::from_slice(&show.stdout).unwrap();
    assert_eq!(show["schema"], "todo.audit-show.v1");
    assert_eq!(show["data"]["run"]["id"], run_id);

    let rules = audit(dir.path(), home.path(), &["audit", "rules", "--json"]);
    assert!(rules.status.success());
    let rules: serde_json::Value = serde_json::from_slice(&rules.stdout).unwrap();
    assert_eq!(rules["schema"], "todo.audit-rules.v1");
    assert_eq!(rules["data"].as_array().unwrap().len(), 4);
}
