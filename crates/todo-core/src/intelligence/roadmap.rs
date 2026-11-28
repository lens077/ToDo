//! Phase 1E Roadmap & Workstream Mapping core.
//!
//! `.virgo/roadmap.yaml` is user-owned intent. This module only reads it and
//! validates it; it never creates or overwrites the file. Proposals are derived
//! records and never become approved intent without an explicit later write.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use chrono::{SecondsFormat, Utc};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::{Error, IntelligenceStore, Result};

pub const ROADMAP_PATH: &str = ".virgo/roadmap.yaml";
pub const ROADMAP_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum WorkstreamStatus {
    Proposed,
    Active,
    Paused,
    Done,
    Unknown,
}

impl WorkstreamStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Proposed => "proposed",
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Done => "done",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum MilestoneStatus {
    Proposed,
    Approved,
    Done,
    Unknown,
}

impl MilestoneStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Proposed => "proposed",
            Self::Approved => "approved",
            Self::Done => "done",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ModuleState {
    Planned,
    Active,
    Done,
    Deprecated,
    Unknown,
}

impl ModuleState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Active => "active",
            Self::Done => "done",
            Self::Deprecated => "deprecated",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Milestone {
    pub id: String,
    pub title: String,
    pub status: MilestoneStatus,
    #[serde(default)]
    pub acceptance_criteria: Vec<String>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub scope: Vec<String>,
    pub source: Option<String>,
    #[serde(default)]
    pub evidence_refs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Workstream {
    pub id: String,
    pub title: String,
    pub status: WorkstreamStatus,
    pub goal_id: Option<String>,
    #[serde(default)]
    pub milestones: Vec<Milestone>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TodoMapping {
    pub source_path: String,
    pub task_id: String,
    pub workstream_id: String,
    pub milestone_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ModuleEvolution {
    pub module_id: String,
    pub workstream_id: String,
    pub state: ModuleState,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Roadmap {
    pub schema_version: u32,
    pub workstreams: Vec<Workstream>,
    #[serde(default)]
    pub todo_mappings: Vec<TodoMapping>,
    #[serde(default)]
    pub module_evolution: Vec<ModuleEvolution>,
}

impl Roadmap {
    pub fn validate(&self) -> Result<()> {
        if self.schema_version != ROADMAP_SCHEMA_VERSION {
            return Err(roadmap_error(
                ROADMAP_PATH,
                format!("unsupported roadmap schema_version {}", self.schema_version),
            ));
        }
        let mut workstreams = HashMap::new();
        for workstream in &self.workstreams {
            if workstream.id.is_empty() {
                return Err(roadmap_error(ROADMAP_PATH, "workstream id is empty"));
            }
            if workstreams
                .insert(workstream.id.as_str(), workstream)
                .is_some()
            {
                return Err(roadmap_error(
                    ROADMAP_PATH,
                    format!("duplicate workstream id `{}`", workstream.id),
                ));
            }
        }

        let mut milestones = HashMap::new();
        for workstream in &self.workstreams {
            for milestone in &workstream.milestones {
                if milestone.id.is_empty() {
                    return Err(roadmap_error(ROADMAP_PATH, "milestone id is empty"));
                }
                if milestones
                    .insert(milestone.id.as_str(), workstream.id.as_str())
                    .is_some()
                {
                    return Err(roadmap_error(
                        ROADMAP_PATH,
                        format!("duplicate milestone id `{}`", milestone.id),
                    ));
                }
                if milestone.status == MilestoneStatus::Done && milestone.evidence_refs.is_empty() {
                    return Err(roadmap_error(
                        ROADMAP_PATH,
                        format!(
                            "done milestone `{}` has no verifiable evidence_refs",
                            milestone.id
                        ),
                    ));
                }
            }
        }

        // depends_on must reference a known milestone and remain a DAG.
        let mut adjacency: HashMap<&str, Vec<&str>> = HashMap::new();
        for workstream in &self.workstreams {
            for milestone in &workstream.milestones {
                for dependency in &milestone.depends_on {
                    if !milestones.contains_key(dependency.as_str()) {
                        return Err(roadmap_error(
                            ROADMAP_PATH,
                            format!(
                                "milestone `{}` depends on unknown milestone `{}`",
                                milestone.id, dependency
                            ),
                        ));
                    }
                    adjacency
                        .entry(milestone.id.as_str())
                        .or_default()
                        .push(dependency.as_str());
                }
            }
        }
        let milestone_ids: HashSet<&str> = milestones.keys().copied().collect();
        if has_cycle(&milestone_ids, &adjacency) {
            return Err(roadmap_error(
                ROADMAP_PATH,
                "milestone depends_on graph contains a cycle",
            ));
        }

        let mut mappings = HashSet::new();
        for mapping in &self.todo_mappings {
            if mapping.source_path.is_empty() || mapping.task_id.is_empty() {
                return Err(roadmap_error(
                    ROADMAP_PATH,
                    "todo mapping lacks source_path or task_id",
                ));
            }
            if !workstreams.contains_key(mapping.workstream_id.as_str()) {
                return Err(roadmap_error(
                    ROADMAP_PATH,
                    format!(
                        "todo mapping references unknown workstream `{}`",
                        mapping.workstream_id
                    ),
                ));
            }
            if let Some(milestone_id) = &mapping.milestone_id {
                let owner = milestones.get(milestone_id.as_str()).ok_or_else(|| {
                    roadmap_error(
                        ROADMAP_PATH,
                        format!("todo mapping references unknown milestone `{milestone_id}`"),
                    )
                })?;
                if owner != &mapping.workstream_id.as_str() {
                    return Err(roadmap_error(
                        ROADMAP_PATH,
                        format!("milestone `{milestone_id}` belongs to another workstream"),
                    ));
                }
            }
            if !mappings.insert((mapping.source_path.as_str(), mapping.task_id.as_str())) {
                return Err(roadmap_error(
                    ROADMAP_PATH,
                    format!(
                        "duplicate todo mapping for `{}` / `{}`",
                        mapping.source_path, mapping.task_id
                    ),
                ));
            }
        }

        let mut modules = HashSet::new();
        for module in &self.module_evolution {
            if module.module_id.is_empty() {
                return Err(roadmap_error(
                    ROADMAP_PATH,
                    "module evolution lacks module_id",
                ));
            }
            if !workstreams.contains_key(module.workstream_id.as_str()) {
                return Err(roadmap_error(
                    ROADMAP_PATH,
                    format!(
                        "module `{}` references unknown workstream `{}`",
                        module.module_id, module.workstream_id
                    ),
                ));
            }
            if !modules.insert(module.module_id.as_str()) {
                return Err(roadmap_error(
                    ROADMAP_PATH,
                    format!("duplicate module evolution for `{}`", module.module_id),
                ));
            }
        }
        Ok(())
    }

    pub fn milestone_owner(&self, milestone_id: &str) -> Option<&str> {
        self.workstreams
            .iter()
            .find(|workstream| {
                workstream
                    .milestones
                    .iter()
                    .any(|milestone| milestone.id == milestone_id)
            })
            .map(|workstream| workstream.id.as_str())
    }
}

fn has_cycle<'a>(ids: &HashSet<&'a str>, adjacency: &HashMap<&'a str, Vec<&'a str>>) -> bool {
    let mut indegree: HashMap<&str, usize> = ids.iter().map(|id| (*id, 0)).collect();
    for targets in adjacency.values() {
        for target in targets {
            if let Some(value) = indegree.get_mut(target) {
                *value += 1;
            }
        }
    }
    let mut queue: Vec<&str> = indegree
        .iter()
        .filter(|(_, degree)| **degree == 0)
        .map(|(id, _)| *id)
        .collect();
    let mut visited = 0usize;
    while let Some(id) = queue.pop() {
        visited += 1;
        if let Some(targets) = adjacency.get(id) {
            for target in targets {
                if let Some(degree) = indegree.get_mut(target) {
                    *degree = degree.saturating_sub(1);
                    if *degree == 0 {
                        queue.push(target);
                    }
                }
            }
        }
    }
    visited != ids.len()
}

pub fn load_roadmap(root: &Path) -> Result<Option<Roadmap>> {
    let path = root.join(ROADMAP_PATH);
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path).map_err(|source| Error::InvalidConfiguration {
        path: path.clone(),
        message: source.to_string(),
    })?;
    let roadmap: Roadmap =
        serde_yaml::from_str(&text).map_err(|source| Error::InvalidConfiguration {
            path: path.clone(),
            message: source.to_string(),
        })?;
    roadmap.validate()?;
    Ok(Some(roadmap))
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ProposalStatus {
    Proposed,
    Approved,
    Rejected,
}

impl ProposalStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Proposed => "proposed",
            Self::Approved => "approved",
            Self::Rejected => "rejected",
        }
    }

    fn from_str(value: &str) -> Option<Self> {
        match value {
            "proposed" => Some(Self::Proposed),
            "approved" => Some(Self::Approved),
            "rejected" => Some(Self::Rejected),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RoadmapProposal {
    pub id: String,
    pub project_key: String,
    pub goal_id: Option<String>,
    pub workstream_id: Option<String>,
    pub milestone_id: Option<String>,
    pub source_path: Option<String>,
    pub task_id: Option<String>,
    pub rationale: String,
    pub evidence_refs: Vec<String>,
    pub impact_modules: Vec<String>,
    pub risks: Vec<String>,
    pub priority: i64,
    pub status: ProposalStatus,
    pub created_at: String,
    pub updated_at: String,
}

impl RoadmapProposal {
    pub fn new(project_key: impl Into<String>, rationale: impl Into<String>) -> Self {
        let now = now_iso();
        Self {
            id: format!("rp_{}", random_id(8)),
            project_key: project_key.into(),
            goal_id: None,
            workstream_id: None,
            milestone_id: None,
            source_path: None,
            task_id: None,
            rationale: rationale.into(),
            evidence_refs: Vec::new(),
            impact_modules: Vec::new(),
            risks: Vec::new(),
            priority: 0,
            status: ProposalStatus::Proposed,
            created_at: now.clone(),
            updated_at: now,
        }
    }

    pub fn for_todo_mapping(
        project_key: impl Into<String>,
        source_path: impl Into<String>,
        task_id: impl Into<String>,
        rationale: impl Into<String>,
    ) -> Self {
        let mut proposal = Self::new(project_key, rationale);
        proposal.source_path = Some(source_path.into());
        proposal.task_id = Some(task_id.into());
        proposal
    }
}

pub fn create_proposal(store: &IntelligenceStore, proposal: &RoadmapProposal) -> Result<()> {
    validate_proposal(proposal)?;
    store.transaction(|transaction| {
        transaction.execute(
            "INSERT INTO roadmap_proposals
             (id, project_key, goal_id, workstream_id, milestone_id, source_path, task_id,
              rationale, evidence_refs, impact_modules, risks, priority, status,
              created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?14)",
            params![
                proposal.id,
                proposal.project_key,
                proposal.goal_id,
                proposal.workstream_id,
                proposal.milestone_id,
                proposal.source_path,
                proposal.task_id,
                proposal.rationale,
                serde_json::to_string(&proposal.evidence_refs).map_err(|source| {
                    Error::InvalidConfiguration {
                        path: PathBuf::from("roadmap_proposals.evidence_refs"),
                        message: source.to_string(),
                    }
                })?,
                serde_json::to_string(&proposal.impact_modules).map_err(|source| {
                    Error::InvalidConfiguration {
                        path: PathBuf::from("roadmap_proposals.impact_modules"),
                        message: source.to_string(),
                    }
                })?,
                serde_json::to_string(&proposal.risks).map_err(|source| {
                    Error::InvalidConfiguration {
                        path: PathBuf::from("roadmap_proposals.risks"),
                        message: source.to_string(),
                    }
                })?,
                proposal.priority,
                proposal.status.as_str(),
                proposal.created_at,
            ],
        )?;
        Ok(())
    })
}

pub fn list_proposals(
    store: &IntelligenceStore,
    project_key: &str,
    status: Option<ProposalStatus>,
) -> Result<Vec<RoadmapProposal>> {
    store.transaction(|transaction| {
        let mut statement = transaction.prepare(
            "SELECT id, project_key, goal_id, workstream_id, milestone_id, source_path, task_id,
                    rationale, evidence_refs, impact_modules, risks, priority, status,
                    created_at, updated_at
             FROM roadmap_proposals
             WHERE project_key = ?1 AND (?2 IS NULL OR status = ?2)
             ORDER BY priority DESC, created_at DESC, id",
        )?;
        let mapped = statement.query_map(
            params![project_key, status.map(ProposalStatus::as_str)],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, String>(10)?,
                    row.get::<_, i64>(11)?,
                    row.get::<_, String>(12)?,
                    row.get::<_, String>(13)?,
                    row.get::<_, String>(14)?,
                ))
            },
        )?;
        let rows = mapped.collect::<std::result::Result<Vec<_>, _>>()?;
        let mut proposals = Vec::with_capacity(rows.len());
        for row in rows {
            let status = ProposalStatus::from_str(&row.12).ok_or_else(|| {
                roadmap_error("roadmap_proposals.status", format!("unknown `{}`", row.12))
            })?;
            proposals.push(RoadmapProposal {
                id: row.0,
                project_key: row.1,
                goal_id: row.2,
                workstream_id: row.3,
                milestone_id: row.4,
                source_path: row.5,
                task_id: row.6,
                rationale: row.7,
                evidence_refs: serde_json::from_str(&row.8).map_err(|source| {
                    Error::InvalidConfiguration {
                        path: PathBuf::from("roadmap_proposals.evidence_refs"),
                        message: source.to_string(),
                    }
                })?,
                impact_modules: serde_json::from_str(&row.9).map_err(|source| {
                    Error::InvalidConfiguration {
                        path: PathBuf::from("roadmap_proposals.impact_modules"),
                        message: source.to_string(),
                    }
                })?,
                risks: serde_json::from_str(&row.10).map_err(|source| {
                    Error::InvalidConfiguration {
                        path: PathBuf::from("roadmap_proposals.risks"),
                        message: source.to_string(),
                    }
                })?,
                priority: row.11,
                status,
                created_at: row.13,
                updated_at: row.14,
            });
        }
        Ok(proposals)
    })
}

