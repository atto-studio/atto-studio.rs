//! Native window front end over the headless [`crate::gui::Gui`] shell.
//!
//! This module is the first real window backend: it renders a
//! [`crate::gui::Frame`] into a pixel buffer with a built-in 5x7
//! bitmap font and presents it through minifb's safe window API
//! (Cocoa on macOS, Win32 on Windows, X11 on Linux). No `unsafe`
//! code appears in this crate: minifb wraps the platform toolkit
//! internally, and this module only calls its safe API.
//!
//! The frame-to-buffer renderer and the key mapping are pure and
//! unit-tested without a display. The live window loop
//! ([`run_native`]) is exercised by an env-gated smoke test
//! (`ATTO_STUDIO_NATIVE_SMOKE=1`) and by manual runs; it is not
//! claimed to run on headless CI runners.
//!
//! Keys: printable characters insert text, `Escape` quits, `F1`
//! formats, `F2` checks, `F3` saves (format-on-save). Lowercase
//! letters are drawn with the uppercase glyph in this first
//! version. Highlight spans from [`crate::format::tokenize`] are
//! mapped onto frame lines by [`render_frame_to_buffer`] using the
//! same palette as the TUI front end.

use crate::format::{HighlightSpan, TokenKind};
use crate::gui::{Frame, Gui, GuiEvent};
use crate::StudioError;
use minifb::{Key, KeyRepeat, Window, WindowOptions};
use std::io;
use std::path::PathBuf;

/// Pixels per character cell, horizontally (5 glyph columns + 1 gap).
pub const CELL_WIDTH: usize = 6;
/// Pixels per character cell, vertically (7 glyph rows + 1 gap).
pub const CELL_HEIGHT: usize = 8;
/// Editor background colour (0xRRGGBB).
pub const COLOR_BACKGROUND: u32 = 0x10_14_18;
/// Editor foreground colour.
pub const COLOR_FOREGROUND: u32 = 0xE6_E6_E6;
/// Title/status bar background colour.
pub const COLOR_BAR_BACKGROUND: u32 = 0x2A_34_40;
/// Diagnostic gutter (`!`) foreground colour.
pub const COLOR_DIAGNOSTIC: u32 = 0xFF_6B_6B;
/// Keyword foreground colour (mirrors the TUI palette).
pub const COLOR_KEYWORD: u32 = 0xFF_66_FF;
/// String literal foreground colour.
pub const COLOR_STRING: u32 = 0x66_FF_66;
/// Comment foreground colour.
pub const COLOR_COMMENT: u32 = 0x88_88_88;
/// Numeric literal foreground colour.
pub const COLOR_NUMBER: u32 = 0xFF_FF_66;
/// Identifier foreground colour.
pub const COLOR_IDENTIFIER: u32 = 0x66_CC_FF;
/// Punctuation/operator foreground colour.
pub const COLOR_PUNCT: u32 = 0x66_FF_FF;

/// Foreground colour for a highlight token kind.
#[must_use]
pub const fn color_for_kind(kind: TokenKind) -> u32 {
    match kind {
        TokenKind::Keyword => COLOR_KEYWORD,
        TokenKind::String => COLOR_STRING,
        TokenKind::Comment => COLOR_COMMENT,
        TokenKind::Number => COLOR_NUMBER,
        TokenKind::Identifier => COLOR_IDENTIFIER,
        TokenKind::Punct => COLOR_PUNCT,
    }
}

