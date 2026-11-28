//! End-to-end acceptance tests for Project Intelligence Phase 1A/1B/1C.
//!
//! These tests use real temporary project directories, the real SQLite store,
//! real file I/O, real snapshots, and the real audit engine. They do not mock
//! the database, filesystem, or evidence verification.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use rusqlite::params;
use tempfile::TempDir;
use todo_core::{
    build_review_prompt, build_snapshot, build_standards_bundle, capture_evidence,
    capture_manifest, create_proposal, gc_evidence_copies, gc_snapshots, get_audit_run,
    get_snapshot, insert_snapshot, is_sensitive_relative_path, list_audit_runs, list_findings,
    list_proposals, list_snapshots, load_model, load_profile, load_roadmap, parse_review_text,
    parse_review_text_for_run, run_audit_context, save_model, set_proposal_status, AppliesTo,
    AuditContext, AuditEngine, AuditInput, AuditRule, AuditRunState, AuditScope, AuditTrigger,
    Authority, DerivedFrom, EdgeKind, Error, EvidenceLimits, FindingDraft, IntelligenceProject,
    IntelligenceStore, LockedRawWriter, ManifestLimits, ModelConfidence, ModelEdge, ModelGraph,
    ModelNode, NodeKind, NodeStatus, ProjectKind, ProposalStatus, RoadmapProposal, RuleEvaluation,
    RuleExecutionState, RuleSpec, Severity, SnapshotTrigger, WorkspaceStore, REVIEW_MAX_BYTES,
};

fn project(root: &Path) -> IntelligenceProject {
    IntelligenceProject {
        project_key: "p1".into(),
        canonical_path: root.to_string_lossy().into_owned(),
        contract_project_id: Some("contract-1".into()),
        name: "E2E Project".into(),
        orphaned_at: None,
    }
}

fn store() -> (TempDir, IntelligenceStore) {
    let dir = tempfile::tempdir().unwrap();
    let store = IntelligenceStore::new(dir.path().join("intel"));
    store.open().unwrap();
    (dir, store)
}

fn clean_root() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join(".virgo/sessions")).unwrap();
    fs::write(
        dir.path().join(".virgo/project.yaml"),
        "schema_version: 1\nproject:\n  id: contract-1\n  name: E2E Project\n",
    )
    .unwrap();
    fs::write(
        dir.path().join(".virgo/acceptance.yaml"),
        "schema_version: 1\nproject:\n  kind: web\n  detail: E2E\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("TODO.md"),
        "---\ntodo-spec: 1\n---\n# TODO\n\n- [ ] one <!--t:t1001-->\n",
    )
    .unwrap();
    fs::write(dir.path().join(".virgo/sessions/s.md"), "session").unwrap();
    dir
}

fn duplicate_root() -> TempDir {
    let dir = clean_root();
    fs::write(
        dir.path().join("TODO.md"),
        "---\ntodo-spec: 1\n---\n# TODO\n\n- [ ] one <!--t:dup001-->\n- [ ] two <!--t:dup001-->\n",
    )
    .unwrap();
    dir
}

fn make_snapshot(
    store: &IntelligenceStore,
    project: &IntelligenceProject,
    root: &Path,
) -> todo_core::SnapshotRecord {
    let draft = build_snapshot(
        project,
        root,
        SnapshotTrigger::Audit,
        &[],
        &ManifestLimits::default(),
    )
    .unwrap();
    insert_snapshot(store, &draft).unwrap()
}

fn run(
    store: &IntelligenceStore,
    project: &IntelligenceProject,
    root: &Path,
    snapshot: &todo_core::SnapshotRecord,
    engine: AuditEngine,
) -> todo_core::AuditOutcome {
    engine.run(store, project, root, snapshot).unwrap()
}

fn count(store: &IntelligenceStore, sql: &str, key: &str) -> i64 {
    store
        .transaction(|transaction| {
            Ok(transaction.query_row(sql, params![key], |row| row.get::<_, i64>(0))?)
        })
        .unwrap()
}

fn finding_status(store: &IntelligenceStore, id: &str) -> String {
    store
        .transaction(|transaction| {
            Ok(transaction.query_row(
                "SELECT status FROM findings WHERE id = ?1",
                params![id],
                |row| row.get::<_, String>(0),
            )?)
        })
        .unwrap()
}

// ---------------------------------------------------------------------------
// 1A: store, transactions, reference protection
// ---------------------------------------------------------------------------

