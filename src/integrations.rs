//! Versioned JSON contracts for upstream atto-lang tools.
//!
//! The studio consumes `atto-index.rs`, `atto-debugger.rs`,
//! `atto-coverage.rs` and `atto-profiler.rs` through bounded, versioned
//! report parsing. These parsers fail closed: oversized input, a wrong
//! `schema_version`, duplicate ids or invalid identifiers are errors,
//! never silent fallbacks. They do not claim the upstream tools emit
//! these exact shapes today; the shapes are the studio's adapter
//! contract, pinned here and exercised with fixtures.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Maximum report size accepted (1 MiB).
pub const MAX_REPORT_BYTES: usize = 1024 * 1024;
/// Maximum entries in one report.
pub const MAX_ENTRIES: usize = 10_000;

/// Integration errors with stable codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IntegrationError {
    /// Report exceeds the size bound.
    TooLarge,
    /// Report is not valid JSON or has the wrong shape.
    Malformed,
    /// `schema_version` is not the supported version.
    UnsupportedVersion {
        /// Version found.
        found: u32,
        /// Version supported.
        supported: u32,
    },
    /// Duplicate identifier in the report.
    DuplicateId,
    /// Identifier fails charset/length validation.
    InvalidId,
}

impl IntegrationError {
    /// Stable snake_case code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::TooLarge => "too_large",
            Self::Malformed => "malformed",
            Self::UnsupportedVersion { .. } => "unsupported_version",
            Self::DuplicateId => "duplicate_id",
            Self::InvalidId => "invalid_id",
        }
    }
}

impl fmt::Display for IntegrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TooLarge => "report exceeds size limit",
            Self::Malformed => "report is malformed",
            Self::UnsupportedVersion { .. } => "unsupported report schema version",
            Self::DuplicateId => "duplicate identifier in report",
            Self::InvalidId => "invalid identifier in report",
        })
    }
}

impl std::error::Error for IntegrationError {}

fn validate_id(id: &str) -> Result<(), IntegrationError> {
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-' | b'/'))
    {
        return Err(IntegrationError::InvalidId);
    }
    Ok(())
}

fn check_size(input: &str) -> Result<(), IntegrationError> {
    if input.len() > MAX_REPORT_BYTES {
        return Err(IntegrationError::TooLarge);
    }
    Ok(())
}

fn check_version(found: u32, supported: u32) -> Result<(), IntegrationError> {
    if found != supported {
        return Err(IntegrationError::UnsupportedVersion { found, supported });
    }
    Ok(())
}

/// One indexed symbol (atto-index adapter contract, schema v1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndexSymbol {
    /// Stable symbol id, e.g. `demo::main`.
    pub id: String,
    /// Kind: `fnc`, `actor`, `struct`, `namespace`, ...
    pub kind: String,
    /// Source path.
    pub path: String,
    /// 1-based line.
    pub line: usize,
}

/// An atto-index report (schema v1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndexReport {
    /// Schema version; only `1` is supported.
    pub schema_version: u32,
    /// Indexed symbols.
    pub symbols: Vec<IndexSymbol>,
}

/// Parse an atto-index report, failing closed on any contract violation.
pub fn parse_index_report(input: &str) -> Result<IndexReport, IntegrationError> {
    check_size(input)?;
    let report: IndexReport =
        serde_json::from_str(input).map_err(|_| IntegrationError::Malformed)?;
    check_version(report.schema_version, 1)?;
    if report.symbols.len() > MAX_ENTRIES {
        return Err(IntegrationError::TooLarge);
    }
    let mut seen = std::collections::BTreeSet::new();
    for symbol in &report.symbols {
        validate_id(&symbol.id)?;
        if !seen.insert(symbol.id.clone()) {
            return Err(IntegrationError::DuplicateId);
        }
        if symbol.line == 0 {
            return Err(IntegrationError::Malformed);
        }
    }
    Ok(report)
}

/// One debugger event (atto-debugger adapter contract, schema v1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DebuggerEvent {
    /// Stable event id.
    pub id: String,
    /// Event kind, e.g. `spawn`, `send`, `restart`, `failure`.
    pub kind: String,
    /// Actor or instance identifier.
    pub actor: String,
    /// Monotonic sequence number.
    pub sequence: u64,
}