/// Render a frame into a row-major `0xRRGGBB` pixel buffer of the
/// given size. Lines beyond the buffer height are clipped; the
/// first and last lines are drawn as bars. Highlight spans are
/// mapped onto editor lines (source line `n` is frame row `n + 1`,
/// after the 8-character gutter prefix) and coloured by token
/// kind; the diagnostic gutter `!` stays red. Pure: no window
/// needed.
#[must_use]
pub fn render_frame_to_buffer(frame: &Frame, width: usize, height: usize) -> Vec<u32> {
    let mut buffer = vec![COLOR_BACKGROUND; width.saturating_mul(height)];
    let rows = height / CELL_HEIGHT;
    let cols = width / CELL_WIDTH;
    let ranges: Vec<(usize, usize, usize, u32)> = frame
        .spans
        .iter()
        .filter_map(|span| {
            span_frame_range(frame, span)
                .map(|(row, start, end)| (row, start, end, color_for_kind(span.kind)))
        })
        .collect();
    for (row, line) in frame.lines.iter().enumerate().take(rows) {
        let is_bar = row == 0 || row + 1 == frame.lines.len();
        if is_bar {
            for x in 0..width {
                buffer[row * CELL_HEIGHT * width + x] = COLOR_BAR_BACKGROUND;
            }
        }
        for (col, ch) in line.chars().take(cols).enumerate() {
            let foreground = if col == 0 && line.starts_with('!') {
                COLOR_DIAGNOSTIC
            } else if let Some((_, _, _, color)) = ranges
                .iter()
                .find(|(range_row, start, end, _)| *range_row == row && *start <= col && col < *end)
            {
                *color
            } else {
                COLOR_FOREGROUND
            };
            draw_glyph(
                &mut buffer,
                width,
                col * CELL_WIDTH,
                row * CELL_HEIGHT,
                ch,
                foreground,
            );
        }
    }
    buffer
}

/// Map a highlight span to frame coordinates: `(row, start_col,
/// end_col)` with `end_col` exclusive. Source line `n` (1-based)
/// is frame row `n + 1` (title and tab bars precede it) and the
/// source text starts at frame column 8, after the gutter prefix.
/// The span's byte column is converted through the frame line's
/// own text so multi-byte characters stay aligned. Returns `None`
/// when the span falls outside the rendered frame.
fn span_frame_range(frame: &Frame, span: &HighlightSpan) -> Option<(usize, usize, usize)> {
    let row = span.line.checked_add(1)?;
    let line = frame.lines.get(row)?;
    let source: String = line.chars().skip(8).collect();
    let mut byte_index = span.column.saturating_sub(1).min(source.len());
    while byte_index > 0 && !source.is_char_boundary(byte_index) {
        byte_index -= 1;
    }
    let start = 8 + source[..byte_index].chars().count();
    Some((row, start, start + span.text.chars().count()))
}

fn draw_glyph(buffer: &mut [u32], width: usize, x0: usize, y0: usize, ch: char, color: u32) {
    for (dy, row_mask) in glyph(ch).iter().enumerate() {
        for dx in 0..5 {
            if row_mask & (1 << (4 - dx)) != 0 {
                let x = x0 + dx;
                let y = y0 + dy;
                if x < width && y < buffer.len() / width.max(1) {
                    buffer[y * width + x] = color;
                }
            }
        }
    }
}

