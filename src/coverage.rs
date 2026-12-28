//! Bounded reader for the real `atto-coverage-pr` delta output.
//!
//! `atto-coverage-pr DB BASE_MAP HEAD_MAP BASE_TREE HEAD_TREE
//! BASE_MANIFEST HEAD_MANIFEST` prints one JSON line with
//! `"schema": "atto-pr-coverage-delta-v1"` comparing two exact
//! candidate maps in a coverage evidence database. This is a
//! read-only delta over declared map identities and observed hits;
//! it does not run tests or certify G8. The studio's
//! samples-based [`crate::integrations::CoverageReport`] contract
//! does not fit this shape (changes only list sites whose
//! observation or identity differs), so the real output is parsed
//! into the dedicated [`CoverageDelta`] type instead of being
//! forced into it.

use crate::integrations::{IntegrationError, MAX_ENTRIES};
use serde::Deserialize;

/// Maximum delta output accepted (1 MiB).
pub const MAX_DELTA_BYTES: usize = 1024 * 1024;

fn is_hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn is_digest(value: &str) -> bool {
    is_hex(value, 64)
}

fn is_tree(value: &str) -> bool {
    is_hex(value, 40) || is_hex(value, 64)
}

fn is_label(value: &str) -> bool {
    !value.is_empty() && value.len() <= 128 && !value.chars().any(char::is_control)
}

/// One changed site in a coverage delta.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CoverageChange {
    /// Semantic site id.
    pub semantic_id: String,
    /// Identity relation between base and head: `shared_declared_id`,
    /// `ambiguous_reused_id`, `added` or `removed`.
    pub identity: String,
    /// Base observation: `observed`, `not_observed`,
    /// `no_eligible_evidence` or `absent_from_declared_map`.
    pub before: String,
    /// Head observation, same vocabulary as `before`.
    pub after: String,
    /// Whether a shared site lost an observed hit.
    pub observed_hit_loss: bool,
    /// Whether the hit loss is under the same eligible test-id set.
    pub same_test_id_set_hit_loss: bool,
    /// Whether the hit loss is under clean receipt cohorts.
    pub clean_cohort_hit_loss: bool,
}

/// One `atto-coverage-pr` delta report.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CoverageDelta {
    /// Schema tag; only `atto-pr-coverage-delta-v1` is supported.
    pub schema: String,
    /// Base map id (64-hex digest).
    pub base_map: String,
    /// Head map id (64-hex digest).
    pub head_map: String,
    /// Base source tree (40- or 64-hex).
    pub base_tree: String,
    /// Head source tree (40- or 64-hex).
    pub head_tree: String,
    /// Base static manifest digest (64-hex).
    pub base_manifest: String,
    /// Head static manifest digest (64-hex).
    pub head_manifest: String,
    /// Build backend, shared by base and head.
    pub backend: String,
    /// Build target, shared by base and head.
    pub target: String,
    /// Compiler digest, shared by base and head.
    pub compiler_sha256: String,
    /// Configuration digest, shared by base and head.
    pub config_sha256: String,
    /// Base artifact digest (64-hex).
    pub base_artifact_sha256: String,
    /// Head artifact digest (64-hex).
    pub head_artifact_sha256: String,
    /// Whether base has an eligible run.
    pub base_has_eligible_run: bool,
    /// Whether head has an eligible run.
    pub head_has_eligible_run: bool,
    /// Changed sites only; unchanged shared sites are omitted.
    pub changes: Vec<CoverageChange>,
    /// Whether base and head share a non-empty eligible test-id set.
    pub same_nonempty_eligible_test_id_set: bool,
    /// Whether both cohorts are clean receipts.
    pub same_clean_receipt_cohorts: bool,
    /// Test ids only in base.
    pub base_only_test_ids: Vec<String>,
    /// Test ids only in head.
    pub head_only_test_ids: Vec<String>,
    /// Always `false` upstream: a delta never makes a merge eligible.
    pub merge_eligible: bool,
    /// Scope note printed by the tool.
    pub scope: String,
}

const IDENTITIES: &[&str] = &[
    "shared_declared_id",
    "ambiguous_reused_id",
    "added",
    "removed",
];

const OBSERVATIONS: &[&str] = &[
    "observed",
    "not_observed",
    "no_eligible_evidence",
    "absent_from_declared_map",
];

/// Parse one `atto-coverage-pr` output line, failing closed.
pub fn parse_delta(input: &str) -> Result<CoverageDelta, IntegrationError> {
    if input.len() > MAX_DELTA_BYTES {
        return Err(IntegrationError::TooLarge);
    }
    if input.lines().count() != 1 {
        return Err(IntegrationError::Malformed);
    }
    let delta: CoverageDelta =
        serde_json::from_str(input).map_err(|_| IntegrationError::Malformed)?;
    if delta.schema != "atto-pr-coverage-delta-v1"
        || !is_digest(&delta.base_map)
        || !is_digest(&delta.head_map)
        || !is_tree(&delta.base_tree)
        || !is_tree(&delta.head_tree)
        || !is_digest(&delta.base_manifest)
        || !is_digest(&delta.head_manifest)
        || !is_label(&delta.backend)
        || !is_label(&delta.target)
        || !is_digest(&delta.compiler_sha256)
        || !is_digest(&delta.config_sha256)
        || !is_digest(&delta.base_artifact_sha256)
        || !is_digest(&delta.head_artifact_sha256)
        || delta.merge_eligible
        || delta.scope.is_empty()
    {
        return Err(IntegrationError::Malformed);
    }
    if delta.changes.len() > MAX_ENTRIES
        || delta.base_only_test_ids.len() > MAX_ENTRIES
        || delta.head_only_test_ids.len() > MAX_ENTRIES
    {
        return Err(IntegrationError::TooLarge);
    }
    let mut seen = std::collections::BTreeSet::new();
    for change in &delta.changes {
        if !is_label(&change.semantic_id)
            || !IDENTITIES.contains(&change.identity.as_str())
            || !OBSERVATIONS.contains(&change.before.as_str())
            || !OBSERVATIONS.contains(&change.after.as_str())
        {
            return Err(IntegrationError::Malformed);
        }
        if !seen.insert(change.semantic_id.clone()) {
            return Err(IntegrationError::DuplicateId);
        }
        if change.observed_hit_loss
            && !(change.identity == "shared_declared_id"
                && change.before == "observed"
                && change.after == "not_observed")
        {
            return Err(IntegrationError::Malformed);
        }
        if (change.same_test_id_set_hit_loss || change.clean_cohort_hit_loss)
            && !change.observed_hit_loss
        {
            return Err(IntegrationError::Malformed);
        }
    }
    Ok(delta)
}
