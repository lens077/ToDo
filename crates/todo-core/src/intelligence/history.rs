//! Phase 1G read models for audit history, findings and retention.
//!
//! AuditRun and Finding rows are permanent; Snapshot GC only removes
//! unreferenced snapshots and appends to `retention_log`.

use std::path::PathBuf;

use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{params, OptionalExtension};
use serde::Serialize;

use super::audit::{AuditFinding, RuleExecutionState, RuleStateRecord};
use crate::{Error, IntelligenceStore, Result};

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AuditRunSummary {
    pub id: String,
    pub project_key: String,
    pub snapshot_id: String,
    pub ruleset_digest: String,
    pub scope: String,
    pub trigger: String,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub exit_code: Option<i64>,
    pub state: String,
    pub findings_count: i64,
    pub partial_reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AuditRunDetail {
    pub run: AuditRunSummary,
    pub report_json: Option<String>,
    pub rule_states: Vec<RuleStateRecord>,
    pub findings: Vec<AuditFinding>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GcReport {
    pub deleted: Vec<String>,
    pub kept_referenced: usize,
    pub kept_recent: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct EvidenceGcReport {
    pub deleted: Vec<String>,
    pub kept_pinned: usize,
    pub kept_unexpired: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AuditGcReport {
    pub snapshots: GcReport,
    pub evidence: EvidenceGcReport,
}

pub fn list_audit_runs(
    store: &IntelligenceStore,
    project_key: &str,
    limit: u32,
) -> Result<Vec<AuditRunSummary>> {
    store.transaction(|transaction| {
        let mut statement = transaction.prepare(
            "SELECT id, project_key, snapshot_id, ruleset_digest, scope, trigger,
                    started_at, finished_at, exit_code, state, findings_count, partial_reasons
             FROM audit_runs WHERE project_key = ?1
             ORDER BY started_at DESC, id DESC LIMIT ?2",
        )?;
        let rows = statement.query_map(params![project_key, limit.max(1)], |row| {
            let partial_reasons: String = row.get(11)?;
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, Option<i64>>(8)?,
                row.get::<_, String>(9)?,
                row.get::<_, i64>(10)?,
                partial_reasons,
            ))
        })?;
        let mut runs = Vec::new();
        for row in rows {
            let row = row?;
            runs.push(AuditRunSummary {
                id: row.0,
                project_key: row.1,
                snapshot_id: row.2,
                ruleset_digest: row.3,
                scope: row.4,
                trigger: row.5,
                started_at: row.6,
                finished_at: row.7,
                exit_code: row.8,
                state: row.9,
                findings_count: row.10,
                partial_reasons: serde_json::from_str(&row.11).unwrap_or_default(),
            });
        }
        Ok(runs)
    })
}

pub fn get_audit_run(store: &IntelligenceStore, run_id: &str) -> Result<Option<AuditRunDetail>> {
    store.transaction(|transaction| {
        let summary = transaction
            .query_row(
                "SELECT id, project_key, snapshot_id, ruleset_digest, scope, trigger,
                        started_at, finished_at, exit_code, state, findings_count,
                        partial_reasons, report_json
                 FROM audit_runs WHERE id = ?1",
                params![run_id],
                |row| {
                    let partial: String = row.get(11)?;
                    Ok((
                        AuditRunSummary {
                            id: row.get(0)?,
                            project_key: row.get(1)?,
                            snapshot_id: row.get(2)?,
                            ruleset_digest: row.get(3)?,
                            scope: row.get(4)?,
                            trigger: row.get(5)?,
                            started_at: row.get(6)?,
                            finished_at: row.get(7)?,
                            exit_code: row.get(8)?,
                            state: row.get(9)?,
                            findings_count: row.get(10)?,
                            partial_reasons: serde_json::from_str(&partial).unwrap_or_default(),
                        },
                        row.get::<_, Option<String>>(12)?,
                    ))
                },
            )
            .optional()?;
        let Some((summary, report_json)) = summary else {
            return Ok(None);
        };
        let rule_states = {
            let mut statement = transaction.prepare(
                "SELECT rule_id, rule_version, execution_state, complete, reads_ok, truncated,
                        finding_count, skip_reason, error
                 FROM audit_rule_states WHERE audit_run_id = ?1 ORDER BY rule_id",
            )?;
            let rows = statement.query_map(params![run_id], |row| {
                let state = row.get::<_, String>(2)?;
                let skip: Option<String> = row.get(7)?;
                let error: Option<String> = row.get(8)?;
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    state,
                    row.get::<_, i64>(3)? != 0,
                    row.get::<_, i64>(4)? != 0,
                    row.get::<_, i64>(5)? != 0,
                    row.get::<_, i64>(6)? as usize,
                    skip,
                    error,
                ))
            })?;
            let mut states = Vec::new();
            for row in rows {
                let row = row?;
                let state = match row.2.as_str() {
                    "executed" => RuleExecutionState::Executed,
                    "skipped" => RuleExecutionState::Skipped,
                    "errored" => RuleExecutionState::Errored,
                    "partial" => RuleExecutionState::Partial,
                    other => {
                        return Err(Error::InvalidConfiguration {
                            path: PathBuf::from("audit_rule_states.execution_state"),
                            message: format!("unknown `{other}`"),
                        })
                    }
                };
                states.push(RuleStateRecord {
                    rule_id: row.0,
                    rule_version: row.1,
                    state,
                    complete: row.3,
                    reads_ok: row.4,
                    truncated: row.5,
                    finding_count: row.6,
                    partial_reasons: row.7.into_iter().collect(),
                    error: row.8,
                });
            }
            states
        };
        let findings = list_findings_for_run(transaction, run_id)?;
        Ok(Some(AuditRunDetail {
            run: summary,
            report_json,
            rule_states,
            findings,
        }))
    })
}