/// An atto-debugger event report (schema v1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DebuggerReport {
    /// Schema version; only `1` is supported.
    pub schema_version: u32,
    /// Events in sequence order.
    pub events: Vec<DebuggerEvent>,
}

/// Parse an atto-debugger report, failing closed.
pub fn parse_debugger_report(input: &str) -> Result<DebuggerReport, IntegrationError> {
    check_size(input)?;
    let report: DebuggerReport =
        serde_json::from_str(input).map_err(|_| IntegrationError::Malformed)?;
    check_version(report.schema_version, 1)?;
    if report.events.len() > MAX_ENTRIES {
        return Err(IntegrationError::TooLarge);
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut previous: Option<u64> = None;
    for event in &report.events {
        validate_id(&event.id)?;
        validate_id(&event.actor)?;
        if !seen.insert(event.id.clone()) {
            return Err(IntegrationError::DuplicateId);
        }
        if let Some(prev) = previous {
            if event.sequence <= prev {
                return Err(IntegrationError::Malformed);
            }
        }
        previous = Some(event.sequence);
    }
    Ok(report)
}

/// One coverage obligation (atto-coverage adapter contract, schema v1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CoverageObligation {
    /// Stable obligation id.
    pub id: String,
    /// Whether the obligation was observed.
    pub hit: bool,
}

/// An atto-coverage report (schema v1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CoverageReport {
    /// Schema version; only `1` is supported.
    pub schema_version: u32,
    /// Obligations.
    pub obligations: Vec<CoverageObligation>,
}

impl CoverageReport {
    /// Fraction of obligations hit, or `None` when there are none.
    #[must_use]
    pub fn hit_ratio(&self) -> Option<f64> {
        if self.obligations.is_empty() {
            return None;
        }
        let hits = self.obligations.iter().filter(|o| o.hit).count();
        Some(hits as f64 / self.obligations.len() as f64)
    }
}

/// Parse an atto-coverage report, failing closed.
pub fn parse_coverage_report(input: &str) -> Result<CoverageReport, IntegrationError> {
    check_size(input)?;
    let report: CoverageReport =
        serde_json::from_str(input).map_err(|_| IntegrationError::Malformed)?;
    check_version(report.schema_version, 1)?;
    if report.obligations.len() > MAX_ENTRIES {
        return Err(IntegrationError::TooLarge);
    }
    let mut seen = std::collections::BTreeSet::new();
    for obligation in &report.obligations {
        validate_id(&obligation.id)?;
        if !seen.insert(obligation.id.clone()) {
            return Err(IntegrationError::DuplicateId);
        }
    }
    Ok(report)
}

/// One profiler sample (atto-profiler adapter contract, schema v1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfilerSample {
    /// Symbol id.
    pub symbol: String,
    /// Source path.
    pub path: String,
    /// 1-based line.
    pub line: usize,
    /// Sample weight (ticks or bytes).
    pub weight: u64,
}

/// An atto-profiler report (schema v1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfilerReport {
    /// Schema version; only `1` is supported.
    pub schema_version: u32,
    /// Samples.
    pub samples: Vec<ProfilerSample>,
}

impl ProfilerReport {
    /// Total sample weight.
    #[must_use]
    pub fn total_weight(&self) -> u64 {
        self.samples
            .iter()
            .fold(0u64, |acc, s| acc.saturating_add(s.weight))
    }
}

/// Parse an atto-profiler report, failing closed.
pub fn parse_profiler_report(input: &str) -> Result<ProfilerReport, IntegrationError> {
    check_size(input)?;
    let report: ProfilerReport =
        serde_json::from_str(input).map_err(|_| IntegrationError::Malformed)?;
    check_version(report.schema_version, 1)?;
    if report.samples.len() > MAX_ENTRIES {
        return Err(IntegrationError::TooLarge);
    }
    for sample in &report.samples {
        validate_id(&sample.symbol)?;
        if sample.line == 0 {
            return Err(IntegrationError::Malformed);
        }
    }
    Ok(report)
}
