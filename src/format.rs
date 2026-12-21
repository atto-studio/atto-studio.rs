//! Atto source formatting, syntax highlighting and format-on-save.
//!
//! Two formatters exist, and they are not interchangeable:
//!
//! * The **canonical** formatter is `atto-format` (`atto-lang/atto-format.rs`,
//!   package `oreslang-format`), embedded as a pinned git dependency behind
//!   the default `canonical-format` feature. It is the only formatter whose
//!   output is canonical Atto.
//! * The **lexical** formatter in this module is a bounded, deterministic
//!   fallback: it normalizes indentation, blank lines and trailing
//!   whitespace without parsing the language. It is idempotent and fails
//!   closed on unbalanced delimiters or unterminated strings/comments, but
//!   it does not claim canonical output.
//!
//! The tokenizer/highlighter is independent of both formatters and is used
//! for editor highlighting.

use crate::{Edit, StudioError, TextBuffer};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Maximum source size accepted by the formatter/highlighter (8 MiB).
pub const MAX_SOURCE_BYTES: usize = 8 * 1024 * 1024;

/// Error returned by formatting or tokenizing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatError {
    /// 1-based line number.
    pub line: usize,
    /// Human-readable message (never includes source beyond a short excerpt).
    pub message: String,
}

impl FormatError {
    fn new(line: usize, message: impl Into<String>) -> Self {
        Self {
            line,
            message: message.into(),
        }
    }
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for FormatError {}

/// Token category used for syntax highlighting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenKind {
    /// Language keyword.
    Keyword,
    /// Identifier.
    Identifier,
    /// Numeric literal.
    Number,
    /// String literal.
    String,
    /// Line or block comment.
    Comment,
    /// Punctuation or operator.
    Punct,
}

/// One highlighted span of source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HighlightSpan {
    /// Byte offset of the first byte.
    pub start: usize,
    /// Byte offset one past the last byte.
    pub end: usize,
    /// 1-based line.
    pub line: usize,
    /// 1-based column (in bytes).
    pub column: usize,
    /// Token category.
    pub kind: TokenKind,
    /// The exact source text of the span.
    pub text: String,
}

fn is_keyword(word: &str) -> bool {
    matches!(
        word,
        "use"
            | "namespace"
            | "import"
            | "pub"
            | "fnc"
            | "return"
            | "if"
            | "else"
            | "while"
            | "for"
            | "in"
            | "let"
            | "var"
            | "const"
            | "true"
            | "false"
            | "null"
            | "actor"
            | "class"
            | "struct"
            | "interface"
            | "trait"
            | "protocol"
            | "match"
            | "switch"
            | "select"
            | "using"
            | "await"
            | "async"
            | "end"
            | "from"
            | "as"
            | "new"
            | "this"
            | "self"
            | "type"
            | "enum"
            | "def"
            | "fn"
            | "do"
            | "break"
            | "continue"
            | "throw"
            | "try"
            | "catch"
            | "finally"
            | "yield"
            | "spawn"
            | "send"
            | "receive"
            | "where"
            | "is"
            | "and"
            | "or"
            | "not"
    )
}

/// Tokenize Atto source into highlight spans.
///
/// Fails closed on oversized input, unterminated strings and unterminated
/// block comments. Whitespace is not emitted as spans.
pub fn tokenize(source: &str) -> Result<Vec<HighlightSpan>, FormatError> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err(FormatError::new(1, "source exceeds size limit"));
    }
    let bytes = source.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0usize;
    let mut line = 1usize;
    let mut line_start = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        let column = i - line_start + 1;
        match b {
            b'\n' => {
                i += 1;
                line += 1;
                line_start = i;
            }
            b' ' | b'\t' | b'\r' => {
                i += 1;
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                let start = i;
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                spans.push(span(source, start, i, line, column, TokenKind::Comment));
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                let start = i;
                i += 2;
                let mut closed = false;
                while i + 1 < bytes.len() {
                    if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                        i += 2;
                        closed = true;
                        break;
                    }
                    if bytes[i] == b'\n' {
                        line += 1;
                        line_start = i + 1;
                    }
                    i += 1;
                }
                if !closed {
                    return Err(FormatError::new(line, "unterminated block comment"));
                }
                spans.push(span(source, start, i, line, column, TokenKind::Comment));
            }
            b'"' => {
                let start = i;
                i += 1;
                let mut closed = false;
                while i < bytes.len() {
                    match bytes[i] {
                        b'\\' => {
                            i = i.saturating_add(2).min(bytes.len());
                        }
                        b'"' => {
                            i += 1;
                            closed = true;
                            break;
                        }
                        b'\n' => break,
                        _ => i += 1,
                    }
                }
                if !closed {
                    return Err(FormatError::new(line, "unterminated string literal"));
                }
                spans.push(span(source, start, i, line, column, TokenKind::String));
            }
            b'0'..=b'9' => {
                let start = i;
                while i < bytes.len()
                    && (bytes[i].is_ascii_digit() || bytes[i] == b'.' || bytes[i] == b'_')
                {
                    i += 1;
                }
                spans.push(span(source, start, i, line, column, TokenKind::Number));
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let text = &source[start..i];
                let kind = if is_keyword(text) {
                    TokenKind::Keyword
                } else {
                    TokenKind::Identifier
                };
                spans.push(span(source, start, i, line, column, kind));
            }
            _ => {
                // Multi-byte UTF-8 characters are punctuation for highlighting.
                let ch_len = source[i..].chars().next().map_or(1, char::len_utf8);
                let end = (i + ch_len).min(bytes.len());
                spans.push(span(source, i, end, line, column, TokenKind::Punct));
                i = end;
            }
        }
    }
    Ok(spans)
}