/// 5x7 bitmap glyph for `ch`, as seven row masks (bit 4 = leftmost).
/// Unknown characters render as `?`; lowercase uses uppercase glyphs.
#[must_use]
pub fn glyph(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'B' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
        ],
        'C' => [
            0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110,
        ],
        'D' => [
            0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100,
        ],
        'E' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
        'F' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'G' => [
            0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01111,
        ],
        'H' => [
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'I' => [
            0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        'J' => [
            0b00111, 0b00010, 0b00010, 0b00010, 0b00010, 0b10010, 0b01100,
        ],
        'K' => [
            0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
        ],
        'L' => [
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
        'M' => [
            0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001,
        ],
        'N' => [
            0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001,
        ],
        'O' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'P' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'Q' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101,
        ],
        'R' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
        ],
        'S' => [
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        'T' => [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'U' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'V' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100,
        ],
        'W' => [
            0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001,
        ],
        'X' => [
            0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b01010, 0b10001,
        ],
        'Y' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'Z' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111,
        ],
        '0' => [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b01110, 0b10000, 0b10001, 0b11111,
        ],
        '3' => [
            0b01110, 0b10001, 0b00001, 0b00110, 0b00001, 0b10001, 0b01110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        '6' => [
            0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110,
        ],
        ' ' => [0, 0, 0, 0, 0, 0, 0],
        '!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0, 0b00100],
        '"' => [0b01010, 0b01010, 0, 0, 0, 0, 0],
        '#' => [
            0b01010, 0b01010, 0b11111, 0b01010, 0b11111, 0b01010, 0b01010,
        ],
        '$' => [
            0b00100, 0b01111, 0b10100, 0b01110, 0b00101, 0b11110, 0b00100,
        ],
        '%' => [
            0b11001, 0b11010, 0b00010, 0b00100, 0b01000, 0b01011, 0b10011,
        ],
        '&' => [
            0b01100, 0b10010, 0b10100, 0b01000, 0b10101, 0b10010, 0b01101,
        ],
        '\'' => [0b00100, 0b00100, 0b01000, 0, 0, 0, 0],
        '(' => [
            0b00110, 0b01000, 0b01000, 0b01000, 0b01000, 0b01000, 0b00110,
        ],
        ')' => [
            0b01100, 0b00010, 0b00010, 0b00010, 0b00010, 0b00010, 0b01100,
        ],
        '*' => [
            0b00100, 0b10101, 0b01110, 0b11111, 0b01110, 0b10101, 0b00100,
        ],
        '+' => [0, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0],
        ',' => [0, 0, 0, 0, 0b00100, 0b00100, 0b01000],
        '-' => [0, 0, 0, 0b11111, 0, 0, 0],
        '.' => [0, 0, 0, 0, 0, 0, 0b00100],
        '/' => [
            0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000,
        ],
        ':' => [0, 0b00100, 0b00100, 0, 0b00100, 0b00100, 0],
        ';' => [0, 0b00100, 0b00100, 0, 0b00100, 0b00100, 0b01000],
        '<' => [
            0b00010, 0b00100, 0b01000, 0b10000, 0b01000, 0b00100, 0b00010,
        ],
        '=' => [0, 0b11111, 0, 0, 0b11111, 0, 0],
        '>' => [
            0b01000, 0b00100, 0b00010, 0b00001, 0b00010, 0b00100, 0b01000,
        ],
        '?' => [0b01110, 0b10001, 0b00001, 0b00110, 0b00100, 0b00100, 0],
        '@' => [
            0b01110, 0b10001, 0b10111, 0b10101, 0b10111, 0b10001, 0b01110,
        ],
        '[' => [
            0b01110, 0b01000, 0b01000, 0b01000, 0b01000, 0b01000, 0b01110,
        ],
        '\\' => [
            0b10000, 0b01000, 0b01000, 0b00100, 0b00010, 0b00010, 0b00001,
        ],
        ']' => [
            0b01110, 0b00010, 0b00010, 0b00010, 0b00010, 0b00010, 0b01110,
        ],
        '^' => [0b00100, 0b01010, 0b10001, 0, 0, 0, 0],
        '_' => [0, 0, 0, 0, 0, 0, 0b11111],
        '`' => [0b00100, 0b01000, 0b10000, 0, 0, 0, 0],
        '{' => [
            0b01110, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b01110,
        ],
        '|' => [
            0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        '}' => [
            0b01110, 0b00001, 0b00001, 0b01110, 0b10000, 0b10000, 0b01110,
        ],
        '~' => [0, 0, 0b01110, 0b10001, 0b01110, 0, 0],
        _ => [0b01110, 0b10001, 0b00001, 0b00110, 0b00100, 0b00100, 0],
    }
}

/// Map a minifb key to a [`GuiEvent`], or `None` for keys the
/// shell does not handle (e.g. `Backspace`, arrows).
#[must_use]
pub fn key_to_event(key: Key) -> Option<GuiEvent> {
    match key {
        Key::Escape => Some(GuiEvent::Quit),
        Key::F1 => Some(GuiEvent::Format),
        Key::F2 => Some(GuiEvent::Check),
        Key::F3 => Some(GuiEvent::Save),
        Key::Enter => Some(GuiEvent::InsertText("\n".to_string())),
        Key::Space => Some(GuiEvent::InsertText(" ".to_string())),
        Key::Key0 => Some(GuiEvent::InsertText("0".to_string())),
        Key::Key1 => Some(GuiEvent::InsertText("1".to_string())),
        Key::Key2 => Some(GuiEvent::InsertText("2".to_string())),
        Key::Key3 => Some(GuiEvent::InsertText("3".to_string())),
        Key::Key4 => Some(GuiEvent::InsertText("4".to_string())),
        Key::Key5 => Some(GuiEvent::InsertText("5".to_string())),
        Key::Key6 => Some(GuiEvent::InsertText("6".to_string())),
        Key::Key7 => Some(GuiEvent::InsertText("7".to_string())),
        Key::Key8 => Some(GuiEvent::InsertText("8".to_string())),
        Key::Key9 => Some(GuiEvent::InsertText("9".to_string())),
        Key::A => Some(GuiEvent::InsertText("a".to_string())),
        Key::B => Some(GuiEvent::InsertText("b".to_string())),
        Key::C => Some(GuiEvent::InsertText("c".to_string())),
        Key::D => Some(GuiEvent::InsertText("d".to_string())),
        Key::E => Some(GuiEvent::InsertText("e".to_string())),
        Key::F => Some(GuiEvent::InsertText("f".to_string())),
        Key::G => Some(GuiEvent::InsertText("g".to_string())),
        Key::H => Some(GuiEvent::InsertText("h".to_string())),
        Key::I => Some(GuiEvent::InsertText("i".to_string())),
        Key::J => Some(GuiEvent::InsertText("j".to_string())),
        Key::K => Some(GuiEvent::InsertText("k".to_string())),
        Key::L => Some(GuiEvent::InsertText("l".to_string())),
        Key::M => Some(GuiEvent::InsertText("m".to_string())),
        Key::N => Some(GuiEvent::InsertText("n".to_string())),
        Key::O => Some(GuiEvent::InsertText("o".to_string())),
        Key::P => Some(GuiEvent::InsertText("p".to_string())),
        Key::Q => Some(GuiEvent::InsertText("q".to_string())),
        Key::R => Some(GuiEvent::InsertText("r".to_string())),
        Key::S => Some(GuiEvent::InsertText("s".to_string())),
        Key::T => Some(GuiEvent::InsertText("t".to_string())),
        Key::U => Some(GuiEvent::InsertText("u".to_string())),
        Key::V => Some(GuiEvent::InsertText("v".to_string())),
        Key::W => Some(GuiEvent::InsertText("w".to_string())),
        Key::X => Some(GuiEvent::InsertText("x".to_string())),
        Key::Y => Some(GuiEvent::InsertText("y".to_string())),
        Key::Z => Some(GuiEvent::InsertText("z".to_string())),
        _ => None,
    }
}

/// Apply one native key to the shell. Returns `Ok(true)` when the
/// shell requested quit, `Ok(false)` otherwise (including unmapped
/// keys), and propagates shell errors.
pub fn handle_native_key(gui: &mut Gui, key: Key) -> Result<bool, StudioError> {
    let Some(event) = key_to_event(key) else {
        return Ok(false);
    };
    gui.handle(event)?;
    Ok(gui.quit_requested())
}

/// Apply one batch of keys to the shell, returning whether the
/// shell requested quit. This is the per-frame input step shared
/// by the live window loop and the scripted e2e loop.
pub fn step_frame(gui: &mut Gui, keys: &[Key]) -> Result<bool, StudioError> {
    for &key in keys {
        handle_native_key(gui, key)?;
        if gui.quit_requested() {
            return Ok(true);
        }
    }
    Ok(gui.quit_requested())
}

/// Parse a comma-separated key script such as `"a,F2,Escape"`.
/// Letters and digits map to their `Key` variants; `Escape`, `F1`,
/// `F2`, `F3`, `Enter` and `Space` are matched case-insensitively.
/// Unknown names are an error, never silently dropped.
pub fn parse_script(input: &str) -> Result<Vec<Key>, String> {
    let mut keys = Vec::new();
    for part in input.split(',') {
        let name = part.trim();
        if name.is_empty() {
            continue;
        }
        let key = match name {
            "Escape" | "escape" => Key::Escape,
            "F1" | "f1" => Key::F1,
            "F2" | "f2" => Key::F2,
            "F3" | "f3" => Key::F3,
            "Enter" | "enter" => Key::Enter,
            "Space" | "space" => Key::Space,
            _ if name.len() == 1 => match name.chars().next() {
                Some('a') => Key::A,
                Some('b') => Key::B,
                Some('c') => Key::C,
                Some('d') => Key::D,
                Some('e') => Key::E,
                Some('f') => Key::F,
                Some('g') => Key::G,
                Some('h') => Key::H,
                Some('i') => Key::I,
                Some('j') => Key::J,
                Some('k') => Key::K,
                Some('l') => Key::L,
                Some('m') => Key::M,
                Some('n') => Key::N,
                Some('o') => Key::O,
                Some('p') => Key::P,
                Some('q') => Key::Q,
                Some('r') => Key::R,
                Some('s') => Key::S,
                Some('t') => Key::T,
                Some('u') => Key::U,
                Some('v') => Key::V,
                Some('w') => Key::W,
                Some('x') => Key::X,
                Some('y') => Key::Y,
                Some('z') => Key::Z,
                Some('0') => Key::Key0,
                Some('1') => Key::Key1,
                Some('2') => Key::Key2,
                Some('3') => Key::Key3,
                Some('4') => Key::Key4,
                Some('5') => Key::Key5,
                Some('6') => Key::Key6,
                Some('7') => Key::Key7,
                Some('8') => Key::Key8,
                Some('9') => Key::Key9,
                _ => return Err(format!("unknown key in script: {name:?}")),
            },
            _ => return Err(format!("unknown key in script: {name:?}")),
        };
        keys.push(key);
    }
    Ok(keys)
}

/// Outcome of a scripted native run: how many frames were
/// presented and the final rendered frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeRunReport {
    /// Number of frames presented to the window.
    pub frames_rendered: usize,
    /// Whether the script ended with a quit request.
    pub quit_requested: bool,
    /// The last frame rendered before exiting.
    pub final_frame: Frame,
}

