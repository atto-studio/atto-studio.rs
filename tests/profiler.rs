//! Unit tests for the real `atto-profiler analyze` output parser.

use atto_studio::integrations::IntegrationError;
use atto_studio::profiler::parse_analysis;

const REAL_OUTPUT: &str = r#"{"complete":true,"dropped":0,"segment_count":3,"total_work_ns":35,"critical_path_work_ns":30,"critical_path":[1,3]}"#;

#[test]
fn parses_real_analysis_output() {
    let analysis = parse_analysis(REAL_OUTPUT).unwrap();
    assert!(analysis.complete);
    assert_eq!(analysis.dropped, 0);
    assert_eq!(analysis.segment_count, 3);
    assert_eq!(analysis.total_work_ns, 35);
    assert_eq!(analysis.critical_path_work_ns, Some(30));
    assert_eq!(analysis.critical_path, Some(vec![1, 3]));
}

#[test]
fn accepts_null_critical_path() {
    let analysis = parse_analysis(
        r#"{"complete":true,"dropped":0,"segment_count":0,"total_work_ns":0,"critical_path_work_ns":null,"critical_path":null}"#,
    )
    .unwrap();
    assert_eq!(analysis.critical_path_work_ns, None);
    assert_eq!(analysis.critical_path, None);
}

#[test]
fn rejects_incomplete_dropped_and_mismatched_nulls() {
    assert_eq!(
        parse_analysis(
            r#"{"complete":false,"dropped":0,"segment_count":0,"total_work_ns":0,"critical_path_work_ns":null,"critical_path":null}"#
        ),
        Err(IntegrationError::Malformed)
    );
    assert_eq!(
        parse_analysis(
            r#"{"complete":true,"dropped":1,"segment_count":0,"total_work_ns":0,"critical_path_work_ns":null,"critical_path":null}"#
        ),
        Err(IntegrationError::Malformed)
    );
    assert_eq!(
        parse_analysis(
            r#"{"complete":true,"dropped":0,"segment_count":1,"total_work_ns":5,"critical_path_work_ns":5,"critical_path":null}"#
        ),
        Err(IntegrationError::Malformed)
    );
    assert_eq!(
        parse_analysis(
            r#"{"complete":true,"dropped":0,"segment_count":1,"total_work_ns":5,"critical_path_work_ns":null,"critical_path":[1]}"#
        ),
        Err(IntegrationError::Malformed)
    );
}

#[test]
fn rejects_unknown_fields_duplicates_and_excess_work() {
    assert_eq!(
        parse_analysis(
            r#"{"complete":true,"dropped":0,"segment_count":1,"total_work_ns":5,"critical_path_work_ns":5,"critical_path":[1],"extra":1}"#
        ),
        Err(IntegrationError::Malformed)
    );
    assert_eq!(
        parse_analysis(
            r#"{"complete":true,"dropped":0,"segment_count":2,"total_work_ns":10,"critical_path_work_ns":10,"critical_path":[1,1]}"#
        ),
        Err(IntegrationError::DuplicateId)
    );
    assert_eq!(
        parse_analysis(
            r#"{"complete":true,"dropped":0,"segment_count":1,"total_work_ns":5,"critical_path_work_ns":6,"critical_path":[1]}"#
        ),
        Err(IntegrationError::Malformed)
    );
}
