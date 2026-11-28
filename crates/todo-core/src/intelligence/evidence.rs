//! Phase 1B evidence-candidate capture.
//!
//! This module validates the local half of the evidence contract: exact quote,
//! line range, file fingerprint, optional Git blob OID, and sensitive-file
//! refusal. It deliberately does not assign a final evidence level or create a
//! Finding; Phase 1C owns that.

use std::{path::Path, process::Command};

use serde::Serialize;

use crate::{
    error::io_error,
    intelligence::{is_sensitive_relative_path, manifest::normalize_rel},
    sha256_hex, Error, Result,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EvidenceLimits {
    pub max_file_bytes: u64,
    pub max_quote_bytes: usize,
}

impl Default for EvidenceLimits {
    fn default() -> Self {
        Self {
            max_file_bytes: 2 * 1024 * 1024,
            max_quote_bytes: 4 * 1024,
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct EvidenceCandidate {
    pub path_rel: String,
    pub line_start: u32,
    pub line_end: u32,
    pub quote: Option<String>,
    pub quote_sha256: Option<String>,
    pub file_sha256: Option<String>,
    pub blob_oid: Option<String>,
    pub denied: bool,
    pub truncated: bool,
}

/// Reads the file and validates the requested quote exactly. The caller provides
/// the quote observed by an agent; this function never invents one.
pub fn capture_evidence(
    root: &Path,
    path: impl AsRef<Path>,
    line_start: u32,
    line_end: u32,
    expected_quote: &str,
    limits: &EvidenceLimits,
) -> Result<EvidenceCandidate> {
    if line_start == 0 || line_end < line_start {
        return Err(Error::InvalidConfiguration {
            path: path.as_ref().to_path_buf(),
            message: "line range must be 1-based and non-empty".into(),
        });
    }
    let root = root
        .canonicalize()
        .map_err(|source| io_error(root, source))?;
    let rel = normalize_rel(path.as_ref())?;
    let absolute = root.join(&rel);
    let metadata =
        std::fs::symlink_metadata(&absolute).map_err(|source| io_error(&absolute, source))?;
    if metadata.file_type().is_symlink() {
        return Err(Error::InvalidConfiguration {
            path: absolute,
            message: "evidence refuses symlink targets".into(),
        });
    }
    if !metadata.is_file() {
        return Err(Error::InvalidConfiguration {
            path: absolute,
            message: "evidence target is not a file".into(),
        });
    }
    let denied = is_sensitive_relative_path(&rel);
    if metadata.len() > limits.max_file_bytes {
        return Ok(EvidenceCandidate {
            path_rel: rel,
            line_start,
            line_end,
            quote: None,
            quote_sha256: None,
            file_sha256: None,
            blob_oid: None,
            denied,
            truncated: true,
        });
    }
    let bytes = std::fs::read(&absolute).map_err(|source| io_error(&absolute, source))?;
    let file_sha256 = format!("sha256:{}", sha256_hex(&bytes));
    if denied {
        return Ok(EvidenceCandidate {
            path_rel: rel.clone(),
            line_start,
            line_end,
            quote: None,
            quote_sha256: None,
            file_sha256: Some(file_sha256),
            blob_oid: git_blob_oid(&root, &rel),
            denied: true,
            truncated: false,
        });
    }
    let text = String::from_utf8(bytes).map_err(|_| Error::InvalidUtf8)?;
    let normalized = text.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let start = (line_start as usize).saturating_sub(1);
    let end = line_end as usize;
    if end > lines.len() {
        return Err(Error::InvalidConfiguration {
            path: absolute,
            message: format!(
                "line range {line_start}..{line_end} exceeds file length {}",
                lines.len()
            ),
        });
    }
    let actual = lines[start..end].join("\n");
    if actual != expected_quote {
        return Err(Error::InvalidConfiguration {
            path: absolute,
            message: "quote does not match the requested line range".into(),
        });
    }
    if actual.len() > limits.max_quote_bytes {
        return Ok(EvidenceCandidate {
            path_rel: rel.clone(),
            line_start,
            line_end,
            quote: None,
            quote_sha256: None,
            file_sha256: Some(file_sha256),
            blob_oid: git_blob_oid(&root, &rel),
            denied: false,
            truncated: true,
        });
    }
    let quote_sha256 = format!("sha256:{}", sha256_hex(actual.as_bytes()));
    Ok(EvidenceCandidate {
        path_rel: rel.clone(),
        line_start,
        line_end,
        quote: Some(actual),
        quote_sha256: Some(quote_sha256),
        file_sha256: Some(file_sha256),
        blob_oid: git_blob_oid(&root, &rel),
        denied: false,
        truncated: false,
    })
}

fn git_blob_oid(root: &Path, path_rel: &str) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .arg("rev-parse")
        .arg(format!("HEAD:{path_rel}"))
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let oid = String::from_utf8(output.stdout).ok()?;
    let oid = oid.trim();
    (oid.len() == 40 || oid.len() == 64).then(|| oid.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn captures_exact_quote() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "one\ntwo\nthree\n").unwrap();
        let candidate =
            capture_evidence(dir.path(), "a.txt", 2, 2, "two", &EvidenceLimits::default()).unwrap();
        assert_eq!(candidate.quote.as_deref(), Some("two"));
        assert!(candidate.quote_sha256.is_some());
        assert!(candidate.file_sha256.is_some());
    }

    #[test]
    fn rejects_quote_mismatch() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "one\ntwo\n").unwrap();
        assert!(capture_evidence(
            dir.path(),
            "a.txt",
            2,
            2,
            "nope",
            &EvidenceLimits::default()
        )
        .is_err());
    }

    #[test]
    fn sensitive_files_are_denied_without_quote() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join(".env"), "TOKEN=secret\n").unwrap();
        let candidate = capture_evidence(
            dir.path(),
            ".env",
            1,
            1,
            "TOKEN=secret",
            &EvidenceLimits::default(),
        )
        .unwrap();
        assert!(candidate.denied);
        assert!(candidate.quote.is_none());
        assert!(candidate.file_sha256.is_some());
    }
}
