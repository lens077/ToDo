//! Manual self-verification against the developer's real skill library.
//!
//! The first scenario in `docs/knowledge-editing-spec.md` is
//! `~/.agents/skills/<skill>/SKILL.md`. This test scans that library
//! **read-only** and proves the round trip on a temporary copy: the real
//! directory is never written by the test.
//!
//! Ignored by default because it depends on a machine-local directory:
//!
//! ```text
//! cargo test -p todo-core --test knowledge_real_corpus -- --ignored
//! ```

use std::{fs, path::PathBuf};

use todo_core::WorkspaceStore;

fn skills_root() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    let skills = PathBuf::from(home).join(".agents").join("skills");
    skills.is_dir().then_some(skills)
}

#[test]
#[ignore = "reads ~/.agents/skills; run with --ignored on a machine with the skill library"]
fn real_skill_library_scans_read_only_and_a_copy_round_trips() {
    let Some(skills) = skills_root() else {
        eprintln!("skip: ~/.agents/skills is not present");
        return;
    };

    let store_dir = tempfile::tempdir().unwrap();
    let store = WorkspaceStore::new(store_dir.path().join("ws"));
    let workspace = store.create_workspace("Real skills", "").unwrap();
    let project = store.add_project(&workspace.id, &skills).unwrap().project;

    let report = store.knowledge_scan(&project.id).unwrap();
    assert!(
        report.scanned > 0,
        "expected the real skill library to contain Markdown"
    );
    let skill_documents: Vec<_> = report
        .documents
        .iter()
        .filter(|document| document.relative_path.ends_with("SKILL.md"))
        .collect();
    assert!(
        !skill_documents.is_empty(),
        "expected at least one SKILL.md in {}",
        skills.display()
    );

    let mut with_frontmatter = 0;
    let mut sample = None;
    for document in &skill_documents {
        let read = store.knowledge_read(&document.id).unwrap();
        assert!(
            !read.content.is_empty(),
            "{} is empty",
            document.relative_path
        );
        if read.frontmatter_present {
            with_frontmatter += 1;
            sample.get_or_insert(read);
        }
    }
    assert!(
        with_frontmatter > 0,
        "expected at least one SKILL.md to carry frontmatter"
    );
    let sample = sample.unwrap();

    // Read-only guarantee: the library is indexed, never written.
    let original = fs::read_to_string(skills.join(&sample.document.relative_path)).unwrap();
    assert_eq!(
        original.strip_prefix('\u{feff}').unwrap_or(&original),
        sample.content
    );

    // Round trip on a temporary copy of the real document.
    let copy_dir = tempfile::tempdir().unwrap();
    let copy_path = copy_dir.path().join("SKILL.md");
    fs::write(&copy_path, &sample.content).unwrap();
    let copy_project = store
        .add_project(&workspace.id, copy_dir.path())
        .unwrap()
        .project;
    store.knowledge_scan(&copy_project.id).unwrap();
    let copy_document = store
        .knowledge_list(&copy_project.id)
        .unwrap()
        .into_iter()
        .find(|document| document.relative_path == "SKILL.md")
        .unwrap();
    let copy_read = store.knowledge_read(&copy_document.id).unwrap();

    let edited = format!("{}\n<!-- real corpus round trip -->\n", copy_read.content);
    let saved = store
        .knowledge_save(&copy_document.id, &copy_read.base_hash, &edited)
        .unwrap();
    let version = saved
        .history_version
        .expect("save must record a restore point");
    assert_eq!(fs::read_to_string(&copy_path).unwrap(), edited);

    let current = store.knowledge_read(&copy_document.id).unwrap();
    store
        .knowledge_restore(&copy_document.id, version, &current.base_hash)
        .unwrap();
    assert_eq!(
        fs::read_to_string(&copy_path).unwrap(),
        copy_read.content,
        "restore must return the real document byte for byte"
    );

    eprintln!(
        "real corpus: {} Markdown documents, {} SKILL.md, {} with frontmatter, source {}",
        report.scanned,
        skill_documents.len(),
        with_frontmatter,
        sample.document.relative_path
    );
}
