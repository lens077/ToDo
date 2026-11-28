//! Phase 1B Project Type Profile.
//!
//! The profile comes from `.virgo/acceptance.yaml`. There is no silent inference
//! from frameworks: a missing file yields `other` + `derived_from: scan`, which
//! later alignment work can propose improving. Unknown kinds/config versions are
//! configuration errors, not guesses.

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_yaml::Value;

use crate::{error::io_error, Error, Result};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ProjectKind {
    Web,
    Desktop,
    Backend,
    Library,
    Infra,
    Game,
    Other,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DerivedFrom {
    User,
    Scan,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TypeProfile {
    pub kind: ProjectKind,
    /// Free text detail, e.g. "Tauri + React".
    pub detail: String,
    pub derived_from: DerivedFrom,
    /// True only when `.virgo/acceptance.yaml` was present and valid.
    pub configured: bool,
}

impl ProjectKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Web => "web",
            Self::Desktop => "desktop",
            Self::Backend => "backend",
            Self::Library => "library",
            Self::Infra => "infra",
            Self::Game => "game",
            Self::Other => "other",
        }
    }

    fn from_str(value: &str) -> Option<Self> {
        match value {
            "web" => Some(Self::Web),
            "desktop" => Some(Self::Desktop),
            "backend" => Some(Self::Backend),
            "library" => Some(Self::Library),
            "infra" => Some(Self::Infra),
            "game" => Some(Self::Game),
            "other" => Some(Self::Other),
            _ => None,
        }
    }
}

/// Loads the profile from `<root>/.virgo/acceptance.yaml`.
pub fn load_profile(root: &Path) -> Result<TypeProfile> {
    let path = root.join(".virgo").join("acceptance.yaml");
    if !path.exists() {
        return Ok(TypeProfile {
            kind: ProjectKind::Other,
            detail: "acceptance.yaml not configured".into(),
            derived_from: DerivedFrom::Scan,
            configured: false,
        });
    }
    let text = std::fs::read_to_string(&path).map_err(|source| io_error(&path, source))?;
    let value: Value =
        serde_yaml::from_str(&text).map_err(|source| Error::InvalidConfiguration {
            path: path.clone(),
            message: source.to_string(),
        })?;
    let mapping = value
        .as_mapping()
        .ok_or_else(|| Error::InvalidConfiguration {
            path: path.clone(),
            message: "acceptance.yaml must be a mapping".into(),
        })?;
    let schema_version = mapping
        .get(Value::String("schema_version".into()))
        .and_then(Value::as_i64)
        .unwrap_or(1);
    if schema_version != 1 {
        return Err(Error::InvalidConfiguration {
            path,
            message: format!("unsupported acceptance schema_version {schema_version}"),
        });
    }
    let project = mapping
        .get(Value::String("project".into()))
        .and_then(Value::as_mapping)
        .ok_or_else(|| Error::InvalidConfiguration {
            path: path.clone(),
            message: "acceptance.yaml is missing project mapping".into(),
        })?;
    let kind = project
        .get(Value::String("kind".into()))
        .and_then(Value::as_str)
        .ok_or_else(|| Error::InvalidConfiguration {
            path: path.clone(),
            message: "acceptance.yaml is missing project.kind".into(),
        })?;
    let kind = ProjectKind::from_str(kind).ok_or_else(|| Error::InvalidConfiguration {
        path: path.clone(),
        message: format!("unknown project.kind `{kind}`"),
    })?;
    let detail = project
        .get(Value::String("detail".into()))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let derived_from = match project
        .get(Value::String("derived_from".into()))
        .and_then(Value::as_str)
        .unwrap_or("user")
    {
        "user" => DerivedFrom::User,
        "scan" => DerivedFrom::Scan,
        other => {
            return Err(Error::InvalidConfiguration {
                path: path.clone(),
                message: format!("unknown project.derived_from `{other}`"),
            });
        }
    };
    Ok(TypeProfile {
        kind,
        detail,
        derived_from,
        configured: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn missing_acceptance_yields_scan_other() {
        let dir = tempdir().unwrap();
        let profile = load_profile(dir.path()).unwrap();
        assert_eq!(profile.kind, ProjectKind::Other);
        assert_eq!(profile.derived_from, DerivedFrom::Scan);
        assert!(!profile.configured);
    }

    #[test]
    fn reads_explicit_profile() {
        let dir = tempdir().unwrap();
        fs::create_dir(dir.path().join(".virgo")).unwrap();
        fs::write(
            dir.path().join(".virgo/acceptance.yaml"),
            "schema_version: 1\nproject:\n  kind: web\n  detail: SvelteKit\n  derived_from: user\n",
        )
        .unwrap();
        let profile = load_profile(dir.path()).unwrap();
        assert_eq!(profile.kind, ProjectKind::Web);
        assert_eq!(profile.detail, "SvelteKit");
        assert!(profile.configured);
    }

    #[test]
    fn rejects_unknown_kind_and_future_schema() {
        let dir = tempdir().unwrap();
        fs::create_dir(dir.path().join(".virgo")).unwrap();
        fs::write(
            dir.path().join(".virgo/acceptance.yaml"),
            "schema_version: 2\nproject:\n  kind: web\n",
        )
        .unwrap();
        assert!(load_profile(dir.path()).is_err());
        fs::write(
            dir.path().join(".virgo/acceptance.yaml"),
            "schema_version: 1\nproject:\n  kind: mobile\n",
        )
        .unwrap();
        assert!(load_profile(dir.path()).is_err());
    }
}
