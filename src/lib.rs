//! Headless workspace core for the [Atto Studio](https://github.com/atto-studio) desktop IDE.
//!
//! This crate implements the editor/agent/terminal model without a GUI toolkit:
//! versioned buffers, equal tab types, split panes, PTY lifecycle, agent session
//! detaching, versioned adapters for atto-lang tooling and restart restoration.
//! The window shell and text-frame renderer live in [`gui`]; the
//! native window front end lives in [`native`] behind the `native`
//! feature (minifb's safe window API over Cocoa/Win32/X11, no
//! `unsafe` in this crate). No Electron or mandatory webview is
//! involved.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod acol;
pub mod atto_tools;
pub mod coverage;
pub mod debugger;
pub mod debugger_semantic_v1;
pub mod diagnostics;
pub mod format;
pub mod gui;
pub mod integrations;
pub mod mcp_servers;
#[cfg(feature = "native")]
pub mod native;
pub mod profiler;
pub mod runner;
pub mod tools;
#[cfg(feature = "tui")]
pub mod tui;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

/// Maximum buffer size (8 MiB).
pub const MAX_BUFFER_BYTES: usize = 8 * 1024 * 1024;
/// Maximum undo entries.
pub const MAX_UNDO: usize = 256;
/// Maximum tabs.
pub const MAX_TABS: usize = 256;
/// Maximum terminal output retained (64 KiB).
pub const MAX_TERMINAL_OUTPUT: usize = 65_536;
/// Maximum snapshot size (8 MiB).
pub const MAX_SNAPSHOT_BYTES: usize = 8 * 1024 * 1024;

/// Stable error type for the workspace core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StudioError {
    /// Buffer revision did not match.
    StalePatch {
        /// Expected revision.
        expected: u64,
        /// Current revision.
        actual: u64,
    },
    /// An agent patch would overwrite a dirty buffer without approval.
    DirtyBufferConflict,
    /// Edit range is invalid.
    InvalidRange,
    /// Buffer or snapshot exceeds the size bound.
    TooLarge,
    /// Tab or session does not exist.
    NotFound,
    /// Closing a dirty buffer requires an explicit decision.
    UnsavedChanges,
    /// Terminal is no longer running.
    TerminalExited,
    /// Invalid terminal size.
    InvalidTerminalSize,
    /// The on-disk file changed underneath the buffer.
    ExternalChange,
    /// Tab limit reached.
    TabLimit,
    /// Snapshot is corrupt.
    SnapshotCorrupt,
    /// Filesystem operation failed.
    Io,
    /// Source could not be formatted.
    FormatFailed,
}

impl StudioError {
    /// Stable snake_case code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::StalePatch { .. } => "stale_patch",
            Self::DirtyBufferConflict => "dirty_buffer_conflict",
            Self::InvalidRange => "invalid_range",
            Self::TooLarge => "too_large",
            Self::NotFound => "not_found",
            Self::UnsavedChanges => "unsaved_changes",
            Self::TerminalExited => "terminal_exited",
            Self::InvalidTerminalSize => "invalid_terminal_size",
            Self::ExternalChange => "external_change",
            Self::TabLimit => "tab_limit",
            Self::SnapshotCorrupt => "snapshot_corrupt",
            Self::Io => "io",
            Self::FormatFailed => "format_failed",
        }
    }
}

impl fmt::Display for StudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::StalePatch { .. } => "stale buffer patch",
            Self::DirtyBufferConflict => "agent patch would overwrite unsaved edits",
            Self::InvalidRange => "invalid edit range",
            Self::TooLarge => "content exceeds size limit",
            Self::NotFound => "not found",
            Self::UnsavedChanges => "buffer has unsaved changes",
            Self::TerminalExited => "terminal process has exited",
            Self::InvalidTerminalSize => "invalid terminal size",
            Self::ExternalChange => "file changed on disk",
            Self::TabLimit => "tab limit reached",
            Self::SnapshotCorrupt => "snapshot is corrupt",
            Self::Io => "filesystem error",
            Self::FormatFailed => "source could not be formatted",
        })
    }
}

impl std::error::Error for StudioError {}

/// One text edit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    /// Byte offset on a UTF-8 boundary.
    pub offset: usize,
    /// Bytes to delete.
    pub delete: usize,
    /// Text to insert.
    pub insert: String,
}

