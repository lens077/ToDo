//! Property tests for project-source discovery (commit b8536c8).
//!
//! Bug: only fixed file names (`todo.md` / `todo` / `todo.txt`) were discovered, so
//! split lists were invisible; and "managed" was true for a file that merely declared
//! the spec, so the board showed tasks it could not address.
//!
//! Two invariants are pinned here, both through the public `ProjectBackend` rather
//! than the private helpers, so they describe what a user actually observes:
//!
//!   - discovery is *declaration-driven*: any `.md`/`.markdown` whose frontmatter
//!     declares `todo-spec` is found, whatever its name;
//!   - `managed` implies every task carries a stable id, because a task without one
//!     cannot be addressed by any write.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use proptest::prelude::*;
use tempfile::TempDir;
use todo_core::ProjectBackend;

fn project_root() -> (TempDir, PathBuf) {
    let temp = tempfile::tempdir().expect("tempdir");
    let path = temp.path().canonicalize().expect("canonicalize");
    (temp, path)
}

fn put(root: &Path, name: &str, text: &str) {
    let path = root.join(name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("mkdir");
    }
    fs::write(path, text).expect("write");
}

fn backend(root: &Path) -> ProjectBackend {
    let mut backend = ProjectBackend::new(Duration::from_millis(200));
    backend.open_project(root).expect("open project");
    backend
}

/// The status strings discovery reports.
fn statuses(root: &Path) -> Vec<(String, String)> {
    let snapshot = backend(root).snapshot().expect("snapshot");
    snapshot
        .sources
        .into_iter()
        .map(|source| (source.path, source.status))
        .collect()
}

// ---------------------------------------------------------------------------
// I12. Discovery has two doors, and both are intentional (commit b8536c8).
//
// Before the fix only fixed names were discovered, so split lists were invisible.
// The fix added a second door: *any* `.md`/`.markdown` whose frontmatter declares
// `todo-spec`. The first door — the conventional names `todo.md` / `todo` /
// `todo.txt` — deliberately stays open *without* a declaration, so a plain
// `TODO.md` the user already has is still picked up.
//
// Getting this wrong in either direction is a real bug: too narrow hides split
// lists, too wide drags unrelated notes onto the board.
// ---------------------------------------------------------------------------

/// Conventional names are discovered even without a declaration.
#[test]
fn conventional_names_are_discovered_without_a_declaration() {
    for name in [
        "TODO.md", "todo.md", "Todo.md", "todo", "TODO.txt", "todo.TXT",
    ] {
        let (_temp, root) = project_root();
        put(
            &root,
            name,
            "- [ ] plain checkbox <!--t:aaaaaa-->
",
        );
        let found = statuses(&root);
        assert_eq!(
            found.len(),
            1,
            "{name} is a conventional task-file name and must be discovered, got {found:?}"
        );
        assert_eq!(found[0].0, name, "path must be root-relative");
    }
}

/// Any Markdown name that declares the spec is discovered.
#[test]
fn any_markdown_name_that_declares_the_spec_is_discovered() {
    let names = [
        "tasks.md",
        "BACKLOG.md",
        "docs/plan.md",
        "nested/deep/very/list.markdown",
        "sprint-42.md",
        "任务.md",
        "a b c.md",
    ];
    for name in names {
        let (_temp, root) = project_root();
        put(
            &root,
            name,
            "---\ntodo-spec: 1\ncolumns:\n  - {id: todo, name: Todo}\n---\n\n## Todo\n\n- [ ] one <!--t:aaaaaa-->\n",
        );
        let found = statuses(&root);
        assert_eq!(
            found.len(),
            1,
            "{name} declares todo-spec and must be discovered, got {found:?}"
        );
        assert_eq!(found[0].0, name, "discovered path must be root-relative");
        assert_eq!(
            found[0].1, "managed",
            "a fully anchored list must be managed, got {found:?}"
        );
    }
}

/// A Markdown file with neither door open is not a source.
#[test]
fn undeclared_non_conventional_markdown_is_not_a_source() {
    for name in ["notes.md", "README.md", "docs/design.markdown"] {
        let (_temp, root) = project_root();
        // Looks like a task list, but neither conventional nor declared.
        put(&root, name, "# Notes\n\n- [ ] something <!--t:aaaaaa-->\n");
        let found = statuses(&root);
        assert!(
            found.is_empty(),
            "{name} is neither conventional nor declared and must not be discovered, got {found:?}"
        );
    }
}

