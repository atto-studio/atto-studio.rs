//! Additive contract tests for `atto-studio` (public API only).

use atto_studio::{
    is_atto_file, user_approved, Edit, MockPty, PtyState, StudioError, TabId, TextBuffer, Workspace,
};
use std::path::{Path, PathBuf};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "atto-studio-additive-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

#[test]
fn is_atto_file_matches_extension_case_insensitively() {
    assert!(is_atto_file(Path::new("main.atto")));
    assert!(is_atto_file(Path::new("MAIN.ATTO")));
    assert!(!is_atto_file(Path::new("main.rs")));
    assert!(!is_atto_file(Path::new("atto")));
}

#[test]
fn tab_ids_validate_alphabet_and_length() {
    assert!(TabId::new("file-1").is_ok());
    assert!(TabId::new("").is_err());
    assert!(TabId::new("bad id").is_err());
    assert!(TabId::new("x".repeat(65)).is_err());
    assert_eq!(TabId::new("file-1").expect("id").as_str(), "file-1");
}

#[test]
fn text_buffer_edits_require_current_revision_and_undo_redo() {
    let mut buffer = TextBuffer::new("file.txt", "hello world").expect("buffer");
    assert!(!buffer.is_dirty());
    assert!(buffer
        .apply(
            1,
            &[Edit {
                offset: 0,
                delete: 5,
                insert: "hi".to_string()
            }]
        )
        .is_err());
    let revision = buffer
        .apply(
            0,
            &[Edit {
                offset: 0,
                delete: 5,
                insert: "hi".to_string(),
            }],
        )
        .expect("apply");
    assert_eq!(revision, 1);
    assert_eq!(buffer.text, "hi world");
    assert!(buffer.is_dirty());
    assert!(buffer.undo());
    assert_eq!(buffer.text, "hello world");
    assert!(buffer.redo());
    assert_eq!(buffer.text, "hi world");
    assert!(buffer.apply(99, &[]).is_err());
    // Revision is 3 after apply + undo + redo.
    assert!(matches!(
        buffer.apply(
            3,
            &[Edit {
                offset: 100,
                delete: 1,
                insert: "x".to_string()
            }]
        ),
        Err(StudioError::InvalidRange)
    ));
}

#[test]
fn agent_patch_refuses_dirty_buffer_without_approval() {
    let mut buffer = TextBuffer::new("file.txt", "base").expect("buffer");
    buffer
        .apply(
            0,
            &[Edit {
                offset: 0,
                delete: 0,
                insert: "x".to_string(),
            }],
        )
        .expect("edit");
    assert!(buffer.is_dirty());
    assert!(buffer
        .apply_agent_patch(
            1,
            &[Edit {
                offset: 0,
                delete: 0,
                insert: "y".to_string()
            }],
            None
        )
        .is_err());
    buffer
        .apply_agent_patch(
            1,
            &[Edit {
                offset: 0,
                delete: 0,
                insert: "y".to_string(),
            }],
            Some(user_approved()),
        )
        .expect("approved patch");
    assert_eq!(buffer.text, "yxbase");
}

#[test]
fn mock_pty_lifecycle_and_bounds() {
    assert!(MockPty::spawn("", 80, 24).is_err());
    assert!(MockPty::spawn("pty-1", 0, 24).is_err());
    assert!(MockPty::spawn("pty-1", 1001, 24).is_err());
    let mut pty = MockPty::spawn("pty-1", 80, 24).expect("spawn");
    assert_eq!(pty.state, PtyState::Running);
    pty.write(b"ls\n").expect("write");
    assert_eq!(pty.input, b"ls\n");
    pty.push_output(b"output");
    assert_eq!(pty.output, b"output");
    pty.resize(100, 30).expect("resize");
    assert_eq!((pty.cols, pty.rows), (100, 30));
    pty.exit(3);
    assert_eq!(pty.state, PtyState::Exited { code: 3 });
    assert!(pty.write(b"x").is_err());
    pty.close();
    assert_eq!(pty.state, PtyState::Closed);
    assert!(pty.output.is_empty());
}

#[test]
fn workspace_opens_terminal_and_tracks_panes() {
    let mut workspace = Workspace::new();
    assert_eq!(workspace.panes().len(), 1);
    let tab = workspace.open_terminal(80, 24).expect("terminal");
    assert!(workspace.terminal(&tab).is_ok());
    assert!(workspace.tabs().contains_key(&tab));
    assert!(workspace
        .open_file(temp_dir("missing").join("nope.txt"))
        .is_err());
}

#[test]
fn text_buffer_save_and_external_change_detection() {
    let dir = temp_dir("save");
    let path = dir.join("file.txt");
    std::fs::write(&path, b"on disk").expect("write");
    let mut buffer = TextBuffer::load(&path).expect("load");
    assert!(!buffer.is_dirty());
    assert!(!buffer.check_external_change(b"on disk").expect("check"));
    assert!(buffer.check_external_change(b"changed").expect("check"));
    buffer
        .apply(
            0,
            &[Edit {
                offset: 0,
                delete: 0,
                insert: "x".to_string(),
            }],
        )
        .expect("edit");
    buffer.save().expect("save");
    assert!(!buffer.is_dirty());
    assert_eq!(std::fs::read_to_string(&path).expect("read"), "xon disk");
}