/// Explicit user approval token required to overwrite dirty buffers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApprovalToken(());

/// Create an approval token. Only call after a user explicitly approved the write.
#[must_use]
pub fn user_approved() -> ApprovalToken {
    ApprovalToken(())
}

fn check_range(text: &str, offset: usize, delete: usize) -> Result<(), StudioError> {
    let end = offset
        .checked_add(delete)
        .ok_or(StudioError::InvalidRange)?;
    if end > text.len() || !text.is_char_boundary(offset) || !text.is_char_boundary(end) {
        return Err(StudioError::InvalidRange);
    }
    Ok(())
}

/// Versioned, undoable text buffer with an on-disk baseline.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextBuffer {
    /// File path.
    pub path: PathBuf,
    /// Current revision.
    pub revision: u64,
    /// Current text.
    pub text: String,
    /// Last saved text.
    saved_text: String,
    /// SHA-256 of the saved bytes.
    saved_hash: [u8; 32],
    undo: Vec<String>,
    redo: Vec<String>,
}

impl TextBuffer {
    /// Create a buffer from text loaded from `path`.
    pub fn new(path: impl Into<PathBuf>, text: impl Into<String>) -> Result<Self, StudioError> {
        let path = path.into();
        let text = text.into();
        if path.as_os_str().is_empty() || text.len() > MAX_BUFFER_BYTES {
            return Err(StudioError::TooLarge);
        }
        let saved_hash: [u8; 32] = Sha256::digest(text.as_bytes()).into();
        Ok(Self {
            path,
            revision: 0,
            text: text.clone(),
            saved_text: text,
            saved_hash,
            undo: Vec::new(),
            redo: Vec::new(),
        })
    }

    /// Load a file from disk with a size bound.
    pub fn load(path: impl Into<PathBuf>) -> Result<Self, StudioError> {
        let path = path.into();
        let metadata = std::fs::metadata(&path).map_err(|_| StudioError::Io)?;
        if metadata.len() > MAX_BUFFER_BYTES as u64 {
            return Err(StudioError::TooLarge);
        }
        let bytes = std::fs::read(&path).map_err(|_| StudioError::Io)?;
        let text = String::from_utf8(bytes).map_err(|_| StudioError::Io)?;
        Self::new(path, text)
    }

    /// Whether the buffer differs from its saved baseline.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.text != self.saved_text
    }

    /// Apply an edit with an expected revision. On error the buffer is unchanged.
    pub fn apply(&mut self, expected_revision: u64, edits: &[Edit]) -> Result<u64, StudioError> {
        if expected_revision != self.revision {
            return Err(StudioError::StalePatch {
                expected: expected_revision,
                actual: self.revision,
            });
        }
        let mut text = self.text.clone();
        for edit in edits {
            check_range(&text, edit.offset, edit.delete)?;
            text.replace_range(edit.offset..edit.offset + edit.delete, &edit.insert);
            if text.len() > MAX_BUFFER_BYTES {
                return Err(StudioError::TooLarge);
            }
        }
        self.push_undo();
        self.text = text;
        self.revision = self.revision.saturating_add(1);
        self.redo.clear();
        Ok(self.revision)
    }

    /// Apply an agent-proposed patch, refusing dirty buffers unless approved.
    pub fn apply_agent_patch(
        &mut self,
        expected_revision: u64,
        edits: &[Edit],
        approval: Option<ApprovalToken>,
    ) -> Result<u64, StudioError> {
        if self.is_dirty() && approval.is_none() {
            return Err(StudioError::DirtyBufferConflict);
        }
        self.apply(expected_revision, edits)
    }

    /// Undo the last edit.
    pub fn undo(&mut self) -> bool {
        let Some(previous) = self.undo.pop() else {
            return false;
        };
        self.redo.push(self.text.clone());
        self.text = previous;
        self.revision = self.revision.saturating_add(1);
        true
    }

    /// Redo the last undone edit.
    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.push_undo();
        self.text = next;
        self.revision = self.revision.saturating_add(1);
        true
    }

    fn push_undo(&mut self) {
        self.undo.push(self.text.clone());
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
    }

    /// Detect an external modification relative to the saved baseline.
    pub fn check_external_change(&self, on_disk: &[u8]) -> Result<bool, StudioError> {
        if on_disk.len() > MAX_BUFFER_BYTES {
            return Err(StudioError::TooLarge);
        }
        let hash: [u8; 32] = Sha256::digest(on_disk).into();
        Ok(hash != self.saved_hash)
    }

    /// Save atomically (temp file + rename) and update the baseline.
    pub fn save(&mut self) -> Result<(), StudioError> {
        if self.text.len() > MAX_BUFFER_BYTES {
            return Err(StudioError::TooLarge);
        }
        let parent = self.path.parent().ok_or(StudioError::Io)?;
        let file_name = self
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(StudioError::Io)?;
        let temp = parent.join(format!(".{file_name}.atto-save-{}", std::process::id()));
        std::fs::write(&temp, self.text.as_bytes()).map_err(|_| StudioError::Io)?;
        std::fs::rename(&temp, &self.path).map_err(|_| {
            std::fs::remove_file(&temp).ok();
            StudioError::Io
        })?;
        self.saved_text = self.text.clone();
        self.saved_hash = Sha256::digest(self.text.as_bytes()).into();
        Ok(())
    }

    /// Restore a buffer from a snapshot, recomputing the saved hash.
    fn from_snapshot(snapshot: BufferSnapshot) -> Result<Self, StudioError> {
        let mut buffer = Self::new(snapshot.path, snapshot.text)?;
        buffer.revision = snapshot.revision;
        buffer.saved_text = snapshot.saved_text;
        buffer.saved_hash = Sha256::digest(buffer.saved_text.as_bytes()).into();
        buffer.undo = snapshot.undo;
        buffer.redo = snapshot.redo;
        Ok(buffer)
    }
}

