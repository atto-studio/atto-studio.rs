#![forbid(unsafe_code)]

use atto_studio_protocol::{Conflict, Patch};
use atto_studio_sandbox::Approval;

#[derive(Debug, PartialEq, Eq)]
pub enum Tab { File(u64), Chat(u64), Terminal(u64) }

pub struct Buffer {
    id: u64,
    revision: u64,
    text: String,
    limit: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Rejection { Denied, Conflict(Conflict) }

impl Buffer {
    /// Allocate an ID that is unique for this open document's lifetime and never reused.
    pub fn open(id: u64, text: String, limit: usize) -> Self {
        Self { id, revision: 0, text, limit }
    }

    pub fn snapshot(&self) -> (u64, u64, &str) {
        (self.id, self.revision, &self.text)
    }

    pub fn edit(&mut self, text: String) -> Result<(), Conflict> {
        self.commit(Patch { document: self.id, revision: self.revision, replacement: text })
    }

    fn commit(&mut self, patch: Patch) -> Result<(), Conflict> {
        let next = patch.next_revision(self.id, self.revision, self.limit)?;
        self.text = patch.replacement;
        self.revision = next;
        Ok(())
    }

    pub fn apply(&mut self, patch: Patch, approval: Option<Approval>) -> Result<(), Rejection> {
        let grant = approval.ok_or(Rejection::Denied)?;
        if !grant.consume(patch.document, patch.revision, &patch.replacement) {
            return Err(Rejection::Denied);
        }
        self.commit(patch).map_err(Rejection::Conflict)
    }
}

#[test]
fn stale_review_preserves_unsaved_edit() {
    let mut file = Buffer::open(1, String::new(), 100);
    let patch = Patch { document: 1, revision: 0, replacement: "agent".into() };
    let grant = Approval::reviewed(1, 0, "agent".into());
    file.edit("human".into()).unwrap();
    assert_eq!(file.apply(patch, Some(grant)), Err(Rejection::Conflict(Conflict::Stale)));
    assert_eq!(file.snapshot(), (1, 1, "human"));
}