#[test]
fn e2e_1a_store_transaction_rolls_back_and_protects_references() {
    let (_dir, store) = store();

    let result: todo_core::Result<()> = store.transaction(|transaction| {
        transaction.execute(
            "INSERT INTO projects
             (project_key, canonical_path, name, created_at, last_seen_at)
             VALUES ('p1', '/tmp/p1', 'P1', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            [],
        )?;
        Err(Error::InvalidConfiguration {
            path: PathBuf::from("e2e-rollback"),
            message: "intentional".into(),
        })
    });
    assert!(result.is_err());
    assert_eq!(
        count(
            &store,
            "SELECT COUNT(*) FROM projects WHERE project_key = ?1",
            "p1"
        ),
        0
    );

    store
        .transaction(|transaction| {
            transaction.execute(
                "INSERT INTO projects
                 (project_key, canonical_path, name, created_at, last_seen_at)
                 VALUES ('p1', '/tmp/p1', 'P1', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                [],
            )?;
            transaction.execute(
                "INSERT INTO ruleset_snapshots
                 (id, digest, rules_json, manifest_version, contract_schema_version,
                  acceptance_schema_version, tool_version, created_at)
                 VALUES ('rs1', 'sha256:aa', '[]', 1, NULL, 1, '0.1.0', '2026-01-01T00:00:00Z')",
                [],
            )?;
            transaction.execute(
                "INSERT INTO snapshots
                 (id, project_key, captured_at, trigger, scan_state, schema_version)
                 VALUES ('s1', 'p1', '2026-01-01T00:00:00Z', 'audit', 'complete', 1)",
                [],
            )?;
            transaction.execute(
                "INSERT INTO audit_runs
                 (id, project_key, snapshot_id, ruleset_snapshot_id, started_at, state)
                 VALUES ('a1', 'p1', 's1', 'rs1', '2026-01-01T00:00:00Z', 'success')",
                [],
            )?;
            Ok(())
        })
        .unwrap();

    let blocked = store.transaction(|transaction| {
        transaction.execute("DELETE FROM snapshots WHERE id = 's1'", [])?;
        Ok(())
    });
    assert!(
        blocked.is_err(),
        "referenced snapshot must not be deletable"
    );

    store
        .transaction(|transaction| {
            transaction.execute("DELETE FROM audit_runs WHERE id = 'a1'", [])?;
            transaction.execute("DELETE FROM snapshots WHERE id = 's1'", [])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        count(&store, "SELECT COUNT(*) FROM snapshots WHERE id = ?1", "s1"),
        0
    );
}

#[test]
fn e2e_1a_registry_mapping_orphans_without_deleting_history() {
    let dir = tempfile::tempdir().unwrap();
    let project_dir = dir.path().join("project");
    fs::create_dir_all(project_dir.join(".virgo")).unwrap();
    fs::write(
        project_dir.join(".virgo/project.yaml"),
        "schema_version: 1\nproject:\n  id: contract-1\n  name: E2E\n",
    )
    .unwrap();

    let workspace = WorkspaceStore::new(dir.path().join("workspace"));
    let workspace_id = workspace.ensure_default_workspace().unwrap();
    workspace.add_project(&workspace_id, &project_dir).unwrap();

    let store = IntelligenceStore::new(dir.path().join("intel"));
    store.open().unwrap();
    assert_eq!(store.sync_projects(&workspace).unwrap(), 1);
    let mapped = store.list_projects().unwrap();
    assert_eq!(mapped.len(), 1);
    assert_eq!(mapped[0].contract_project_id.as_deref(), Some("contract-1"));

    workspace.delete_project(&mapped[0].project_key).unwrap();
    assert_eq!(store.sync_projects(&workspace).unwrap(), 0);
    let orphan = store.project(&mapped[0].project_key).unwrap().unwrap();
    assert!(
        orphan.orphaned_at.is_some(),
        "registry deletion is an orphan"
    );
}

// ---------------------------------------------------------------------------
// 1A: raw writer preview, backup, restore, stale fingerprint
// ---------------------------------------------------------------------------

#[test]
fn e2e_1a_raw_writer_preview_backup_restore_and_race() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join(".virgo")).unwrap();
    fs::write(root.join(".virgo/project.yaml"), "schema_version: 1\n").unwrap();
    let writer = LockedRawWriter::new(root).unwrap();

    let preview = writer
        .preview(".virgo/project.yaml", "schema_version: 1\nname: e2e\n")
        .unwrap();
    assert!(!preview.diff.hunks.is_empty());
    let commit = writer
        .commit(&preview, "schema_version: 1\nname: e2e\n")
        .unwrap();
    assert!(commit.backup_id.is_some());
    assert_eq!(
        fs::read_to_string(root.join(".virgo/project.yaml")).unwrap(),
        "schema_version: 1\nname: e2e\n"
    );

    writer
        .restore(commit.backup_id.as_deref().unwrap())
        .unwrap();
    assert_eq!(
        fs::read_to_string(root.join(".virgo/project.yaml")).unwrap(),
        "schema_version: 1\n"
    );

    let stale_preview = writer
        .preview(".virgo/project.yaml", "schema_version: 1\nname: x\n")
        .unwrap();
    fs::write(
        root.join(".virgo/project.yaml"),
        "schema_version: 1\nname: external\n",
    )
    .unwrap();
    let error = writer.commit(&stale_preview, "schema_version: 1\nname: x\n");
    assert!(error.is_err(), "changed file must reject the old preview");
    assert_eq!(
        fs::read_to_string(root.join(".virgo/project.yaml")).unwrap(),
        "schema_version: 1\nname: external\n"
    );
}

// ---------------------------------------------------------------------------
// 1A: manifest caps and sensitive policy
// ---------------------------------------------------------------------------

#[test]
fn e2e_1a_manifest_records_limits_and_secret_denial() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("TODO.md"), "0123456789").unwrap();
    fs::write(root.join(".env"), "TOKEN=secret").unwrap();

    let manifest = capture_manifest(
        root,
        ["TODO.md", ".env", "missing.txt", "not-there"],
        &ManifestLimits {
            max_files: 10,
            max_total_bytes: 100,
            max_file_bytes: 4,
        },
    )
    .unwrap();
    assert!(manifest.partial, "TODO.md is too large for this limit");
    assert!(manifest
        .entries
        .iter()
        .any(|entry| entry.path_rel == ".env" && entry.denied));
    assert!(manifest
        .entries
        .iter()
        .any(|entry| entry.path_rel == "missing.txt" && !entry.exists));
    assert!(is_sensitive_relative_path(".ssh/id_rsa"));
    assert!(!is_sensitive_relative_path(".env.example"));
}