/// Tab identity.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct TabId(String);

impl TabId {
    /// Validate a tab id.
    pub fn new(value: impl Into<String>) -> Result<Self, StudioError> {
        let value = value.into();
        if value.is_empty()
            || value.len() > 64
            || !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
        {
            return Err(StudioError::NotFound);
        }
        Ok(Self(value))
    }

    /// Borrow as a string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for TabId {
    type Error = StudioError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}
impl From<TabId> for String {
    fn from(value: TabId) -> Self {
        value.0
    }
}

/// Pane identity.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PaneId(String);

impl PaneId {
    /// Validate a pane id.
    pub fn new(value: impl Into<String>) -> Result<Self, StudioError> {
        let value = value.into();
        if value.is_empty()
            || value.len() > 64
            || !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
        {
            return Err(StudioError::NotFound);
        }
        Ok(Self(value))
    }

    /// Borrow as a string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for PaneId {
    type Error = StudioError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}
impl From<PaneId> for String {
    fn from(value: PaneId) -> Self {
        value.0
    }
}

/// Split orientation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Orientation {
    /// Panes side by side.
    Horizontal,
    /// Panes stacked.
    Vertical,
}

/// Terminal process state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum PtyState {
    /// Running.
    Running,
    /// Process exited; the tab may remain open.
    Exited {
        /// Exit code.
        code: i32,
    },
    /// Tab closed; process cleaned up.
    Closed,
}

/// Deterministic PTY model used by the core and tests.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MockPty {
    /// Stable pty id.
    pub pty_id: String,
    /// Columns.
    pub cols: u16,
    /// Rows.
    pub rows: u16,
    /// Process state.
    pub state: PtyState,
    /// Retained output.
    pub output: Vec<u8>,
    /// Bytes written by the UI.
    pub input: Vec<u8>,
}

impl MockPty {
    /// Spawn a pseudo-terminal model.
    pub fn spawn(pty_id: impl Into<String>, cols: u16, rows: u16) -> Result<Self, StudioError> {
        let pty_id = pty_id.into();
        if pty_id.is_empty() || pty_id.len() > 64 {
            return Err(StudioError::NotFound);
        }
        if cols == 0 || rows == 0 || cols > 1000 || rows > 1000 {
            return Err(StudioError::InvalidTerminalSize);
        }
        Ok(Self {
            pty_id,
            cols,
            rows,
            state: PtyState::Running,
            output: Vec::new(),
            input: Vec::new(),
        })
    }

    /// Write input to a running process.
    pub fn write(&mut self, bytes: &[u8]) -> Result<(), StudioError> {
        if self.state != PtyState::Running {
            return Err(StudioError::TerminalExited);
        }
        if self.input.len().saturating_add(bytes.len()) > MAX_TERMINAL_OUTPUT {
            return Err(StudioError::TooLarge);
        }
        self.input.extend_from_slice(bytes);
        Ok(())
    }

