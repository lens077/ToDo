//! Phase 1C audit engine core.
//!
//! This is the first executable audit slice: a resolved ruleset, per-rule
//! execution state, findings with verified evidence candidates, AuditRun
//! persistence, exit-code precedence, and the basic Active/Stale/Superseded/
//! Resolved transitions. It does not expose CLI/UI entry points and does not run
//! completion-gate checks.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use chrono::{SecondsFormat, Utc};
use rusqlite::{params, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::digest::canonical_json;
use crate::{
    capture_evidence, load_contract, load_profile, parse_file, sha256_hex, Error,
    EvidenceCandidate, EvidenceLimits, InputManifestEntry, IntelligenceProject, IntelligenceStore,
    Result, SnapshotRecord,
};

pub const RULESET_MANIFEST_VERSION: i64 = 1;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AuditScope {
    Full,
    Incremental,
}

impl AuditScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Incremental => "incremental",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AuditTrigger {
    Manual,
    Session,
    AuditRun,
    Auto,
}

impl AuditTrigger {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Session => "session",
            Self::AuditRun => "audit_run",
            Self::Auto => "auto",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AppliesTo {
    Audit,
    Completion,
    Both,
}

impl AppliesTo {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Audit => "audit",
            Self::Completion => "completion",
            Self::Both => "both",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RuleSpec {
    pub id: String,
    pub version: i64,
    pub severity: Severity,
    pub applies_to: AppliesTo,
    pub title: String,
    pub reads: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Ruleset {
    pub specs: Vec<RuleSpec>,
    pub digest: String,
    pub manifest_version: i64,
}

impl Ruleset {
    pub fn new(mut specs: Vec<RuleSpec>) -> Result<Self> {
        specs.sort_by(|left, right| left.id.cmp(&right.id));
        for pair in specs.windows(2) {
            if pair[0].id == pair[1].id {
                return Err(Error::InvalidConfiguration {
                    path: PathBuf::from("ruleset"),
                    message: format!("duplicate rule id `{}`", pair[0].id),
                });
            }
        }
        let specs_value =
            serde_json::to_value(&specs).map_err(|source| Error::InvalidConfiguration {
                path: PathBuf::from("ruleset"),
                message: source.to_string(),
            })?;
        let digest = format!(
            "sha256:{}",
            sha256_hex(canonical_json(&specs_value).as_bytes())
        );
        Ok(Self {
            specs,
            digest,
            manifest_version: RULESET_MANIFEST_VERSION,
        })
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FindingDraft {
    pub sub_rule_id: Option<String>,
    pub message: String,
    pub subject_kind: String,
    pub subject_id: String,
    pub path_rel: Option<String>,
    pub line_start: Option<u32>,
    pub line_end: Option<u32>,
    pub quote: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct RuleEvaluation {
    pub findings: Vec<FindingDraft>,
    pub reads_ok: bool,
    pub partial_reasons: Vec<String>,
}

impl RuleEvaluation {
    pub fn clean() -> Self {
        Self {
            findings: Vec::new(),
            reads_ok: true,
            partial_reasons: Vec::new(),
        }
    }

    pub fn partial(reason: impl Into<String>) -> Self {
        Self {
            findings: Vec::new(),
            reads_ok: false,
            partial_reasons: vec![reason.into()],
        }
    }

    pub fn finding(mut self, finding: FindingDraft) -> Self {
        self.findings.push(finding);
        self
    }
}

pub struct AuditInput<'a> {
    pub project: &'a IntelligenceProject,
    pub root: &'a Path,
    pub snapshot: &'a SnapshotRecord,
}

impl AuditInput<'_> {
    pub fn input(&self, path: &str) -> Option<&InputManifestEntry> {
        self.snapshot
            .inputs
            .iter()
            .find(|entry| entry.path_rel == path)
    }

    /// Reads a file only if the snapshot recorded a readable, unchanged input.
    pub fn read_snapshot_file(&self, path: &str) -> std::result::Result<Option<String>, String> {
        let Some(input) = self.input(path) else {
            return Err(format!("`{path}` is not in the audit input manifest"));
        };
        if !input.exists {
            return Ok(None);
        }
        if !input.read_ok {
            return Err(format!("`{path}` was not readable at snapshot time"));
        }
        let absolute = self.root.join(path);
        let bytes = std::fs::read(&absolute).map_err(|error| format!("`{path}`: {error}"))?;
        let digest = format!("sha256:{}", sha256_hex(&bytes));
        if input.sha256.as_deref() != Some(digest.as_str()) {
            return Err(format!("`{path}` changed since the snapshot"));
        }
        String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| format!("`{path}` is not UTF-8"))
    }
}

pub trait AuditRule: Send + Sync {
    fn spec(&self) -> RuleSpec;
    fn evaluate(&self, input: &AuditInput<'_>) -> Result<RuleEvaluation>;
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RuleExecutionState {
    Executed,
    Skipped,
    Errored,
    Partial,
}

impl RuleExecutionState {
    fn as_str(self) -> &'static str {
        match self {
            Self::Executed => "executed",
            Self::Skipped => "skipped",
            Self::Errored => "errored",
            Self::Partial => "partial",
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct RuleStateRecord {
    pub rule_id: String,
    pub rule_version: i64,
    pub state: RuleExecutionState,
    pub complete: bool,
    pub reads_ok: bool,
    pub truncated: bool,
    pub finding_count: usize,
    pub partial_reasons: Vec<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AuditRunState {
    Success,
    Partial,
    Failed,
}

impl AuditRunState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Partial => "partial",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AuditFinding {
    pub id: String,
    pub rule_id: String,
    pub sub_rule_id: Option<String>,
    pub severity: Severity,
    pub message: String,
    pub status: String,
    pub subject_kind: String,
    pub subject_id: String,
    pub path_rel: Option<String>,
    pub line_start: Option<u32>,
    pub line_end: Option<u32>,
    pub quote: Option<String>,
    pub evidence_level: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AuditOutcome {
    pub run_id: String,
    pub ruleset_id: String,
    pub ruleset_digest: String,
    pub scope: AuditScope,
    pub trigger: AuditTrigger,
    pub exit_code: i64,
    pub state: AuditRunState,
    pub findings: Vec<AuditFinding>,
    pub rule_states: Vec<RuleStateRecord>,
}

pub struct AuditEngine {
    rules: Vec<Box<dyn AuditRule>>,
}

impl AuditEngine {
    pub fn new(rules: Vec<Box<dyn AuditRule>>) -> Self {
        Self { rules }
    }

    pub fn builtin() -> Self {
        Self {
            rules: vec![
                Box::new(TodoPresentRule),
                Box::new(TodoDuplicateIdsRule),
                Box::new(AcceptanceProfileRule),
                Box::new(ContractValidRule),
            ],
        }
    }

    pub fn with_rule(mut self, rule: Box<dyn AuditRule>) -> Self {
        self.rules.push(rule);
        self
    }

    pub fn specs(&self) -> Vec<RuleSpec> {
        self.rules.iter().map(|rule| rule.spec()).collect()
    }

    pub fn ruleset(&self) -> Result<Ruleset> {
        Ruleset::new(self.specs())
    }

    pub fn run(
        &self,
        store: &IntelligenceStore,
        project: &IntelligenceProject,
        root: &Path,
        snapshot: &SnapshotRecord,
    ) -> Result<AuditOutcome> {
        self.run_with(
            store,
            project,
            root,
            snapshot,
            AuditScope::Full,
            AuditTrigger::AuditRun,
        )
    }

    pub fn run_with(
        &self,
        store: &IntelligenceStore,
        project: &IntelligenceProject,
        root: &Path,
        snapshot: &SnapshotRecord,
        scope: AuditScope,
        trigger: AuditTrigger,
    ) -> Result<AuditOutcome> {
        if snapshot.project_key != project.project_key {
            return Err(Error::InvalidConfiguration {
                path: PathBuf::from("snapshot.project_key"),
                message: "snapshot does not belong to the project".into(),
            });
        }
        let ruleset = self.ruleset()?;
        let run_id = format!("run_{}", random_id(8));
        let started_at = now_iso();
        let mut rule_states = Vec::with_capacity(self.rules.len());
        let mut drafts = Vec::new();
        let input = AuditInput {
            project,
            root,
            snapshot,
        };

        for rule in &self.rules {
            let spec = rule.spec();
            let truncated = spec.reads.iter().any(|path| {
                input
                    .input(path)
                    .and_then(|entry| entry.reason.as_deref())
                    .is_some_and(|reason| reason == "too_large" || reason == "total_limit")
            });
            match rule.evaluate(&input) {
                Ok(evaluation) => {
                    let partial =
                        !evaluation.reads_ok || truncated || !evaluation.partial_reasons.is_empty();
                    let state = if partial {
                        RuleExecutionState::Partial
                    } else {
                        RuleExecutionState::Executed
                    };
                    let complete = state == RuleExecutionState::Executed;
                    let finding_count = evaluation.findings.len();
                    drafts.extend(
                        evaluation
                            .findings
                            .into_iter()
                            .map(|finding| (spec.clone(), finding)),
                    );
                    rule_states.push(RuleStateRecord {
                        rule_id: spec.id,
                        rule_version: spec.version,
                        state,
                        complete,
                        reads_ok: evaluation.reads_ok && !truncated,
                        truncated,
                        finding_count,
                        partial_reasons: evaluation.partial_reasons,
                        error: None,
                    });
                }
                Err(error) => {
                    rule_states.push(RuleStateRecord {
                        rule_id: spec.id,
                        rule_version: spec.version,
                        state: RuleExecutionState::Errored,
                        complete: false,
                        reads_ok: false,
                        truncated,
                        finding_count: 0,
                        partial_reasons: Vec::new(),
                        error: Some(error.to_string()),
                    });
                }
            }
        }

        let blocking = drafts
            .iter()
            .any(|(spec, _)| spec.id == "VPC001" || spec.severity == Severity::Error);
        let incomplete = rule_states
            .iter()
            .any(|state| !state.complete || state.state != RuleExecutionState::Executed);
        let exit_code = if blocking {
            6
        } else if incomplete {
            7
        } else {
            0
        };
        let run_state = if incomplete {
            AuditRunState::Partial
        } else {
            AuditRunState::Success
        };
        let partial_reasons = rule_states
            .iter()
            .flat_map(|state| {
                let mut reasons = state.partial_reasons.clone();
                if let Some(error) = &state.error {
                    reasons.push(error.clone());
                }
                reasons
            })
            .collect::<Vec<_>>();
        let specs_value =
            serde_json::to_value(&ruleset.specs).map_err(|source| Error::InvalidConfiguration {
                path: PathBuf::from("ruleset"),
                message: source.to_string(),
            })?;
        let rules_json = canonical_json(&specs_value);
        let report_json = canonical_json(&json!({
            "exit_code": exit_code,
            "state": run_state.as_str(),
            "scope": scope.as_str(),
            "trigger": trigger.as_str(),
            "rule_states": rule_states,
        }));
        let finished_at = now_iso();

        let outcome = store.transaction(|transaction| {
            let ruleset_id = ensure_ruleset(transaction, &ruleset, &rules_json)?;
            transaction.execute(
                "INSERT INTO audit_runs
                 (id, project_key, snapshot_id, ruleset_snapshot_id, ruleset_digest,
                  head, worktree_clean, dirty_paths, scope, trigger, started_at, finished_at,
                  exit_code, state, partial_reasons, tool_version, input_manifest_digest,
                  report_json, findings_count)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?17, ?18, ?9, ?10,
                         ?11, ?12, ?13, ?14, ?15, ?16, 0)",
                params![
                    run_id,
                    project.project_key,
                    snapshot.id,
                    ruleset_id,
                    ruleset.digest,
                    snapshot.head,
                    snapshot
                        .worktree_clean
                        .map(|value| if value { 1 } else { 0 }),
                    serde_json::to_string(&snapshot.dirty_paths).unwrap_or_else(|_| "[]".into()),
                    started_at,
                    finished_at,
                    exit_code,
                    run_state.as_str(),
                    serde_json::to_string(&partial_reasons).unwrap_or_else(|_| "[]".into()),
                    env!("CARGO_PKG_VERSION"),
                    snapshot.input_manifest_digest,
                    report_json,
                    scope.as_str(),
                    trigger.as_str(),
                ],
            )?;
            let findings =
                persist_findings(transaction, project, root, snapshot, &run_id, &drafts)?;
            apply_lifecycle(
                transaction,
                project,
                snapshot,
                &run_id,
                &ruleset,
                &rule_states,
                &findings,
            )?;
            transaction.execute(
                "UPDATE audit_runs SET findings_count = ?1 WHERE id = ?2",
                params![findings.len() as i64, run_id],
            )?;
            for state in &rule_states {
                transaction.execute(
                    "INSERT INTO audit_rule_states
                     (audit_run_id, rule_id, rule_version, execution_state, complete,
                      skip_reason, error, finding_count, reads_ok, truncated,
                      dependency_skipped, started_at, finished_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0, ?11, ?12)",
                    params![
                        run_id,
                        state.rule_id,
                        state.rule_version,
                        state.state.as_str(),
                        if state.complete { 1 } else { 0 },
                        if state.partial_reasons.is_empty() {
                            None
                        } else {
                            Some(state.partial_reasons.join("; "))
                        },
                        state.error,
                        state.finding_count as i64,
                        if state.reads_ok { 1 } else { 0 },
                        if state.truncated { 1 } else { 0 },
                        started_at,
                        finished_at,
                    ],
                )?;
            }
            Ok((ruleset_id, findings))
        })?;

        Ok(AuditOutcome {
            run_id,
            ruleset_id: outcome.0,
            ruleset_digest: ruleset.digest.clone(),
            scope,
            trigger,
            exit_code,
            state: run_state,
            findings: outcome.1,
            rule_states,
        })
    }
}

fn ensure_ruleset(
    transaction: &Transaction<'_>,
    ruleset: &Ruleset,
    rules_json: &str,
) -> Result<String> {
    if let Some(id) = transaction
        .query_row(
            "SELECT id FROM ruleset_snapshots WHERE digest = ?1",
            params![ruleset.digest],
            |row| row.get::<_, String>(0),
        )
        .optional()?
    {
        return Ok(id);
    }
    let id = format!("rs_{}", random_id(8));
    transaction.execute(
        "INSERT INTO ruleset_snapshots
         (id, digest, rules_json, manifest_version, contract_schema_version,
          acceptance_schema_version, tool_version, created_at)
         VALUES (?1, ?2, ?3, ?4, NULL, 1, ?5, ?6)",
        params![
            id,
            ruleset.digest,
            rules_json,
            ruleset.manifest_version,
            env!("CARGO_PKG_VERSION"),
            now_iso(),
        ],
    )?;
    Ok(id)
}

#[allow(clippy::too_many_arguments)]
fn persist_findings(
    transaction: &Transaction<'_>,
    project: &IntelligenceProject,
    root: &Path,
    snapshot: &SnapshotRecord,
    run_id: &str,
    drafts: &[(RuleSpec, FindingDraft)],
) -> Result<Vec<AuditFinding>> {
    let mut findings = Vec::with_capacity(drafts.len());
    for (spec, draft) in drafts {
        let id = finding_id(project, spec, draft);
        let existing = transaction
            .query_row(
                "SELECT status FROM findings WHERE id = ?1",
                params![id],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        if let Some(status) = existing {
            let active_status = if status == "stale" {
                transaction.execute(
                    "UPDATE findings SET status = 'active', updated_at = ?1 WHERE id = ?2",
                    params![now_iso(), id],
                )?;
                transaction.execute(
                    "INSERT INTO finding_events
                     (id, finding_id, event_type, from_status, to_status, reason, actor, at,
                      evidence_id, audit_run_id)
                     VALUES (?1, ?2, 'activated', 'stale', 'active', NULL, 'audit', ?3, NULL, ?4)",
                    params![format!("fe_{}", random_id(8)), id, now_iso(), run_id],
                )?;
                "active".to_string()
            } else {
                status
            };
            findings.push(AuditFinding {
                id,
                rule_id: spec.id.clone(),
                sub_rule_id: draft.sub_rule_id.clone(),
                severity: spec.severity,
                message: draft.message.clone(),
                status: active_status,
                subject_kind: draft.subject_kind.clone(),
                subject_id: draft.subject_id.clone(),
                path_rel: draft.path_rel.clone(),
                line_start: draft.line_start,
                line_end: draft.line_end,
                quote: draft.quote.clone(),
                evidence_level: "existing".into(),
            });
            continue;
        }
        let evidence_id = format!("ev_{}", random_id(8));
        let candidate = evidence_candidate(root, draft, &EvidenceLimits::default());
        let (level, validation, source_type) = match &candidate {
            Some(candidate) if candidate.denied || candidate.truncated => {
                ("suspected", "unverifiable", "quote")
            }
            Some(_) => ("verified", "verified", "quote"),
            None => ("inference", "unverifiable", "inference"),
        };
        let quote = candidate
            .as_ref()
            .and_then(|candidate| candidate.quote.clone())
            .or_else(|| draft.quote.clone());
        let quote_sha = candidate
            .as_ref()
            .and_then(|candidate| candidate.quote_sha256.clone());
        let file_sha = candidate
            .as_ref()
            .and_then(|candidate| candidate.file_sha256.clone());
        let blob_oid = candidate
            .as_ref()
            .and_then(|candidate| candidate.blob_oid.clone());
        let now = now_iso();
        transaction.execute(
            "INSERT INTO findings
             (id, project_key, audit_run_id, snapshot_id, rule_id, rule_version, sub_rule_id,
              severity, message, subject_kind, subject_id, path_rel, line_start, line_end,
              status, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                     'active', ?15, ?15)",
            params![
                id,
                project.project_key,
                run_id,
                snapshot.id,
                spec.id,
                spec.version,
                draft.sub_rule_id,
                spec.severity.as_str(),
                draft.message,
                draft.subject_kind,
                draft.subject_id,
                draft.path_rel,
                draft.line_start.map(|value| value as i64),
                draft.line_end.map(|value| value as i64),
                now,
            ],
        )?;
        transaction.execute(
            "INSERT INTO evidence
             (id, finding_id, project_key, snapshot_id, audit_run_id, path_rel, line_start, line_end,
              quote, quote_sha256, file_sha256, blob_oid, blob_size, source_type, level, validation,
              created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, NULL, ?13, ?14, ?15, ?16)",
            params![
                evidence_id,
                id,
                project.project_key,
                snapshot.id,
                run_id,
                draft.path_rel,
                draft.line_start.map(|value| value as i64),
                draft.line_end.map(|value| value as i64),
                quote,
                quote_sha,
                file_sha,
                blob_oid,
                source_type,
                level,
                validation,
                now,
            ],
        )?;
        transaction.execute(
            "INSERT INTO finding_events
             (id, finding_id, event_type, from_status, to_status, reason, actor, at, evidence_id,
              audit_run_id)
             VALUES (?1, ?2, 'created', NULL, 'active', NULL, 'audit', ?3, ?4, ?5)",
            params![format!("fe_{}", random_id(8)), id, now, evidence_id, run_id,],
        )?;
        findings.push(AuditFinding {
            id,
            rule_id: spec.id.clone(),
            sub_rule_id: draft.sub_rule_id.clone(),
            severity: spec.severity,
            message: draft.message.clone(),
            status: "active".into(),
            subject_kind: draft.subject_kind.clone(),
            subject_id: draft.subject_id.clone(),
            path_rel: draft.path_rel.clone(),
            line_start: draft.line_start,
            line_end: draft.line_end,
            quote,
            evidence_level: level.into(),
        });
    }
    Ok(findings)
}

fn evidence_candidate(
    root: &Path,
    draft: &FindingDraft,
    limits: &EvidenceLimits,
) -> Option<EvidenceCandidate> {
    let path = draft.path_rel.as_deref()?;
    let start = draft.line_start?;
    let end = draft.line_end?;
    let quote = draft.quote.as_deref()?;
    capture_evidence(root, path, start, end, quote, limits).ok()
}

fn apply_lifecycle(
    transaction: &Transaction<'_>,
    project: &IntelligenceProject,
    snapshot: &SnapshotRecord,
    run_id: &str,
    ruleset: &Ruleset,
    states: &[RuleStateRecord],
    new_findings: &[AuditFinding],
) -> Result<()> {
    let seen: HashSet<&str> = new_findings
        .iter()
        .map(|finding| finding.id.as_str())
        .collect();
    let replacement: HashMap<(String, String, String, Option<String>), &str> = new_findings
        .iter()
        .map(|finding| {
            (
                (
                    finding.rule_id.clone(),
                    finding.subject_kind.clone(),
                    finding.subject_id.clone(),
                    finding.path_rel.clone(),
                ),
                finding.id.as_str(),
            )
        })
        .collect();
    let rule_ids: HashSet<&str> = ruleset.specs.iter().map(|spec| spec.id.as_str()).collect();
    let complete: HashMap<&str, bool> = states
        .iter()
        .map(|state| (state.rule_id.as_str(), state.complete))
        .collect();
    let rows = {
        let mut statement = transaction.prepare(
            "SELECT id, rule_id, subject_kind, subject_id, path_rel, status, suppressed_at
             FROM findings WHERE project_key = ?1 AND status IN ('active', 'stale')",
        )?;
        let mapped = statement.query_map(params![project.project_key], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, Option<String>>(6)?,
            ))
        })?;
        mapped.collect::<std::result::Result<Vec<_>, _>>()?
    };
    let now = now_iso();
    for (id, rule_id, subject_kind, subject_id, path_rel, status, suppressed_at) in rows {
        if seen.contains(id.as_str()) || suppressed_at.is_some() {
            continue;
        }
        let key = (rule_id.clone(), subject_kind, subject_id, path_rel);
        let replacement_id = replacement.get(&key).copied();
        let (to_status, event_type, superseded_by) = if !rule_ids.contains(rule_id.as_str()) {
            ("superseded", "superseded", None)
        } else if let Some(new_id) = replacement_id {
            ("superseded", "superseded", Some(new_id))
        } else if complete.get(rule_id.as_str()).copied().unwrap_or(false) {
            ("resolved", "resolved", None)
        } else {
            ("stale", "staled", None)
        };
        if status == to_status {
            continue;
        }
        let resolved_evidence = if to_status == "resolved" {
            let evidence_id = format!("ev_{}", random_id(8));
            transaction.execute(
                "INSERT INTO evidence
                 (id, finding_id, project_key, snapshot_id, audit_run_id, path_rel, line_start,
                  line_end, quote, quote_sha256, file_sha256, blob_oid, blob_size, source_type,
                  level, validation, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL,
                         'absence', 'supported', 'verified', ?6)",
                params![
                    evidence_id,
                    id,
                    project.project_key,
                    snapshot.id,
                    run_id,
                    now
                ],
            )?;
            Some(evidence_id)
        } else {
            None
        };
        transaction.execute(
            "UPDATE findings
             SET status = ?1, updated_at = ?2,
                 resolved_by_run_id = CASE WHEN ?1 = 'resolved' THEN ?3 ELSE resolved_by_run_id END,
                 resolved_evidence_id = CASE WHEN ?1 = 'resolved' THEN ?4 ELSE resolved_evidence_id END,
                 superseded_by_id = CASE WHEN ?1 = 'superseded' THEN ?6 ELSE superseded_by_id END
             WHERE id = ?5",
            params![
                to_status,
                now,
                run_id,
                resolved_evidence.as_deref(),
                id,
                superseded_by,
            ],
        )?;
        transaction.execute(
            "INSERT INTO finding_events
             (id, finding_id, event_type, from_status, to_status, reason, actor, at, evidence_id,
              audit_run_id)
             VALUES (?1, ?2, ?3, ?4, ?5, NULL, 'audit', ?6, ?7, ?8)",
            params![
                format!("fe_{}", random_id(8)),
                id,
                event_type,
                status,
                to_status,
                now,
                resolved_evidence.as_deref(),
                run_id,
            ],
        )?;
    }
    Ok(())
}

fn finding_id(project: &IntelligenceProject, spec: &RuleSpec, draft: &FindingDraft) -> String {
    let quote_sha = draft
        .quote
        .as_deref()
        .map(|quote| sha256_hex(quote.as_bytes()))
        .unwrap_or_default();
    let payload = format!(
        "{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}",
        project.project_key,
        spec.id,
        draft.sub_rule_id.as_deref().unwrap_or(""),
        draft.subject_kind,
        draft.subject_id,
        draft.path_rel.as_deref().unwrap_or(""),
        quote_sha,
    );
    let hash = sha256_hex(payload.as_bytes());
    format!("f_{}", &hash[..20])
}

struct TodoPresentRule;
struct TodoDuplicateIdsRule;
struct AcceptanceProfileRule;
struct ContractValidRule;

impl AuditRule for TodoPresentRule {
    fn spec(&self) -> RuleSpec {
        RuleSpec {
            id: "pi.todo.present".into(),
            version: 1,
            severity: Severity::Error,
            applies_to: AppliesTo::Audit,
            title: "TODO.md is present and readable".into(),
            reads: vec!["TODO.md".into()],
        }
    }

    fn evaluate(&self, input: &AuditInput<'_>) -> Result<RuleEvaluation> {
        let readable = input
            .input("TODO.md")
            .is_some_and(|entry| entry.exists && entry.read_ok);
        if readable {
            Ok(RuleEvaluation::clean())
        } else {
            Ok(RuleEvaluation::clean().finding(FindingDraft {
                sub_rule_id: None,
                message: "TODO.md is missing or unreadable".into(),
                subject_kind: "project".into(),
                subject_id: input.project.project_key.clone(),
                path_rel: Some("TODO.md".into()),
                line_start: None,
                line_end: None,
                quote: None,
            }))
        }
    }
}

impl AuditRule for TodoDuplicateIdsRule {
    fn spec(&self) -> RuleSpec {
        RuleSpec {
            id: "pi.todo.duplicate_ids".into(),
            version: 1,
            severity: Severity::Warning,
            applies_to: AppliesTo::Audit,
            title: "TODO task IDs are unique".into(),
            reads: vec!["TODO.md".into()],
        }
    }

    fn evaluate(&self, input: &AuditInput<'_>) -> Result<RuleEvaluation> {
        let text = match input.read_snapshot_file("TODO.md") {
            Ok(Some(text)) => text,
            Ok(None) => return Ok(RuleEvaluation::partial("TODO.md is missing")),
            Err(reason) => return Ok(RuleEvaluation::partial(reason)),
        };
        let path = input.root.join("TODO.md");
        let document = match parse_file(&path) {
            Ok(document) => document,
            Err(error) => {
                return Ok(RuleEvaluation::partial(format!(
                    "TODO.md did not parse: {error}"
                )));
            }
        };
        let mut evaluation = RuleEvaluation::clean();
        for id in document.duplicate_ids() {
            let Some(task) = document
                .tasks
                .iter()
                .find(|task| task.id.as_deref() == Some(id.as_str()))
            else {
                continue;
            };
            let start = task.line_range.start;
            let end = task.line_range.end;
            let line = document.source[..start]
                .bytes()
                .filter(|byte| *byte == b'\n')
                .count()
                + 1;
            let quote = document.source[start..end].trim_end().to_string();
            evaluation = evaluation.finding(FindingDraft {
                sub_rule_id: None,
                message: format!("duplicate task ID `{id}`"),
                subject_kind: "task".into(),
                subject_id: id,
                path_rel: Some("TODO.md".into()),
                line_start: Some(line as u32),
                line_end: Some(line as u32),
                quote: Some(quote),
            });
        }
        let _ = text;
        Ok(evaluation)
    }
}

impl AuditRule for AcceptanceProfileRule {
    fn spec(&self) -> RuleSpec {
        RuleSpec {
            id: "pi.acceptance.profile".into(),
            version: 1,
            severity: Severity::Warning,
            applies_to: AppliesTo::Audit,
            title: "Project type is explicitly configured".into(),
            reads: vec![".virgo/acceptance.yaml".into()],
        }
    }

    fn evaluate(&self, input: &AuditInput<'_>) -> Result<RuleEvaluation> {
        match load_profile(input.root) {
            Ok(profile) if profile.configured => Ok(RuleEvaluation::clean()),
            Ok(_) => Ok(RuleEvaluation::clean().finding(FindingDraft {
                sub_rule_id: None,
                message: "project type is not configured in .virgo/acceptance.yaml".into(),
                subject_kind: "project".into(),
                subject_id: input.project.project_key.clone(),
                path_rel: Some(".virgo/acceptance.yaml".into()),
                line_start: None,
                line_end: None,
                quote: None,
            })),
            Err(error) => Ok(RuleEvaluation::clean().finding(FindingDraft {
                sub_rule_id: None,
                message: format!("acceptance profile is invalid: {error}"),
                subject_kind: "project".into(),
                subject_id: input.project.project_key.clone(),
                path_rel: Some(".virgo/acceptance.yaml".into()),
                line_start: None,
                line_end: None,
                quote: None,
            })),
        }
    }
}

impl AuditRule for ContractValidRule {
    fn spec(&self) -> RuleSpec {
        RuleSpec {
            id: "pi.contract.valid".into(),
            version: 1,
            severity: Severity::Error,
            applies_to: AppliesTo::Audit,
            title: "Project Contract is present and valid".into(),
            reads: vec![".virgo/project.yaml".into()],
        }
    }

    fn evaluate(&self, input: &AuditInput<'_>) -> Result<RuleEvaluation> {
        match load_contract(input.root) {
            Ok(Some(_)) => Ok(RuleEvaluation::clean()),
            Ok(None) => Ok(RuleEvaluation::clean().finding(FindingDraft {
                sub_rule_id: None,
                message: ".virgo/project.yaml is missing".into(),
                subject_kind: "project".into(),
                subject_id: input.project.project_key.clone(),
                path_rel: Some(".virgo/project.yaml".into()),
                line_start: None,
                line_end: None,
                quote: None,
            })),
            Err(error) => Ok(RuleEvaluation::clean().finding(FindingDraft {
                sub_rule_id: None,
                message: format!("contract is invalid: {error}"),
                subject_kind: "project".into(),
                subject_id: input.project.project_key.clone(),
                path_rel: Some(".virgo/project.yaml".into()),
                line_start: None,
                line_end: None,
                quote: None,
            })),
        }
    }
}

fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn random_id(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    if getrandom::fill(&mut buffer).is_err() {
        let nanos = Utc::now().timestamp_nanos_opt().unwrap_or_default();
        for (index, byte) in buffer.iter_mut().enumerate() {
            *byte = ((nanos >> ((index % 8) * 8)) as u8).wrapping_add(index as u8);
        }
    }
    buffer.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        build_snapshot, get_snapshot, insert_snapshot, IntelligenceProject, ManifestLimits,
        SnapshotTrigger,
    };
    use std::fs;
    use tempfile::tempdir;

    enum Mode {
        Finding,
        Clean,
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
                    title: "test toggle".into(),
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

        fn evaluate(&self, input: &AuditInput<'_>) -> Result<RuleEvaluation> {
            match self.mode {
                Mode::Clean => Ok(RuleEvaluation::clean()),
                Mode::Finding => Ok(RuleEvaluation::clean().finding(FindingDraft {
                    sub_rule_id: None,
                    message: "toggle finding".into(),
                    subject_kind: "project".into(),
                    subject_id: input.project.project_key.clone(),
                    path_rel: None,
                    line_start: None,
                    line_end: None,
                    quote: None,
                })),
                Mode::Partial => Ok(RuleEvaluation::partial("intentional partial")),
                Mode::Error => Err(Error::InvalidConfiguration {
                    path: PathBuf::from("toggle"),
                    message: "intentional error".into(),
                }),
            }
        }
    }

    fn project(root: &Path) -> IntelligenceProject {
        IntelligenceProject {
            project_key: "p1".into(),
            canonical_path: root.to_string_lossy().into_owned(),
            contract_project_id: Some("contract-1".into()),
            name: "P1".into(),
            orphaned_at: None,
        }
    }

    fn store() -> (tempfile::TempDir, IntelligenceStore) {
        let dir = tempdir().unwrap();
        let store = IntelligenceStore::new(dir.path().join("intel"));
        store.open().unwrap();
        (dir, store)
    }

    fn clean_root() -> tempfile::TempDir {
        let dir = tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".virgo")).unwrap();
        fs::write(
            dir.path().join(".virgo/project.yaml"),
            "schema_version: 1\nproject:\n  id: contract-1\n  name: P1\n",
        )
        .unwrap();
        fs::write(
            dir.path().join(".virgo/acceptance.yaml"),
            "schema_version: 1\nproject:\n  kind: web\n  detail: test\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("TODO.md"),
            "---\ntodo-spec: 1\n---\n# TODO\n\n- [ ] one <!--t:t1001-->\n",
        )
        .unwrap();
        dir
    }

    fn snapshot(
        store: &IntelligenceStore,
        project: &IntelligenceProject,
        root: &Path,
    ) -> SnapshotRecord {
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
        snapshot: &SnapshotRecord,
        engine: AuditEngine,
    ) -> AuditOutcome {
        engine.run(store, project, root, snapshot).unwrap()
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

    #[test]
    fn builtin_clean_project_exits_zero() {
        let root = clean_root();
        let project = project(root.path());
        let (_dir, store) = store();
        let snapshot = snapshot(&store, &project, root.path());
        let outcome = run(
            &store,
            &project,
            root.path(),
            &snapshot,
            AuditEngine::builtin(),
        );
        assert_eq!(outcome.exit_code, 0, "states: {:?}", outcome.rule_states);
        assert_eq!(outcome.state, AuditRunState::Success);
        assert!(
            outcome.findings.is_empty(),
            "findings: {:?}",
            outcome.findings
        );
        assert!(outcome.rule_states.iter().all(|state| state.complete));
        assert_eq!(outcome.rule_states.len(), 4, "builtin rules should execute");
    }

    #[test]
    fn missing_todo_blocks_with_six() {
        let root = clean_root();
        fs::remove_file(root.path().join("TODO.md")).unwrap();
        let project = project(root.path());
        let (_dir, store) = store();
        let snapshot = snapshot(&store, &project, root.path());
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
        assert!(outcome
            .rule_states
            .iter()
            .any(|state| state.rule_id == "pi.todo.duplicate_ids" && !state.complete));
    }

    #[test]
    fn duplicate_ids_report_with_verified_evidence() {
        let root = clean_root();
        fs::write(
            root.path().join("TODO.md"),
            "---\ntodo-spec: 1\n---\n# TODO\n\n- [ ] one <!--t:dup001-->\n- [ ] two <!--t:dup001-->\n",
        )
        .unwrap();
        let project = project(root.path());
        let (_dir, store) = store();
        let snapshot = snapshot(&store, &project, root.path());
        let outcome = run(
            &store,
            &project,
            root.path(),
            &snapshot,
            AuditEngine::builtin(),
        );
        assert_eq!(outcome.exit_code, 0, "warnings do not block");
        assert_eq!(outcome.findings.len(), 1);
        assert_eq!(outcome.findings[0].evidence_level, "verified");
        assert!(outcome.findings[0].quote.is_some());
        assert_eq!(
            finding_status(&store, &outcome.findings[0].id),
            "active".to_string()
        );
    }

    #[test]
    fn rule_error_is_seven() {
        let root = clean_root();
        let project = project(root.path());
        let (_dir, store) = store();
        let snapshot = snapshot(&store, &project, root.path());
        let outcome = run(
            &store,
            &project,
            root.path(),
            &snapshot,
            AuditEngine::new(vec![Box::new(ToggleRule::new("test.error", Mode::Error))]),
        );
        assert_eq!(outcome.exit_code, 7);
        assert_eq!(outcome.state, AuditRunState::Partial);
        assert_eq!(outcome.rule_states[0].state, RuleExecutionState::Errored);
        assert!(!outcome.rule_states[0].complete);
    }

    #[test]
    fn vpc001_is_six_and_beats_partial() {
        let root = clean_root();
        let project = project(root.path());
        let (_dir, store) = store();
        let snapshot = snapshot(&store, &project, root.path());
        let outcome = run(
            &store,
            &project,
            root.path(),
            &snapshot,
            AuditEngine::new(vec![
                Box::new(ToggleRule::new("VPC001", Mode::Finding)),
                Box::new(ToggleRule::new("test.partial", Mode::Partial)),
            ]),
        );
        assert_eq!(outcome.exit_code, 6);
        assert_eq!(outcome.state, AuditRunState::Partial);
        assert_eq!(outcome.findings.len(), 1);
    }

    #[test]
    fn clean_rerun_resolves_active_finding() {
        let root = clean_root();
        let project = project(root.path());
        let (_dir, store) = store();
        let snapshot = snapshot(&store, &project, root.path());
        let first = run(
            &store,
            &project,
            root.path(),
            &snapshot,
            AuditEngine::new(vec![Box::new(ToggleRule::new(
                "test.toggle",
                Mode::Finding,
            ))]),
        );
        assert!(first.findings[0].status == "active");
        let second = run(
            &store,
            &project,
            root.path(),
            &snapshot,
            AuditEngine::new(vec![Box::new(ToggleRule::new("test.toggle", Mode::Clean))]),
        );
        assert_eq!(second.findings.len(), 0);
        assert_eq!(
            finding_status(&store, &first.findings[0].id),
            "resolved".to_string()
        );
    }

    #[test]
    fn partial_rerun_marks_stale() {
        let root = clean_root();
        let project = project(root.path());
        let (_dir, store) = store();
        let snapshot = snapshot(&store, &project, root.path());
        let first = run(
            &store,
            &project,
            root.path(),
            &snapshot,
            AuditEngine::new(vec![Box::new(ToggleRule::new(
                "test.toggle",
                Mode::Finding,
            ))]),
        );
        let second = run(
            &store,
            &project,
            root.path(),
            &snapshot,
            AuditEngine::new(vec![Box::new(ToggleRule::new(
                "test.toggle",
                Mode::Partial,
            ))]),
        );
        assert_eq!(second.exit_code, 7);
        assert_eq!(
            finding_status(&store, &first.findings[0].id),
            "stale".to_string()
        );
    }

    #[test]
    fn removed_rule_supersedes_finding() {
        let root = clean_root();
        let project = project(root.path());
        let (_dir, store) = store();
        let snapshot = snapshot(&store, &project, root.path());
        let first = run(
            &store,
            &project,
            root.path(),
            &snapshot,
            AuditEngine::new(vec![Box::new(ToggleRule::new(
                "test.toggle",
                Mode::Finding,
            ))]),
        );
        let second = run(
            &store,
            &project,
            root.path(),
            &snapshot,
            AuditEngine::new(Vec::new()),
        );
        assert_eq!(second.exit_code, 0);
        assert_eq!(
            finding_status(&store, &first.findings[0].id),
            "superseded".to_string()
        );
    }

    #[test]
    fn stale_finding_reactivates_when_reobserved() {
        let root = clean_root();
        let project = project(root.path());
        let (_dir, store) = store();
        let snapshot = snapshot(&store, &project, root.path());
        let first = run(
            &store,
            &project,
            root.path(),
            &snapshot,
            AuditEngine::new(vec![Box::new(ToggleRule::new(
                "test.toggle",
                Mode::Finding,
            ))]),
        );
        run(
            &store,
            &project,
            root.path(),
            &snapshot,
            AuditEngine::new(vec![Box::new(ToggleRule::new(
                "test.toggle",
                Mode::Partial,
            ))]),
        );
        assert_eq!(
            finding_status(&store, &first.findings[0].id),
            "stale".to_string()
        );
        run(
            &store,
            &project,
            root.path(),
            &snapshot,
            AuditEngine::new(vec![Box::new(ToggleRule::new(
                "test.toggle",
                Mode::Finding,
            ))]),
        );
        assert_eq!(
            finding_status(&store, &first.findings[0].id),
            "active".to_string()
        );
    }

    #[test]
    fn repeated_finding_stays_active() {
        let root = clean_root();
        let project = project(root.path());
        let (_dir, store) = store();
        let snapshot = snapshot(&store, &project, root.path());
        let engine = || {
            AuditEngine::new(vec![Box::new(ToggleRule::new(
                "test.toggle",
                Mode::Finding,
            ))])
        };
        let first = run(&store, &project, root.path(), &snapshot, engine());
        let second = run(&store, &project, root.path(), &snapshot, engine());
        let id = &first.findings[0].id;
        assert_eq!(finding_status(&store, id), "active".to_string());
        assert_eq!(second.findings[0].id, *id);
        assert_eq!(second.findings[0].status, "active".to_string());
    }

    #[test]
    fn ruleset_snapshot_is_deduplicated() {
        let root = clean_root();
        let project = project(root.path());
        let (_dir, store) = store();
        let snapshot = snapshot(&store, &project, root.path());
        let engine = AuditEngine::new(vec![Box::new(ToggleRule::new("test.toggle", Mode::Clean))]);
        let first = run(&store, &project, root.path(), &snapshot, engine);
        let second = run(
            &store,
            &project,
            root.path(),
            &snapshot,
            AuditEngine::new(vec![Box::new(ToggleRule::new("test.toggle", Mode::Clean))]),
        );
        assert_eq!(first.ruleset_id, second.ruleset_id);
        let count = store
            .transaction(|transaction| {
                Ok(
                    transaction.query_row("SELECT COUNT(*) FROM ruleset_snapshots", [], |row| {
                        row.get::<_, i64>(0)
                    })?,
                )
            })
            .unwrap();
        assert_eq!(count, 1);
        let _ = get_snapshot(&store, &snapshot.id).unwrap();
    }
}
