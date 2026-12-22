//! Window shell and text-frame renderer over the headless [`Workspace`].
//!
//! This module is the desktop-app layer that can be exercised end to end
//! without a native windowing toolkit: a [`Gui`] owns a [`Workspace`],
//! accepts [`GuiEvent`]s, and renders a bounded [`Frame`] (title bar, tab
//! bar, editor area with line numbers and diagnostic gutter, status bar).
//! Highlight spans from [`crate::format::tokenize`] are exposed on the
//! frame so a native renderer can colour them; the text frame itself is
//! plain. The native window front end lives in [`crate::native`]
//! behind the `native` feature (minifb's safe window API over
//! Cocoa/Win32/X11); this shell remains the testable model it drives,
//! and `unsafe_code = "forbid"` is preserved because minifb wraps the
//! platform toolkit internally.

use crate::diagnostics::{check_source, Diagnostic};
use crate::format::{format_on_save, tokenize, HighlightSpan};
use crate::{CloseDecision, Edit, StudioError, TabId, Workspace};
use std::path::PathBuf;

/// Maximum window width in cells.
pub const MAX_WINDOW_WIDTH: usize = 240;
/// Maximum window height in rows.
pub const MAX_WINDOW_HEIGHT: usize = 120;

/// Bounded window size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowSize {
    /// Columns.
    pub width: usize,
    /// Rows.
    pub height: usize,
}

impl WindowSize {
    /// Create a bounded size; out-of-range values are clamped.
    #[must_use]
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width: width.clamp(20, MAX_WINDOW_WIDTH),
            height: height.clamp(5, MAX_WINDOW_HEIGHT),
        }
    }
}

/// One input to the window shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuiEvent {
    /// Open a file tab.
    OpenFile(PathBuf),
    /// Make a tab active.
    ActivateTab(TabId),
    /// Insert text at the cursor in the active file buffer.
    InsertText(String),
    /// Format the active buffer (revision-checked).
    Format,
    /// Run obvious-issue diagnostics on the active buffer.
    Check,
    /// Format-on-save, then save the active buffer.
    Save,
    /// Close a tab.
    CloseTab(TabId, CloseDecision),
    /// Resize the window (clamped).
    Resize(WindowSize),
    /// Request shutdown.
    Quit,
}

/// One rendered frame: plain-text lines plus highlight spans for the
/// active file buffer (empty when no file tab is active).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// Window size the frame was rendered at.
    pub size: WindowSize,
    /// Text lines, at most `size.height` entries.
    pub lines: Vec<String>,
    /// Highlight spans of the active buffer, if any.
    pub spans: Vec<HighlightSpan>,
}

impl Frame {
    /// The frame as a single string, lines joined by `\n`.
    #[must_use]
    pub fn render_text(&self) -> String {
        self.lines.join("\n")
    }
}

/// The window shell: a [`Workspace`] plus cursor, diagnostics and status.
#[derive(Debug)]
pub struct Gui {
    workspace: Workspace,
    size: WindowSize,
    cursor: usize,
    diagnostics: Vec<Diagnostic>,
    status: String,
    quit: bool,
}

impl Gui {
    /// Create a shell with a default 80x24 window.
    #[must_use]
    pub fn new() -> Self {
        Self {
            workspace: Workspace::new(),
            size: WindowSize::new(80, 24),
            cursor: 0,
            diagnostics: Vec::new(),
            status: "ready".to_string(),
            quit: false,
        }
    }

    /// The underlying workspace.
    #[must_use]
    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    /// Whether a quit was requested.
    #[must_use]
    pub fn quit_requested(&self) -> bool {
        self.quit
    }

    /// Diagnostics from the last [`GuiEvent::Check`].
    #[must_use]
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Current status line text.
    #[must_use]
    pub fn status(&self) -> &str {
        &self.status
    }