// ---------------------------------------------------------------------------
// 1B: snapshot persistence, dedup, partial
// ---------------------------------------------------------------------------

#[test]
fn e2e_1b_snapshot_persists_inputs_dedup_and_partial() {
    let root = clean_root();
    let project = project(root.path());
    let (_dir, store) = store();
    let snapshot = make_snapshot(&store, &project, root.path());

    assert_eq!(snapshot.trigger, SnapshotTrigger::Audit);
    assert!(snapshot
        .inputs
        .iter()
        .any(|input| input.path_rel == "TODO.md"));
    assert!(snapshot
        .inputs
        .iter()
        .any(|input| input.path_rel == ".virgo/sessions/s.md"));
    assert!(snapshot.head.is_none(), "test temp dir is not a Git repo");
    assert!(snapshot
        .state_reasons
        .iter()
        .any(|reason| reason == "non_git"));

    let fetched = get_snapshot(&store, &snapshot.id).unwrap().unwrap();
    assert_eq!(fetched.id, snapshot.id);
    assert_eq!(fetched.inputs.len(), snapshot.inputs.len());
    assert_eq!(list_snapshots(&store, "p1", 10).unwrap().len(), 1);

    let draft_again = build_snapshot(
        &project,
        root.path(),
        SnapshotTrigger::Manual,
        &[],
        &ManifestLimits::default(),
    )
    .unwrap();
    let duplicate = insert_snapshot(&store, &draft_again).unwrap();
    assert_eq!(duplicate.id, snapshot.id, "same state reuses the snapshot");

    let partial_draft = build_snapshot(
        &project,
        root.path(),
        SnapshotTrigger::Audit,
        &[],
        &ManifestLimits {
            max_files: 10,
            max_total_bytes: 100,
            max_file_bytes: 4,
        },
    )
    .unwrap();
    assert_eq!(partial_draft.scan_state, todo_core::ScanState::Partial);
}

#[test]
fn e2e_1b_profile_and_evidence_candidate_are_real_files() {
    let root = clean_root();
    let profile = load_profile(root.path()).unwrap();
    assert_eq!(profile.kind, ProjectKind::Web);
    assert_eq!(profile.derived_from, DerivedFrom::User);
    assert!(profile.configured);

    fs::write(root.path().join("note.txt"), "alpha\nbeta\ngamma\n").unwrap();
    let candidate = capture_evidence(
        root.path(),
        "note.txt",
        2,
        3,
        "beta\ngamma",
        &EvidenceLimits::default(),
    )
    .unwrap();
    assert_eq!(candidate.quote.as_deref(), Some("beta\ngamma"));
    assert!(candidate.file_sha256.is_some());
    assert!(!candidate.denied);

    let mismatch = capture_evidence(
        root.path(),
        "note.txt",
        2,
        2,
        "wrong",
        &EvidenceLimits::default(),
    );
    assert!(mismatch.is_err(), "quote must match exactly");
}

// ---------------------------------------------------------------------------
// 1C: audit engine, exit codes, persistence, lifecycle
// ---------------------------------------------------------------------------

enum Mode {
    Finding,
    Partial,
    Error,
}

struct ToggleRule {
    spec: RuleSpec,
    mode: Mode,
}

impl ToggleRule {
    fn new(id: &str, mode: Mode) -> Self {
        Self {
            spec: RuleSpec {
                id: id.into(),
                version: 1,
                severity: Severity::Warning,
                applies_to: AppliesTo::Audit,
                title: "e2e toggle".into(),
                reads: Vec::new(),
            },
            mode,
        }
    }
}

impl AuditRule for ToggleRule {
    fn spec(&self) -> RuleSpec {
        self.spec.clone()
    }

    fn evaluate(&self, input: &AuditInput<'_>) -> todo_core::Result<RuleEvaluation> {
        match self.mode {
            Mode::Finding => Ok(RuleEvaluation::clean().finding(FindingDraft {
                sub_rule_id: None,
                message: "e2e finding".into(),
                subject_kind: "project".into(),
                subject_id: input.project.project_key.clone(),
                path_rel: None,
                line_start: None,
                line_end: None,
                quote: None,
            })),
            Mode::Partial => Ok(RuleEvaluation::partial("e2e partial")),
            Mode::Error => Err(Error::InvalidConfiguration {
                path: PathBuf::from("e2e-toggle"),
                message: "intentional".into(),
            }),
        }
    }
}