    /// Resize the terminal.
    pub fn resize(&mut self, cols: u16, rows: u16) -> Result<(), StudioError> {
        if cols == 0 || rows == 0 || cols > 1000 || rows > 1000 {
            return Err(StudioError::InvalidTerminalSize);
        }
        if self.state != PtyState::Running {
            return Err(StudioError::TerminalExited);
        }
        self.cols = cols;
        self.rows = rows;
        Ok(())
    }

    /// Append output, keeping only the most recent [`MAX_TERMINAL_OUTPUT`] bytes.
    pub fn push_output(&mut self, bytes: &[u8]) {
        self.output.extend_from_slice(bytes);
        if self.output.len() > MAX_TERMINAL_OUTPUT {
            let excess = self.output.len() - MAX_TERMINAL_OUTPUT;
            self.output.drain(..excess);
        }
    }

    /// Record process exit. The tab stays open.
    pub fn exit(&mut self, code: i32) {
        self.state = PtyState::Exited { code };
    }

    /// Close the tab and terminate the process.
    pub fn close(&mut self) {
        self.state = PtyState::Closed;
        self.output.clear();
        self.input.clear();
    }
}

/// Agent session lifecycle policy when its tab closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentSessionPolicy {
    /// Session survives tab closure.
    DetachOnTabClose,
    /// Session is terminated with the tab.
    TerminateOnTabClose,
}

/// Agent session state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentSession {
    /// Session identifier.
    pub session_id: String,
    /// Lifecycle policy.
    pub policy: AgentSessionPolicy,
    /// Whether the session is alive.
    pub alive: bool,
}

/// Tab kinds are first-class and equal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TabKind {
    /// Source file.
    File {
        /// Tab id doubles as buffer id.
        path: PathBuf,
    },
    /// Agent chat.
    Agent {
        /// Session identifier.
        session_id: String,
    },
    /// Terminal.
    Terminal {
        /// Pty identifier.
        pty_id: String,
    },
}

/// A tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tab {
    /// Identity.
    pub id: TabId,
    /// Kind and payload.
    pub kind: TabKind,
}

/// A pane holding tabs.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pane {
    /// Identity.
    pub id: PaneId,
    /// Tabs in display order.
    pub tabs: Vec<TabId>,
    /// Active tab.
    pub active: Option<TabId>,
    /// Split orientation relative to the previous pane.
    pub orientation: Orientation,
}

/// Decision when closing a dirty buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseDecision {
    /// Refuse the close.
    Keep,
    /// Discard unsaved edits.
    Discard,
}

/// Snapshot of a buffer.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BufferSnapshot {
    path: PathBuf,
    revision: u64,
    text: String,
    saved_text: String,
    undo: Vec<String>,
    redo: Vec<String>,
}

/// Serializable workspace snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceSnapshot {
    /// Schema version.
    pub schema_version: u32,
    /// Panes.
    pub panes: Vec<Pane>,
    /// Tabs.
    pub tabs: Vec<Tab>,
    /// Buffers keyed by tab id string.
    buffers: BTreeMap<String, BufferSnapshot>,
    /// Terminals keyed by pty id.
    pub terminals: BTreeMap<String, MockPty>,
    /// Agent sessions keyed by session id.
    pub agents: BTreeMap<String, AgentSession>,
    /// Active pane.
    pub active_pane: PaneId,
}

/// Headless workspace.
#[derive(Debug)]
pub struct Workspace {
    panes: BTreeMap<PaneId, Pane>,
    tabs: BTreeMap<TabId, Tab>,
    buffers: BTreeMap<TabId, TextBuffer>,
    terminals: BTreeMap<String, MockPty>,
    agents: BTreeMap<String, AgentSession>,
    active_pane: PaneId,
    next_id: u64,
}

impl Default for Workspace {
    fn default() -> Self {
        Self::new()
    }
}

