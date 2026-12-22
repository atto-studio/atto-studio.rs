//! Contract tests for the stable public surface of `atto-studio`.
//!
//! These pin the contract that other repos and future refactors depend on:
//! the README section structure, the stable `StudioError` codes, the size
//! and limit constants, and identifier validation rules. Behavioral tests
//! (buffer round-trips, undo/redo, snapshots, PTY and agent flows) live in
//! `tests/studio.rs` and `tests/e2e.rs` and are intentionally not repeated
//! here.

use std::path::Path;

use atto_studio::{
    is_atto_file, PaneId, StudioError, TabId, MAX_BUFFER_BYTES, MAX_SNAPSHOT_BYTES, MAX_TABS,
    MAX_TERMINAL_OUTPUT, MAX_UNDO,
};

/// Read the README, skipping fenced code blocks so that `#` lines inside
/// examples are not mistaken for headings.
fn readme_headings() -> Vec<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("README.md");
    let text = std::fs::read_to_string(path).expect("README.md must exist");
    let mut headings = Vec::new();
    let mut in_fence = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        if line.starts_with('#') {
            headings.push(line.to_string());
        }
    }
    headings
}

#[test]
fn readme_has_the_expected_h1() {
    let headings = readme_headings();
    assert_eq!(
        headings.first().map(String::as_str),
        Some("# atto-studio.rs")
    );
}

#[test]
fn readme_sections_exist_in_order() {
    let required = [
        "## Implementation status",
        "## Build and test",
        "## Verification record",
        "## Known limitations and non-claims",
        "## Scope and ownership",
        "## Planned capabilities",
        "## Security and correctness requirements",
        "## Initial acceptance criteria",
        "## Dependencies and integration",
        "## Roadmap",
        "## Contributing and licensing",
    ];
    let all_headings = readme_headings();
    let headings: Vec<&str> = all_headings
        .iter()
        .map(String::as_str)
        .filter(|h| h.starts_with("## "))
        .collect();
    let mut cursor = 0usize;
    for section in &required {
        let found = headings[cursor..]
            .iter()
            .position(|h| h == section)
            .unwrap_or_else(|| panic!("missing section {section:?}"));
        cursor += found + 1;
    }
    let unexpected: Vec<&&str> = headings
        .iter()
        .filter(|h| !required.contains(&**h))
        .collect();
    assert!(unexpected.is_empty(), "unexpected sections: {unexpected:?}");
}

#[test]
fn studio_error_codes_are_stable() {
    let expected = [
        (
            "stale_patch",
            StudioError::StalePatch {
                expected: 1,
                actual: 2,
            },
        ),
        ("dirty_buffer_conflict", StudioError::DirtyBufferConflict),
        ("invalid_range", StudioError::InvalidRange),
        ("too_large", StudioError::TooLarge),
        ("not_found", StudioError::NotFound),
        ("unsaved_changes", StudioError::UnsavedChanges),
        ("terminal_exited", StudioError::TerminalExited),
        ("invalid_terminal_size", StudioError::InvalidTerminalSize),
        ("external_change", StudioError::ExternalChange),
        ("tab_limit", StudioError::TabLimit),
        ("snapshot_corrupt", StudioError::SnapshotCorrupt),
        ("io", StudioError::Io),
        ("format_failed", StudioError::FormatFailed),
    ];
    for (code, error) in &expected {
        assert_eq!(error.code(), *code);
    }
    assert_eq!(expected.len(), 13, "the error surface has 13 variants");
}

#[test]
fn limit_constants_are_pinned() {
    assert_eq!(MAX_BUFFER_BYTES, 8 * 1024 * 1024);
    assert_eq!(MAX_UNDO, 256);
    assert_eq!(MAX_TABS, 256);
    assert_eq!(MAX_TERMINAL_OUTPUT, 65_536);
    assert_eq!(MAX_SNAPSHOT_BYTES, 8 * 1024 * 1024);
}

#[test]
fn tab_and_pane_ids_validate_the_same_way() {
    for valid in ["tab-1", "a.b_c", "pane:0", "X9"] {
        assert_eq!(TabId::new(valid).unwrap().as_str(), valid);
        assert_eq!(PaneId::new(valid).unwrap().as_str(), valid);
    }
    for invalid in ["", "has space", "has/slash", &"x".repeat(65)] {
        assert_eq!(TabId::new(invalid), Err(StudioError::NotFound));
        assert_eq!(PaneId::new(invalid), Err(StudioError::NotFound));
    }
    assert_eq!(
        TabId::new("x".repeat(64)).map(|id| id.as_str().len()),
        Ok(64)
    );
}

#[test]
fn atto_file_detection_is_extension_based_and_case_insensitive() {
    assert!(is_atto_file(Path::new("demo.atto")));
    assert!(is_atto_file(Path::new("deep/path/DEMO.ATTO")));
    assert!(!is_atto_file(Path::new("demo.rs")));
    assert!(!is_atto_file(Path::new("README")));
    assert!(!is_atto_file(Path::new(".atto")));
}