#[test]
fn e2e_1c_clean_audit_persists_run_ruleset_and_rule_states() {
    let root = clean_root();
    let project = project(root.path());
    let (_dir, store) = store();
    let snapshot = make_snapshot(&store, &project, root.path());
    let outcome = run(
        &store,
        &project,
        root.path(),
        &snapshot,
        AuditEngine::builtin(),
    );

    assert_eq!(outcome.exit_code, 0);
    assert_eq!(outcome.state, AuditRunState::Success);
    assert!(outcome.findings.is_empty());
    assert_eq!(outcome.rule_states.len(), 4);
    assert_eq!(
        count(
            &store,
            "SELECT COUNT(*) FROM audit_runs WHERE project_key = ?1",
            "p1"
        ),
        1
    );
    assert_eq!(
        count(
            &store,
            "SELECT COUNT(*) FROM audit_rule_states WHERE audit_run_id = ?1",
            &outcome.run_id
        ),
        4
    );
    assert_eq!(
        count(
            &store,
            "SELECT COUNT(*) FROM ruleset_snapshots WHERE id = ?1",
            &outcome.ruleset_id
        ),
        1
    );
}

#[test]
fn e2e_1c_missing_todo_is_six_and_beats_partial() {
    let root = clean_root();
    fs::remove_file(root.path().join("TODO.md")).unwrap();
    let project = project(root.path());
    let (_dir, store) = store();
    let snapshot = make_snapshot(&store, &project, root.path());
    let outcome = run(
        &store,
        &project,
        root.path(),
        &snapshot,
        AuditEngine::builtin(),
    );

    assert_eq!(outcome.exit_code, 6);
    assert_eq!(outcome.state, AuditRunState::Partial);
    assert!(outcome
        .findings
        .iter()
        .any(|finding| finding.rule_id == "pi.todo.present"));
    assert!(outcome.rule_states.iter().any(|state| {
        state.rule_id == "pi.todo.duplicate_ids"
            && state.state == RuleExecutionState::Partial
            && !state.complete
    }));
}

#[test]
fn e2e_1c_duplicate_id_warning_is_zero_and_persisted() {
    let root = duplicate_root();
    let project = project(root.path());
    let (_dir, store) = store();
    let snapshot = make_snapshot(&store, &project, root.path());
    let outcome = run(
        &store,
        &project,
        root.path(),
        &snapshot,
        AuditEngine::builtin(),
    );

    assert_eq!(outcome.exit_code, 0);
    assert_eq!(outcome.findings.len(), 1);
    assert_eq!(outcome.findings[0].evidence_level, "verified");
    assert!(outcome.findings[0].quote.is_some());
    assert_eq!(
        finding_status(&store, &outcome.findings[0].id),
        "active".to_string()
    );
    assert_eq!(
        count(
            &store,
            "SELECT COUNT(*) FROM evidence WHERE finding_id = ?1",
            &outcome.findings[0].id
        ),
        1
    );
}

#[test]
fn e2e_1c_changed_input_is_seven_not_a_clean_pass() {
    let root = clean_root();
    let project = project(root.path());
    let (_dir, store) = store();
    let snapshot = make_snapshot(&store, &project, root.path());
    // Same path, different bytes after the snapshot: the duplicate-ID rule must
    // refuse to audit unverified content instead of silently passing.
    fs::write(
        root.path().join("TODO.md"),
        "---\ntodo-spec: 1\n---\n# TODO\n\n- [ ] changed <!--t:chg001-->\n",
    )
    .unwrap();
    let outcome = run(
        &store,
        &project,
        root.path(),
        &snapshot,
        AuditEngine::builtin(),
    );
    assert_eq!(outcome.exit_code, 7);
    assert!(outcome.rule_states.iter().any(|state| {
        state.rule_id == "pi.todo.duplicate_ids"
            && state.state == RuleExecutionState::Partial
            && state
                .partial_reasons
                .iter()
                .any(|reason| reason.contains("changed since the snapshot"))
    }));
}

#[test]
fn e2e_1c_rule_error_is_seven() {
    let root = clean_root();
    let project = project(root.path());
    let (_dir, store) = store();
    let snapshot = make_snapshot(&store, &project, root.path());
    let outcome = run(
        &store,
        &project,
        root.path(),
        &snapshot,
        AuditEngine::new(vec![Box::new(ToggleRule::new("e2e.error", Mode::Error))]),
    );

    assert_eq!(outcome.exit_code, 7);
    assert_eq!(outcome.state, AuditRunState::Partial);
    assert_eq!(outcome.rule_states[0].state, RuleExecutionState::Errored);
    assert_eq!(
        count(
            &store,
            "SELECT COUNT(*) FROM audit_runs WHERE id = ?1",
            &outcome.run_id
        ),
        1
    );
}

