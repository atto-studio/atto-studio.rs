//! Unit tests for the real `atto-coverage-pr` delta parser.

use atto_studio::coverage::parse_delta;
use atto_studio::integrations::IntegrationError;

const REAL_OUTPUT: &str = r#"{"backend":"rs","base_artifact_sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","base_has_eligible_run":true,"base_manifest":"3333333333333333333333333333333333333333333333333333333333333333","base_map":"d1e3789490590d92ae7557ac9491324ea68315a0fb703b74e45f12530b9c2a3d","base_only_test_ids":[],"base_tree":"1111111111111111111111111111111111111111","changes":[{"after":"not_observed","before":"observed","clean_cohort_hit_loss":true,"identity":"shared_declared_id","observed_hit_loss":true,"same_test_id_set_hit_loss":true,"semantic_id":"k"}],"compiler_sha256":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","config_sha256":"cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc","head_artifact_sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","head_has_eligible_run":true,"head_manifest":"4444444444444444444444444444444444444444444444444444444444444444","head_map":"2f3543c4645f0478a35dc85ba9431d3b49ef9e9ddcb5ba68d6c65bef12fe8cb7","head_only_test_ids":[],"head_tree":"2222222222222222222222222222222222222222","merge_eligible":false,"same_clean_receipt_cohorts":true,"same_nonempty_eligible_test_id_set":true,"schema":"atto-pr-coverage-delta-v1","scope":"declared map identities and observed hits only; no test-inventory equivalence, producer attestation, fresh GitHub refs or semantic proof","target":"wasm32"}"#;

#[test]
fn parses_real_delta_output() {
    let delta = parse_delta(REAL_OUTPUT).unwrap();
    assert_eq!(delta.schema, "atto-pr-coverage-delta-v1");
    assert_eq!(
        delta.base_map,
        "d1e3789490590d92ae7557ac9491324ea68315a0fb703b74e45f12530b9c2a3d"
    );
    assert_eq!(
        delta.head_map,
        "2f3543c4645f0478a35dc85ba9431d3b49ef9e9ddcb5ba68d6c65bef12fe8cb7"
    );
    assert_eq!(delta.base_tree, "1".repeat(40));
    assert_eq!(delta.head_tree, "2".repeat(40));
    assert!(delta.base_has_eligible_run && delta.head_has_eligible_run);
    assert!(!delta.merge_eligible);
    assert_eq!(delta.changes.len(), 1);
    let change = &delta.changes[0];
    assert_eq!(change.semantic_id, "k");
    assert_eq!(change.identity, "shared_declared_id");
    assert_eq!(change.before, "observed");
    assert_eq!(change.after, "not_observed");
    assert!(change.observed_hit_loss);
    assert!(change.same_test_id_set_hit_loss);
    assert!(change.clean_cohort_hit_loss);
}

#[test]
fn rejects_wrong_schema_and_bad_digests() {
    let bad = REAL_OUTPUT.replace("atto-pr-coverage-delta-v1", "atto-pr-coverage-delta-v2");
    assert_eq!(parse_delta(&bad), Err(IntegrationError::Malformed));
    let bad = REAL_OUTPUT.replace(&"a".repeat(64), &"A".repeat(64));
    assert_eq!(parse_delta(&bad), Err(IntegrationError::Malformed));
    let bad = REAL_OUTPUT.replace(&"1".repeat(40), "HEAD");
    assert_eq!(parse_delta(&bad), Err(IntegrationError::Malformed));
}

#[test]
fn rejects_inconsistent_hit_loss_flags() {
    let bad = REAL_OUTPUT.replace("\"observed_hit_loss\":true", "\"observed_hit_loss\":false");
    assert_eq!(parse_delta(&bad), Err(IntegrationError::Malformed));
    let bad = REAL_OUTPUT.replace("\"after\":\"not_observed\"", "\"after\":\"observed\"");
    assert_eq!(parse_delta(&bad), Err(IntegrationError::Malformed));
}

#[test]
fn rejects_unknown_fields_and_duplicate_changes() {
    let bad = REAL_OUTPUT.replace(
        "\"merge_eligible\":false",
        "\"merge_eligible\":false,\"extra\":1",
    );
    assert_eq!(parse_delta(&bad), Err(IntegrationError::Malformed));
    let change = r#"{"after":"not_observed","before":"observed","clean_cohort_hit_loss":true,"identity":"shared_declared_id","observed_hit_loss":true,"same_test_id_set_hit_loss":true,"semantic_id":"k"}"#;
    let bad = REAL_OUTPUT.replace(
        &format!("\"changes\":[{change}]"),
        &format!("\"changes\":[{change},{change}]"),
    );
    assert_eq!(parse_delta(&bad), Err(IntegrationError::DuplicateId));
}
