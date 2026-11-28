//! Phase 1G shared AuditContext for CLI, Desktop and Serve.
//!
//! All entry points resolve the same project root, task sources, scope and
//! trigger, then enter `AuditEngine` through `run_audit_context`. `auto` is an
//! index-refresh trigger and deliberately never creates a Snapshot.

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{
    audit::{AuditEngine, AuditOutcome, AuditScope, AuditTrigger},
    snapshot::{build_snapshot, insert_snapshot, SnapshotRecord, SnapshotTrigger},
};
use crate::{Error, IntelligenceProject, IntelligenceStore, ManifestLimits, Result};

pub const DEFAULT_TASK_SOURCES: [&str; 2] = ["TODO.md", "TODO.archive.md"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AuditContext {
    pub project_root: PathBuf,
    pub task_sources: Vec<PathBuf>,
    pub audit_scope: AuditScope,
    pub trigger: AuditTrigger,
}

impl AuditContext {
    pub fn for_root(root: impl Into<PathBuf>) -> Self {
        Self {
            project_root: root.into(),
            task_sources: DEFAULT_TASK_SOURCES.iter().map(PathBuf::from).collect(),
            audit_scope: AuditScope::Incremental,
            trigger: AuditTrigger::Manual,
        }
    }

    pub fn with_scope(mut self, scope: AuditScope) -> Self {
        self.audit_scope = scope;
        self
    }

    pub fn with_trigger(mut self, trigger: AuditTrigger) -> Self {
        self.trigger = trigger;
        self
    }

    pub fn with_task_sources(mut self, sources: Vec<PathBuf>) -> Self {
        self.task_sources = sources;
        self
    }

    fn resolved_root(&self) -> &Path {
        if self.project_root.is_file() {
            self.project_root.parent().unwrap_or(&self.project_root)
        } else {
            &self.project_root
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.task_sources.is_empty() {
            return Err(context_error("task_sources must not be empty"));
        }
        if self.trigger == AuditTrigger::Auto {
            return Err(context_error(
                "auto trigger only refreshes derived indexes and must not create a snapshot",
            ));
        }
        let root = self
            .resolved_root()
            .canonicalize()
            .map_err(|source| crate::error::io_error(self.resolved_root(), source))?;
        if !root.is_dir() {
            return Err(context_error("project_root is not a directory"));
        }
        for source in &self.task_sources {
            if source.is_absolute()
                || source
                    .components()
                    .any(|component| matches!(component, Component::ParentDir))
            {
                return Err(context_error(format!(
                    "task source must be project-relative: {}",
                    source.display()
                )));
            }
            if source.as_os_str().is_empty() {
                return Err(context_error("task source is empty"));
            }
        }
        Ok(())
    }

    fn snapshot_trigger(&self) -> Result<SnapshotTrigger> {
        match self.trigger {
            AuditTrigger::Manual => Ok(SnapshotTrigger::Manual),
            AuditTrigger::Session => Ok(SnapshotTrigger::Session),
            AuditTrigger::AuditRun => Ok(SnapshotTrigger::Audit),
            AuditTrigger::Auto => Err(context_error("auto trigger must not create a snapshot")),
        }
    }

    fn extra_paths(&self) -> Vec<PathBuf> {
        self.task_sources
            .iter()
            .filter(|path| {
                let relative = path.to_string_lossy();
                !DEFAULT_TASK_SOURCES.iter().any(|fixed| *fixed == relative)
            })
            .cloned()
            .collect()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AuditExecution {
    pub project: IntelligenceProject,
    pub snapshot: SnapshotRecord,
    pub outcome: AuditOutcome,
}

/// Shared orchestration used by `todo audit`, Desktop and Serve.
pub fn run_audit_context(
    store: &IntelligenceStore,
    context: &AuditContext,
) -> Result<AuditExecution> {
    context.validate()?;
    let root = context
        .resolved_root()
        .canonicalize()
        .map_err(|source| crate::error::io_error(context.resolved_root(), source))?;
    let project = IntelligenceProject::discover(&root)?;
    store.open()?;
    let draft = build_snapshot(
        &project,
        &root,
        context.snapshot_trigger()?,
        &context.extra_paths(),
        &ManifestLimits::default(),
    )?;
    let snapshot = insert_snapshot(store, &draft)?;
    let outcome = AuditEngine::builtin().run_with(
        store,
        &project,
        &root,
        &snapshot,
        context.audit_scope,
        context.trigger,
    )?;
    Ok(AuditExecution {
        project,
        snapshot,
        outcome,
    })
}

pub fn run_audit_at(
    store: &IntelligenceStore,
    root: impl Into<PathBuf>,
    scope: AuditScope,
    trigger: AuditTrigger,
) -> Result<AuditExecution> {
    let context = AuditContext::for_root(root)
        .with_scope(scope)
        .with_trigger(trigger);
    run_audit_context(store, &context)
}

fn context_error(message: impl Into<String>) -> Error {
    Error::InvalidConfiguration {
        path: PathBuf::from("audit_context"),
        message: message.into(),
    }
}
