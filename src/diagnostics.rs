//! Obvious compile issues, detected without a compiler.
//!
//! This is a fast, bounded pre-check for the editor (red squiggles before
//! `attoc` runs). It catches unbalanced delimiters, unterminated strings
//! and comments, missing callable return types, and tab indentation.
//! It is **not** a type checker: a clean result does not mean the program
//! compiles. When `attoc` is available, [`crate::runner::check_file`] is
//! authoritative.

use crate::format::{tokenize, TokenKind};
use serde::{Deserialize, Serialize};

/// Maximum source size accepted (8 MiB).
pub const MAX_SOURCE_BYTES: usize = 8 * 1024 * 1024;

/// Diagnostic severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Must be fixed before the source can be accepted.
    Error,
    /// Suspicious but not necessarily fatal.
    Warning,
}

/// One obvious-issue diagnostic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Diagnostic {
    /// Stable snake_case code, e.g. `unbalanced_delimiter`.
    pub code: &'static str,
    /// Severity.
    pub severity: Severity,
    /// 1-based line.
    pub line: usize,
    /// 1-based column (bytes).
    pub column: usize,
    /// Human-readable message.
    pub message: String,
}

impl Diagnostic {
    fn new(
        code: &'static str,
        severity: Severity,
        line: usize,
        column: usize,
        message: impl Into<String>,
    ) -> Self {
        Self {
            code,
            severity,
            line,
            column,
            message: message.into(),
        }
    }
}

/// Run all obvious-issue checks. Oversized input yields a single
/// `too_large` error diagnostic instead of allocating unboundedly.
#[must_use]
pub fn check_source(source: &str) -> Vec<Diagnostic> {
    if source.len() > MAX_SOURCE_BYTES {
        return vec![Diagnostic::new(
            "too_large",
            Severity::Error,
            1,
            1,
            "source exceeds size limit",
        )];
    }
    let mut diagnostics = Vec::new();
    check_delimiters(source, &mut diagnostics);
    check_unterminated(source, &mut diagnostics);
    check_return_types(source, &mut diagnostics);
    check_tabs(source, &mut diagnostics);
    diagnostics
}

/// Whether any diagnostic is an error.
#[must_use]
pub fn has_errors(diagnostics: &[Diagnostic]) -> bool {
    diagnostics.iter().any(|d| d.severity == Severity::Error)
}

fn check_delimiters(source: &str, diagnostics: &mut Vec<Diagnostic>) {
    let spans = match tokenize(source) {
        Ok(spans) => spans,
        Err(_) => return, // unterminated cases are reported separately
    };
    let mut stack: Vec<(char, usize, usize)> = Vec::new();
    for span in &spans {
        if span.kind != TokenKind::Punct {
            continue;
        }
        let ch = span.text.chars().next();
        match ch {
            Some('{' | '(' | '[') => stack.push((ch.unwrap_or('?'), span.line, span.column)),
            Some('}' | ')' | ']') => {
                let open = match ch {
                    Some('}') => '{',
                    Some(')') => '(',
                    _ => '[',
                };
                match stack.pop() {
                    Some((found, _, _)) if found == open => {}
                    Some((found, open_line, open_col)) => {
                        diagnostics.push(Diagnostic::new(
                            "unbalanced_delimiter",
                            Severity::Error,
                            span.line,
                            span.column,
                            format!(
                                "closing delimiter does not match '{found}' opened at line {open_line}, column {open_col}"
                            ),
                        ));
                    }
                    None => {
                        diagnostics.push(Diagnostic::new(
                            "unbalanced_delimiter",
                            Severity::Error,
                            span.line,
                            span.column,
                            "closing delimiter without a matching opening delimiter",
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    for (open, line, column) in stack {
        diagnostics.push(Diagnostic::new(
            "unbalanced_delimiter",
            Severity::Error,
            line,
            column,
            format!("unclosed '{open}'"),
        ));
    }
}

fn check_unterminated(source: &str, diagnostics: &mut Vec<Diagnostic>) {
    if let Err(err) = tokenize(source) {
        let code = if err.message.contains("string") {
            "unterminated_string"
        } else {
            "unterminated_comment"
        };
        diagnostics.push(Diagnostic::new(
            code,
            Severity::Error,
            err.line,
            1,
            err.message,
        ));
    }
}

fn check_return_types(source: &str, diagnostics: &mut Vec<Diagnostic>) {
    // Scan for `fnc name(...)` headers. A header whose parameter list is
    // followed directly by `{` (no `: type` or `-> type`) is missing a
    // return type. Canonical Atto requires an explicit return type.
    let bytes = source.as_bytes();
    let mut i = 0usize;
    let mut line = 1usize;
    let mut line_start = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            line += 1;
            line_start = i + 1;
            i += 1;
            continue;
        }
        if is_word_at(bytes, i, "fnc") {
            let header_start = i;
            let mut j = skip_ws(bytes, i + 3);
            // Name.
            while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                j += 1;
            }
            j = skip_ws(bytes, j);
            if bytes.get(j) == Some(&b'(') {
                // Find matching close paren (bounded, no nesting expected
                // beyond one level of defaults; track depth anyway).
                let mut depth = 0i64;
                let mut k = j;
                while k < bytes.len() {
                    match bytes[k] {
                        b'(' => depth += 1,
                        b')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        b'\n' => break,
                        _ => {}
                    }
                    k += 1;
                }
                if k < bytes.len() && bytes[k] == b')' {
                    let after = skip_ws(bytes, k + 1);
                    let has_type = matches!(bytes.get(after), Some(b':') | Some(b'-'));
                    if !has_type {
                        diagnostics.push(Diagnostic::new(
                            "missing_return_type",
                            Severity::Error,
                            line,
                            header_start - line_start + 1,
                            "callable header is missing an explicit return type",
                        ));
                    }
                }
            }
            i = j.max(i + 3);
        } else {
            i += 1;
        }
    }
}

fn is_word_at(bytes: &[u8], at: usize, word: &str) -> bool {
    if bytes.get(at..at + word.len()) != Some(word.as_bytes()) {
        return false;
    }
    let after_ok = match bytes.get(at + word.len()) {
        None => true,
        Some(b) => !(b.is_ascii_alphanumeric() || *b == b'_'),
    };
    let before_ok = at == 0
        || match bytes.get(at - 1) {
            None => true,
            Some(b) => !(b.is_ascii_alphanumeric() || *b == b'_'),
        };
    after_ok && before_ok
}

fn skip_ws(bytes: &[u8], mut at: usize) -> usize {
    while matches!(bytes.get(at), Some(b' ' | b'\t' | b'\r')) {
        at += 1;
    }
    at
}

fn check_tabs(source: &str, diagnostics: &mut Vec<Diagnostic>) {
    for (index, line) in source.lines().enumerate() {
        if line.starts_with('\t') {
            diagnostics.push(Diagnostic::new(
                "tab_indentation",
                Severity::Warning,
                index + 1,
                1,
                "indentation uses a tab; Atto formatting uses two spaces",
            ));
        }
    }
}
