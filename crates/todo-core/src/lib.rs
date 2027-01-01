//! Lossless parser and surgical writer for TODO.md format v1.
//! Parsed values are a view over the original bytes; writes never serialize Markdown.

mod adoption;
mod ai;
mod column_setup;
mod contract;
mod desktop;
mod error;
mod heading_priority;
mod history;
mod id;
mod intelligence;
mod knowledge;
mod knowledge_edit;
mod knowledge_frontmatter;
mod llm;
mod lock;
mod model;
mod overview;
mod parse;
mod profile;
mod project;
mod projection;
mod prompt;
mod reading;
mod reconcile;
mod scan;
mod session;
pub mod tls;
mod workspace;
mod write;

pub use adoption::{ensure_unmodified, plan_adoption, AdoptPlan};
pub use ai::*;
pub use column_setup::{
    ColumnHeadingOption, ColumnHeadingSelection, ColumnSetupOptions, ColumnSetupPreview,
    ColumnSetupSelection, PlannedColumn,
};
pub use contract::{
    check_contract, install_agent_rules, load_contract, path_is_safe_relative,
    uninstall_agent_rules, ContractCheckReport, ContractFinding, DocumentRef, DocumentRole,
    Enforcement, InstallOutcome, Policy, ProjectContract, CONTRACT_SCHEMA_VERSION, MANAGED_RULES,
};
pub use desktop::*;
pub use error::{Error, Result};
pub use heading_priority::{
    effective_priorities, heading_priorities, parse_priority_label, EffectivePriority,
    HeadingPriority, PriorityLabel, PriorityScale, PrioritySource,
};
pub use history::{
    diff_document, diff_lines, DiffHunk, DiffKind, History, HistoryEntry, TextDiff, DEFAULT_KEEP,
    STATE_DIR,
};
pub use id::{generate_task_id, DEFAULT_ID_LENGTH};
pub use intelligence::{
    build_review_prompt, build_snapshot, build_standards_bundle, canonical_digest,
    capture_evidence, capture_manifest, create_proposal, get_snapshot, insert_snapshot,
    is_sensitive_relative_path, list_proposals, list_snapshots, load_model, load_profile,
    load_roadmap, model_node_id, parse_review_file, parse_review_text, parse_review_text_for_run,
    save_model, set_proposal_status, sha256_file, sha256_hex, AcceptanceRuleProposal, AppliesTo,
    AuditEngine, AuditFinding, AuditInput, AuditOutcome, AuditRule, AuditRunState, Authority,
    DerivedFrom, EdgeKind, EvidenceCandidate, EvidenceLimits, FindingDraft, InputManifest,
    InputManifestEntry, IntelligenceProject, IntelligenceStore, LockedRawWriter, ManifestLimits,
    Milestone, MilestoneStatus, ModelConfidence, ModelEdge, ModelGraph, ModelNode, ModuleEvolution,
    ModuleState, NodeKind, NodeStatus, ProjectKind, ProposalStatus, RawCommit, RawPreview,
    ReviewCitation, ReviewClaim, ReviewDocument, ReviewStance, Roadmap, RoadmapProposal,
    RuleEvaluation, RuleExecutionState, RuleSpec, RuleStateRecord, Ruleset, ScanState, Severity,
    SnapshotDraft, SnapshotRecord, SnapshotTrigger, SourceRef, StandardProposal, StandardsBundle,
    TodoMapping, TypeProfile, Workstream, WorkstreamStatus, INTELLIGENCE_DB_FILE,
    INTELLIGENCE_SCHEMA_VERSION, REVIEW_MAX_BYTES, REVIEW_MAX_CLAIMS, REVIEW_MAX_QUOTE_BYTES,
    ROADMAP_PATH, ROADMAP_SCHEMA_VERSION, RULESET_MANIFEST_VERSION, SNAPSHOT_SCHEMA_VERSION,
};
pub use intelligence::{
    gc_all, gc_evidence_copies, gc_snapshots, get_audit_run, list_audit_runs, list_findings,
    run_audit_at, run_audit_context, AuditContext, AuditExecution, AuditGcReport, AuditRunDetail,
    AuditRunSummary, AuditScope, AuditTrigger, EvidenceGcReport, GcReport, DEFAULT_TASK_SOURCES,
};
pub use knowledge::{
    render_markdown, KnowledgeDocument, KnowledgeDocumentContent, KnowledgeScanReport,
    KnowledgeSearchHit, LOGICAL_TYPES,
};
pub use knowledge_edit::{KnowledgeHistoryEntry, KnowledgeSaveResult, KNOWLEDGE_HISTORY_KEEP};
pub use knowledge_frontmatter::{
    KnowledgeFrontmatterEdit, KnowledgeFrontmatterField, KNOWN_KEYS as KNOWLEDGE_FRONTMATTER_KEYS,
};
pub use llm::{LlmConfig, LlmProvider, LlmSemanticReconciler};
pub use lock::{FileLockGuard, LockedWriter};
pub use model::*;
pub use overview::{OverviewReport, ProjectOverview};
pub use parse::{parse, parse_file};
pub use profile::{
    scan_environment, EnvironmentProfile, ObservedCommand, ObservedEnvironment, ProjectProfile,
    ScanSummary,
};
pub use project::*;
pub use projection::{
    project_document, ProjectedTask, Projection, ProjectionSnapshot, UpdateStats, SCHEMA_HASH,
};
pub use prompt::{
    review_alignment, AlignmentResponse, AlignmentReview, AlignmentVerdict, Confidence,
    RejectedVerdict, Verdict, ALIGNMENT_PROMPT,
};
pub use reading::{
    is_wechat_content_link, js_unescape, normalize_reading_url, normalize_wechat_link,
    reading_stats, resolve_wechat_link, ImageProxyConfig, ProofSigner, ProxyProof,
    ReadingAnnotation, ReadingAnnotationInput, ReadingArticle, ReadingArticleDetail,
    ReadingContext, ReadingContextInput, ReadingExportFormat, ReadingExportNaming,
    ReadingExportResult, ReadingLink, ReadingNetworkRoute, ReadingNetworkSettings, ReadingShelf,
    ReadingStore, ShelfChange, WechatLinkMeta, PullOutcome, PullInterruption,
};
pub use reconcile::*;
pub use scan::{import_text, scan, CodeComment, LooseCheckbox, ScanOptions, ScanReport, ScanStats};
pub use session::{
    begin as session_begin, docs_validate, docs_validate_blocking, finish as session_finish,
    interrupt as session_interrupt, list as session_list, resume as session_resume, DocsFinding,
    DocsSeverity, SessionFinishInput, SessionResume, SessionSummary, ValidationEntry,
};
pub use tls::http_client_builder;
pub use workspace::{AddedProject, ProjectSummary, WorkspaceStore, WorkspaceSummary};
pub use write::{apply_changes, atomic_write, Change, Edit, InsertPosition, OptimisticLock};
