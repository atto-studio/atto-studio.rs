//! Tests for formatting, highlighting and format-on-save.

use atto_studio::format::{
    format_on_save, format_source, format_source_lexical, is_formatted, tokenize, FormatOutcome,
    TokenKind,
};
use atto_studio::{Edit, TextBuffer};

const MESSY: &str = "use namespace demo;\n\n\nfnc main(): int {\nreturn 42;\n}\n";

#[test]
fn lexical_formatter_normalizes_indentation_and_blank_lines() {
    let formatted = format_source_lexical(MESSY).expect("lexical format");
    assert_eq!(
        formatted,
        "use namespace demo;\n\nfnc main(): int {\n  return 42;\n}\n"
    );
    // Idempotent.
    assert_eq!(
        format_source_lexical(&formatted).expect("second pass"),
        formatted
    );
}

#[test]
fn lexical_formatter_rejects_unbalanced_and_unterminated() {
    assert!(format_source_lexical("fnc main(): int {\n").is_err());
    assert!(format_source_lexical("let x = \"oops;\n").is_err());
    assert!(format_source_lexical("/* never closed").is_err());
}

#[test]
fn format_source_is_idempotent_on_fixture() {
    let source = std::fs::read_to_string("fixtures/atto-demo/main.atto").expect("fixture");
    let once = format_source(&source).expect("format fixture");
    let twice = format_source(&once).expect("format again");
    assert_eq!(once, twice);
    assert!(is_formatted(&once).expect("is_formatted"));
}

#[test]
fn tokenizer_classifies_keywords_identifiers_and_strings() {
    let spans = tokenize("pub fnc main(): int { return \"hi\"; }").expect("tokenize");
    let kinds: Vec<TokenKind> = spans.iter().map(|s| s.kind).collect();
    assert!(kinds.contains(&TokenKind::Keyword));
    assert!(kinds.contains(&TokenKind::Identifier));
    assert!(kinds.contains(&TokenKind::String));
    assert!(kinds.contains(&TokenKind::Punct));
    assert!(spans.iter().any(|s| s.text == "main"));
}

#[test]
fn tokenizer_rejects_unterminated_string() {
    assert!(tokenize("let x = \"oops;").is_err());
}

#[test]
fn format_on_save_rewrites_and_bumps_revision() {
    let mut buffer = TextBuffer::new("demo.atto", MESSY).expect("buffer");
    let outcome = format_on_save(&mut buffer, 0).expect("format on save");
    assert_eq!(outcome, FormatOutcome::Reformatted { revision: 1 });
    assert!(buffer.text.contains("  return 42;"));
}

#[test]
fn format_on_save_is_noop_when_already_formatted() {
    let formatted = format_source(MESSY).expect("format");
    let mut buffer = TextBuffer::new("demo.atto", formatted).expect("buffer");
    assert_eq!(
        format_on_save(&mut buffer, 0).expect("format on save"),
        FormatOutcome::Unchanged
    );
}

#[test]
fn format_on_save_rejects_stale_revision_without_mutation() {
    let mut buffer = TextBuffer::new("demo.atto", MESSY).expect("buffer");
    let before = buffer.text.clone();
    assert!(format_on_save(&mut buffer, 99).is_err());
    assert_eq!(buffer.text, before);
}

#[test]
fn format_on_save_rejects_unformattable_source() {
    let mut buffer = TextBuffer::new("demo.atto", "fnc main(): int {\n").expect("buffer");
    assert!(format_on_save(&mut buffer, 0).is_err());
    assert_eq!(buffer.text, "fnc main(): int {\n");
}

#[test]
fn buffer_edit_still_works_after_format() {
    let formatted = format_source_lexical(MESSY).expect("format");
    let mut buffer = TextBuffer::new("demo.atto", formatted).expect("buffer");
    let revision = buffer
        .apply(
            0,
            &[Edit {
                offset: 0,
                delete: 0,
                insert: "// hi\n".to_string(),
            }],
        )
        .expect("edit");
    assert_eq!(revision, 1);
}
