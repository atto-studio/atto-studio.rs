//! Terminal front end for the [`Gui`] window shell.
//!
//! This is a real interactive renderer: it draws the active buffer with
//! syntax-highlight styles derived from [`crate::format::tokenize`],
//! diagnostic gutter markers, and a status bar, and it translates
//! keyboard input into [`GuiEvent`]s. It is feature-gated behind `tui`
//! (ratatui + crossterm) so the default headless build is unchanged.
//! Rendering is exercised end to end in tests through ratatui's
//! `TestBackend`; the live terminal loop itself is `NOT_EXECUTED` in CI.

use crate::diagnostics::Severity;
use crate::format::{tokenize, TokenKind};
use crate::gui::{Gui, GuiEvent};
use crate::StudioError;
use crossterm::event::{KeyCode, KeyModifiers};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;
use ratatui::widgets::{Paragraph, Widget};

/// Style for one highlight token kind.
#[must_use]
pub fn style_for(kind: TokenKind) -> Style {
    match kind {
        TokenKind::Keyword => Style::default()
            .fg(Color::Magenta)
            .add_modifier(Modifier::BOLD),
        TokenKind::String => Style::default().fg(Color::Green),
        TokenKind::Comment => Style::default()
            .fg(Color::DarkGray)
            .add_modifier(Modifier::ITALIC),
        TokenKind::Number => Style::default().fg(Color::Yellow),
        TokenKind::Identifier => Style::default().fg(Color::LightBlue),
        TokenKind::Punct => Style::default().fg(Color::Cyan),
    }
}

/// Draw the shell state into `area`: title and tab bars, the active
/// buffer with line numbers, diagnostic gutter markers and highlight
/// styles, then the status bar.
pub fn render_gui(gui: &Gui, area: Rect, buf: &mut Buffer) {
    let frame = gui.render();
    let title = frame.lines.first().map_or("", String::as_str);
    let tabs = frame.lines.get(1).map_or("", String::as_str);
    let status = frame.lines.last().map_or("", String::as_str);
    Paragraph::new(title).render(Rect::new(area.x, area.y, area.width, 1), buf);
    if area.height > 1 {
        Paragraph::new(tabs).render(Rect::new(area.x, area.y + 1, area.width, 1), buf);
    }
    let editor_height = area.height.saturating_sub(3);
    if editor_height > 0 {
        let editor = Rect::new(area.x, area.y + 2, area.width, editor_height);
        let error_lines: std::collections::BTreeSet<usize> = gui
            .diagnostics()
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| d.line)
            .collect();
        if let Some(tab) = gui.workspace().active_tab() {
            if let Ok(buffer) = gui.workspace().buffer(&tab) {
                let spans = tokenize(&buffer.text).unwrap_or_default();
                let mut line_start = 0usize;
                for (index, line) in buffer.text.lines().enumerate() {
                    if index as u16 >= editor_height {
                        break;
                    }
                    let y = editor.y + index as u16;
                    let gutter = if error_lines.contains(&(index + 1)) {
                        "!"
                    } else {
                        " "
                    };
                    buf.set_string(
                        editor.x,
                        y,
                        format!("{gutter}{:>4} | ", index + 1),
                        Style::default().fg(Color::DarkGray),
                    );
                    let text_x = editor.x + 8;
                    let mut cursor = line_start;
                    for span in spans.iter().filter(|s| s.line == index + 1) {
                        let start = span.start.saturating_sub(line_start);
                        let end = span.end.saturating_sub(line_start);
                        if start > cursor {
                            let plain: String = line
                                .char_indices()
                                .filter(|(i, _)| *i >= cursor && *i < start)
                                .map(|(_, c)| c)
                                .collect();
                            buf.set_string(
                                text_x + char_len(&line[..cursor]),
                                y,
                                &plain,
                                Style::default(),
                            );
                        }
                        let styled: String = line
                            .char_indices()
                            .filter(|(i, _)| *i >= start && *i < end)
                            .map(|(_, c)| c)
                            .collect();
                        buf.set_string(
                            text_x + char_len(&line[..start]),
                            y,
                            &styled,
                            style_for(span.kind),
                        );
                        cursor = end;
                    }
                    if cursor < line.len() {
                        buf.set_string(
                            text_x + char_len(&line[..cursor]),
                            y,
                            &line[cursor..],
                            Style::default(),
                        );
                    }
                    line_start += line.len() + 1;
                }
            }
        }
    }
    if area.height > 2 {
        Paragraph::new(Span::styled(
            status,
            Style::default().add_modifier(Modifier::REVERSED),
        ))
        .render(
            Rect::new(area.x, area.y + area.height - 1, area.width, 1),
            buf,
        );
    }
}

fn char_len(text: &str) -> u16 {
    text.chars().count() as u16
}

/// Translate one key press into a shell action. Returns `true` when the
/// front end should quit. Printable characters insert at the cursor;
/// `Ctrl-Q` quits, `Ctrl-S` saves (format-on-save), `Ctrl-F` formats,
/// and `Ctrl-C` runs the diagnostics check.
pub fn handle_key(
    gui: &mut Gui,
    code: KeyCode,
    modifiers: KeyModifiers,
) -> Result<bool, StudioError> {
    let ctrl = modifiers.contains(KeyModifiers::CONTROL);
    match code {
        KeyCode::Char('q') if ctrl => {
            gui.handle(GuiEvent::Quit)?;
            Ok(true)
        }
        KeyCode::Char('s') if ctrl => {
            gui.handle(GuiEvent::Save)?;
            Ok(false)
        }
        KeyCode::Char('f') if ctrl => {
            gui.handle(GuiEvent::Format)?;
            Ok(false)
        }
        KeyCode::Char('c') if ctrl => {
            gui.handle(GuiEvent::Check)?;
            Ok(false)
        }
        KeyCode::Char(c) if !ctrl && !modifiers.contains(KeyModifiers::ALT) => {
            gui.handle(GuiEvent::InsertText(c.to_string()))?;
            Ok(false)
        }
        _ => Ok(false),
    }
}