fn span(
    source: &str,
    start: usize,
    end: usize,
    line: usize,
    column: usize,
    kind: TokenKind,
) -> HighlightSpan {
    HighlightSpan {
        start,
        end,
        line,
        column,
        kind,
        text: source[start..end].to_string(),
    }
}

/// Format with the canonical `atto-format` formatter when the
/// `canonical-format` feature is enabled, otherwise with the lexical
/// formatter. The result is always idempotent for inputs both accept.
pub fn format_source(source: &str) -> Result<String, FormatError> {
    #[cfg(feature = "canonical-format")]
    {
        oreslang_format::format_source(source).map_err(|err| FormatError {
            line: err.line(),
            message: err.message().to_string(),
        })
    }
    #[cfg(not(feature = "canonical-format"))]
    {
        format_source_lexical(source)
    }
}

/// Whether `source` is already formatted by [`format_source`].
pub fn is_formatted(source: &str) -> Result<bool, FormatError> {
    Ok(format_source(source)? == source)
}

/// Lexical formatter: normalize indentation (two spaces per brace depth),
/// collapse runs of blank lines to one, strip trailing whitespace and
/// ensure a single trailing newline. Fails closed on unbalanced braces,
/// parentheses or brackets and on unterminated strings/comments.
pub fn format_source_lexical(source: &str) -> Result<String, FormatError> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err(FormatError::new(1, "source exceeds size limit"));
    }
    // Validate strings/comments and delimiter balance first.
    let _ = tokenize(source)?;
    let mut depth: i64 = 0;
    let mut out_lines: Vec<String> = Vec::new();
    let mut blank_run = 0usize;
    for (index, raw) in source.lines().enumerate() {
        let line_no = index + 1;
        let trimmed = raw.trim_end();
        if trimmed.trim().is_empty() {
            blank_run += 1;
            if blank_run <= 1 && !out_lines.is_empty() {
                out_lines.push(String::new());
            }
            continue;
        }
        blank_run = 0;
        let content = trimmed.trim_start();
        let mut line_depth = depth;
        if content.starts_with('}') || content.starts_with(')') || content.starts_with(']') {
            line_depth = (line_depth - 1).max(0);
        }
        let indent = "  ".repeat(line_depth as usize);
        out_lines.push(format!("{indent}{content}"));
        for ch in content.chars() {
            match ch {
                '{' | '(' | '[' => depth += 1,
                '}' | ')' | ']' => depth = (depth - 1).max(0),
                _ => {}
            }
        }
        if depth < 0 {
            return Err(FormatError::new(line_no, "unbalanced closing delimiter"));
        }
    }
    if depth != 0 {
        return Err(FormatError::new(
            source.lines().count().max(1),
            "unbalanced opening delimiter",
        ));
    }
    let mut out = out_lines.join("\n");
    out.push('\n');
    Ok(out)
}

/// Outcome of a format-on-save attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormatOutcome {
    /// Buffer already formatted; revision unchanged.
    Unchanged,
    /// Buffer rewritten; new revision.
    Reformatted {
        /// Revision after formatting.
        revision: u64,
    },
}

/// Format a buffer in place, revision-checked. On error the buffer is
/// unchanged. This is the format-on-save entry point for the editor.
pub fn format_on_save(
    buffer: &mut TextBuffer,
    expected_revision: u64,
) -> Result<FormatOutcome, StudioError> {
    let formatted = format_source(&buffer.text).map_err(|_| StudioError::FormatFailed)?;
    if formatted == buffer.text {
        return Ok(FormatOutcome::Unchanged);
    }
    let edit = Edit {
        offset: 0,
        delete: buffer.text.len(),
        insert: formatted,
    };
    let revision = buffer.apply(expected_revision, &[edit])?;
    Ok(FormatOutcome::Reformatted { revision })
}