#[test]
fn e2e_1c_vpc001_six_beats_partial() {
    let root = clean_root();
    let project = project(root.path());
    let (_dir, store) = store();
    let snapshot = make_snapshot(&store, &project, root.path());
    let outcome = run(
        &store,
        &project,
        root.path(),
        &snapshot,
        AuditEngine::new(vec![
            Box::new(ToggleRule::new("VPC001", Mode::Finding)),
            Box::new(ToggleRule::new("e2e.partial", Mode::Partial)),
        ]),
    );

    assert_eq!(outcome.exit_code, 6);
    assert_eq!(outcome.state, AuditRunState::Partial);
    assert_eq!(outcome.findings.len(), 1);
}

#[test]
fn e2e_1c_lifecycle_resolved_stale_superseded() {
    let root = clean_root();
    let project = project(root.path());
    let (_dir, store) = store();
    let snapshot = make_snapshot(&store, &project, root.path());

    let first = run(
        &store,
        &project,
        root.path(),
        &snapshot,
        AuditEngine::new(vec![Box::new(ToggleRule::new("e2e.toggle", Mode::Finding))]),
    );
    assert_eq!(
        finding_status(&store, &first.findings[0].id),
        "active".to_string()
    );

    let stale = run(
        &store,
        &project,
        root.path(),
        &snapshot,
        AuditEngine::new(vec![Box::new(ToggleRule::new("e2e.toggle", Mode::Partial))]),
    );
    assert_eq!(stale.exit_code, 7);
    assert_eq!(
        finding_status(&store, &first.findings[0].id),
        "stale".to_string()
    );

    let _active = run(
        &store,
        &project,
        root.path(),
        &snapshot,
        AuditEngine::new(vec![Box::new(ToggleRule::new("e2e.toggle", Mode::Finding))]),
    );
    assert_eq!(
        finding_status(&store, &first.findings[0].id),
        "active".to_string(),
        "re-observation reactivates stale"
    );

    let superseded = run(
        &store,
        &project,
        root.path(),
        &snapshot,
        AuditEngine::new(Vec::new()),
    );
    assert_eq!(superseded.exit_code, 0);
    assert_eq!(
        finding_status(&store, &first.findings[0].id),
        "superseded".to_string()
    );
}

#[test]
fn e2e_1d_model_roundtrip_validation_and_schema_v3() {
    let (_dir, store) = store();
    assert_eq!(
        store
            .transaction(|transaction| {
                Ok(transaction.query_row(
                    "SELECT value FROM meta WHERE key = 'schema_version'",
                    [],
                    |row| row.get::<_, String>(0),
                )?)
            })
            .unwrap(),
        "3".to_string()
    );

    let goal = ModelNode::new(
        "goal1",
        "p1",
        NodeKind::Goal,
        "Ship project intelligence",
        NodeStatus::Approved,
        Authority::User,
        ModelConfidence::Supported,
    );
    let decision = ModelNode::new(
        "decision1",
        "p1",
        NodeKind::Decision,
        "Use an independent store",
        NodeStatus::Approved,
        Authority::ProjectFile,
        ModelConfidence::Verified,
    );
    let module = ModelNode::new(
        "module1",
        "p1",
        NodeKind::Module,
        "todo-core intelligence",
        NodeStatus::Unknown,
        Authority::Derived,
        ModelConfidence::Supported,
    );
    let graph = ModelGraph::new(
        "p1",
        vec![goal, decision, module],
        vec![
            ModelEdge::new(
                "goal1",
                "module1",
                EdgeKind::Motivates,
                Authority::User,
                ModelConfidence::Supported,
            ),
            ModelEdge::new(
                "decision1",
                "module1",
                EdgeKind::Implements,
                Authority::ProjectFile,
                ModelConfidence::Verified,
            ),
        ],
    )
    .unwrap();
    save_model(&store, &graph).unwrap();
    let loaded = load_model(&store, "p1").unwrap().unwrap();
    assert_eq!(loaded.nodes.len(), 3);
    assert_eq!(loaded.edges.len(), 2);
    assert_eq!(
        count(
            &store,
            "SELECT COUNT(*) FROM model_nodes WHERE project_key = ?1",
            "p1"
        ),
        3
    );

    // A cycle is rejected before the current model is replaced.
    let a = ModelNode::new(
        "a",
        "p1",
        NodeKind::Module,
        "a",
        NodeStatus::Unknown,
        Authority::Derived,
        ModelConfidence::Inference,
    );
    let b = ModelNode::new(
        "b",
        "p1",
        NodeKind::Module,
        "b",
        NodeStatus::Unknown,
        Authority::Derived,
        ModelConfidence::Inference,
    );
    let cycle = ModelGraph::new(
        "p1",
        vec![a, b],
        vec![
            ModelEdge::new(
                "a",
                "b",
                EdgeKind::DependsOn,
                Authority::Derived,
                ModelConfidence::Inference,
            ),
            ModelEdge::new(
                "b",
                "a",
                EdgeKind::DependsOn,
                Authority::Derived,
                ModelConfidence::Inference,
            ),
        ],
    );
    assert!(cycle.is_err());
    assert_eq!(
        count(
            &store,
            "SELECT COUNT(*) FROM model_nodes WHERE project_key = ?1",
            "p1"
        ),
        3,
        "invalid graph must not replace the current model"
    );

    let derived_goal = ModelNode::new(
        "goal-derived",
        "p1",
        NodeKind::Goal,
        "Derived goal",
        NodeStatus::Approved,
        Authority::Derived,
        ModelConfidence::Inference,
    );
    assert!(ModelGraph::new("p1", vec![derived_goal], Vec::new()).is_err());
}

