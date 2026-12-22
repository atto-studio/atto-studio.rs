//! Acceptance and negative tests for the headless studio workspace.

use atto_studio::{
    is_atto_file, user_approved, AgentSessionPolicy, CloseDecision, Edit, MockPty, Orientation,
    PtyState, StudioError, TabId, Workspace, MAX_SNAPSHOT_BYTES,
};
use std::path::PathBuf;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "atto-studio-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn insert(offset: usize, text: &str) -> Edit {
    Edit {
        offset,
        delete: 0,
        insert: text.into(),
    }
}

#[test]
fn open_edit_save_round_trip() {
    let dir = temp_dir("save");
    let path = dir.join("main.rs");
    std::fs::write(&path, "fn main() {}").expect("write");
    let mut workspace = Workspace::new();
    let tab = workspace.open_file(&path).expect("open");
    assert!(!workspace.buffer(&tab).expect("buffer").is_dirty());
    workspace
        .buffer_mut(&tab)
        .expect("buffer")
        .apply(0, &[insert(0, "// header\n")])
        .expect("edit");
    assert!(workspace.buffer(&tab).expect("buffer").is_dirty());
    workspace
        .buffer_mut(&tab)
        .expect("buffer")
        .save()
        .expect("save");
    assert!(!workspace.buffer(&tab).expect("buffer").is_dirty());
    assert_eq!(
        std::fs::read_to_string(&path).expect("read"),
        "// header\nfn main() {}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn stale_patch_is_rejected_and_buffer_unchanged() {
    let dir = temp_dir("stale");
    let path = dir.join("file.txt");
    std::fs::write(&path, "hello").expect("write");
    let mut workspace = Workspace::new();
    let tab = workspace.open_file(&path).expect("open");
    workspace
        .buffer_mut(&tab)
        .expect("buffer")
        .apply(0, &[insert(5, " world")])
        .expect("edit");
    let err = workspace
        .buffer_mut(&tab)
        .expect("buffer")
        .apply(0, &[insert(0, "stale")])
        .expect_err("stale");
    assert_eq!(
        err,
        StudioError::StalePatch {
            expected: 0,
            actual: 1
        }
    );
    assert_eq!(workspace.buffer(&tab).expect("buffer").text, "hello world");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn agent_patch_cannot_silently_overwrite_dirty_buffer() {
    let dir = temp_dir("dirty");
    let path = dir.join("file.txt");
    std::fs::write(&path, "hello").expect("write");
    let mut workspace = Workspace::new();
    let tab = workspace.open_file(&path).expect("open");
    workspace
        .buffer_mut(&tab)
        .expect("buffer")
        .apply(0, &[insert(5, " human")])
        .expect("edit");
    let err = workspace
        .buffer_mut(&tab)
        .expect("buffer")
        .apply_agent_patch(1, &[insert(0, "agent ")], None)
        .expect_err("dirty");
    assert_eq!(err, StudioError::DirtyBufferConflict);
    assert_eq!(workspace.buffer(&tab).expect("buffer").text, "hello human");
    workspace
        .buffer_mut(&tab)
        .expect("buffer")
        .apply_agent_patch(1, &[insert(0, "agent ")], Some(user_approved()))
        .expect("approved");
    assert_eq!(
        workspace.buffer(&tab).expect("buffer").text,
        "agent hello human"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn closing_dirty_buffer_requires_explicit_decision() {
    let dir = temp_dir("close");
    let path = dir.join("file.txt");
    std::fs::write(&path, "hello").expect("write");
    let mut workspace = Workspace::new();
    let tab = workspace.open_file(&path).expect("open");
    workspace
        .buffer_mut(&tab)
        .expect("buffer")
        .apply(0, &[insert(0, "x")])
        .expect("edit");
    assert_eq!(
        workspace
            .close_tab(&tab, CloseDecision::Keep)
            .expect_err("keep"),
        StudioError::UnsavedChanges
    );
    assert!(workspace.tabs().contains_key(&tab));
    workspace
        .close_tab(&tab, CloseDecision::Discard)
        .expect("discard");
    assert!(!workspace.tabs().contains_key(&tab));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn external_change_is_detected() {
    let dir = temp_dir("external");
    let path = dir.join("file.txt");
    std::fs::write(&path, "hello").expect("write");
    let mut workspace = Workspace::new();
    let tab = workspace.open_file(&path).expect("open");
    let buffer = workspace.buffer(&tab).expect("buffer");
    assert!(!buffer.check_external_change(b"hello").expect("check"));
    assert!(buffer.check_external_change(b"changed").expect("check"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn tabs_are_equal_and_can_be_split_and_moved() {
    let dir = temp_dir("tabs");
    let path = dir.join("file.txt");
    std::fs::write(&path, "hello").expect("write");
    let mut workspace = Workspace::new();
    let file = workspace.open_file(&path).expect("file");
    let terminal = workspace.open_terminal(80, 24).expect("terminal");
    let agent = workspace
        .open_agent("session-1", AgentSessionPolicy::DetachOnTabClose)
        .expect("agent");
    assert_eq!(workspace.tabs().len(), 3);
    let second = workspace.split(Orientation::Vertical).expect("split");
    workspace.move_tab(&terminal, &second, 0).expect("move");
    workspace.move_tab(&agent, &second, 1).expect("move");
    let pane = workspace.panes().get(&second).expect("pane");
    assert_eq!(pane.tabs.len(), 2);
    assert!(pane.tabs.contains(&terminal));
    assert!(workspace.tabs().contains_key(&file));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn terminal_process_exit_is_distinct_from_tab_closure() {
    let mut workspace = Workspace::new();
    let tab = workspace.open_terminal(80, 24).expect("terminal");
    workspace.terminal_mut(&tab).expect("pty").exit(7);
    assert_eq!(
        workspace.terminal(&tab).expect("pty").state,
        PtyState::Exited { code: 7 }
    );
    assert!(workspace.tabs().contains_key(&tab));
    assert_eq!(
        workspace
            .terminal_mut(&tab)
            .expect("pty")
            .write(b"x")
            .expect_err("exited"),
        StudioError::TerminalExited
    );
    workspace
        .close_tab(&tab, CloseDecision::Keep)
        .expect("close");
    assert!(!workspace.tabs().contains_key(&tab));
    assert!(workspace.terminal(&tab).is_err());
}

#[test]
fn terminal_resize_and_output_are_bounded() {
    let mut workspace = Workspace::new();
    let tab = workspace.open_terminal(80, 24).expect("terminal");
    let pty = workspace.terminal_mut(&tab).expect("pty");
    pty.resize(120, 40).expect("resize");
    assert_eq!((pty.cols, pty.rows), (120, 40));
    assert_eq!(
        pty.resize(0, 40).expect_err("zero"),
        StudioError::InvalidTerminalSize
    );
    pty.push_output(&vec![b'a'; atto_studio::MAX_TERMINAL_OUTPUT + 100]);
    assert_eq!(pty.output.len(), atto_studio::MAX_TERMINAL_OUTPUT);
    assert_eq!(
        MockPty::spawn("bad", 0, 1).expect_err("size"),
        StudioError::InvalidTerminalSize
    );
}

#[test]
fn agent_session_detaches_or_terminates_on_tab_close() {
    let mut workspace = Workspace::new();
    let detached = workspace
        .open_agent("detached", AgentSessionPolicy::DetachOnTabClose)
        .expect("agent");
    workspace
        .close_tab(&detached, CloseDecision::Keep)
        .expect("close");
    assert!(workspace.agents().get("detached").is_some_and(|s| s.alive));

    let terminated = workspace
        .open_agent("terminated", AgentSessionPolicy::TerminateOnTabClose)
        .expect("agent");
    workspace
        .close_tab(&terminated, CloseDecision::Keep)
        .expect("close");
    assert!(workspace.agents().get("terminated").is_none());
}

#[test]
fn restart_restores_tabs_dirty_buffers_and_sessions() {
    let dir = temp_dir("restore");
    let path = dir.join("file.txt");
    std::fs::write(&path, "hello").expect("write");
    let snapshot_path = dir.join("workspace.json");

    let mut workspace = Workspace::new();
    let file = workspace.open_file(&path).expect("open");
    workspace
        .buffer_mut(&file)
        .expect("buffer")
        .apply(0, &[insert(5, " unsaved")])
        .expect("edit");
    let terminal = workspace.open_terminal(100, 30).expect("terminal");
    workspace
        .open_agent("session-1", AgentSessionPolicy::DetachOnTabClose)
        .expect("agent");
    workspace.split(Orientation::Horizontal).expect("split");
    workspace.save_snapshot(&snapshot_path).expect("snapshot");

    let restored = Workspace::restore(&snapshot_path).expect("restore");
    assert_eq!(restored.tabs().len(), 3);
    assert_eq!(restored.panes().len(), 2);
    let buffer = restored.buffer(&file).expect("buffer");
    assert_eq!(buffer.text, "hello unsaved");
    assert!(buffer.is_dirty());
    assert_eq!(restored.terminal(&terminal).expect("pty").cols, 100);
    assert!(restored.agents().contains_key("session-1"));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn corrupt_and_oversized_snapshots_are_rejected() {
    let dir = temp_dir("corrupt");
    let snapshot = dir.join("workspace.json");
    std::fs::write(&snapshot, b"{not json").expect("write");
    assert_eq!(
        Workspace::restore(&snapshot).expect_err("corrupt").code(),
        "snapshot_corrupt"
    );
    std::fs::write(&snapshot, vec![b'a'; MAX_SNAPSHOT_BYTES + 1]).expect("write");
    assert_eq!(
        Workspace::restore(&snapshot).expect_err("oversized").code(),
        "too_large"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn undo_and_redo_are_versioned() {
    let dir = temp_dir("undo");
    let path = dir.join("file.txt");
    std::fs::write(&path, "abc").expect("write");
    let mut workspace = Workspace::new();
    let tab = workspace.open_file(&path).expect("open");
    let buffer = workspace.buffer_mut(&tab).expect("buffer");
    buffer.apply(0, &[insert(3, "d")]).expect("edit");
    assert_eq!(buffer.revision, 1);
    assert!(buffer.undo());
    assert_eq!(buffer.text, "abc");
    assert_eq!(buffer.revision, 2);
    assert!(buffer.redo());
    assert_eq!(buffer.text, "abcd");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn atto_files_and_fixtures_are_recognized() {
    assert!(is_atto_file(&PathBuf::from("src/main.atto")));
    assert!(is_atto_file(&PathBuf::from("MAIN.ATTO")));
    assert!(!is_atto_file(&PathBuf::from("src/main.rs")));
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/atto-demo/main.atto");
    assert!(fixture.exists());
    assert!(std::fs::read_to_string(fixture)
        .expect("read fixture")
        .contains("pub fnc main"));
}

#[test]
fn duplicate_file_tab_is_reused() {
    let dir = temp_dir("dupe");
    let path = dir.join("file.txt");
    std::fs::write(&path, "hello").expect("write");
    let mut workspace = Workspace::new();
    let first = workspace.open_file(&path).expect("open");
    let second = workspace.open_file(&path).expect("open again");
    assert_eq!(first, second);
    assert_eq!(workspace.tabs().len(), 1);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn invalid_tab_ids_are_rejected() {
    assert!(TabId::new("ok-1").is_ok());
    assert!(TabId::new("").is_err());
    assert!(TabId::new("bad id").is_err());
}

#[test]
fn agent_review_cannot_overwrite_intervening_unsaved_edits() {
    let dir = temp_dir("review");
    let path = dir.join("main.rs");
    std::fs::write(&path, "base").expect("write");
    let mut workspace = Workspace::new();
    let tab = workspace.open_file(&path).expect("open");
    workspace
        .buffer_mut(&tab)
        .expect("buffer")
        .apply(0, &[insert(4, " unsaved")])
        .expect("human edit");
    let stale = [Edit {
        offset: 0,
        delete: 12,
        insert: "agent".into(),
    }];
    assert_eq!(
        workspace
            .buffer_mut(&tab)
            .expect("buffer")
            .apply_agent_patch(1, &stale, None),
        Err(StudioError::DirtyBufferConflict)
    );
    assert_eq!(workspace.buffer(&tab).expect("buffer").text, "base unsaved");
    assert_eq!(
        workspace
            .buffer_mut(&tab)
            .expect("buffer")
            .apply_agent_patch(0, &stale, Some(user_approved())),
        Err(StudioError::StalePatch {
            expected: 0,
            actual: 1
        })
    );
    assert_eq!(workspace.buffer(&tab).expect("buffer").text, "base unsaved");
    workspace
        .buffer_mut(&tab)
        .expect("buffer")
        .apply_agent_patch(1, &stale, Some(user_approved()))
        .expect("reviewed patch at current revision");
    assert_eq!(workspace.buffer(&tab).expect("buffer").text, "agent");
    std::fs::remove_dir_all(&dir).ok();
}