    /// Apply one event. On error the workspace is left as the underlying
    /// operation left it (buffer edits are revision-checked and atomic).
    pub fn handle(&mut self, event: GuiEvent) -> Result<(), StudioError> {
        match event {
            GuiEvent::OpenFile(path) => {
                let tab = self.workspace.open_file(path)?;
                self.cursor = 0;
                self.status = format!("opened {}", tab.as_str());
                Ok(())
            }
            GuiEvent::ActivateTab(tab) => {
                self.workspace.activate_tab(&tab)?;
                self.cursor = 0;
                self.status = format!("active {}", tab.as_str());
                Ok(())
            }
            GuiEvent::InsertText(text) => {
                let Some(tab) = self.workspace.active_tab() else {
                    return Err(StudioError::NotFound);
                };
                let buffer = self.workspace.buffer_mut(&tab)?;
                let offset = self.cursor.min(buffer.text.len());
                let offset = if buffer.text.is_char_boundary(offset) {
                    offset
                } else {
                    buffer
                        .text
                        .char_indices()
                        .map(|(i, _)| i)
                        .take_while(|&i| i <= offset)
                        .last()
                        .unwrap_or(0)
                };
                let revision = buffer.apply(
                    buffer.revision,
                    &[Edit {
                        offset,
                        delete: 0,
                        insert: text.clone(),
                    }],
                )?;
                self.cursor = offset + text.len();
                self.status = format!("edited {} rev {revision}", tab.as_str());
                Ok(())
            }
            GuiEvent::Format => {
                let Some(tab) = self.workspace.active_tab() else {
                    return Err(StudioError::NotFound);
                };
                let buffer = self.workspace.buffer_mut(&tab)?;
                let outcome = format_on_save(buffer, buffer.revision)?;
                self.status = format!("formatted {}: {outcome:?}", tab.as_str());
                Ok(())
            }
            GuiEvent::Check => {
                let Some(tab) = self.workspace.active_tab() else {
                    return Err(StudioError::NotFound);
                };
                let text = self.workspace.buffer(&tab)?.text.clone();
                self.diagnostics = check_source(&text);
                self.status = format!("{} diagnostic(s)", self.diagnostics.len());
                Ok(())
            }
            GuiEvent::Save => {
                let Some(tab) = self.workspace.active_tab() else {
                    return Err(StudioError::NotFound);
                };
                {
                    let buffer = self.workspace.buffer_mut(&tab)?;
                    let _ = format_on_save(buffer, buffer.revision)?;
                }
                self.workspace.buffer_mut(&tab)?.save()?;
                self.status = format!("saved {}", tab.as_str());
                Ok(())
            }
            GuiEvent::CloseTab(tab, decision) => {
                self.workspace.close_tab(&tab, decision)?;
                self.status = format!("closed {}", tab.as_str());
                Ok(())
            }
            GuiEvent::Resize(size) => {
                self.size = WindowSize::new(size.width, size.height);
                self.status = format!("resized {}x{}", self.size.width, self.size.height);
                Ok(())
            }
            GuiEvent::Quit => {
                self.quit = true;
                self.status = "quit".to_string();
                Ok(())
            }
        }
    }

    /// Render the current state as a bounded frame.
    #[must_use]
    pub fn render(&self) -> Frame {
        let width = self.size.width;
        let mut lines: Vec<String> = Vec::new();
        lines.push(truncate(
            &format!("Atto Studio — {}x{}", width, self.size.height),
            width,
        ));
        // Tab bar.
        let tabs: Vec<String> = self
            .workspace
            .tabs()
            .values()
            .map(|tab| {
                let marker = if Some(&tab.id) == self.workspace.active_tab().as_ref() {
                    "*"
                } else {
                    " "
                };
                format!("{marker}{}", tab.id.as_str())
            })
            .collect();
        lines.push(truncate(&format!("[{}]", tabs.join(" | ")), width));
        // Editor area.
        let mut spans: Vec<HighlightSpan> = Vec::new();
        if let Some(tab) = self.workspace.active_tab() {
            if let Ok(buffer) = self.workspace.buffer(&tab) {
                if let Ok(found) = tokenize(&buffer.text) {
                    spans = found;
                }
                let error_lines: std::collections::BTreeSet<usize> = self
                    .diagnostics
                    .iter()
                    .filter(|d| d.severity == crate::diagnostics::Severity::Error)
                    .map(|d| d.line)
                    .collect();
                for (index, line) in buffer.text.lines().enumerate() {
                    let gutter = if error_lines.contains(&(index + 1)) {
                        "!"
                    } else {
                        " "
                    };
                    lines.push(truncate(
                        &format!("{gutter}{:>4} | {}", index + 1, line),
                        width,
                    ));
                }
            }
        }
        // Status bar last.
        while lines.len() < self.size.height.saturating_sub(1) {
            lines.push(String::new());
        }
        lines.push(truncate(&format!("-- {} --", self.status), width));
        lines.truncate(self.size.height);
        Frame {
            size: self.size,
            lines,
            spans,
        }
    }
}

impl Default for Gui {
    fn default() -> Self {
        Self::new()
    }
}

/// Apply a scripted event sequence and return the final frame. This is
/// the desktop end-to-end harness: tests drive the shell exactly as a
/// native front end would, then assert on the rendered frame.
pub fn run_script(events: &[GuiEvent]) -> Result<Frame, StudioError> {
    let mut gui = Gui::new();
    for event in events {
        gui.handle(event.clone())?;
    }
    Ok(gui.render())
}

fn truncate(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        text.to_string()
    } else {
        text.chars().take(width).collect()
    }
}
