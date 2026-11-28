//! Phase 1A independent Intelligence store.
//!
//! One SQLite database per machine at `~/.todo/intelligence/intelligence.sqlite`.
//! It exists beside `workspace.sqlite`, never inside it. The schema is created
//! additively; a newer schema refuses to open rather than silently degrading.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use chrono::{SecondsFormat, Utc};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::Serialize;

use crate::{error::io_error, Error, Result, WorkspaceStore};

pub const INTELLIGENCE_DB_FILE: &str = "intelligence.sqlite";
pub const INTELLIGENCE_SCHEMA_VERSION: i64 = 3;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct IntelligenceProject {
    pub project_key: String,
    pub canonical_path: String,
    pub contract_project_id: Option<String>,
    pub name: String,
    pub orphaned_at: Option<String>,
}

impl IntelligenceProject {
    /// Discovers a stable project identity from a project root without a
    /// workspace registry. A contract project id wins so moving the checkout
    /// keeps history; otherwise a local path hash is used.
    pub fn discover(root: &Path) -> Result<Self> {
        let root = if root.is_file() {
            root.parent().unwrap_or(root)
        } else {
            root
        };
        let canonical = root
            .canonicalize()
            .map_err(|source| crate::error::io_error(root, source))?;
        let contract = crate::load_contract(&canonical).ok().flatten();
        let contract_project_id = contract.as_ref().map(|(_, value)| value.project.id.clone());
        let name = contract
            .as_ref()
            .map(|(_, value)| value.project.name.clone())
            .or_else(|| {
                canonical
                    .file_name()
                    .map(|value| value.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| "project".into());
        let project_key = contract_project_id.clone().unwrap_or_else(|| {
            let digest = crate::sha256_hex(canonical.to_string_lossy().as_bytes());
            format!("local_{}", &digest[..24])
        });
        Ok(Self {
            project_key,
            canonical_path: canonical.to_string_lossy().into_owned(),
            contract_project_id,
            name,
            orphaned_at: None,
        })
    }
}

#[derive(Debug, Clone)]
pub struct IntelligenceStore {
    root: PathBuf,
}

impl IntelligenceStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn global() -> Result<Self> {
        if let Some(root) = std::env::var_os("TODO_INTELLIGENCE_ROOT") {
            return Ok(Self::new(root));
        }
        let home = dirs::home_dir().ok_or(Error::HomeDirectoryUnavailable)?;
        Ok(Self::new(home.join(".todo").join("intelligence")))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn path(&self) -> PathBuf {
        self.root.join(INTELLIGENCE_DB_FILE)
    }

    pub fn open(&self) -> Result<()> {
        let _ = self.connect()?;
        Ok(())
    }

    fn connect(&self) -> Result<Connection> {
        fs::create_dir_all(&self.root).map_err(|source| io_error(&self.root, source))?;
        let path = self.path();
        let connection = Connection::open(&path)?;
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;")?;
        migrate(&connection, &path)?;
        Ok(connection)
    }

    /// Runs a closure inside a single transaction. Returning an error rolls
    /// back; returning `Ok` commits. No partial writes remain on failure.
    pub fn transaction<T>(&self, f: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T> {
        let mut connection = self.connect()?;
        let transaction = connection.transaction()?;
        let value = f(&transaction)?;
        transaction.commit()?;
        Ok(value)
    }

    /// Mirrors the local registry into `projects`. Registry remains the
    /// authority; this table is a join key for historical rows. Projects that
    /// disappear from the registry are marked orphaned, never deleted.
    pub fn sync_projects(&self, workspace: &WorkspaceStore) -> Result<usize> {
        let projects = workspace.list_projects()?;
        let now = now_iso();
        self.transaction(|transaction| {
            let mut seen = Vec::with_capacity(projects.len());
            for project in &projects {
                let contract_id = if Path::new(&project.root_path).is_dir() {
                    crate::load_contract(Path::new(&project.root_path))
                        .ok()
                        .flatten()
                        .map(|(_, contract)| contract.project.id)
                } else {
                    None
                };
                transaction.execute(
                    "INSERT INTO projects
                     (project_key, canonical_path, contract_project_id, name, created_at, last_seen_at, orphaned_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?5, NULL)
                     ON CONFLICT(project_key) DO UPDATE SET
                       canonical_path = excluded.canonical_path,
                       contract_project_id = excluded.contract_project_id,
                       name = excluded.name,
                       last_seen_at = excluded.last_seen_at,
                       orphaned_at = NULL",
                    params![
                        project.id,
                        project.root_path,
                        contract_id,
                        project.name,
                        now,
                    ],
                )?;
                seen.push(project.id.clone());
            }

            let rows = {
                let mut statement =
                    transaction.prepare("SELECT project_key, orphaned_at FROM projects")?;
                let mapped = statement.query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
                })?;
                mapped.collect::<std::result::Result<Vec<_>, _>>()?
            };
            for (key, orphaned_at) in rows {
                if !seen.contains(&key) && orphaned_at.is_none() {
                    transaction.execute(
                        "UPDATE projects SET orphaned_at = ?1 WHERE project_key = ?2",
                        params![now, key],
                    )?;
                }
            }
            Ok(projects.len())
        })
    }

    pub fn list_projects(&self) -> Result<Vec<IntelligenceProject>> {
        let connection = self.connect()?;
        let mut statement = connection.prepare(
            "SELECT project_key, canonical_path, contract_project_id, name, orphaned_at
             FROM projects ORDER BY created_at",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(IntelligenceProject {
                project_key: row.get(0)?,
                canonical_path: row.get(1)?,
                contract_project_id: row.get(2)?,
                name: row.get(3)?,
                orphaned_at: row.get(4)?,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Into::into)
    }

    pub fn project(&self, project_key: &str) -> Result<Option<IntelligenceProject>> {
        let connection = self.connect()?;
        let project = connection
            .query_row(
                "SELECT project_key, canonical_path, contract_project_id, name, orphaned_at
                 FROM projects WHERE project_key = ?1",
                params![project_key],
                |row| {
                    Ok(IntelligenceProject {
                        project_key: row.get(0)?,
                        canonical_path: row.get(1)?,
                        contract_project_id: row.get(2)?,
                        name: row.get(3)?,
                        orphaned_at: row.get(4)?,
                    })
                },
            )
            .optional()?;
        Ok(project)
    }
}

fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn migrate(connection: &Connection, path: &Path) -> Result<()> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS meta (
           key TEXT PRIMARY KEY,
           value TEXT NOT NULL
         );",
    )?;
    let stored: Option<String> = connection
        .query_row(
            "SELECT value FROM meta WHERE key = 'schema_version'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    let stored = match stored {
        Some(value) => value
            .parse::<i64>()
            .map_err(|_| Error::InvalidConfiguration {
                path: path.to_path_buf(),
                message: "meta.schema_version is not an integer".into(),
            })?,
        None => 0,
    };
    if stored > INTELLIGENCE_SCHEMA_VERSION {
        return Err(Error::IntelligenceSchema {
            path: path.to_path_buf(),
            stored,
            current: INTELLIGENCE_SCHEMA_VERSION,
        });
    }

    connection.execute_batch(SCHEMA)?;
    if stored != INTELLIGENCE_SCHEMA_VERSION {
        connection.execute(
            "INSERT INTO meta (key, value) VALUES ('schema_version', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![INTELLIGENCE_SCHEMA_VERSION.to_string()],
        )?;
    }
    Ok(())
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS projects (
  project_key TEXT PRIMARY KEY,
  canonical_path TEXT NOT NULL,
  contract_project_id TEXT,
  name TEXT NOT NULL DEFAULT '',
  created_at TEXT NOT NULL,
  last_seen_at TEXT NOT NULL,
  orphaned_at TEXT
);

