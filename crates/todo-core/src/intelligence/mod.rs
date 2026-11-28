//! Project Intelligence Phase 1A: independent store, canonical digests,
//! snapshot input manifest, and the generic raw-file writer.
//!
//! Phase 1A does not run audits, produce findings, or expose CLI/UI entry
//! points. Those arrive in later sub-phases, each behind its own approval gate.

mod audit;
mod context;
mod digest;
mod evidence;
mod history;
mod manifest;
mod model;
mod profile;
mod review;
mod roadmap;
mod snapshot;
mod standards;
mod store;
mod writer;

pub use audit::{
    AppliesTo, AuditEngine, AuditFinding, AuditInput, AuditOutcome, AuditRule, AuditRunState,
    AuditScope, AuditTrigger, FindingDraft, RuleEvaluation, RuleExecutionState, RuleSpec,
    RuleStateRecord, Ruleset, Severity, RULESET_MANIFEST_VERSION,
};
pub use context::{
    run_audit_at, run_audit_context, AuditContext, AuditExecution, DEFAULT_TASK_SOURCES,
};
pub use digest::{canonical_digest, sha256_file, sha256_hex};
pub use evidence::{capture_evidence, EvidenceCandidate, EvidenceLimits};
pub use history::{
    gc_all, gc_evidence_copies, gc_snapshots, get_audit_run, list_audit_runs, list_findings,
    AuditGcReport, AuditRunDetail, AuditRunSummary, EvidenceGcReport, GcReport,
};
pub use manifest::{
    capture_manifest, is_sensitive_relative_path, InputManifest, InputManifestEntry, ManifestLimits,
};
pub use model::{
    load_model, model_node_id, save_model, Authority, EdgeKind, ModelConfidence, ModelEdge,
    ModelGraph, ModelNode, NodeKind, NodeStatus, SourceRef,
};
pub use profile::{load_profile, DerivedFrom, ProjectKind, TypeProfile};
pub use review::{
    build_review_prompt, parse_review_file, parse_review_text, parse_review_text_for_run,
    ReviewCitation, ReviewClaim, ReviewDocument, ReviewStance, REVIEW_MAX_BYTES, REVIEW_MAX_CLAIMS,
    REVIEW_MAX_QUOTE_BYTES,
};
pub use roadmap::{
    create_proposal, list_proposals, load_roadmap, set_proposal_status, Milestone, MilestoneStatus,
    ModuleEvolution, ModuleState, ProposalStatus, Roadmap, RoadmapProposal, TodoMapping,
    Workstream, WorkstreamStatus, ROADMAP_PATH, ROADMAP_SCHEMA_VERSION,
};
pub use snapshot::{
    build_snapshot, get_snapshot, insert_snapshot, list_snapshots, ScanState, SnapshotDraft,
    SnapshotRecord, SnapshotTrigger, SNAPSHOT_SCHEMA_VERSION,
};
pub use standards::{
    build_standards_bundle, AcceptanceRuleProposal, StandardProposal, StandardsBundle,
};
pub use store::{
    IntelligenceProject, IntelligenceStore, INTELLIGENCE_DB_FILE, INTELLIGENCE_SCHEMA_VERSION,
};
pub use writer::{LockedRawWriter, RawCommit, RawPreview};