fn list_findings_for_run(
    transaction: &rusqlite::Transaction<'_>,
    run_id: &str,
) -> Result<Vec<AuditFinding>> {
    let mut statement = transaction.prepare(
        "SELECT f.id, f.rule_id, f.sub_rule_id, f.severity, f.message, f.status,
                f.subject_kind, f.subject_id, f.path_rel, f.line_start, f.line_end,
                e.quote, e.level
         FROM findings f
         LEFT JOIN evidence e ON e.id = (
             SELECT id FROM evidence WHERE finding_id = f.id ORDER BY created_at DESC LIMIT 1
         )
         WHERE f.audit_run_id = ?1 ORDER BY f.rule_id, f.id",
    )?;
    let rows = statement.query_map(params![run_id], map_finding)?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(Into::into)
}

pub fn list_findings(
    store: &IntelligenceStore,
    project_key: &str,
    status: Option<&str>,
    limit: u32,
) -> Result<Vec<AuditFinding>> {
    store.transaction(|transaction| {
        let mut statement = transaction.prepare(
            "SELECT f.id, f.rule_id, f.sub_rule_id, f.severity, f.message, f.status,
                    f.subject_kind, f.subject_id, f.path_rel, f.line_start, f.line_end,
                    e.quote, e.level
             FROM findings f
             LEFT JOIN evidence e ON e.id = (
                 SELECT id FROM evidence WHERE finding_id = f.id ORDER BY created_at DESC LIMIT 1
             )
             WHERE f.project_key = ?1 AND (?2 IS NULL OR f.status = ?2)
             ORDER BY f.severity DESC, f.rule_id, f.id LIMIT ?3",
        )?;
        let rows = statement.query_map(params![project_key, status, limit.max(1)], map_finding)?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Into::into)
    })
}

fn map_finding(row: &rusqlite::Row<'_>) -> rusqlite::Result<AuditFinding> {
    let severity: String = row.get(3)?;
    Ok(AuditFinding {
        id: row.get(0)?,
        rule_id: row.get(1)?,
        sub_rule_id: row.get(2)?,
        severity: match severity.as_str() {
            "error" => super::audit::Severity::Error,
            "warning" => super::audit::Severity::Warning,
            _ => super::audit::Severity::Info,
        },
        message: row.get(4)?,
        status: row.get(5)?,
        subject_kind: row.get(6)?,
        subject_id: row.get(7)?,
        path_rel: row.get(8)?,
        line_start: row.get(9)?,
        line_end: row.get(10)?,
        quote: row.get(11)?,
        evidence_level: row.get(12)?,
    })
}