CREATE TABLE IF NOT EXISTS snapshots (
  id TEXT PRIMARY KEY,
  project_key TEXT NOT NULL,
  canonical_path TEXT,
  contract_project_id TEXT,
  captured_at TEXT NOT NULL,
  trigger TEXT NOT NULL CHECK(trigger IN ('manual','session','audit')),
  head TEXT,
  worktree_clean INTEGER CHECK(worktree_clean IN (0, 1) OR worktree_clean IS NULL),
  dirty_paths TEXT NOT NULL DEFAULT '[]',
  input_manifest_digest TEXT,
  content_digest TEXT,
  scan_state TEXT NOT NULL CHECK(scan_state IN ('complete','partial','failed')),
  state_reasons TEXT NOT NULL DEFAULT '[]',
  schema_version INTEGER NOT NULL,
  dedup_key TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS snapshots_dedup
  ON snapshots(dedup_key) WHERE dedup_key IS NOT NULL;

CREATE TABLE IF NOT EXISTS snapshot_inputs (
  snapshot_id TEXT NOT NULL REFERENCES snapshots(id) ON DELETE CASCADE,
  path_rel TEXT NOT NULL,
  exists_flag INTEGER NOT NULL CHECK(exists_flag IN (0, 1)),
  kind TEXT NOT NULL,
  sha256 TEXT,
  size_bytes INTEGER,
  blob_oid TEXT,
  excluded INTEGER NOT NULL DEFAULT 0 CHECK(excluded IN (0, 1)),
  read_ok INTEGER NOT NULL DEFAULT 0 CHECK(read_ok IN (0, 1)),
  denied INTEGER NOT NULL DEFAULT 0 CHECK(denied IN (0, 1)),
  reason TEXT,
  PRIMARY KEY(snapshot_id, path_rel)
);

CREATE TABLE IF NOT EXISTS ruleset_snapshots (
  id TEXT PRIMARY KEY,
  digest TEXT NOT NULL UNIQUE,
  rules_json TEXT NOT NULL,
  manifest_version INTEGER NOT NULL,
  contract_schema_version INTEGER,
  acceptance_schema_version INTEGER,
  tool_version TEXT NOT NULL,
  created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS audit_runs (
  id TEXT PRIMARY KEY,
  project_key TEXT NOT NULL,
  snapshot_id TEXT NOT NULL REFERENCES snapshots(id) ON DELETE RESTRICT,
  ruleset_snapshot_id TEXT NOT NULL REFERENCES ruleset_snapshots(id) ON DELETE RESTRICT,
  ruleset_digest TEXT NOT NULL DEFAULT '',
  head TEXT,
  worktree_clean INTEGER CHECK(worktree_clean IN (0, 1) OR worktree_clean IS NULL),
  dirty_paths TEXT NOT NULL DEFAULT '[]',
  scope TEXT NOT NULL DEFAULT 'full',
  trigger TEXT NOT NULL DEFAULT 'audit',
  started_at TEXT NOT NULL,
  finished_at TEXT,
  exit_code INTEGER CHECK(exit_code IN (0, 6, 7) OR exit_code IS NULL),
  state TEXT NOT NULL CHECK(state IN ('success','partial','failed')),
  partial_reasons TEXT NOT NULL DEFAULT '[]',
  tool_version TEXT NOT NULL DEFAULT '',
  input_manifest_digest TEXT,
  report_json TEXT,
  findings_count INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS audit_runs_project ON audit_runs(project_key, started_at);

CREATE TABLE IF NOT EXISTS audit_rule_states (
  audit_run_id TEXT NOT NULL REFERENCES audit_runs(id) ON DELETE CASCADE,
  rule_id TEXT NOT NULL,
  rule_version INTEGER NOT NULL DEFAULT 0,
  execution_state TEXT NOT NULL CHECK(execution_state IN ('executed','skipped','errored','partial')),
  complete INTEGER NOT NULL DEFAULT 0 CHECK(complete IN (0, 1)),
  skip_reason TEXT,
  error TEXT,
  finding_count INTEGER NOT NULL DEFAULT 0,
  reads_ok INTEGER NOT NULL DEFAULT 0 CHECK(reads_ok IN (0, 1)),
  truncated INTEGER NOT NULL DEFAULT 0 CHECK(truncated IN (0, 1)),
  dependency_skipped INTEGER NOT NULL DEFAULT 0 CHECK(dependency_skipped IN (0, 1)),
  started_at TEXT,
  finished_at TEXT,
  PRIMARY KEY(audit_run_id, rule_id)
);

CREATE TABLE IF NOT EXISTS findings (
  id TEXT PRIMARY KEY,
  project_key TEXT NOT NULL,
  audit_run_id TEXT NOT NULL REFERENCES audit_runs(id) ON DELETE RESTRICT,
  snapshot_id TEXT NOT NULL REFERENCES snapshots(id) ON DELETE RESTRICT,
  rule_id TEXT NOT NULL,
  rule_version INTEGER NOT NULL DEFAULT 0,
  sub_rule_id TEXT,
  severity TEXT NOT NULL CHECK(severity IN ('error','warning','info')),
  message TEXT NOT NULL,
  subject_kind TEXT NOT NULL,
  subject_id TEXT NOT NULL,
  path_rel TEXT,
  line_start INTEGER,
  line_end INTEGER,
  status TEXT NOT NULL CHECK(status IN ('active','stale','superseded','resolved')),
  suppressed_at TEXT,
  suppressed_actor TEXT,
  suppressed_reason TEXT,
  supersedes_id TEXT,
  superseded_by_id TEXT,
  resolved_by_run_id TEXT,
  resolved_evidence_id TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS findings_project_status ON findings(project_key, status);

CREATE TABLE IF NOT EXISTS finding_events (
  id TEXT PRIMARY KEY,
  finding_id TEXT NOT NULL REFERENCES findings(id) ON DELETE CASCADE,
  event_type TEXT NOT NULL CHECK(event_type IN ('created','activated','staled','superseded','resolved','suppressed','unsuppressed')),
  from_status TEXT,
  to_status TEXT,
  reason TEXT,
  actor TEXT,
  at TEXT NOT NULL,
  evidence_id TEXT,
  audit_run_id TEXT
);

CREATE TABLE IF NOT EXISTS evidence (
  id TEXT PRIMARY KEY,
  finding_id TEXT NOT NULL REFERENCES findings(id) ON DELETE RESTRICT,
  project_key TEXT NOT NULL,
  snapshot_id TEXT NOT NULL REFERENCES snapshots(id) ON DELETE RESTRICT,
  audit_run_id TEXT NOT NULL REFERENCES audit_runs(id) ON DELETE RESTRICT,
  path_rel TEXT,
  line_start INTEGER,
  line_end INTEGER,
  quote TEXT,
  quote_sha256 TEXT,
  file_sha256 TEXT,
  blob_oid TEXT,
  blob_size INTEGER,
  source_type TEXT NOT NULL,
  level TEXT NOT NULL CHECK(level IN ('verified','supported','suspected','inference','rejected')),
  validation TEXT NOT NULL CHECK(validation IN ('verified','rejected','unverifiable')),
  created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS evidence_copies (
  id TEXT PRIMARY KEY,
  evidence_id TEXT NOT NULL REFERENCES evidence(id) ON DELETE RESTRICT,
  path_rel TEXT NOT NULL,
  sha256 TEXT NOT NULL,
  size_bytes INTEGER NOT NULL,
  content TEXT,
  truncated INTEGER NOT NULL DEFAULT 0 CHECK(truncated IN (0, 1)),
  denied INTEGER NOT NULL DEFAULT 0 CHECK(denied IN (0, 1)),
  reason TEXT,
  created_at TEXT NOT NULL,
  expires_at TEXT NOT NULL,
  pinned INTEGER NOT NULL DEFAULT 0 CHECK(pinned IN (0, 1)),
  pin_reason TEXT
);

CREATE TABLE IF NOT EXISTS retention_log (
  id TEXT PRIMARY KEY,
  entity_type TEXT NOT NULL,
  entity_id TEXT NOT NULL,
  project_key TEXT,
  at TEXT NOT NULL,
  reason TEXT NOT NULL,
  referenced INTEGER NOT NULL DEFAULT 0 CHECK(referenced IN (0, 1)),
  outcome TEXT NOT NULL,
  detail TEXT
);

CREATE TABLE IF NOT EXISTS model_nodes (
  id TEXT PRIMARY KEY,
  project_key TEXT NOT NULL,
  kind TEXT NOT NULL CHECK(kind IN ('goal','decision','module','component','dependency','constraint','milestone','workstream_view','risk')),
  title TEXT NOT NULL,
  summary TEXT NOT NULL DEFAULT '',
  status TEXT NOT NULL CHECK(status IN ('proposed','approved','active','realized','deprecated','unknown')),
  authority TEXT NOT NULL CHECK(authority IN ('user','project_file','derived')),
  confidence TEXT NOT NULL CHECK(confidence IN ('verified','supported','suspected','inference')),
  source_refs TEXT NOT NULL DEFAULT '[]',
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS model_nodes_project ON model_nodes(project_key, kind);

CREATE TABLE IF NOT EXISTS model_edges (
  project_key TEXT NOT NULL,
  from_id TEXT NOT NULL REFERENCES model_nodes(id) ON DELETE CASCADE,
  to_id TEXT NOT NULL REFERENCES model_nodes(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK(kind IN ('depends_on','implements','motivates','blocks','contains','maps_to','supersedes')),
  authority TEXT NOT NULL CHECK(authority IN ('user','project_file','derived')),
  confidence TEXT NOT NULL CHECK(confidence IN ('verified','supported','suspected','inference')),
  source_refs TEXT NOT NULL DEFAULT '[]',
  created_at TEXT NOT NULL,
  PRIMARY KEY(from_id, to_id, kind)
);

CREATE TABLE IF NOT EXISTS roadmap_proposals (
  id TEXT PRIMARY KEY,
  project_key TEXT NOT NULL,
  goal_id TEXT,
  workstream_id TEXT,
  milestone_id TEXT,
  source_path TEXT,
  task_id TEXT,
  rationale TEXT NOT NULL,
  evidence_refs TEXT NOT NULL DEFAULT '[]',
  impact_modules TEXT NOT NULL DEFAULT '[]',
  risks TEXT NOT NULL DEFAULT '[]',
  priority INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL CHECK(status IN ('proposed','approved','rejected')),
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS roadmap_proposals_project ON roadmap_proposals(project_key, status, priority);
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    fn store() -> (tempfile::TempDir, IntelligenceStore) {
        let dir = tempdir().unwrap();
        let store = IntelligenceStore::new(dir.path().join("intel"));
        store.open().unwrap();
        (dir, store)
    }

    #[test]
    fn schema_version_is_fail_loud() {
        let (dir, store) = store();
        store
            .transaction(|transaction| {
                transaction.execute(
                    "UPDATE meta SET value = '99' WHERE key = 'schema_version'",
                    [],
                )?;
                Ok(())
            })
            .unwrap();
        let error = store.open().unwrap_err();
        assert!(matches!(
            error,
            Error::IntelligenceSchema {
                stored: 99,
                current: 3,
                ..
            }
        ));
        drop(dir);
    }

    #[test]
    fn transaction_rolls_back_on_error() {
        let (_dir, store) = store();
        let result: Result<()> = store.transaction(|transaction| {
            transaction.execute(
                "INSERT INTO projects
                 (project_key, canonical_path, name, created_at, last_seen_at)
                 VALUES ('p1', '/tmp/p1', 'P1', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                [],
            )?;
            Err(Error::InvalidConfiguration {
                path: PathBuf::from("rollback"),
                message: "intentional".into(),
            })
        });
        assert!(result.is_err());
        let projects = store.list_projects().unwrap();
        assert!(projects.is_empty());
    }

    #[test]
    fn referenced_snapshot_cannot_be_deleted() {
        let (_dir, store) = store();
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
                 VALUES ('rs1', 'sha256:aa', '[]', 1, 1, 1, '0.1.0', '2026-01-01T00:00:00Z')",
                    [],
                )?;
                transaction.execute(
                    "INSERT INTO snapshots
                 (id, project_key, captured_at, trigger, scan_state, schema_version)
                 VALUES ('s1', 'p1', '2026-01-01T00:00:00Z', 'manual', 'complete', 1)",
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

        let delete_snapshot = store.transaction(|transaction| {
            transaction.execute("DELETE FROM snapshots WHERE id = 's1'", [])?;
            Ok(())
        });
        assert!(matches!(delete_snapshot, Err(Error::Sqlite(_))));

        store
            .transaction(|transaction| {
                transaction.execute("DELETE FROM audit_runs WHERE id = 'a1'", [])?;
                transaction.execute("DELETE FROM snapshots WHERE id = 's1'", [])?;
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn sync_maps_registry_and_contract_identity() {
        let dir = tempdir().unwrap();
        let project_dir = dir.path().join("project");
        fs::create_dir_all(project_dir.join(".virgo")).unwrap();
        fs::write(
            project_dir.join(".virgo/project.yaml"),
            "schema_version: 1\nproject:\n  id: contract-1\n  name: Contract One\n",
        )
        .unwrap();

        let workspace = WorkspaceStore::new(dir.path().join("workspace"));
        let workspace_id = workspace.ensure_default_workspace().unwrap();
        workspace.add_project(&workspace_id, &project_dir).unwrap();

        let store = IntelligenceStore::new(dir.path().join("intel"));
        store.open().unwrap();
        assert_eq!(store.sync_projects(&workspace).unwrap(), 1);
        let projects = store.list_projects().unwrap();
        assert_eq!(projects.len(), 1);
        assert_eq!(
            projects[0].contract_project_id.as_deref(),
            Some("contract-1")
        );
        assert!(projects[0].orphaned_at.is_none());

        workspace.delete_project(&projects[0].project_key).unwrap();
        assert_eq!(store.sync_projects(&workspace).unwrap(), 0);
        let orphan = store.project(&projects[0].project_key).unwrap().unwrap();
        assert!(orphan.orphaned_at.is_some());
    }
}