impl Workspace {
    /// Create a workspace with one pane.
    #[must_use]
    pub fn new() -> Self {
        let pane_id = PaneId::new("pane-1").unwrap_or_else(|_| PaneId("pane-1".into()));
        let pane = Pane {
            id: pane_id.clone(),
            tabs: Vec::new(),
            active: None,
            orientation: Orientation::Horizontal,
        };
        let mut panes = BTreeMap::new();
        panes.insert(pane_id.clone(), pane);
        Self {
            panes,
            tabs: BTreeMap::new(),
            buffers: BTreeMap::new(),
            terminals: BTreeMap::new(),
            agents: BTreeMap::new(),
            active_pane: pane_id,
            next_id: 1,
        }
    }

    /// Open a file tab. Returns an existing tab if the path is already open.
    pub fn open_file(&mut self, path: impl Into<PathBuf>) -> Result<TabId, StudioError> {
        let path = path.into();
        if let Some((id, _)) = self.tabs.iter().find(
            |(_, tab)| matches!(&tab.kind, TabKind::File { path: existing } if existing == &path),
        ) {
            return Ok(id.clone());
        }
        let buffer = TextBuffer::load(&path)?;
        let id = self.allocate_id("file")?;
        self.buffers.insert(id.clone(), buffer);
        self.insert_tab(Tab {
            id: id.clone(),
            kind: TabKind::File { path },
        })?;
        Ok(id)
    }

    fn allocate_id(&mut self, prefix: &str) -> Result<TabId, StudioError> {
        if self.tabs.len() >= MAX_TABS {
            return Err(StudioError::TabLimit);
        }
        let id = TabId::new(format!("{prefix}-{}", self.next_id))?;
        self.next_id = self.next_id.saturating_add(1);
        Ok(id)
    }

    fn insert_tab(&mut self, tab: Tab) -> Result<(), StudioError> {
        if self.tabs.len() >= MAX_TABS {
            return Err(StudioError::TabLimit);
        }
        let pane = self
            .panes
            .get_mut(&self.active_pane)
            .ok_or(StudioError::NotFound)?;
        pane.tabs.push(tab.id.clone());
        pane.active = Some(tab.id.clone());
        self.tabs.insert(tab.id.clone(), tab);
        Ok(())
    }

    /// Open a terminal tab.
    pub fn open_terminal(&mut self, cols: u16, rows: u16) -> Result<TabId, StudioError> {
        let id = self.allocate_id("term")?;
        let pty = MockPty::spawn(id.as_str().to_string(), cols, rows)?;
        self.terminals.insert(pty.pty_id.clone(), pty);
        self.insert_tab(Tab {
            id: id.clone(),
            kind: TabKind::Terminal {
                pty_id: id.as_str().to_string(),
            },
        })?;
        Ok(id)
    }

    /// Open an agent chat tab.
    pub fn open_agent(
        &mut self,
        session_id: impl Into<String>,
        policy: AgentSessionPolicy,
    ) -> Result<TabId, StudioError> {
        let session_id = session_id.into();
        if session_id.is_empty() || session_id.len() > 64 {
            return Err(StudioError::NotFound);
        }
        let id = self.allocate_id("agent")?;
        self.agents.insert(
            session_id.clone(),
            AgentSession {
                session_id: session_id.clone(),
                policy,
                alive: true,
            },
        );
        self.insert_tab(Tab {
            id: id.clone(),
            kind: TabKind::Agent { session_id },
        })?;
        Ok(id)
    }

    /// Borrow a buffer by tab id.
    pub fn buffer(&self, id: &TabId) -> Result<&TextBuffer, StudioError> {
        self.buffers.get(id).ok_or(StudioError::NotFound)
    }

    /// Mutably borrow a buffer by tab id.
    pub fn buffer_mut(&mut self, id: &TabId) -> Result<&mut TextBuffer, StudioError> {
        self.buffers.get_mut(id).ok_or(StudioError::NotFound)
    }

    /// Borrow a terminal by tab id.
    pub fn terminal(&self, id: &TabId) -> Result<&MockPty, StudioError> {
        let tab = self.tabs.get(id).ok_or(StudioError::NotFound)?;
        match &tab.kind {
            TabKind::Terminal { pty_id } => self.terminals.get(pty_id).ok_or(StudioError::NotFound),
            _ => Err(StudioError::NotFound),
        }
    }

