//! External contract tests for the editor buffer.
//!
//! `Buffer` combines the protocol's conflict taxonomy with the sandbox's
//! review grant: local edits go through `edit`, agent patches go through
//! `apply` with an approval. These tests pin both paths and the exact
//! `Rejection` each failure mode produces.

use atto_studio::{Buffer, Rejection};
use atto_studio_protocol::{Conflict, Patch};
use atto_studio_sandbox::Approval;

fn patch(document: u64, revision: u64, replacement: &str) -> Patch {
    Patch {
        document,
        revision,
        replacement: replacement.to_owned(),
    }
}

#[test]
fn fresh_buffer_starts_at_revision_zero() {
    let buffer = Buffer::open(1, "base".into(), 100);
    assert_eq!(buffer.snapshot(), (1, 0, "base"));
}

#[test]
fn local_edit_advances_revision_and_text() {
    let mut buffer = Buffer::open(1, String::new(), 100);
    buffer.edit("v1".into()).unwrap();
    buffer.edit("v2".into()).unwrap();
    assert_eq!(buffer.snapshot(), (1, 2, "v2"));
}

#[test]
fn local_edit_respects_the_limit() {
    let mut buffer = Buffer::open(1, String::new(), 3);
    assert_eq!(buffer.edit("abcd".into()), Err(Conflict::TooLarge));
    assert_eq!(buffer.snapshot(), (1, 0, ""), "rejected edit leaves no trace");
}

#[test]
fn apply_without_approval_is_denied() {
    let mut buffer = Buffer::open(1, "base".into(), 100);
    assert_eq!(buffer.apply(patch(1, 0, "agent"), None), Err(Rejection::Denied));
    assert_eq!(buffer.snapshot(), (1, 0, "base"));
}

#[test]
fn apply_with_mismatched_approval_is_denied() {
    let mut buffer = Buffer::open(1, "base".into(), 100);
    // The grant was for different text: same coordinates, wrong payload.
    let grant = Approval::reviewed(1, 0, "reviewed".into());
    assert_eq!(
        buffer.apply(patch(1, 0, "surprise"), Some(grant)),
        Err(Rejection::Denied)
    );
    assert_eq!(buffer.snapshot(), (1, 0, "base"));
}

#[test]
fn apply_with_stale_approval_conflicts() {
    let mut buffer = Buffer::open(1, "base".into(), 100);
    let grant = Approval::reviewed(1, 0, "agent".into());
    buffer.edit("human".into()).unwrap(); // bumps revision to 1
    assert_eq!(
        buffer.apply(patch(1, 0, "agent"), Some(grant)),
        Err(Rejection::Conflict(Conflict::Stale))
    );
    assert_eq!(buffer.snapshot(), (1, 1, "human"));
}

#[test]
fn apply_with_wrong_document_conflicts() {
    let mut buffer = Buffer::open(1, "base".into(), 100);
    // The grant and the patch agree with each other (document 2); the
    // buffer's own id (1) disagrees, so commit reports WrongDocument.
    let grant = Approval::reviewed(2, 0, "agent".into());
    assert_eq!(
        buffer.apply(patch(2, 0, "agent"), Some(grant)),
        Err(Rejection::Conflict(Conflict::WrongDocument))
    );
    assert_eq!(buffer.snapshot(), (1, 0, "base"));
}

#[test]
fn approved_current_patch_is_committed() {
    let mut buffer = Buffer::open(1, "base".into(), 100);
    let grant = Approval::reviewed(1, 0, "agent".into());
    buffer.apply(patch(1, 0, "agent"), Some(grant)).unwrap();
    assert_eq!(buffer.snapshot(), (1, 1, "agent"));
}

#[test]
fn tabs_are_distinguishable_by_kind_and_id() {
    use atto_studio::Tab;
    assert_ne!(Tab::File(7), Tab::Chat(7));
    assert_ne!(Tab::Chat(7), Tab::Terminal(7));
    assert_eq!(Tab::File(7), Tab::File(7));
}