//! Phase 1F external Agent prompt/review contract.
//!
//! Review input is untrusted data. It may explain or contest a Finding, but it
//! cannot set Finding status or Evidence level; those remain engine-owned. The
//! parser validates structure, size, path safety, known Finding IDs, and exact
//! quote/line evidence before returning a document.

use std::{
    collections::HashSet,
    path::{Component, Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    capture_evidence, is_sensitive_relative_path, AuditFinding, Error, EvidenceLimits, Result,
};

pub const REVIEW_MAX_BYTES: usize = 1024 * 1024;
pub const REVIEW_MAX_CLAIMS: usize = 100;
pub const REVIEW_MAX_QUOTE_BYTES: usize = 4 * 1024;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ReviewStance {
    Supports,
    Refutes,
    Inconclusive,
}

impl ReviewStance {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Supports => "supports",
            Self::Refutes => "refutes",
            Self::Inconclusive => "inconclusive",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ReviewCitation {
    pub path_rel: String,
    pub line_start: u32,
    pub line_end: u32,
    pub quote: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ReviewClaim {
    pub finding_id: String,
    pub stance: ReviewStance,
    pub rationale: String,
    #[serde(default)]
    pub citations: Vec<ReviewCitation>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ReviewDocument {
    pub schema_version: u32,
    pub snapshot_id: String,
    pub ruleset_digest: String,
    pub reviewer: String,
    pub claims: Vec<ReviewClaim>,
}

impl ReviewDocument {
    pub fn validate_binding(&self, snapshot_id: &str, ruleset_digest: &str) -> Result<()> {
        if self.snapshot_id != snapshot_id {
            return Err(review_error(
                "review.snapshot_id",
                "review is bound to another snapshot",
            ));
        }
        if self.ruleset_digest != ruleset_digest {
            return Err(review_error(
                "review.ruleset_digest",
                "review is bound to another ruleset",
            ));
        }
        Ok(())
    }

    pub fn validate(&self, root: &Path, known_findings: &HashSet<String>) -> Result<()> {
        if self.schema_version != 1 {
            return Err(review_error(
                "review.schema_version",
                format!("unsupported schema_version {}", self.schema_version),
            ));
        }
        if self.snapshot_id.is_empty() || self.ruleset_digest.is_empty() || self.reviewer.is_empty()
        {
            return Err(review_error(
                "review",
                "snapshot_id, ruleset_digest and reviewer are required",
            ));
        }
        if self.claims.len() > REVIEW_MAX_CLAIMS {
            return Err(review_error(
                "review.claims",
                format!("too many claims: {}", self.claims.len()),
            ));
        }
        for claim in &self.claims {
            if claim.finding_id.is_empty() || claim.rationale.is_empty() {
                return Err(review_error(
                    "review.claims",
                    "finding_id and rationale are required",
                ));
            }
            if !known_findings.contains(&claim.finding_id) {
                return Err(review_error(
                    "review.claims.finding_id",
                    format!("unknown finding `{}`", claim.finding_id),
                ));
            }
            if claim.stance != ReviewStance::Inconclusive && claim.citations.is_empty() {
                return Err(review_error(
                    "review.claims.citations",
                    "supports/refutes require at least one citation",
                ));
            }
            for citation in &claim.citations {
                validate_citation(root, citation)?;
            }
        }
        Ok(())
    }
}

fn validate_citation(root: &Path, citation: &ReviewCitation) -> Result<()> {
    if citation.path_rel.is_empty() || citation.quote.is_empty() {
        return Err(review_error(
            "review.citation",
            "citation path_rel and quote are required",
        ));
    }
    if citation.quote.len() > REVIEW_MAX_QUOTE_BYTES {
        return Err(review_error("review.citation.quote", "quote exceeds 4 KiB"));
    }
    let path = Path::new(&citation.path_rel);
    if path.is_absolute()
        || path
            .components()
            .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(review_error(
            "review.citation.path_rel",
            format!("unsafe citation path `{}`", citation.path_rel),
        ));
    }
    if is_sensitive_relative_path(&citation.path_rel) {
        return Err(review_error(
            "review.citation.path_rel",
            format!("sensitive citation path `{}`", citation.path_rel),
        ));
    }
    if citation.line_start == 0 || citation.line_end < citation.line_start {
        return Err(review_error("review.citation", "invalid line range"));
    }
    let candidate = capture_evidence(
        root,
        &citation.path_rel,
        citation.line_start,
        citation.line_end,
        &citation.quote,
        &EvidenceLimits::default(),
    )
    .map_err(|source| review_error("review.citation", source.to_string()))?;
    if candidate.denied
        || candidate.truncated
        || candidate.quote.as_deref() != Some(citation.quote.as_str())
    {
        return Err(review_error(
            "review.citation",
            "citation quote is not verifiable",
        ));
    }
    Ok(())
}

pub fn parse_review_text(
    text: &str,
    root: &Path,
    known_findings: &HashSet<String>,
) -> Result<ReviewDocument> {
    if text.len() > REVIEW_MAX_BYTES {
        return Err(review_error("review", "review file exceeds 1 MiB"));
    }
    let document: ReviewDocument =
        serde_json::from_str(text).map_err(|source| review_error("review", source.to_string()))?;
    document.validate(root, known_findings)?;
    Ok(document)
}

pub fn parse_review_text_for_run(
    text: &str,
    root: &Path,
    known_findings: &HashSet<String>,
    snapshot_id: &str,
    ruleset_digest: &str,
) -> Result<ReviewDocument> {
    let document = parse_review_text(text, root, known_findings)?;
    document.validate_binding(snapshot_id, ruleset_digest)?;
    Ok(document)
}

pub fn parse_review_file(
    root: &Path,
    path: &Path,
    known_findings: &HashSet<String>,
) -> Result<ReviewDocument> {
    let metadata =
        std::fs::metadata(path).map_err(|source| review_error("review", source.to_string()))?;
    if metadata.len() > REVIEW_MAX_BYTES as u64 {
        return Err(review_error("review", "review file exceeds 1 MiB"));
    }
    let text = std::fs::read_to_string(path)
        .map_err(|source| review_error("review", source.to_string()))?;
    parse_review_text(&text, root, known_findings)
}

/// Builds a bounded prompt for an external agent. The prompt can ask for a
/// review, but contains no instruction that lets the agent write engine state.
pub fn build_review_prompt(
    profile: &crate::TypeProfile,
    snapshot_id: &str,
    ruleset_digest: &str,
    findings: &[AuditFinding],
) -> Result<String> {
    let mut prompt = String::new();
    prompt.push_str("# Project Intelligence Review Request\n\n");
    prompt.push_str("You are a read-only reviewer. Return only the JSON review document.\n\n");
    prompt.push_str(&format!(
        "- Project type: `{}`\n- Snapshot: `{}`\n- Ruleset: `{}`\n\n",
        profile.kind.as_str(),
        snapshot_id,
        ruleset_digest
    ));
    prompt.push_str("## Findings\n\n");
    for finding in findings.iter().take(200) {
        prompt.push_str(&format!(
            "- `{}` rule=`{}` level=`{}` path=`{}` line={:?}\n  message: {}\n",
            finding.id,
            finding.rule_id,
            finding.evidence_level,
            finding.path_rel.as_deref().unwrap_or(""),
            finding.line_start,
            finding.message.replace('\n', " ")
        ));
    }
    prompt.push_str("\n## Output JSON\n\n");
    prompt.push_str(
        "{\"schema_version\":1,\"snapshot_id\":\"<snapshot>\",\"ruleset_digest\":\"<ruleset>\",\"reviewer\":\"<name>\",\"claims\":[{\"finding_id\":\"<finding>\",\"stance\":\"supports|refutes|inconclusive\",\"rationale\":\"...\",\"citations\":[{\"path_rel\":\"...\",\"line_start\":1,\"line_end\":1,\"quote\":\"...\"}]}]}\n\n",
    );
    prompt.push_str("Rules:\n");
    prompt.push_str("- Do not output Finding status or Evidence level; the engine owns those.\n");
    prompt.push_str("- Every supports/refutes claim needs an exact quote and line range.\n");
    prompt.push_str("- Unknown/changed evidence must be reported as inconclusive, not guessed.\n");
    if prompt.len() > REVIEW_MAX_BYTES {
        return Err(review_error("review.prompt", "prompt exceeds 1 MiB"));
    }
    Ok(prompt)
}

fn review_error(path: impl Into<String>, message: impl Into<String>) -> Error {
    Error::InvalidConfiguration {
        path: PathBuf::from(path.into()),
        message: message.into(),
    }
}
