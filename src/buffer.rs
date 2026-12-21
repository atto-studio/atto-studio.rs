//! Versioned text buffers with patch validation and bounded undo history.
//!
//! A buffer carries a monotonically increasing revision. Patches must name the
//! exact revision they were computed against; otherwise they are rejected and
//! the document is left unchanged. Dirty state is content-based: the current
//! text hash is compared with the hash recorded by [`TextBuffer::mark_saved`].
//!
//! External modifications on disk are detected by hashing the bytes supplied by
//! the caller and comparing them with the saved baseline.

use std::fmt;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Maximum number of retained undo (and redo) entries.
pub const MAX_UNDO_ENTRIES: usize = 256;
/// Maximum number of edits accepted in a single patch.
pub const MAX_EDITS_PER_PATCH: usize = 1024;
/// Maximum byte length of a single replacement string.
pub const MAX_EDIT_BYTES: usize = 1024 * 1024;
/// Maximum byte length of buffer text.
pub const MAX_BUFFER_BYTES: usize = 4 * 1024 * 1024;

/// A byte range in buffer text, end-exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ByteRange {
    /// Start byte offset.
    pub start: usize,
    /// End byte offset (exclusive).
    pub end: usize,
}

impl ByteRange {
    /// Creates a range. Bounds are validated when the range is applied.
    pub fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    /// Returns `end - start` using saturating arithmetic.
    pub fn len(&self) -> usize {
        self.end.saturating_sub(self.start)
    }

    /// Returns true when the range is empty.
    pub fn is_empty(&self) -> bool {
        self.end <= self.start
    }
}

/// A single replacement edit within a patch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextEdit {
    /// Byte range to replace.
    pub range: ByteRange,
    /// Replacement text inserted at the range.
    pub replacement: String,
}

impl TextEdit {
    /// Creates an edit.
    pub fn new(start: usize, end: usize, replacement: impl Into<String>) -> Self {
        Self {
            range: ByteRange::new(start, end),
            replacement: replacement.into(),
        }
    }
}

/// Proof that a user explicitly approved overriding a dirty buffer.
///
/// The value cannot be fabricated by deserialization; callers must obtain it
/// through [`UserApproval::grant`] at the point where a human decision is
/// recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserApproval {
    _private: (),
}

impl UserApproval {
    /// Records an explicit user approval.
    pub fn grant() -> Self {
        Self { _private: () }
    }
}

/// Policy controlling whether an agent patch may touch a dirty buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverridePolicy {
    /// Refuse to overwrite a buffer with unsaved edits.
    Deny,
    /// Allow the patch only with an explicit user approval token.
    AllowDirtyWithUserApproval(UserApproval),
}

impl Default for OverridePolicy {
    fn default() -> Self {
        Self::Deny
    }
}

/// Describes an external change detected on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalChange {
    /// Buffer revision at detection time.
    pub buffer_revision: u64,
    /// Hex SHA-256 of the saved baseline.
    pub expected_hash: String,
    /// Hex SHA-256 of the bytes currently on disk.
    pub actual_hash: String,
}

/// Errors produced by buffer operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BufferError {
    /// The patch named a revision other than the current one.
    StalePatch {
        /// Revision named by the patch.
        expected: u64,
        /// Current buffer revision.
        actual: u64,
    },
    /// A range fell outside the buffer or was inverted.
    OutOfBounds {
        /// Start offset.
        start: usize,
        /// End offset.
        end: usize,
        /// Buffer byte length.
        len: usize,
    },
    /// A range boundary was not on a UTF-8 character boundary.
    NotCharBoundary {
        /// Rejected byte offset.
        offset: usize,
    },
    /// Two edits in one patch overlapped.
    OverlappingEdits,
    /// A patch contained too many edits.
    TooManyEdits {
        /// Observed edit count.
        count: usize,
        /// Accepted maximum.
        max: usize,
    },
    /// A replacement string exceeded [`MAX_EDIT_BYTES`].
    EditTooLarge {
        /// Observed byte length.
        len: usize,
        /// Accepted maximum.
        max: usize,
    },
    /// An agent patch attempted to replace unsaved edits without approval.
    DirtyBufferConflict,
    /// The revision counter would overflow.
    RevisionOverflow,
    /// The initial or resulting text exceeded [`MAX_BUFFER_BYTES`].
    BufferTooLarge {
        /// Observed byte length.
        len: usize,
        /// Accepted maximum.
        max: usize,
    },
    /// A restored saved hash was not 64 lowercase hex characters.
    InvalidSavedHash,
    /// A restored revision was zero.
    InvalidRevision,
}