/// Non-Markdown extensions are only reachable through the conventional-name door.
#[test]
fn non_markdown_extensions_need_the_conventional_name() {
    // `todo.txt` and the extensionless `todo` are conventional.
    for name in ["todo.txt", "todo"] {
        let (_temp, root) = project_root();
        put(&root, name, "- [ ] a <!--t:aaaaaa-->\n");
        let found = statuses(&root);
        assert_eq!(found.len(), 1, "{name} is conventional, got {found:?}");
    }
    // Anything else that merely declares the spec is not Markdown, so it is ignored.
    for name in ["todo.yaml", "list.html", "spec.json", "TODO.TXT.bak"] {
        let (_temp, root) = project_root();
        put(&root, name, "---\ntodo-spec: 1\ncolumns: []\n---\n");
        let found = statuses(&root);
        assert!(
            found.is_empty(),
            "{name} is not a Markdown file and not conventional, got {found:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// I13. Frontmatter edge cases are decided deterministically.
//
// `declares_todo_spec` reads at most the first 1 KiB and never follows symlinks.
// Exhaustive over the shapes that decide the answer.
// ---------------------------------------------------------------------------

#[test]
fn frontmatter_edge_cases_are_decided_consistently() {
    // Use a non-conventional name so only the declaration door can match.
    let cases: Vec<(&str, &str, bool)> = vec![
        (
            "plain",
            "---\ntodo-spec: 1\n---\n- [ ] a <!--t:aaaaaa-->\n",
            true,
        ),
        (
            "bom",
            "\u{feff}---\ntodo-spec: 1\n---\n- [ ] a <!--t:aaaaaa-->\n",
            true,
        ),
        (
            "crlf",
            "---\r\ntodo-spec: 1\r\n---\r\n- [ ] a <!--t:aaaaaa-->\r\n",
            true,
        ),
        (
            "spaced key",
            "---\n  todo-spec : 1\n---\n- [ ] a <!--t:aaaaaa-->\n",
            true,
        ),
        // No closing fence: `declares_todo_spec` only requires the opening `---`
        // and a `todo-spec:` line, so the declaration door still opens. The file is
        // then *discovered* but fails to parse, surfacing as `error` rather than
        // silently vanishing — that is the intended trade: a broken task file is
        // visible on the board instead of being hidden.
        (
            "unterminated",
            "---\ntodo-spec: 1\n- [ ] a <!--t:aaaaaa-->\n",
            true,
        ),
        // Key only after the closing fence: not frontmatter.
        (
            "after fence",
            "---\ncolumns: []\n---\ntodo-spec: 1\n- [ ] a <!--t:aaaaaa-->\n",
            false,
        ),
        // First line is not `---`.
        (
            "no frontmatter",
            "todo-spec: 1\n- [ ] a <!--t:aaaaaa-->\n",
            false,
        ),
        // The scanner is line-based, so a nested key still counts. Pinned so a
        // change here is deliberate rather than accidental.
        (
            "nested key",
            "---\nmeta:\n  todo-spec: 1\n---\n- [ ] a <!--t:aaaaaa-->\n",
            true,
        ),
    ];

    for (label, text, expect_discovered) in cases {
        let (_temp, root) = project_root();
        put(&root, "list.md", text);
        let found = statuses(&root);
        assert_eq!(
            !found.is_empty(),
            expect_discovered,
            "{label}: expected discovered={expect_discovered}, got {found:?}"
        );
    }
}

/// A declaration beyond the 1 KiB read window must not be discovered.
#[test]
fn a_declaration_beyond_the_read_window_is_not_seen() {
    let mut text = String::from("---\n");
    text.push_str(&format!("# {}\n", "x".repeat(1200)));
    text.push_str("todo-spec: 1\n---\n\n- [ ] a <!--t:aaaaaa-->\n");
    let (_temp, root) = project_root();
    put(&root, "list.md", &text);
    let found = statuses(&root);
    assert!(
        found.is_empty(),
        "a key past the 1 KiB window must not be discovered, got {found:?}"
    );
}

// ---------------------------------------------------------------------------
// I14. `managed` implies every task is addressable.
//
// This is the second half of b8536c8: the board used to render tasks it could not
// address. The invariant is structural — if a source is reported managed, every task
// in it must carry a stable id, because every write is keyed by id.
// ---------------------------------------------------------------------------

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn a_managed_source_has_only_addressable_tasks(
        // Some tasks carry ids, some do not; the mix decides `managed`.
        ids in prop::collection::vec(prop::option::of("[a-z]{6}"), 1..8),
    ) {
        let mut body = String::from("---\ntodo-spec: 1\ncolumns:\n  - {id: todo, name: Todo}\n---\n\n## Todo\n\n");
        let mut seen = std::collections::HashSet::new();
        for (index, id) in ids.iter().enumerate() {
            match id {
                Some(id) if seen.insert(id.clone()) => {
                    body.push_str(&format!("- [ ] task {index} <!--t:{id}-->\n"));
                }
                // Duplicate or absent: emit a task with no anchor.
                _ => body.push_str(&format!("- [ ] task {index}\n")),
            }
        }

        let (_temp, root) = project_root();
        put(&root, "TODO.md", &body);
        let snapshot = backend(&root).snapshot().expect("snapshot");
        let source = snapshot.sources.first().expect("discovered");

        if source.status == "managed" {
            prop_assert!(
                snapshot.tasks.iter().all(|task| task.id.is_some()),
                "a managed source must not contain an unaddressable task"
            );
        } else {
            // Not managed: it must say so with a status we recognise, never a silent
            // empty state.
            prop_assert!(
                matches!(source.status.as_str(), "error" | "unmanaged" | "loose" | "managed"),
                "unexpected status {}",
                source.status
            );
        }
    }
}

// ---------------------------------------------------------------------------
// I15. Symlinks are never followed during discovery.
//
// Following a symlink could pull in a file outside the project root, which the write
// path then refuses to address — a source the board can show but never modify.
// ---------------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn symlinked_task_files_are_not_followed() {
    let (_temp, root) = project_root();
    let outside = tempfile::tempdir().expect("outside");
    let target = outside.path().join("REAL.md");
    fs::write(
        &target,
        "---\ntodo-spec: 1\ncolumns:\n  - {id: todo, name: Todo}\n---\n\n## Todo\n\n- [ ] a <!--t:aaaaaa-->\n",
    )
    .expect("write target");

    std::os::unix::fs::symlink(&target, root.join("LINK.md")).expect("symlink");
    let found = statuses(&root);
    assert!(
        found.is_empty(),
        "a symlinked task file must not be discovered, got {found:?}"
    );
}
