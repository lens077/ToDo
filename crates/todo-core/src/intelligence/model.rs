//! Phase 1D Project Model core.
//!
//! The model is a validated provenance DAG: goals, decisions, modules,
//! components, dependencies, constraints, milestones, workstream views, and
//! risks. Approved goals/decisions may only come from users or project files;
//! derived facts can inform the graph but cannot silently approve intent.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

use chrono::{SecondsFormat, Utc};
use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::{sha256_hex, Error, IntelligenceStore, Result};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum NodeKind {
    Goal,
    Decision,
    Module,
    Component,
    Dependency,
    Constraint,
    Milestone,
    WorkstreamView,
    Risk,
}

impl NodeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Goal => "goal",
            Self::Decision => "decision",
            Self::Module => "module",
            Self::Component => "component",
            Self::Dependency => "dependency",
            Self::Constraint => "constraint",
            Self::Milestone => "milestone",
            Self::WorkstreamView => "workstream_view",
            Self::Risk => "risk",
        }
    }

    fn from_str(value: &str) -> Option<Self> {
        match value {
            "goal" => Some(Self::Goal),
            "decision" => Some(Self::Decision),
            "module" => Some(Self::Module),
            "component" => Some(Self::Component),
            "dependency" => Some(Self::Dependency),
            "constraint" => Some(Self::Constraint),
            "milestone" => Some(Self::Milestone),
            "workstream_view" => Some(Self::WorkstreamView),
            "risk" => Some(Self::Risk),
            _ => None,
        }
    }

    fn is_goal_or_decision(self) -> bool {
        matches!(self, Self::Goal | Self::Decision)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum NodeStatus {
    Proposed,
    Approved,
    Active,
    Realized,
    Deprecated,
    Unknown,
}

impl NodeStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Proposed => "proposed",
            Self::Approved => "approved",
            Self::Active => "active",
            Self::Realized => "realized",
            Self::Deprecated => "deprecated",
            Self::Unknown => "unknown",
        }
    }

    fn from_str(value: &str) -> Option<Self> {
        match value {
            "proposed" => Some(Self::Proposed),
            "approved" => Some(Self::Approved),
            "active" => Some(Self::Active),
            "realized" => Some(Self::Realized),
            "deprecated" => Some(Self::Deprecated),
            "unknown" => Some(Self::Unknown),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Authority {
    User,
    ProjectFile,
    Derived,
}

impl Authority {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::ProjectFile => "project_file",
            Self::Derived => "derived",
        }
    }

    fn from_str(value: &str) -> Option<Self> {
        match value {
            "user" => Some(Self::User),
            "project_file" => Some(Self::ProjectFile),
            "derived" => Some(Self::Derived),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ModelConfidence {
    Verified,
    Supported,
    Suspected,
    Inference,
}

impl ModelConfidence {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::Supported => "supported",
            Self::Suspected => "suspected",
            Self::Inference => "inference",
        }
    }

    fn from_str(value: &str) -> Option<Self> {
        match value {
            "verified" => Some(Self::Verified),
            "supported" => Some(Self::Supported),
            "suspected" => Some(Self::Suspected),
            "inference" => Some(Self::Inference),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EdgeKind {
    DependsOn,
    Implements,
    Motivates,
    Blocks,
    Contains,
    MapsTo,
    Supersedes,
}

impl EdgeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DependsOn => "depends_on",
            Self::Implements => "implements",
            Self::Motivates => "motivates",
            Self::Blocks => "blocks",
            Self::Contains => "contains",
            Self::MapsTo => "maps_to",
            Self::Supersedes => "supersedes",
        }
    }

    fn from_str(value: &str) -> Option<Self> {
        match value {
            "depends_on" => Some(Self::DependsOn),
            "implements" => Some(Self::Implements),
            "motivates" => Some(Self::Motivates),
            "blocks" => Some(Self::Blocks),
            "contains" => Some(Self::Contains),
            "maps_to" => Some(Self::MapsTo),
            "supersedes" => Some(Self::Supersedes),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SourceRef {
    pub kind: String,
    pub path: Option<String>,
    pub line: Option<u32>,
    pub commit: Option<String>,
    pub session_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModelNode {
    pub id: String,
    pub project_key: String,
    pub kind: NodeKind,
    pub title: String,
    pub summary: String,
    pub status: NodeStatus,
    pub authority: Authority,
    pub confidence: ModelConfidence,
    pub source_refs: Vec<SourceRef>,
    pub created_at: String,
    pub updated_at: String,
}

impl ModelNode {
    pub fn new(
        id: impl Into<String>,
        project_key: impl Into<String>,
        kind: NodeKind,
        title: impl Into<String>,
        status: NodeStatus,
        authority: Authority,
        confidence: ModelConfidence,
    ) -> Self {
        let now = now_iso();
        Self {
            id: id.into(),
            project_key: project_key.into(),
            kind,
            title: title.into(),
            summary: String::new(),
            status,
            authority,
            confidence,
            source_refs: Vec::new(),
            created_at: now.clone(),
            updated_at: now,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModelEdge {
    pub from_id: String,
    pub to_id: String,
    pub kind: EdgeKind,
    pub authority: Authority,
    pub confidence: ModelConfidence,
    pub source_refs: Vec<SourceRef>,
}

impl ModelEdge {
    pub fn new(
        from_id: impl Into<String>,
        to_id: impl Into<String>,
        kind: EdgeKind,
        authority: Authority,
        confidence: ModelConfidence,
    ) -> Self {
        Self {
            from_id: from_id.into(),
            to_id: to_id.into(),
            kind,
            authority,
            confidence,
            source_refs: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModelGraph {
    pub project_key: String,
    pub nodes: Vec<ModelNode>,
    pub edges: Vec<ModelEdge>,
}

impl ModelGraph {
    pub fn new(
        project_key: impl Into<String>,
        nodes: Vec<ModelNode>,
        edges: Vec<ModelEdge>,
    ) -> Result<Self> {
        let graph = Self {
            project_key: project_key.into(),
            nodes,
            edges,
        };
        graph.validate()?;
        Ok(graph)
    }

    pub fn validate(&self) -> Result<()> {
        if self.project_key.is_empty() {
            return Err(model_error("project_key", "model project key is empty"));
        }
        let mut ids = HashSet::new();
        for node in &self.nodes {
            if node.id.is_empty() {
                return Err(model_error("model_nodes", "model node id is empty"));
            }
            if node.project_key != self.project_key {
                return Err(model_error(
                    "model_nodes",
                    format!("node `{}` belongs to another project", node.id),
                ));
            }
            if !ids.insert(node.id.as_str()) {
                return Err(model_error(
                    "model_nodes",
                    format!("duplicate node id `{}`", node.id),
                ));
            }
            if node.kind.is_goal_or_decision()
                && node.status == NodeStatus::Approved
                && node.authority == Authority::Derived
            {
                return Err(model_error(
                    "model_nodes",
                    format!(
                        "approved {} `{}` cannot be derived",
                        node.kind.as_str(),
                        node.id
                    ),
                ));
            }
        }
        let mut adjacency: HashMap<&str, Vec<&str>> = HashMap::new();
        for edge in &self.edges {
            if edge.from_id == edge.to_id {
                return Err(model_error(
                    "model_edges",
                    format!("self edge `{}` -> `{}`", edge.from_id, edge.to_id),
                ));
            }
            if !ids.contains(edge.from_id.as_str()) || !ids.contains(edge.to_id.as_str()) {
                return Err(model_error(
                    "model_edges",
                    format!(
                        "edge references unknown node `{}` -> `{}`",
                        edge.from_id, edge.to_id
                    ),
                ));
            }
            adjacency
                .entry(edge.from_id.as_str())
                .or_default()
                .push(edge.to_id.as_str());
        }
        if has_cycle(&ids, &adjacency) {
            return Err(model_error("model_edges", "model graph contains a cycle"));
        }
        Ok(())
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

/// Replaces the current model for the project in one transaction. This keeps a
/// single current graph; historical model revisions are a later concern.
pub fn save_model(store: &IntelligenceStore, graph: &ModelGraph) -> Result<()> {
    graph.validate()?;
    store.transaction(|transaction| {
        transaction.execute(
            "DELETE FROM model_edges WHERE project_key = ?1",
            params![graph.project_key],
        )?;
        transaction.execute(
            "DELETE FROM model_nodes WHERE project_key = ?1",
            params![graph.project_key],
        )?;
        for node in &graph.nodes {
            transaction.execute(
                "INSERT INTO model_nodes
                 (id, project_key, kind, title, summary, status, authority, confidence,
                  source_refs, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    node.id,
                    node.project_key,
                    node.kind.as_str(),
                    node.title,
                    node.summary,
                    node.status.as_str(),
                    node.authority.as_str(),
                    node.confidence.as_str(),
                    serde_json::to_string(&node.source_refs).map_err(|source| {
                        Error::InvalidConfiguration {
                            path: PathBuf::from("model_nodes.source_refs"),
                            message: source.to_string(),
                        }
                    })?,
                    node.created_at,
                    node.updated_at,
                ],
            )?;
        }
        for edge in &graph.edges {
            transaction.execute(
                "INSERT INTO model_edges
                 (project_key, from_id, to_id, kind, authority, confidence, source_refs, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    graph.project_key,
                    edge.from_id,
                    edge.to_id,
                    edge.kind.as_str(),
                    edge.authority.as_str(),
                    edge.confidence.as_str(),
                    serde_json::to_string(&edge.source_refs).map_err(|source| {
                        Error::InvalidConfiguration {
                            path: PathBuf::from("model_edges.source_refs"),
                            message: source.to_string(),
                        }
                    })?,
                    now_iso(),
                ],
            )?;
        }
        Ok(())
    })
}

pub fn load_model(store: &IntelligenceStore, project_key: &str) -> Result<Option<ModelGraph>> {
    store.transaction(|transaction| {
        let mut statement = transaction.prepare(
            "SELECT id, project_key, kind, title, summary, status, authority, confidence,
                    source_refs, created_at, updated_at
             FROM model_nodes WHERE project_key = ?1 ORDER BY id",
        )?;
        let mapped = statement.query_map(params![project_key], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, String>(8)?,
                row.get::<_, String>(9)?,
                row.get::<_, String>(10)?,
            ))
        })?;
        let node_rows = mapped.collect::<std::result::Result<Vec<_>, _>>()?;
        if node_rows.is_empty() {
            return Ok(None);
        }
        let mut nodes = Vec::with_capacity(node_rows.len());
        for row in node_rows {
            let kind = NodeKind::from_str(&row.2)
                .ok_or_else(|| model_error("model_nodes.kind", format!("unknown `{}`", row.2)))?;
            let status = NodeStatus::from_str(&row.5)
                .ok_or_else(|| model_error("model_nodes.status", format!("unknown `{}`", row.5)))?;
            let authority = Authority::from_str(&row.6).ok_or_else(|| {
                model_error("model_nodes.authority", format!("unknown `{}`", row.6))
            })?;
            let confidence = ModelConfidence::from_str(&row.7).ok_or_else(|| {
                model_error("model_nodes.confidence", format!("unknown `{}`", row.7))
            })?;
            let source_refs =
                serde_json::from_str(&row.8).map_err(|source| Error::InvalidConfiguration {
                    path: PathBuf::from("model_nodes.source_refs"),
                    message: source.to_string(),
                })?;
            nodes.push(ModelNode {
                id: row.0,
                project_key: row.1,
                kind,
                title: row.3,
                summary: row.4,
                status,
                authority,
                confidence,
                source_refs,
                created_at: row.9,
                updated_at: row.10,
            });
        }
        let edges = {
            let mut statement = transaction.prepare(
                "SELECT from_id, to_id, kind, authority, confidence, source_refs
                 FROM model_edges WHERE project_key = ?1 ORDER BY from_id, to_id, kind",
            )?;
            let mapped = statement.query_map(params![project_key], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                ))
            })?;
            mapped.collect::<std::result::Result<Vec<_>, _>>()?
        };
        let mut parsed_edges = Vec::with_capacity(edges.len());
        for row in edges {
            let kind = EdgeKind::from_str(&row.2)
                .ok_or_else(|| model_error("model_edges.kind", format!("unknown `{}`", row.2)))?;
            let authority = Authority::from_str(&row.3).ok_or_else(|| {
                model_error("model_edges.authority", format!("unknown `{}`", row.3))
            })?;
            let confidence = ModelConfidence::from_str(&row.4).ok_or_else(|| {
                model_error("model_edges.confidence", format!("unknown `{}`", row.4))
            })?;
            let source_refs =
                serde_json::from_str(&row.5).map_err(|source| Error::InvalidConfiguration {
                    path: PathBuf::from("model_edges.source_refs"),
                    message: source.to_string(),
                })?;
            parsed_edges.push(ModelEdge {
                from_id: row.0,
                to_id: row.1,
                kind,
                authority,
                confidence,
                source_refs,
            });
        }
        let graph = ModelGraph {
            project_key: project_key.to_string(),
            nodes,
            edges: parsed_edges,
        };
        graph.validate()?;
        Ok(Some(graph))
    })
}

/// Stable ID helper for model nodes derived from a path/title. Callers should
/// prefer user-facing IDs, but a deterministic fallback prevents random churn.
pub fn model_node_id(kind: NodeKind, key: &str) -> String {
    let digest = sha256_hex(format!("{}|{}", kind.as_str(), key).as_bytes());
    format!("{}_{}", kind.as_str(), &digest[..12])
}

fn model_error(path: impl Into<String>, message: impl Into<String>) -> Error {
    Error::InvalidConfiguration {
        path: PathBuf::from(path.into()),
        message: message.into(),
    }
}

fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &str, kind: NodeKind, status: NodeStatus, authority: Authority) -> ModelNode {
        ModelNode::new(
            id,
            "p1",
            kind,
            id,
            status,
            authority,
            ModelConfidence::Supported,
        )
    }

    #[test]
    fn rejects_derived_approved_goals_and_cycles() {
        let goal = node(
            "goal1",
            NodeKind::Goal,
            NodeStatus::Approved,
            Authority::Derived,
        );
        assert!(ModelGraph::new("p1", vec![goal], Vec::new()).is_err());

        let a = node(
            "a",
            NodeKind::Module,
            NodeStatus::Unknown,
            Authority::Derived,
        );
        let b = node(
            "b",
            NodeKind::Module,
            NodeStatus::Unknown,
            Authority::Derived,
        );
        let edges = vec![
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
        ];
        assert!(ModelGraph::new("p1", vec![a, b], edges).is_err());
    }

    #[test]
    fn accepts_valid_dag_and_has_stable_node_ids() {
        let goal = node(
            "goal1",
            NodeKind::Goal,
            NodeStatus::Approved,
            Authority::User,
        );
        let module = node(
            "module1",
            NodeKind::Module,
            NodeStatus::Unknown,
            Authority::Derived,
        );
        let edge = ModelEdge::new(
            "goal1",
            "module1",
            EdgeKind::Motivates,
            Authority::User,
            ModelConfidence::Supported,
        );
        let graph = ModelGraph::new("p1", vec![goal, module], vec![edge]).unwrap();
        graph.validate().unwrap();
        assert_eq!(
            model_node_id(NodeKind::Module, "crates/a"),
            model_node_id(NodeKind::Module, "crates/a")
        );
        assert_ne!(
            model_node_id(NodeKind::Module, "a"),
            model_node_id(NodeKind::Module, "b")
        );
    }
}
