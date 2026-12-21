//! Tests for versioned upstream-tool report contracts.

use atto_studio::integrations::{
    parse_coverage_report, parse_debugger_report, parse_index_report, parse_profiler_report,
    IntegrationError,
};

#[test]
fn parses_valid_index_report() {
    let report = parse_index_report(
        r#"{"schema_version":1,"symbols":[{"id":"demo::main","kind":"fnc","path":"main.atto","line":7}]}"#,
    )
    .expect("index report");
    assert_eq!(report.symbols.len(), 1);
    assert_eq!(report.symbols[0].id, "demo::main");
}

#[test]
fn rejects_wrong_schema_version_and_duplicates() {
    assert_eq!(
        parse_index_report(r#"{"schema_version":2,"symbols":[]}"#),
        Err(IntegrationError::UnsupportedVersion {
            found: 2,
            supported: 1
        })
    );
    let dup = r#"{"schema_version":1,"symbols":[
        {"id":"a","kind":"fnc","path":"a.atto","line":1},
        {"id":"a","kind":"fnc","path":"a.atto","line":2}]}"#;
    assert_eq!(parse_index_report(dup), Err(IntegrationError::DuplicateId));
}

#[test]
fn rejects_malformed_and_invalid_ids() {
    assert_eq!(
        parse_index_report("not json"),
        Err(IntegrationError::Malformed)
    );
    assert_eq!(
        parse_index_report(
            r#"{"schema_version":1,"symbols":[{"id":"bad id!","kind":"fnc","path":"a.atto","line":1}]}"#
        ),
        Err(IntegrationError::InvalidId)
    );
}

#[test]
fn debugger_events_must_be_strictly_ordered() {
    let ok = r#"{"schema_version":1,"events":[
        {"id":"e1","kind":"spawn","actor":"a1","sequence":1},
        {"id":"e2","kind":"send","actor":"a1","sequence":2}]}"#;
    assert!(parse_debugger_report(ok).is_ok());
    let bad = r#"{"schema_version":1,"events":[
        {"id":"e1","kind":"spawn","actor":"a1","sequence":2},
        {"id":"e2","kind":"send","actor":"a1","sequence":2}]}"#;
    assert_eq!(parse_debugger_report(bad), Err(IntegrationError::Malformed));
}

#[test]
fn coverage_hit_ratio_and_empty_case() {
    let report = parse_coverage_report(
        r#"{"schema_version":1,"obligations":[{"id":"o1","hit":true},{"id":"o2","hit":false}]}"#,
    )
    .expect("coverage");
    assert_eq!(report.hit_ratio(), Some(0.5));
    let empty = parse_coverage_report(r#"{"schema_version":1,"obligations":[]}"#).expect("empty");
    assert_eq!(empty.hit_ratio(), None);
}

#[test]
fn profiler_total_weight_saturates() {
    let report = parse_profiler_report(
        r#"{"schema_version":1,"samples":[
            {"symbol":"demo::main","path":"main.atto","line":7,"weight":18446744073709551615},
            {"symbol":"demo::main","path":"main.atto","line":7,"weight":1}]}"#,
    )
    .expect("profiler");
    assert_eq!(report.total_weight(), u64::MAX);
}

#[test]
fn oversized_report_is_rejected() {
    let huge = format!(
        r#"{{"schema_version":1,"symbols":[{}]}}"#,
        " ".repeat(1024 * 1024)
    );
    assert_eq!(parse_index_report(&huge), Err(IntegrationError::TooLarge));
}
