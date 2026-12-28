//! Headless end-to-end scenario: open, edit, format-on-save, diagnose,
//! run a terminal and an agent concurrently, snapshot and restore.
//!
//! This is the desktop-app e2e harness without a GUI renderer: it drives
//! the same `Workspace` core the renderer will use. GUI rendering itself
//! remains NOT_EXECUTED.

use atto_studio::diagnostics::{check_source, has_errors};
use atto_studio::format::{format_on_save, FormatOutcome};
use atto_studio::{AgentSessionPolicy, CloseDecision, Edit, Workspace};

fn temp_path(name: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!(
        "atto-studio-e2e-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    path
}

#[test]
fn full_editor_session_round_trip() {
    let path = temp_path("main.atto");
    std::fs::write(
        &path,
        "use namespace demo;\n\nfnc main(): int {\nreturn 42;\n}\n",
    )
    .expect("seed file");

    let mut workspace = Workspace::new();
    let tab = workspace.open_file(&path).expect("open file");
    // Diagnostics are clean before formatting.
    assert!(!has_errors(&check_source(
        &workspace.buffer(&tab).expect("buffer").text
    )));

    // Format on save.
    let outcome =
        format_on_save(workspace.buffer_mut(&tab).expect("buffer mut"), 0).expect("format on save");
    assert_eq!(outcome, FormatOutcome::Reformatted { revision: 1 });
    assert!(workspace
        .buffer(&tab)
        .expect("buffer")
        .text
        .contains("  return 42;"));

    // Stale patch is rejected without mutation.
    let before = workspace.buffer(&tab).expect("buffer").text.clone();
    assert!(workspace
        .buffer_mut(&tab)
        .expect("buffer mut")
        .apply(
            0,
            &[Edit {
                offset: 0,
                delete: 0,
                insert: "x".to_string()
            }]
        )
        .is_err());
    assert_eq!(workspace.buffer(&tab).expect("buffer").text, before);

    // Terminal and agent run concurrently with the file tab.
    let term = workspace.open_terminal(80, 24).expect("terminal");
    workspace
        .terminal_mut(&term)
        .expect("terminal mut")
        .write(b"atto run main.atto\n")
        .expect("terminal write");
    let agent = workspace
        .open_agent("session-1", AgentSessionPolicy::DetachOnTabClose)
        .expect("agent");
    workspace
        .close_tab(&agent, CloseDecision::Keep)
        .expect("close agent");
    assert!(workspace.agents().contains_key("session-1"));

    // Snapshot and restore preserves unsaved content and tabs.
    let snapshot_path = temp_path("snapshot.json");
    workspace.save_snapshot(&snapshot_path).expect("snapshot");
    let restored = Workspace::restore(&snapshot_path).expect("restore");
    assert_eq!(restored.tabs().len(), 2);
    assert!(restored
        .buffer(&tab)
        .expect("restored buffer")
        .text
        .contains("  return 42;"));

    // Clean up.
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&snapshot_path);
}

#[test]
fn diagnostics_flag_broken_edit_before_save() {
    let path = temp_path("broken.atto");
    std::fs::write(&path, "fnc main() {\n  return 1;\n").expect("seed");
    let mut workspace = Workspace::new();
    let tab = workspace.open_file(&path).expect("open");
    let diagnostics = check_source(&workspace.buffer(&tab).expect("buffer").text);
    assert!(has_errors(&diagnostics));
    assert!(diagnostics.iter().any(|d| d.code == "missing_return_type"));
    assert!(diagnostics.iter().any(|d| d.code == "unbalanced_delimiter"));
    let _ = std::fs::remove_file(&path);
}