pub fn set_proposal_status(
    store: &IntelligenceStore,
    proposal_id: &str,
    status: ProposalStatus,
) -> Result<()> {
    store.transaction(|transaction| {
        let current = transaction
            .query_row(
                "SELECT status FROM roadmap_proposals WHERE id = ?1",
                params![proposal_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .ok_or_else(|| {
                roadmap_error(
                    "roadmap_proposals",
                    format!("unknown proposal `{proposal_id}`"),
                )
            })?;
        let current = ProposalStatus::from_str(&current)
            .ok_or_else(|| roadmap_error("roadmap_proposals.status", "unknown stored status"))?;
        match (current, status) {
            (ProposalStatus::Proposed, ProposalStatus::Approved)
            | (ProposalStatus::Proposed, ProposalStatus::Rejected) => {}
            (same, target) if same == target => return Ok(()),
            _ => {
                return Err(roadmap_error(
                    "roadmap_proposals.status",
                    "approved/rejected proposals are terminal",
                ))
            }
        }
        transaction.execute(
            "UPDATE roadmap_proposals SET status = ?1, updated_at = ?2 WHERE id = ?3",
            params![status.as_str(), now_iso(), proposal_id],
        )?;
        Ok(())
    })
}

fn validate_proposal(proposal: &RoadmapProposal) -> Result<()> {
    if proposal.project_key.is_empty() || proposal.rationale.is_empty() {
        return Err(roadmap_error(
            "roadmap_proposals",
            "project_key and rationale are required",
        ));
    }
    if proposal.status != ProposalStatus::Proposed {
        return Err(roadmap_error(
            "roadmap_proposals",
            "new proposals must start as proposed",
        ));
    }
    if proposal.source_path.is_some() != proposal.task_id.is_some() {
        return Err(roadmap_error(
            "roadmap_proposals",
            "source_path and task_id must be supplied together",
        ));
    }
    Ok(())
}

fn roadmap_error(path: impl Into<String>, message: impl Into<String>) -> Error {
    Error::InvalidConfiguration {
        path: PathBuf::from(path.into()),
        message: message.into(),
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

    fn parse(yaml: &str) -> Roadmap {
        serde_yaml::from_str(yaml).unwrap()
    }

    #[test]
    fn accepts_zero_workstreams_and_rejects_bad_milestones() {
        let empty = parse("schema_version: 1\nworkstreams: []\n");
        empty.validate().unwrap();

        let cycle = parse(
            "schema_version: 1\nworkstreams:\n  - id: w\n    title: W\n    status: active\n    milestones:\n      - id: a\n        title: A\n        status: proposed\n        depends_on: [b]\n      - id: b\n        title: B\n        status: proposed\n        depends_on: [a]\n",
        );
        assert!(cycle.validate().is_err());

        let done_without_evidence = parse(
            "schema_version: 1\nworkstreams:\n  - id: w\n    title: W\n    status: active\n    milestones:\n      - id: a\n        title: A\n        status: done\n        evidence_refs: []\n",
        );
        assert!(done_without_evidence.validate().is_err());

        let bad_mapping = parse(
            "schema_version: 1\nworkstreams: []\ntodo_mappings:\n  - source_path: TODO.md\n    task_id: t1001\n    workstream_id: missing\n",
        );
        assert!(bad_mapping.validate().is_err());
    }

    #[test]
    fn accepts_multiple_workstreams_and_mapping_owner() {
        let roadmap = parse(
            "schema_version: 1\nworkstreams:\n  - id: w1\n    title: W1\n    status: active\n    milestones:\n      - id: m1\n        title: M1\n        status: approved\n  - id: w2\n    title: W2\n    status: paused\ntodo_mappings:\n  - source_path: TODO.md\n    task_id: t1001\n    workstream_id: w1\n    milestone_id: m1\n",
        );
        roadmap.validate().unwrap();
        assert_eq!(roadmap.milestone_owner("m1"), Some("w1"));
        assert_eq!(roadmap.workstreams.len(), 2);
    }

    #[test]
    fn proposal_starts_proposed_and_terminal_transitions_are_guarded() {
        let mut proposal = RoadmapProposal::new("p1", "why");
        assert_eq!(proposal.status, ProposalStatus::Proposed);
        proposal.status = ProposalStatus::Approved;
        assert!(validate_proposal(&proposal).is_err());
    }
}
