//! Bounded readers for the real `atto-debugger` formats.
//!
//! `atto-debugger summarize-v1` reads an `atto-debug-event-v1` TSV
//! capture on stdin and prints a single `key=value` summary line.
//! This module parses both sides fail-closed: the capture into the
//! studio's [`DebuggerReport`] contract, and the summary line into
//! [`DebuggerSummary`]. Unlike the JSON contract, capture sequences
//! are monotonic per stream (`instance` + `boot`), not globally, so
//! the capture adapter validates per stream and preserves file order.

use crate::integrations::{DebuggerEvent, DebuggerReport, IntegrationError};
use std::collections::{BTreeMap, BTreeSet};

/// Maximum capture size accepted (1 MiB, matching upstream).
pub const MAX_CAPTURE_BYTES: usize = 1024 * 1024;
/// Maximum events in one capture.
pub const MAX_EVENTS: usize = 10_000;

/// Event kinds admitted by `atto-debugger`'s `event_v1` module.
const KINDS: &[&str] = &[
    "spawn",
    "send",
    "receive",
    "throw",
    "raise",
    "panic_notice",
    "restart",
    "stop",
    "cancel",
    "mailbox_pressure",
    "scheduler_delay",
];

fn is_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn is_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Parse a canonical unsigned decimal: no leading zeros, no sign.
fn decimal(value: &str) -> Result<u64, IntegrationError> {
    if value.is_empty()
        || (value.len() > 1 && value.starts_with('0'))
        || !value.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(IntegrationError::Malformed);
    }
    value.parse().map_err(|_| IntegrationError::Malformed)
}

/// Parse an `atto-debug-event-v1` TSV capture into a
/// [`DebuggerReport`]. Each line has twelve tab-separated fields:
/// version, instance, boot, build, artifact, manifest, probe map,
/// sequence, actor, incarnation, kind, site (`-` or an ordinal).
pub fn parse_capture(input: &str) -> Result<DebuggerReport, IntegrationError> {
    if input.len() > MAX_CAPTURE_BYTES {
        return Err(IntegrationError::TooLarge);
    }
    let mut events = Vec::new();
    let mut last_sequence: BTreeMap<(&str, &str), u64> = BTreeMap::new();
    let mut seen_ids = BTreeSet::new();
    for line in input.lines() {
        if events.len() >= MAX_EVENTS {
            return Err(IntegrationError::TooLarge);
        }
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() != 12 {
            return Err(IntegrationError::Malformed);
        }
        let [version, instance, boot, build, artifact, manifest, probe_map, sequence, actor, incarnation, kind, site] =
            fields.as_slice()
        else {
            return Err(IntegrationError::Malformed);
        };
        if *version != "atto-debug-event-v1"
            || !is_id(instance)
            || !is_id(boot)
            || !is_id(actor)
            || ![build, artifact, manifest, probe_map]
                .iter()
                .all(|d| is_digest(d))
            || !KINDS.contains(kind)
        {
            return Err(IntegrationError::Malformed);
        }
        let sequence = decimal(sequence)?;
        let _incarnation = decimal(incarnation)?;
        if *site != "-" {
            let _site = decimal(site)?;
        }
        let key = (*instance, *boot);
        if let Some(previous) = last_sequence.get(&key) {
            if sequence <= *previous {
                return Err(IntegrationError::Malformed);
            }
        }
        last_sequence.insert(key, sequence);
        let id = format!("{instance}/{boot}/{sequence}");
        if !seen_ids.insert(id.clone()) {
            return Err(IntegrationError::DuplicateId);
        }
        events.push(DebuggerEvent {
            id,
            kind: (*kind).to_string(),
            actor: (*actor).to_string(),
            sequence,
        });
    }
    if events.is_empty() {
        return Err(IntegrationError::Malformed);
    }
    Ok(DebuggerReport {
        schema_version: 1,
        events,
    })
}