impl fmt::Display for BufferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StalePatch { expected, actual } => {
                write!(f, "stale patch: expected revision {expected}, current {actual}")
            }
            Self::OutOfBounds { start, end, len } => {
                write!(f, "edit range {start}..{end} is outside buffer length {len}")
            }
            Self::NotCharBoundary { offset } => {
                write!(f, "offset {offset} is not a UTF-8 character boundary")
            }
            Self::OverlappingEdits => f.write_str("patch edits overlap or share a start offset"),
            Self::TooManyEdits { count, max } => {
                write!(f, "patch has {count} edits, maximum is {max}")
            }
            Self::EditTooLarge { len, max } => {
                write!(f, "replacement is {len} bytes, maximum is {max}")
            }
            Self::DirtyBufferConflict => {
                f.write_str("buffer has unsaved edits; explicit user approval is required")
            }
            Self::RevisionOverflow => f.write_str("buffer revision counter overflowed"),
            Self::BufferTooLarge { len, max } => {
                write!(f, "buffer text is {len} bytes, maximum is {max}")
            }
            Self::InvalidSavedHash => f.write_str("saved hash must be 64 lowercase hex characters"),
            Self::InvalidRevision => f.write_str("buffer revision must be at least 1"),
        }
    }
}

impl std::error::Error for BufferError {}

fn hash_bytes(bytes: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(bytes);
    let mut out = [0_u8; 32];
    out.copy_from_slice(&digest);
    out
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    out
}