/// Deletes unreferenced snapshots outside the newest `keep` rows and older
/// than `days`. Referenced snapshots are never deleted.
pub fn gc_snapshots(
    store: &IntelligenceStore,
    project_key: &str,
    keep: u32,
    days: i64,
) -> Result<GcReport> {
    store.transaction(|transaction| {
        let rows = {
            let mut statement = transaction.prepare(
                "SELECT id, captured_at,
                        EXISTS(SELECT 1 FROM audit_runs WHERE audit_runs.snapshot_id = snapshots.id)
                 FROM snapshots WHERE project_key = ?1 ORDER BY captured_at DESC",
            )?;
            let mapped = statement.query_map(params![project_key], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)? != 0,
                ))
            })?;
            mapped.collect::<std::result::Result<Vec<_>, _>>()?
        };
        let cutoff = Utc::now() - chrono::Duration::days(days);
        let mut deleted = Vec::new();
        let mut kept_referenced = 0;
        let mut kept_recent = 0;
        for (index, (id, captured_at, referenced)) in rows.iter().enumerate() {
            if *referenced {
                kept_referenced += 1;
                continue;
            }
            if index < keep as usize {
                kept_recent += 1;
                continue;
            }
            let captured = DateTime::parse_from_rfc3339(captured_at)
                .map(|value| value.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            if captured > cutoff {
                kept_recent += 1;
                continue;
            }
            transaction.execute("DELETE FROM snapshots WHERE id = ?1", params![id])?;
            transaction.execute(
                "INSERT INTO retention_log
                 (id, entity_type, entity_id, project_key, at, reason, referenced, outcome, detail)
                 VALUES (?1, 'snapshot', ?2, ?3, ?4, 'gc: keep/days', 0, 'deleted', NULL)",
                params![
                    format!("ret_{}", random_id(8)),
                    id,
                    project_key,
                    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
                ],
            )?;
            deleted.push(id.clone());
        }
        Ok(GcReport {
            deleted,
            kept_referenced,
            kept_recent,
        })
    })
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

/// Deletes expired, unpinned Evidence Copy rows for a project. Evidence rows and
/// Finding history remain; only the copied body is removed.
pub fn gc_evidence_copies(
    store: &IntelligenceStore,
    project_key: &str,
) -> Result<EvidenceGcReport> {
    gc_evidence_copies_at(store, project_key, Utc::now())
}

fn gc_evidence_copies_at(
    store: &IntelligenceStore,
    project_key: &str,
    now: DateTime<Utc>,
) -> Result<EvidenceGcReport> {
    store.transaction(|transaction| {
        let rows = {
            let mut statement = transaction.prepare(
                "SELECT c.id, c.expires_at, c.pinned
                 FROM evidence_copies c
                 JOIN evidence e ON e.id = c.evidence_id
                 JOIN findings f ON f.id = e.finding_id
                 WHERE f.project_key = ?1
                 ORDER BY c.expires_at, c.id",
            )?;
            let mapped = statement.query_map(params![project_key], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)? != 0,
                ))
            })?;
            mapped.collect::<std::result::Result<Vec<_>, _>>()?
        };
        let mut deleted = Vec::new();
        let mut kept_pinned = 0;
        let mut kept_unexpired = 0;
        for (id, expires_at, pinned) in rows {
            if pinned {
                kept_pinned += 1;
                continue;
            }
            let expires = DateTime::parse_from_rfc3339(&expires_at)
                .map(|value| value.with_timezone(&Utc))
                .unwrap_or(now);
            if expires > now {
                kept_unexpired += 1;
                continue;
            }
            transaction.execute("DELETE FROM evidence_copies WHERE id = ?1", params![id])?;
            transaction.execute(
                "INSERT INTO retention_log
                 (id, entity_type, entity_id, project_key, at, reason, referenced, outcome, detail)
                 VALUES (?1, 'evidence_copy', ?2, ?3, ?4, 'expires_at', 0, 'deleted', NULL)",
                params![
                    format!("ret_{}", random_id(8)),
                    id,
                    project_key,
                    now.to_rfc3339_opts(SecondsFormat::Millis, true),
                ],
            )?;
            deleted.push(id);
        }
        Ok(EvidenceGcReport {
            deleted,
            kept_pinned,
            kept_unexpired,
        })
    })
}

pub fn gc_all(
    store: &IntelligenceStore,
    project_key: &str,
    keep: u32,
    days: i64,
) -> Result<AuditGcReport> {
    Ok(AuditGcReport {
        snapshots: gc_snapshots(store, project_key, keep, days)?,
        evidence: gc_evidence_copies(store, project_key)?,
    })
}