#[test]
fn e2e_1e_reads_zero_and_multiple_workstreams_without_creating_authority() {
    let root = tempfile::tempdir().unwrap();
    assert!(load_roadmap(root.path()).unwrap().is_none());
    assert!(
        !root.path().join(".virgo/roadmap.yaml").exists(),
        "load must not create the file"
    );

    fs::create_dir_all(root.path().join(".virgo")).unwrap();
    fs::write(
        root.path().join(".virgo/roadmap.yaml"),
        "schema_version: 1\nworkstreams: []\n",
    )
    .unwrap();
    let zero = load_roadmap(root.path()).unwrap().unwrap();
    assert!(zero.workstreams.is_empty());
    assert_eq!(zero.schema_version, 1);

    fs::write(
        root.path().join(".virgo/roadmap.yaml"),
        "schema_version: 1\nworkstreams:\n  - id: w1\n    title: W1\n    status: active\n    milestones:\n      - id: m1\n        title: M1\n        status: approved\n  - id: w2\n    title: W2\n    status: paused\ntodo_mappings:\n  - source_path: TODO.md\n    task_id: t1001\n    workstream_id: w1\n    milestone_id: m1\n",
    )
    .unwrap();
    let multiple = load_roadmap(root.path()).unwrap().unwrap();
    assert_eq!(multiple.workstreams.len(), 2);
    assert_eq!(multiple.todo_mappings.len(), 1);
    assert_eq!(multiple.milestone_owner("m1"), Some("w1"));
}

#[test]
fn e2e_1e_rejects_unverified_done_bad_mappings_and_cycles() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir_all(root.path().join(".virgo")).unwrap();
    let path = root.path().join(".virgo/roadmap.yaml");

    fs::write(
        &path,
        "schema_version: 1\nworkstreams:\n  - id: w\n    title: W\n    status: active\n    milestones:\n      - id: done\n        title: Done\n        status: done\n        evidence_refs: []\n",
    )
    .unwrap();
    assert!(
        load_roadmap(root.path()).is_err(),
        "done needs verifiable evidence"
    );

    fs::write(
        &path,
        "schema_version: 1\nworkstreams: []\ntodo_mappings:\n  - source_path: TODO.md\n    task_id: t1001\n    workstream_id: missing\n",
    )
    .unwrap();
    assert!(
        load_roadmap(root.path()).is_err(),
        "mapping must reference a workstream"
    );

    fs::write(
        &path,
        "schema_version: 1\nworkstreams:\n  - id: w\n    title: W\n    status: active\n    milestones:\n      - id: a\n        title: A\n        status: proposed\n        depends_on: [b]\n      - id: b\n        title: B\n        status: proposed\n        depends_on: [a]\n",
    )
    .unwrap();
    assert!(
        load_roadmap(root.path()).is_err(),
        "milestone cycle must reject"
    );

    fs::write(&path, "schema_version: 1\nworkstreams: []\nunknown: true\n").unwrap();
    assert!(
        load_roadmap(root.path()).is_err(),
        "unknown fields must reject"
    );
}

#[test]
fn e2e_1e_proposals_do_not_change_roadmap_authority() {
    let root = tempfile::tempdir().unwrap();
    let (_dir, store) = store();
    assert!(!root.path().join(".virgo/roadmap.yaml").exists());

    let proposal = RoadmapProposal::for_todo_mapping(
        "p1",
        "TODO.md",
        "t1001",
        "map this task to a workstream",
    );
    create_proposal(&store, &proposal).unwrap();
    assert_eq!(
        list_proposals(&store, "p1", Some(ProposalStatus::Proposed))
            .unwrap()
            .len(),
        1
    );
    assert!(
        !root.path().join(".virgo/roadmap.yaml").exists(),
        "proposal must not create authority"
    );

    set_proposal_status(&store, &proposal.id, ProposalStatus::Approved).unwrap();
    let approved = list_proposals(&store, "p1", Some(ProposalStatus::Approved)).unwrap();
    assert_eq!(approved[0].source_path.as_deref(), Some("TODO.md"));
    assert!(!root.path().join(".virgo/roadmap.yaml").exists());
    assert!(
        set_proposal_status(&store, &proposal.id, ProposalStatus::Rejected).is_err(),
        "approved proposals are terminal"
    );
}

#[test]
fn e2e_1f_standards_proposals_are_deterministic_and_unwritten() {
    let root = clean_root();
    let profile = load_profile(root.path()).unwrap();
    let bundle = build_standards_bundle(&profile).unwrap();
    assert_eq!(bundle.profile.kind, ProjectKind::Web);
    assert_eq!(bundle.agents_md.target_path, "AGENTS.md");
    assert_eq!(bundle.skills.len(), 1);
    assert_eq!(bundle.acceptance_rules.len(), 2);
    assert!(
        !root.path().join("AGENTS.md").exists(),
        "proposal must not write AGENTS.md"
    );
    assert!(
        !root
            .path()
            .join(".agents/skills/project-intelligence-web/SKILL.md")
            .exists(),
        "proposal must not install skills"
    );
    let again = build_standards_bundle(&profile).unwrap();
    assert_eq!(bundle.agents_md.digest, again.agents_md.digest);
}