fn hex_decode_32(raw: &str) -> Option<[u8; 32]> {
    if raw.len() != 64 {
        return None;
    }
    let bytes = raw.as_bytes();
    let mut out = [0_u8; 32];
    for (index, pair) in bytes.chunks_exact(2).enumerate() {
        let high = hex_value(pair.first().copied()?)?;
        let low = hex_value(pair.get(1).copied()?)?;
        *out.get_mut(index)? = (high << 4) | low;
    }
    Some(out)
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

#[derive(Debug, Clone)]
struct UndoEntry {
    text: String,
}

/// A versioned text buffer.
#[derive(Debug, Clone)]
pub struct TextBuffer {
    text: String,
    revision: u64,
    saved_hash: [u8; 32],
    undo: Vec<UndoEntry>,
    redo: Vec<UndoEntry>,
}

impl TextBuffer {
    /// Creates a buffer from initial text. The revision starts at 1 and the
    /// initial content is treated as the saved baseline.
    pub fn new(text: impl Into<String>) -> Result<Self, BufferError> {
        let text = text.into();
        if text.len() > MAX_BUFFER_BYTES {
            return Err(BufferError::BufferTooLarge {
                len: text.len(),
                max: MAX_BUFFER_BYTES,
            });
        }
        let saved_hash = hash_bytes(text.as_bytes());
        Ok(Self {
            text,
            revision: 1,
            saved_hash,
            undo: Vec::new(),
            redo: Vec::new(),
        })
    }

    /// Restores a buffer from persisted parts.
    pub fn from_parts(
        text: String,
        revision: u64,
        saved_hash_hex: &str,
    ) -> Result<Self, BufferError> {
        if revision == 0 {
            return Err(BufferError::InvalidRevision);
        }
        if text.len() > MAX_BUFFER_BYTES {
            return Err(BufferError::BufferTooLarge {
                len: text.len(),
                max: MAX_BUFFER_BYTES,
            });
        }
        let saved_hash = hex_decode_32(saved_hash_hex).ok_or(BufferError::InvalidSavedHash)?;
        Ok(Self {
            text,
            revision,
            saved_hash,
            undo: Vec::new(),
            redo: Vec::new(),
        })
    }

    /// Returns the current revision.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Returns the buffer text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Returns true when the current text differs from the saved baseline.
    pub fn is_dirty(&self) -> bool {
        hash_bytes(self.text.as_bytes()) != self.saved_hash
    }

    /// Returns the hex SHA-256 of the saved baseline.
    pub fn saved_hash_hex(&self) -> String {
        hex_encode(&self.saved_hash)
    }

    /// Returns the number of undo entries retained.
    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    /// Returns the number of redo entries retained.
    pub fn redo_depth(&self) -> usize {
        self.redo.len()
    }

    fn check_text_size(len: usize) -> Result<(), BufferError> {
        if len > MAX_BUFFER_BYTES {
            return Err(BufferError::BufferTooLarge {
                len,
                max: MAX_BUFFER_BYTES,
            });
        }
        Ok(())
    }

    fn validate_edits(&self, edits: &[TextEdit]) -> Result<Vec<TextEdit>, BufferError> {
        if edits.len() > MAX_EDITS_PER_PATCH {
            return Err(BufferError::TooManyEdits {
                count: edits.len(),
                max: MAX_EDITS_PER_PATCH,
            });
        }
        let len = self.text.len();
        let mut checked = Vec::with_capacity(edits.len());
        let mut growth = 0_usize;
        for edit in edits {
            let start = edit.range.start;
            let end = edit.range.end;
            if start > end || end > len {
                return Err(BufferError::OutOfBounds { start, end, len });
            }
            if !self.text.is_char_boundary(start) {
                return Err(BufferError::NotCharBoundary { offset: start });
            }
            if !self.text.is_char_boundary(end) {
                return Err(BufferError::NotCharBoundary { offset: end });
            }
            if edit.replacement.len() > MAX_EDIT_BYTES {
                return Err(BufferError::EditTooLarge {
                    len: edit.replacement.len(),
                    max: MAX_EDIT_BYTES,
                });
            }
            growth = growth
                .checked_add(edit.replacement.len())
                .ok_or(BufferError::BufferTooLarge {
                    len: usize::MAX,
                    max: MAX_BUFFER_BYTES,
                })?;
            checked.push(edit.clone());
        }
        checked.sort_by(|left, right| {
            left.range
                .start
                .cmp(&right.range.start)
                .then(left.range.end.cmp(&right.range.end))
        });
        for pair in checked.windows(2) {
            let (Some(previous), Some(current)) = (pair.first(), pair.get(1)) else {
                continue;
            };
            if current.range.start < previous.range.end
                || (current.range.start == previous.range.start
                    && previous.range.start == previous.range.end
                    && current.range.start == current.range.end)
            {
                return Err(BufferError::OverlappingEdits);
            }
        }
        let removed: usize = checked.iter().map(|edit| edit.range.len()).sum();
        let projected = len
            .checked_sub(removed)
            .and_then(|value| value.checked_add(growth))
            .ok_or(BufferError::BufferTooLarge {
                len: usize::MAX,
                max: MAX_BUFFER_BYTES,
            })?;
        Self::check_text_size(projected)?;
        Ok(checked)
    }

    fn push_undo(&mut self) {
        if self.undo.len() >= MAX_UNDO_ENTRIES {
            self.undo.remove(0);
        }
        self.undo.push(UndoEntry {
            text: self.text.clone(),
        });
    }

    fn push_redo(&mut self) {
        if self.redo.len() >= MAX_UNDO_ENTRIES {
            self.redo.remove(0);
        }
        self.redo.push(UndoEntry {
            text: self.text.clone(),
        });
    }

    fn bump_revision(&mut self) -> Result<u64, BufferError> {
        self.revision = self
            .revision
            .checked_add(1)
            .ok_or(BufferError::RevisionOverflow)?;
        Ok(self.revision)
    }

    /// Applies a patch computed against `expected_revision`.
    ///
    /// On any validation failure the buffer is unchanged. Returns the new
    /// revision on success.
    pub fn apply_patch(
        &mut self,
        expected_revision: u64,
        edits: &[TextEdit],
    ) -> Result<u64, BufferError> {
        if expected_revision != self.revision {
            return Err(BufferError::StalePatch {
                expected: expected_revision,
                actual: self.revision,
            });
        }
        let mut checked = self.validate_edits(edits)?;
        if checked.is_empty() {
            return Ok(self.revision);
        }
        checked.sort_by(|left, right| right.range.start.cmp(&left.range.start));
        self.push_undo();
        for edit in &checked {
            self.text
                .replace_range(edit.range.start..edit.range.end, &edit.replacement);
        }
        self.redo.clear();
        self.bump_revision()
    }

    /// Applies a patch proposed by an agent.
    ///
    /// The revision must match and, unless the buffer is clean, an explicit
    /// [`OverridePolicy::AllowDirtyWithUserApproval`] token is required.
    pub fn apply_agent_patch(
        &mut self,
        expected_revision: u64,
        edits: &[TextEdit],
        policy: OverridePolicy,
    ) -> Result<u64, BufferError> {
        if expected_revision != self.revision {
            return Err(BufferError::StalePatch {
                expected: expected_revision,
                actual: self.revision,
            });
        }
        if self.is_dirty() && !matches!(policy, OverridePolicy::AllowDirtyWithUserApproval(_)) {
            return Err(BufferError::DirtyBufferConflict);
        }
        self.apply_patch(expected_revision, edits)
    }

    /// Undoes the most recent change. Returns the new revision, or `None` when
    /// there is nothing to undo.
    pub fn undo(&mut self) -> Result<Option<u64>, BufferError> {
        let Some(entry) = self.undo.pop() else {
            return Ok(None);
        };
        self.push_redo();
        self.text = entry.text;
        let revision = self.bump_revision()?;
        Ok(Some(revision))
    }

    /// Redoes the most recently undone change. Returns the new revision, or
    /// `None` when there is nothing to redo.
    pub fn redo(&mut self) -> Result<Option<u64>, BufferError> {
        let Some(entry) = self.redo.pop() else {
            return Ok(None);
        };
        if self.undo.len() >= MAX_UNDO_ENTRIES {
            self.undo.remove(0);
        }
        self.undo.push(UndoEntry {
            text: self.text.clone(),
        });
        self.text = entry.text;
        let revision = self.bump_revision()?;
        Ok(Some(revision))
    }

    /// Marks the current text as the saved baseline and clears dirty state.
    pub fn mark_saved(&mut self) {
        self.saved_hash = hash_bytes(self.text.as_bytes());
    }

    /// Compares the supplied on-disk bytes with the saved baseline.
    ///
    /// Returns `Some` when they differ, including when the file was deleted or
    /// replaced with different content.
    pub fn check_external_change(&self, on_disk_bytes: &[u8]) -> Option<ExternalChange> {
        let actual = hash_bytes(on_disk_bytes);
        if actual == self.saved_hash {
            return None;
        }
        Some(ExternalChange {
            buffer_revision: self.revision,
            expected_hash: hex_encode(&self.saved_hash),
            actual_hash: hex_encode(&actual),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buffer(text: &str) -> TextBuffer {
        TextBuffer::new(text).expect("bounded buffer")
    }

    #[test]
    fn stale_patch_is_rejected_and_leaves_text_unchanged() {
        let mut buffer = buffer("hello");
        let revision = buffer.revision();
        buffer
            .apply_patch(revision, &[TextEdit::new(0, 5, "world")])
            .expect("fresh patch");
        let after = buffer.text().to_owned();
        let error = buffer
            .apply_patch(revision, &[TextEdit::new(0, 5, "stale")])
            .expect_err("stale patch must fail");
        assert_eq!(
            error,
            BufferError::StalePatch {
                expected: revision,
                actual: revision + 1
            }
        );
        assert_eq!(buffer.text(), after);
    }

    #[test]
    fn rejects_bounds_and_utf8_boundary_violations() {
        let mut buffer = buffer("héllo");
        let revision = buffer.revision();
        assert!(buffer
            .apply_patch(revision, &[TextEdit::new(0, 100, "x")])
            .is_err());
        assert_eq!(
            buffer.apply_patch(revision, &[TextEdit::new(1, 2, "x")]),
            Err(BufferError::NotCharBoundary { offset: 1 })
        );
        assert_eq!(buffer.text(), "héllo");
    }

    #[test]
    fn overlapping_edits_are_rejected() {
        let mut buffer = buffer("abcdef");
        let revision = buffer.revision();
        let edits = [TextEdit::new(0, 3, "x"), TextEdit::new(2, 4, "y")];
        assert_eq!(
            buffer.apply_patch(revision, &edits),
            Err(BufferError::OverlappingEdits)
        );
        assert_eq!(buffer.text(), "abcdef");
    }

    #[test]
    fn undo_redo_and_saved_baseline() {
        let mut buffer = buffer("a");
        let revision = buffer.revision();
        let second = buffer
            .apply_patch(revision, &[TextEdit::new(1, 1, "b")])
            .expect("insert");
        assert_eq!(buffer.text(), "ab");
        assert!(buffer.is_dirty());
        buffer.mark_saved();
        assert!(!buffer.is_dirty());
        let third = buffer
            .apply_patch(second, &[TextEdit::new(2, 2, "c")])
            .expect("insert");
        assert_eq!(third, second + 1);
        assert!(buffer.undo().expect("undo").is_some());
        assert_eq!(buffer.text(), "ab");
        assert!(!buffer.is_dirty());
        assert!(buffer.undo().expect("undo").is_some());
        assert_eq!(buffer.text(), "a");
        assert!(buffer.is_dirty());
        assert!(buffer.redo().expect("redo").is_some());
        assert_eq!(buffer.text(), "ab");
        assert!(!buffer.is_dirty());
    }

    #[test]
    fn undo_history_is_bounded() {
        let mut buffer = buffer("");
        let mut revision = buffer.revision();
        for index in 0..(MAX_UNDO_ENTRIES + 32) {
            let edit = TextEdit::new(index, index, "x");
            revision = buffer.apply_patch(revision, &[edit]).expect("append");
        }
        assert_eq!(buffer.undo_depth(), MAX_UNDO_ENTRIES);
    }

    #[test]
    fn external_change_detection_uses_saved_baseline() {
        let buffer = buffer("stable");
        assert!(buffer.check_external_change(b"stable").is_none());
        let change = buffer
            .check_external_change(b"changed on disk")
            .expect("detected");
        assert_eq!(change.buffer_revision, buffer.revision());
        assert_ne!(change.expected_hash, change.actual_hash);
    }

    #[test]
    fn agent_patch_cannot_overwrite_dirty_buffer() {
        let mut buffer = buffer("base");
        let revision = buffer.revision();
        buffer
            .apply_patch(revision, &[TextEdit::new(4, 4, " user")])
            .expect("user edit");
        assert!(buffer.is_dirty());
        let current = buffer.revision();
        let error = buffer
            .apply_agent_patch(current, &[TextEdit::new(0, 4, "agent")], OverridePolicy::Deny)
            .expect_err("dirty conflict");
        assert_eq!(error, BufferError::DirtyBufferConflict);
        assert_eq!(buffer.text(), "base user");
        let approved = buffer
            .apply_agent_patch(
                current,
                &[TextEdit::new(0, 4, "agent")],
                OverridePolicy::AllowDirtyWithUserApproval(UserApproval::grant()),
            )
            .expect("approved patch");
        assert_eq!(buffer.text(), "agent user");
        assert_eq!(approved, current + 1);
    }

    #[test]
    fn from_parts_validates_hash_and_revision() {
        let buffer = buffer("x");
        let restored =
            TextBuffer::from_parts("x".to_owned(), 7, &buffer.saved_hash_hex()).expect("restore");
        assert_eq!(restored.revision(), 7);
        assert_eq!(
            TextBuffer::from_parts("x".to_owned(), 0, &buffer.saved_hash_hex()),
            Err(BufferError::InvalidRevision)
        );
        assert_eq!(
            TextBuffer::from_parts("x".to_owned(), 1, "zz"),
            Err(BufferError::InvalidSavedHash)
        );
    }
}