    /// Mutably borrow a terminal by tab id.
    pub fn terminal_mut(&mut self, id: &TabId) -> Result<&mut MockPty, StudioError> {
        let pty_id = match self.tabs.get(id).map(|tab| &tab.kind) {
            Some(TabKind::Terminal { pty_id }) => pty_id.clone(),
            _ => return Err(StudioError::NotFound),
        };
        self.terminals.get_mut(&pty_id).ok_or(StudioError::NotFound)
    }

    /// Agent session by tab id.
    pub fn agent(&self, id: &TabId) -> Result<&AgentSession, StudioError> {
        let session_id = match self.tabs.get(id).map(|tab| &tab.kind) {
            Some(TabKind::Agent { session_id }) => session_id,
            _ => return Err(StudioError::NotFound),
        };
        self.agents.get(session_id).ok_or(StudioError::NotFound)
    }

    /// Split the active pane, returning the new pane id.
    pub fn split(&mut self, orientation: Orientation) -> Result<PaneId, StudioError> {
        let next_number = self.panes.len() + 1;
        let id = PaneId::new(format!("pane-{next_number}"))?;
        let pane = Pane {
            id: id.clone(),
            tabs: Vec::new(),
            active: None,
            orientation,
        };
        self.panes.insert(id.clone(), pane);
        self.active_pane = id.clone();
        Ok(id)
    }

    /// Move a tab to another pane at `index` (clamped to the pane length).
    pub fn move_tab(
        &mut self,
        tab: &TabId,
        target: &PaneId,
        index: usize,
    ) -> Result<(), StudioError> {
        if !self.tabs.contains_key(tab) || !self.panes.contains_key(target) {
            return Err(StudioError::NotFound);
        }
        for pane in self.panes.values_mut() {
            pane.tabs.retain(|id| id != tab);
            if pane.active.as_ref() == Some(tab) {
                pane.active = pane.tabs.last().cloned();
            }
        }
        let pane = self.panes.get_mut(target).ok_or(StudioError::NotFound)?;
        let index = index.min(pane.tabs.len());
        pane.tabs.insert(index, tab.clone());
        pane.active = Some(tab.clone());
        Ok(())
    }

    /// Close a tab. Dirty buffers require `Discard`; terminals are cleaned up;
    /// agent sessions follow their lifecycle policy.
    pub fn close_tab(&mut self, tab: &TabId, decision: CloseDecision) -> Result<(), StudioError> {
        let kind = self
            .tabs
            .get(tab)
            .map(|tab| tab.kind.clone())
            .ok_or(StudioError::NotFound)?;
        match kind {
            TabKind::File { .. } => {
                if let Some(buffer) = self.buffers.get(tab) {
                    if buffer.is_dirty() && decision != CloseDecision::Discard {
                        return Err(StudioError::UnsavedChanges);
                    }
                }
                self.buffers.remove(tab);
            }
            TabKind::Terminal { pty_id } => {
                if let Some(pty) = self.terminals.get_mut(&pty_id) {
                    pty.close();
                }
                self.terminals.remove(&pty_id);
            }
            TabKind::Agent { session_id } => {
                if let Some(session) = self.agents.get_mut(&session_id) {
                    match session.policy {
                        AgentSessionPolicy::DetachOnTabClose => {
                            session.alive = true;
                        }
                        AgentSessionPolicy::TerminateOnTabClose => {
                            session.alive = false;
                            self.agents.remove(&session_id);
                        }
                    }
                }
            }
        }
        self.tabs.remove(tab);
        for pane in self.panes.values_mut() {
            pane.tabs.retain(|id| id != tab);
            if pane.active.as_ref() == Some(tab) {
                pane.active = pane.tabs.last().cloned();
            }
        }
        Ok(())
    }

    /// Active pane.
    #[must_use]
    pub fn active_pane(&self) -> &PaneId {
        &self.active_pane
    }

    /// The active tab of the active pane, if any.
    #[must_use]
    pub fn active_tab(&self) -> Option<TabId> {
        self.panes
            .get(&self.active_pane)
            .and_then(|pane| pane.active.clone())
    }

    /// Make `tab` the active tab of the active pane.
    pub fn activate_tab(&mut self, tab: &TabId) -> Result<(), StudioError> {
        if !self.tabs.contains_key(tab) {
            return Err(StudioError::NotFound);
        }
        let pane = self
            .panes
            .get_mut(&self.active_pane)
            .ok_or(StudioError::NotFound)?;
        pane.active = Some(tab.clone());
        Ok(())
    }