#[test]
fn e2e_1f_review_is_validated_and_cannot_write_finding_status() {
    let root = duplicate_root();
    let project = project(root.path());
    let (_dir, store) = store();
    let snapshot = make_snapshot(&store, &project, root.path());
    let outcome = run(
        &store,
        &project,
        root.path(),
        &snapshot,
        AuditEngine::builtin(),
    );
    let finding = &outcome.findings[0];
    let line = finding.line_start.unwrap();
    let quote = finding.quote.as_deref().unwrap();
    let known: HashSet<String> = [finding.id.clone()].into_iter().collect();
    let review = format!(
        "{{\"schema_version\":1,\"snapshot_id\":\"{}\",\"ruleset_digest\":\"{}\",\"reviewer\":\"e2e\",\"claims\":[{{\"finding_id\":\"{}\",\"stance\":\"supports\",\"rationale\":\"duplicate confirmed\",\"citations\":[{{\"path_rel\":\"TODO.md\",\"line_start\":{},\"line_end\":{},\"quote\":\"{}\"}}]}}]}}",
        snapshot.id,
        outcome.ruleset_digest,
        finding.id,
        line,
        line,
        quote,
    );
    let parsed = parse_review_text_for_run(
        &review,
        root.path(),
        &known,
        &snapshot.id,
        &outcome.ruleset_digest,
    )
    .unwrap();
    assert_eq!(parsed.claims.len(), 1);
    assert!(
        parse_review_text_for_run(
            &review,
            root.path(),
            &known,
            "other-snapshot",
            &outcome.ruleset_digest
        )
        .is_err(),
        "review must be bound to the exact snapshot"
    );
    assert_eq!(
        finding_status(&store, &finding.id),
        "active".to_string(),
        "review parsing must not resolve or verify findings"
    );

    let with_status = review.replace(
        "\"stance\":\"supports\"",
        "\"stance\":\"supports\",\"status\":\"verified\"",
    );
    assert!(parse_review_text(&with_status, root.path(), &known).is_err());
    let unknown = review.replace(&finding.id, "f_unknown");
    assert!(parse_review_text(&unknown, root.path(), &known).is_err());
    let oversized = format!("{}{}", review, " ".repeat(REVIEW_MAX_BYTES + 1));
    assert!(parse_review_text(&oversized, root.path(), &known).is_err());

    let prompt = build_review_prompt(
        &load_profile(root.path()).unwrap(),
        &snapshot.id,
        &outcome.ruleset_id,
        &outcome.findings,
    )
    .unwrap();
    assert!(prompt.contains("Do not output Finding status"));
    assert!(prompt.len() <= REVIEW_MAX_BYTES);
}

#[test]
fn e2e_1g_shared_context_persists_scope_trigger_and_history() {
    let root = clean_root();
    let (_dir, store) = store();
    let context = AuditContext::for_root(root.path())
        .with_scope(AuditScope::Full)
        .with_trigger(AuditTrigger::Manual);
    let execution = run_audit_context(&store, &context).unwrap();
    assert_eq!(execution.outcome.scope, AuditScope::Full);
    assert_eq!(execution.outcome.trigger, AuditTrigger::Manual);
    assert_eq!(execution.snapshot.trigger, SnapshotTrigger::Manual);
    assert_eq!(execution.outcome.exit_code, 0);

    let runs = list_audit_runs(&store, &execution.project.project_key, 10).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].scope, "full");
    assert_eq!(runs[0].trigger, "manual");
    let detail = get_audit_run(&store, &execution.outcome.run_id)
        .unwrap()
        .unwrap();
    assert_eq!(detail.run.findings_count, 0);
    assert_eq!(detail.rule_states.len(), 4);
    assert!(detail.report_json.is_some());

    let all = list_findings(&store, &execution.project.project_key, None, 20).unwrap();
    assert!(all.is_empty());
}

#[test]
fn e2e_1g_auto_trigger_never_creates_a_snapshot() {
    let root = clean_root();
    let (_dir, store) = store();
    let context = AuditContext::for_root(root.path()).with_trigger(AuditTrigger::Auto);
    assert!(run_audit_context(&store, &context).is_err());
    assert_eq!(
        count(
            &store,
            "SELECT COUNT(*) FROM snapshots WHERE project_key = ?1",
            "contract-1"
        ),
        0
    );
}