/// Open a window over `files` and drive it with `script`: one key
/// is applied after each presented frame, then one final frame is
/// rendered and the report returned. This is the interactive e2e
/// path: keys go through the real window loop, not a headless
/// shortcut. Exits early when the script requests quit.
pub fn run_native_scripted(files: &[PathBuf], script: &[Key]) -> io::Result<NativeRunReport> {
    let mut gui = Gui::new();
    for file in files {
        gui.handle(GuiEvent::OpenFile(file.clone()))
            .map_err(|err| io::Error::other(err.to_string()))?;
    }
    let mut window = Window::new(
        "Atto Studio",
        800,
        600,
        WindowOptions {
            resize: true,
            title: true,
            ..WindowOptions::default()
        },
    )
    .map_err(|err| io::Error::other(err.to_string()))?;
    window.set_target_fps(30);
    let mut frames_rendered = 0usize;
    let mut scripted = script.iter().copied();
    loop {
        let frame = gui.render();
        let buffer = render_frame_to_buffer(&frame, 800, 600);
        window
            .update_with_buffer(&buffer, 800, 600)
            .map_err(|err| io::Error::other(err.to_string()))?;
        frames_rendered += 1;
        if gui.quit_requested() || !window.is_open() {
            return Ok(NativeRunReport {
                frames_rendered,
                quit_requested: gui.quit_requested(),
                final_frame: frame,
            });
        }
        match scripted.next() {
            Some(key) => {
                step_frame(&mut gui, &[key]).map_err(|err| io::Error::other(err.to_string()))?;
            }
            None => {
                return Ok(NativeRunReport {
                    frames_rendered,
                    quit_requested: gui.quit_requested(),
                    final_frame: frame,
                });
            }
        }
    }
}