/// Read and parse one capture file, enforcing the size bound first.
pub fn parse_capture_file(path: &std::path::Path) -> Result<DebuggerReport, IntegrationError> {
    let metadata = std::fs::metadata(path).map_err(|_| IntegrationError::Malformed)?;
    if metadata.len() > MAX_CAPTURE_BYTES as u64 {
        return Err(IntegrationError::TooLarge);
    }
    let text = std::fs::read_to_string(path).map_err(|_| IntegrationError::Malformed)?;
    parse_capture(&text)
}

/// Summary printed by `atto-debugger summarize-v1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebuggerSummary {
    /// Events in the capture.
    pub events: usize,
    /// Distinct (instance, boot) streams.
    pub streams: usize,
    /// Distinct actor incarnations.
    pub actor_incarnations: usize,
    /// Sequence gaps between consecutive events in a stream.
    pub sequence_gap_intervals: usize,
    /// Distinct declared builds.
    pub declared_builds: usize,
    /// Events carrying a site ordinal.
    pub declared_site_observations: usize,
    /// Provenance label printed by the tool (e.g. `unverified`).
    pub provenance: String,
    /// Completeness label printed by the tool (e.g. `unknown`).
    pub completeness: String,
    /// Site-resolution label printed by the tool (e.g. `unverified`).
    pub site_resolution: String,
}

fn summary_number(fields: &BTreeMap<&str, &str>, key: &str) -> Result<usize, IntegrationError> {
    let value = fields.get(key).ok_or(IntegrationError::Malformed)?;
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(IntegrationError::Malformed);
    }
    value.parse().map_err(|_| IntegrationError::Malformed)
}

fn summary_label(fields: &BTreeMap<&str, &str>, key: &str) -> Result<String, IntegrationError> {
    let value = fields.get(key).ok_or(IntegrationError::Malformed)?;
    if value.is_empty()
        || value.len() > 64
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(IntegrationError::Malformed);
    }
    Ok((*value).to_string())
}

/// Parse the single `key=value` summary line printed by
/// `atto-debugger summarize-v1`. Unknown, duplicate or missing keys
/// are errors; the tool prints exactly nine keys.
pub fn parse_summary(input: &str) -> Result<DebuggerSummary, IntegrationError> {
    if input.len() > MAX_CAPTURE_BYTES {
        return Err(IntegrationError::TooLarge);
    }
    let line = input.lines().next().ok_or(IntegrationError::Malformed)?;
    if input.lines().count() != 1 {
        return Err(IntegrationError::Malformed);
    }
    let mut fields: BTreeMap<&str, &str> = BTreeMap::new();
    for token in line.split_whitespace() {
        let (key, value) = token.split_once('=').ok_or(IntegrationError::Malformed)?;
        if key.is_empty() || value.is_empty() || fields.insert(key, value).is_some() {
            return Err(IntegrationError::Malformed);
        }
    }
    const EXPECTED: &[&str] = &[
        "events",
        "streams",
        "actor_incarnations",
        "sequence_gap_intervals",
        "declared_builds",
        "declared_site_observations",
        "provenance",
        "completeness",
        "site_resolution",
    ];
    if fields.len() != EXPECTED.len() || EXPECTED.iter().any(|k| !fields.contains_key(k)) {
        return Err(IntegrationError::Malformed);
    }
    Ok(DebuggerSummary {
        events: summary_number(&fields, "events")?,
        streams: summary_number(&fields, "streams")?,
        actor_incarnations: summary_number(&fields, "actor_incarnations")?,
        sequence_gap_intervals: summary_number(&fields, "sequence_gap_intervals")?,
        declared_builds: summary_number(&fields, "declared_builds")?,
        declared_site_observations: summary_number(&fields, "declared_site_observations")?,
        provenance: summary_label(&fields, "provenance")?,
        completeness: summary_label(&fields, "completeness")?,
        site_resolution: summary_label(&fields, "site_resolution")?,
    })
}