    /// Panes.
    #[must_use]
    pub fn panes(&self) -> &BTreeMap<PaneId, Pane> {
        &self.panes
    }

    /// Tabs.
    #[must_use]
    pub fn tabs(&self) -> &BTreeMap<TabId, Tab> {
        &self.tabs
    }

    /// Agents that are still alive, including detached sessions.
    #[must_use]
    pub fn agents(&self) -> &BTreeMap<String, AgentSession> {
        &self.agents
    }

    /// Create a serializable snapshot, including unsaved buffer content.
    #[must_use]
    pub fn snapshot(&self) -> WorkspaceSnapshot {
        let buffers = self
            .buffers
            .iter()
            .map(|(id, buffer)| {
                (
                    id.as_str().to_string(),
                    BufferSnapshot {
                        path: buffer.path.clone(),
                        revision: buffer.revision,
                        text: buffer.text.clone(),
                        saved_text: buffer.saved_text.clone(),
                        undo: buffer.undo.clone(),
                        redo: buffer.redo.clone(),
                    },
                )
            })
            .collect();
        WorkspaceSnapshot {
            schema_version: 1,
            panes: self.panes.values().cloned().collect(),
            tabs: self.tabs.values().cloned().collect(),
            buffers,
            terminals: self.terminals.clone(),
            agents: self.agents.clone(),
            active_pane: self.active_pane.clone(),
        }
    }

    /// Save a snapshot atomically.
    pub fn save_snapshot(&self, path: &Path) -> Result<(), StudioError> {
        let bytes =
            serde_json::to_vec(&self.snapshot()).map_err(|_| StudioError::SnapshotCorrupt)?;
        if bytes.len() > MAX_SNAPSHOT_BYTES {
            return Err(StudioError::TooLarge);
        }
        let temp = path.with_extension(format!("tmp-{}", std::process::id()));
        std::fs::write(&temp, &bytes).map_err(|_| StudioError::Io)?;
        std::fs::rename(&temp, path).map_err(|_| StudioError::Io)
    }

    /// Restore a workspace from a snapshot file with a size bound.
    pub fn restore(path: &Path) -> Result<Self, StudioError> {
        let metadata = std::fs::metadata(path).map_err(|_| StudioError::Io)?;
        if metadata.len() > MAX_SNAPSHOT_BYTES as u64 {
            return Err(StudioError::TooLarge);
        }
        let bytes = std::fs::read(path).map_err(|_| StudioError::Io)?;
        let snapshot: WorkspaceSnapshot =
            serde_json::from_slice(&bytes).map_err(|_| StudioError::SnapshotCorrupt)?;
        Self::from_snapshot(snapshot)
    }

    fn from_snapshot(snapshot: WorkspaceSnapshot) -> Result<Self, StudioError> {
        if snapshot.schema_version != 1 || snapshot.panes.is_empty() {
            return Err(StudioError::SnapshotCorrupt);
        }
        let mut panes = BTreeMap::new();
        for pane in snapshot.panes {
            if panes.insert(pane.id.clone(), pane).is_some() {
                return Err(StudioError::SnapshotCorrupt);
            }
        }
        if !panes.contains_key(&snapshot.active_pane) {
            return Err(StudioError::SnapshotCorrupt);
        }
        let mut tabs = BTreeMap::new();
        for tab in snapshot.tabs {
            if tabs.insert(tab.id.clone(), tab).is_some() {
                return Err(StudioError::SnapshotCorrupt);
            }
        }
        let mut buffers = BTreeMap::new();
        for (id, buffer) in snapshot.buffers {
            buffers.insert(TabId::new(id)?, TextBuffer::from_snapshot(buffer)?);
        }
        let mut workspace = Self {
            panes,
            tabs,
            buffers,
            terminals: snapshot.terminals,
            agents: snapshot.agents,
            active_pane: snapshot.active_pane,
            next_id: 1,
        };
        // Keep generated ids from colliding with restored ids.
        while workspace
            .tabs
            .keys()
            .any(|id| id.as_str().ends_with(&format!("-{}", workspace.next_id)))
        {
            workspace.next_id = workspace.next_id.saturating_add(1);
        }
        Ok(workspace)
    }
}

/// Whether a path looks like an Atto source file.
#[must_use]
pub fn is_atto_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("atto"))
}
