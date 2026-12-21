//! Tests for obvious-issue diagnostics.

use atto_studio::diagnostics::{check_source, has_errors, Severity};

#[test]
fn clean_fixture_has_no_errors() {
    let source = std::fs::read_to_string("fixtures/atto-demo/main.atto").expect("fixture");
    let diagnostics = check_source(&source);
    assert!(!has_errors(&diagnostics), "{diagnostics:?}");
}

#[test]
fn detects_unclosed_brace() {
    let diagnostics = check_source("fnc main(): int {\n  return 1;\n");
    assert!(diagnostics.iter().any(|d| d.code == "unbalanced_delimiter"));
    assert!(has_errors(&diagnostics));
}

#[test]
fn detects_mismatched_delimiter() {
    let diagnostics = check_source("fnc main(): int { return (1]; }");
    assert!(diagnostics.iter().any(|d| d.code == "unbalanced_delimiter"));
}

#[test]
fn detects_unterminated_string_and_comment() {
    assert!(check_source("let x = \"oops;")
        .iter()
        .any(|d| d.code == "unterminated_string"));
    assert!(check_source("/* never closed")
        .iter()
        .any(|d| d.code == "unterminated_comment"));
}

#[test]
fn detects_missing_return_type() {
    let diagnostics = check_source("fnc main() {\n  return 1;\n}");
    assert!(diagnostics.iter().any(|d| d.code == "missing_return_type"));
    let ok = check_source("fnc main(): int {\n  return 1;\n}");
    assert!(!ok.iter().any(|d| d.code == "missing_return_type"));
    let arrow = check_source("fnc main() -> int {\n  return 1;\n}");
    assert!(!arrow.iter().any(|d| d.code == "missing_return_type"));
}

#[test]
fn tab_indentation_is_a_warning_not_an_error() {
    let diagnostics = check_source("fnc main(): int {\n\treturn 1;\n}");
    assert!(diagnostics
        .iter()
        .any(|d| d.code == "tab_indentation" && d.severity == Severity::Warning));
    assert!(!has_errors(&diagnostics));
}

#[test]
fn oversized_input_is_a_single_error() {
    let huge = "x".repeat(8 * 1024 * 1024 + 1);
    let diagnostics = check_source(&huge);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code, "too_large");
}