#[test]
fn e2e_1g_gc_deletes_only_unreferenced_old_snapshots() {
    let root = clean_root();
    let (_dir, store) = store();
    let context = AuditContext::for_root(root.path());
    let execution = run_audit_context(&store, &context).unwrap();
    store
        .transaction(|transaction| {
            for index in 0..3 {
                transaction.execute(
                    "INSERT INTO snapshots
                     (id, project_key, captured_at, trigger, scan_state, schema_version)
                     VALUES (?1, ?2, '2020-01-01T00:00:00Z', 'manual', 'complete', 1)",
                    params![format!("old{index}"), execution.project.project_key],
                )?;
            }
            Ok(())
        })
        .unwrap();
    let report = gc_snapshots(&store, &execution.project.project_key, 2, 90).unwrap();
    assert_eq!(report.deleted.len(), 2, "{report:?}");
    assert_eq!(report.kept_referenced, 1);
    assert_eq!(report.kept_recent, 1);
    assert!(get_snapshot(&store, &execution.snapshot.id)
        .unwrap()
        .is_some());
}

#[test]
fn e2e_1g_evidence_copy_gc_respects_expiry_and_pins() {
    let root = duplicate_root();
    let (_dir, store) = store();
    let execution = run_audit_context(&store, &AuditContext::for_root(root.path())).unwrap();
    assert!(!execution.outcome.findings.is_empty());
    let evidence_id: String = store
        .transaction(|transaction| {
            Ok(transaction.query_row(
                "SELECT id FROM evidence WHERE project_key = ?1 LIMIT 1",
                params![execution.project.project_key],
                |row| row.get(0),
            )?)
        })
        .unwrap();
    store
        .transaction(|transaction| {
            for (id, expires, pinned) in [
                ("ec_expired", "2020-01-01T00:00:00Z", 0),
                ("ec_pinned", "2020-01-01T00:00:00Z", 1),
                ("ec_future", "2999-01-01T00:00:00Z", 0),
            ] {
                transaction.execute(
                    "INSERT INTO evidence_copies
                     (id, evidence_id, path_rel, sha256, size_bytes, content, truncated, denied,
                      created_at, expires_at, pinned)
                     VALUES (?1, ?2, 'TODO.md', 'sha256:x', 1, 'x', 0, 0,
                             '2026-01-01T00:00:00Z', ?3, ?4)",
                    params![id, evidence_id, expires, pinned],
                )?;
            }
            Ok(())
        })
        .unwrap();
    let report = gc_evidence_copies(&store, &execution.project.project_key).unwrap();
    assert_eq!(report.deleted, vec!["ec_expired"]);
    assert_eq!(report.kept_pinned, 1);
    assert_eq!(report.kept_unexpired, 1);
    assert_eq!(
        count(
            &store,
            "SELECT COUNT(*) FROM evidence_copies WHERE id = ?1",
            "ec_pinned"
        ),
        1
    );
}

#[test]
fn e2e_full_project_flow_resolves_a_real_duplicate_finding() {
    let dir = tempfile::tempdir().unwrap();
    let project_dir = dir.path().join("project");
    fs::create_dir_all(project_dir.join(".virgo/sessions")).unwrap();
    fs::write(
        project_dir.join(".virgo/project.yaml"),
        "schema_version: 1\nproject:\n  id: contract-1\n  name: E2E\n",
    )
    .unwrap();
    fs::write(
        project_dir.join(".virgo/acceptance.yaml"),
        "schema_version: 1\nproject:\n  kind: web\n  detail: E2E\n",
    )
    .unwrap();
    fs::write(
        project_dir.join("TODO.md"),
        "---\ntodo-spec: 1\n---\n# TODO\n\n- [ ] one <!--t:dup001-->\n- [ ] two <!--t:dup001-->\n",
    )
    .unwrap();

    let workspace = WorkspaceStore::new(dir.path().join("workspace"));
    let workspace_id = workspace.ensure_default_workspace().unwrap();
    workspace.add_project(&workspace_id, &project_dir).unwrap();

    let store = IntelligenceStore::new(dir.path().join("intel"));
    store.open().unwrap();
    assert_eq!(store.sync_projects(&workspace).unwrap(), 1);
    let project = store.list_projects().unwrap().pop().unwrap();
    let first_snapshot = make_snapshot(&store, &project, &project_dir);
    let first = run(
        &store,
        &project,
        &project_dir,
        &first_snapshot,
        AuditEngine::builtin(),
    );
    assert_eq!(first.exit_code, 0);
    assert_eq!(first.findings.len(), 1);
    let finding_id = first.findings[0].id.clone();

    // Fix the duplicate ID, capture a new snapshot, rerun; the old finding must
    // resolve from a complete rerun, not from a partial or missing rule.
    fs::write(
        project_dir.join("TODO.md"),
        "---\ntodo-spec: 1\n---\n# TODO\n\n- [ ] one <!--t:t1001-->\n",
    )
    .unwrap();
    let second_snapshot = make_snapshot(&store, &project, &project_dir);
    let second = run(
        &store,
        &project,
        &project_dir,
        &second_snapshot,
        AuditEngine::builtin(),
    );
    assert_eq!(second.exit_code, 0);
    assert!(second.findings.is_empty());
    assert_eq!(finding_status(&store, &finding_id), "resolved".to_string());
    assert_eq!(
        count(
            &store,
            "SELECT COUNT(*) FROM audit_runs WHERE project_key = ?1",
            &project.project_key,
        ),
        2
    );
}
