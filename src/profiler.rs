//! Bounded reader for the real `atto-profiler analyze` output.
//!
//! `atto-profiler analyze TRACE.json` prints one JSON line:
//! `{"complete":true,"dropped":0,"segment_count":N,
//! "total_work_ns":T,"critical_path_work_ns":W|null,
//! "critical_path":[ids]|null}`. This is offline weighted-DAG
//! critical-path analysis, not live sampling. The studio's
//! samples-based [`crate::integrations::ProfilerReport`] contract
//! does not fit this shape (trace segments carry no symbol, path
//! or line), so the real output is parsed into the dedicated
//! [`ProfilerAnalysis`] type instead of being forced into it.

use crate::integrations::IntegrationError;
use serde::Deserialize;

/// Maximum analysis output accepted (1 MiB, matching upstream).
pub const MAX_ANALYSIS_BYTES: usize = 1024 * 1024;
/// Maximum segments in one trace (matching upstream).
pub const MAX_SEGMENTS: usize = 100_000;

/// One `atto-profiler analyze` report.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfilerAnalysis {
    /// Trace completeness; upstream rejects incomplete traces, so
    /// a real report always has this `true`.
    pub complete: bool,
    /// Dropped segments; upstream rejects non-zero, so a real
    /// report always has this `0`.
    pub dropped: u64,
    /// Number of segments in the trace.
    pub segment_count: usize,
    /// Sum of all segment work.
    pub total_work_ns: u64,
    /// Work on the critical path, or `None` when there is none.
    pub critical_path_work_ns: Option<u64>,
    /// Segment ids on the critical path, or `None` when there is
    /// none. Present exactly when [`Self::critical_path_work_ns`]
    /// is present.
    pub critical_path: Option<Vec<u64>>,
}

/// Parse one `atto-profiler analyze` output line, failing closed.
pub fn parse_analysis(input: &str) -> Result<ProfilerAnalysis, IntegrationError> {
    if input.len() > MAX_ANALYSIS_BYTES {
        return Err(IntegrationError::TooLarge);
    }
    if input.lines().count() != 1 {
        return Err(IntegrationError::Malformed);
    }
    let analysis: ProfilerAnalysis =
        serde_json::from_str(input).map_err(|_| IntegrationError::Malformed)?;
    if !analysis.complete || analysis.dropped != 0 {
        return Err(IntegrationError::Malformed);
    }
    if analysis.segment_count > MAX_SEGMENTS {
        return Err(IntegrationError::TooLarge);
    }
    match (&analysis.critical_path_work_ns, &analysis.critical_path) {
        (None, None) => {}
        (Some(work), Some(path)) => {
            if path.is_empty() || path.len() > MAX_SEGMENTS {
                return Err(IntegrationError::Malformed);
            }
            let mut seen = std::collections::BTreeSet::new();
            for id in path {
                if !seen.insert(*id) {
                    return Err(IntegrationError::DuplicateId);
                }
            }
            if *work > analysis.total_work_ns {
                return Err(IntegrationError::Malformed);
            }
        }
        _ => return Err(IntegrationError::Malformed),
    }
    Ok(analysis)
}
