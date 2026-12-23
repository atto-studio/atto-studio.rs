//! Unit tests for the real `atto-debugger` TSV capture and
//! `summarize-v1` summary parsers.

use atto_studio::debugger::{parse_capture, parse_summary};
use atto_studio::integrations::IntegrationError;
use std::path::PathBuf;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/atto-demo")
        .join(name)
}

fn capture_text() -> String {
    std::fs::read_to_string(fixture("debug-capture.tsv")).unwrap()
}

#[test]
fn parses_real_capture_per_stream() {
    let report = parse_capture(&capture_text()).unwrap();
    assert_eq!(report.schema_version, 1);
    assert_eq!(report.events.len(), 3);
    assert_eq!(report.events[0].id, "instance-a/boot-a/0");
    assert_eq!(report.events[0].kind, "spawn");
    assert_eq!(report.events[0].actor, "actor-a");
    assert_eq!(report.events[0].sequence, 0);
    assert_eq!(report.events[1].kind, "restart");
    assert_eq!(report.events[1].sequence, 2);
    // Second stream restarts its own sequence at 0: per-stream
    // monotonicity, not global.
    assert_eq!(report.events[2].id, "instance-b/boot-a/0");
    assert_eq!(report.events[2].actor, "actor-b");
}

#[test]
fn rejects_non_increasing_sequence_within_stream() {
    let mut text = capture_text().replace("\r\n", "\n");
    text = text.replace("\t2\tactor-a\t1\trestart\t7", "\t0\tactor-a\t1\trestart\t7");
    assert_eq!(parse_capture(&text), Err(IntegrationError::Malformed));
}

#[test]
fn rejects_bad_kind_digest_and_field_count() {
    // Windows checkouts may convert the fixture to CRLF; normalize so the
    // line-ending-sensitive mutations below apply on every platform.
    let mut text = capture_text().replace("\r\n", "\n");
    text = text.replace("spawn", "explode");
    assert_eq!(parse_capture(&text), Err(IntegrationError::Malformed));

    let mut text = capture_text().replace("\r\n", "\n");
    text = text.replace(&"a".repeat(64), &"z".repeat(64));
    assert_eq!(parse_capture(&text), Err(IntegrationError::Malformed));

    let mut text = capture_text().replace("\r\n", "\n");
    text = text.replace("\t-\n", "\n");
    assert_eq!(parse_capture(&text), Err(IntegrationError::Malformed));
}

#[test]
fn parses_real_summary_line() {
    let summary = parse_summary(
        "events=3 streams=2 actor_incarnations=3 sequence_gap_intervals=1 \
         declared_builds=1 declared_site_observations=1 provenance=unverified \
         completeness=unknown site_resolution=unverified",
    )
    .unwrap();
    assert_eq!(summary.events, 3);
    assert_eq!(summary.streams, 2);
    assert_eq!(summary.actor_incarnations, 3);
    assert_eq!(summary.sequence_gap_intervals, 1);
    assert_eq!(summary.declared_builds, 1);
    assert_eq!(summary.declared_site_observations, 1);
    assert_eq!(summary.provenance, "unverified");
    assert_eq!(summary.completeness, "unknown");
    assert_eq!(summary.site_resolution, "unverified");
}

#[test]
fn rejects_incomplete_or_duplicate_summary() {
    assert_eq!(
        parse_summary("events=1 streams=1"),
        Err(IntegrationError::Malformed)
    );
    assert_eq!(
        parse_summary(
            "events=1 events=1 streams=1 actor_incarnations=1 \
             sequence_gap_intervals=0 declared_builds=1 \
             declared_site_observations=0 provenance=unverified \
             completeness=unknown site_resolution=unverified"
        ),
        Err(IntegrationError::Malformed)
    );
}