/// Run the native window loop over `files`. With `smoke_frames`
/// set, render that many frames and exit (used by the smoke test);
/// otherwise run until the window closes or `Escape` is pressed.
pub fn run_native(files: &[PathBuf], smoke_frames: Option<usize>) -> io::Result<()> {
    let mut gui = Gui::new();
    for file in files {
        gui.handle(GuiEvent::OpenFile(file.clone()))
            .map_err(|err| io::Error::other(err.to_string()))?;
    }
    let mut window = Window::new(
        "Atto Studio",
        800,
        600,
        WindowOptions {
            resize: true,
            title: true,
            ..WindowOptions::default()
        },
    )
    .map_err(|err| io::Error::other(err.to_string()))?;
    window.set_target_fps(30);
    let mut frames_rendered = 0usize;
    loop {
        let frame = gui.render();
        let buffer = render_frame_to_buffer(&frame, 800, 600);
        window
            .update_with_buffer(&buffer, 800, 600)
            .map_err(|err| io::Error::other(err.to_string()))?;
        frames_rendered += 1;
        if let Some(limit) = smoke_frames {
            if frames_rendered >= limit {
                return Ok(());
            }
        }
        if !window.is_open() || gui.quit_requested() {
            return Ok(());
        }
        let keys = window.get_keys_pressed(KeyRepeat::No);
        step_frame(&mut gui, &keys).map_err(|err| io::Error::other(err.to_string()))?;
    }
}
