//! Tab and pane model.
//!
//! File, agent and terminal tabs are equal tab types: each is identified by a
//! validated [`TabId`] and carries a [`TabKind`]. A [`Workspace`] owns panes;
//! each pane owns an ordered list of tab ids plus one active tab.
//!
//! [`Workspace`]: crate::workspace::Workspace

use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Maximum length in bytes of a [`TabId`], [`PaneId`] or child session id.
pub const MAX_ID_LEN: usize = 64;
/// Maximum length in bytes of a tab title.
pub const MAX_TITLE_LEN: usize = 256;
/// Maximum length in bytes of a file path stored in a tab.
pub const MAX_PATH_LEN: usize = 4096;

/// Errors produced while validating identifiers, tabs and panes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TabError {
    /// An identifier was empty.
    EmptyId {
        /// Human-readable identifier kind.
        what: &'static str,
    },
    /// An identifier exceeded [`MAX_ID_LEN`].
    IdTooLong {
        /// Human-readable identifier kind.
        what: &'static str,
        /// Observed byte length.
        len: usize,
    },
    /// An identifier contained a character outside the allowed set
    /// (`A-Z`, `a-z`, `0-9`, `.`, `_`, `:`, `-`).
    InvalidCharacter {
        /// Human-readable identifier kind.
        what: &'static str,
        /// The rejected character.
        character: char,
    },
    /// A file path was empty or contained a NUL byte.
    InvalidPath,
    /// A tab title contained a control character or was too long.
    InvalidTitle,
    /// A pane listed the same tab id more than once.
    DuplicateTab,
    /// A pane's active tab is not one of its tabs.
    InvalidActiveTab,
}

impl fmt::Display for TabError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyId { what } => write!(f, "{what} must not be empty"),
            Self::IdTooLong { what, len } => {
                write!(f, "{what} is {len} bytes, maximum is {MAX_ID_LEN}")
            }
            Self::InvalidCharacter { what, character } => {
                write!(f, "{what} contains invalid character {character:?}")
            }
            Self::InvalidPath => f.write_str("path must be non-empty and contain no NUL bytes"),
            Self::InvalidTitle => {
                f.write_str("title is empty, too long or contains control characters")
            }
            Self::DuplicateTab => f.write_str("pane lists the same tab id more than once"),
            Self::InvalidActiveTab => f.write_str("pane active tab is not present in the pane"),
        }
    }
}

impl std::error::Error for TabError {}

fn validate_id(raw: &str, what: &'static str) -> Result<(), TabError> {
    if raw.is_empty() {
        return Err(TabError::EmptyId { what });
    }
    if raw.len() > MAX_ID_LEN {
        return Err(TabError::IdTooLong { what, len: raw.len() });
    }
    for character in raw.chars() {
        let valid = character.is_ascii_alphanumeric()
            || matches!(character, '.' | '_' | ':' | '-');
        if !valid {
            return Err(TabError::InvalidCharacter { what, character });
        }
    }
    Ok(())
}

macro_rules! validated_id {
    ($name:ident, $what:literal) => {
        #[doc = concat!("Validated identifier for a ", $what, ".")]
        #[doc = ""]
        #[doc = "Accepted characters are ASCII alphanumerics and `.`, `_`, `:`, `-`;"]
        #[doc = concat!("length is bounded by [`MAX_ID_LEN`]. Deserialization validates too.")]
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            #[doc = concat!("Creates a validated ", $what, ".")]
            pub fn new(raw: &str) -> Result<Self, TabError> {
                validate_id(raw, $what)?;
                Ok(Self(raw.to_owned()))
            }

            /// Returns the identifier as a string slice.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl FromStr for $name {
            type Err = TabError;

            fn from_str(raw: &str) -> Result<Self, Self::Err> {
                Self::new(raw)
            }
        }

        impl TryFrom<String> for $name {
            type Error = TabError;

            fn try_from(raw: String) -> Result<Self, Self::Error> {
                validate_id(&raw, $what)?;
                Ok(Self(raw))
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> Self {
                value.0
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }
    };
}

validated_id!(TabId, "tab id");
validated_id!(PaneId, "pane id");

/// The payload of a tab. All three kinds are first-class and equal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TabKind {
    /// A file editor tab backed by a [`crate::buffer::TextBuffer`].
    File {
        /// Workspace-relative or absolute path of the edited file.
        path: PathBuf,
    },
    /// An agent conversation tab attached to a registered agent session.
    Agent {
        /// Identifier of the agent session.
        session_id: String,
    },
    /// A terminal tab attached to a spawned terminal session.
    Terminal {
        /// Identifier of the terminal (PTY) session.
        pty_id: String,
    },
}

impl TabKind {
    /// Creates a file tab kind after validating the path.
    pub fn file(path: impl Into<PathBuf>) -> Result<Self, TabError> {
        let path = path.into();
        validate_path(&path)?;
        Ok(Self::File { path })
    }

    /// Creates an agent tab kind after validating the session id.
    pub fn agent(session_id: &str) -> Result<Self, TabError> {
        validate_id(session_id, "agent session id")?;
        Ok(Self::Agent {
            session_id: session_id.to_owned(),
        })
    }

    /// Creates a terminal tab kind after validating the PTY id.
    pub fn terminal(pty_id: &str) -> Result<Self, TabError> {
        validate_id(pty_id, "terminal id")?;
        Ok(Self::Terminal {
            pty_id: pty_id.to_owned(),
        })
    }

    /// Re-validates a tab kind, for use after deserialization.
    pub fn validate(&self) -> Result<(), TabError> {
        match self {
            Self::File { path } => validate_path(path),
            Self::Agent { session_id } => validate_id(session_id, "agent session id"),
            Self::Terminal { pty_id } => validate_id(pty_id, "terminal id"),
        }
    }

    /// Returns a short human-readable label for the tab kind.
    pub fn label(&self) -> String {
        match self {
            Self::File { path } => path
                .file_name()
                .map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into()),
            Self::Agent { session_id } => format!("Agent {session_id}"),
            Self::Terminal { pty_id } => format!("Terminal {pty_id}"),
        }
    }
}

fn validate_path(path: &std::path::Path) -> Result<(), TabError> {
    let raw = path.as_os_str();
    if raw.is_empty() || raw.len() > MAX_PATH_LEN {
        return Err(TabError::InvalidPath);
    }
    if raw.to_string_lossy().contains('\0') {
        return Err(TabError::InvalidPath);
    }
    Ok(())
}

/// A tab with a validated id, payload and display title.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tab {
    id: TabId,
    kind: TabKind,
    title: String,
}

impl Tab {
    /// Creates a tab. The title defaults to the kind label.
    pub fn new(id: TabId, kind: TabKind) -> Result<Self, TabError> {
        kind.validate()?;
        let title = kind.label();
        Self::with_title(id, kind, title)
    }

    /// Creates a tab with an explicit title, validated for length and control
    /// characters.
    pub fn with_title(id: TabId, kind: TabKind, title: String) -> Result<Self, TabError> {
        kind.validate()?;
        if title.is_empty()
            || title.len() > MAX_TITLE_LEN
            || title.chars().any(char::is_control)
        {
            return Err(TabError::InvalidTitle);
        }
        Ok(Self { id, kind, title })
    }

    /// Returns the tab id.
    pub fn id(&self) -> &TabId {
        &self.id
    }

    /// Returns the tab payload.
    pub fn kind(&self) -> &TabKind {
        &self.kind
    }

    /// Returns the display title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Replaces the title after validation.
    pub fn set_title(&mut self, title: String) -> Result<(), TabError> {
        if title.is_empty()
            || title.len() > MAX_TITLE_LEN
            || title.chars().any(char::is_control)
        {
            return Err(TabError::InvalidTitle);
        }
        self.title = title;
        Ok(())
    }
}

/// A pane: an ordered list of tabs plus the active tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pane {
    id: PaneId,
    tabs: Vec<TabId>,
    active: Option<TabId>,
}

impl Pane {
    /// Creates an empty pane.
    pub fn new(id: PaneId) -> Self {
        Self {
            id,
            tabs: Vec::new(),
            active: None,
        }
    }

    /// Creates a pane from restored parts, rejecting duplicate tab ids and an
    /// active tab that is not present.
    pub fn from_parts(
        id: PaneId,
        tabs: Vec<TabId>,
        active: Option<TabId>,
    ) -> Result<Self, TabError> {
        let mut seen = Vec::new();
        for tab in &tabs {
            if seen.contains(tab) {
                return Err(TabError::DuplicateTab);
            }
            seen.push(tab.clone());
        }
        if let Some(active) = &active {
            if !tabs.contains(active) {
                return Err(TabError::InvalidActiveTab);
            }
        }
        Ok(Self { id, tabs, active })
    }

    /// Returns the pane id.
    pub fn id(&self) -> &PaneId {
        &self.id
    }

    /// Returns the ordered tab ids in this pane.
    pub fn tabs(&self) -> &[TabId] {
        &self.tabs
    }

    /// Returns the active tab, if any.
    pub fn active_tab(&self) -> Option<&TabId> {
        self.active.as_ref()
    }

    /// Returns true when the pane contains no tabs.
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    pub(crate) fn contains(&self, tab: &TabId) -> bool {
        self.tabs.contains(tab)
    }

    pub(crate) fn insert(&mut self, index: usize, tab: TabId) -> bool {
        if index > self.tabs.len() {
            return false;
        }
        self.tabs.insert(index, tab.clone());
        self.active = Some(tab);
        true
    }

    pub(crate) fn remove(&mut self, tab: &TabId) -> Option<usize> {
        let index = self.tabs.iter().position(|candidate| candidate == tab)?;
        self.tabs.remove(index);
        if self.active.as_ref() == Some(tab) {
            self.active = self.tabs.last().cloned();
        }
        Some(index)
    }

    pub(crate) fn set_active(&mut self, tab: Option<TabId>) -> bool {
        if let Some(tab) = &tab {
            if !self.tabs.contains(tab) {
                return false;
            }
        }
        self.active = tab;
        true
    }
}

/// Direction of a pane split.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitDirection {
    /// Split side by side; the new pane is placed to the right.
    Horizontal,
    /// Split top to bottom; the new pane is placed below.
    Vertical,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_ids() {
        assert_eq!(TabId::new(""), Err(TabError::EmptyId { what: "tab id" }));
        assert!(TabId::new(&"a".repeat(MAX_ID_LEN + 1)).is_err());
        assert!(TabId::new("bad id").is_err());
        assert!(PaneId::new("pane/1").is_err());
        assert!(TabId::new("tab-1").is_ok());
    }

    #[test]
    fn deserialization_validates_ids() {
        assert!(serde_json::from_str::<TabId>("\"tab-1\"").is_ok());
        assert!(serde_json::from_str::<TabId>("\"bad id\"").is_err());
    }

    #[test]
    fn tab_kinds_are_equal_citizens() {
        let file = TabKind::file("src/main.rs").expect("path");
        let agent = TabKind::agent("agent-1").expect("session");
        let terminal = TabKind::terminal("pty-1").expect("pty");
        assert!(matches!(file, TabKind::File { .. }));
        assert!(matches!(agent, TabKind::Agent { .. }));
        assert!(matches!(terminal, TabKind::Terminal { .. }));
        assert_eq!(file.label(), "main.rs");
    }

    #[test]
    fn pane_from_parts_rejects_duplicates_and_bad_active() {
        let a = TabId::new("a").expect("id");
        let b = TabId::new("b").expect("id");
        let pane = PaneId::new("pane-1").expect("id");
        assert!(Pane::from_parts(pane.clone(), vec![a.clone(), a], None).is_err());
        assert!(Pane::from_parts(pane, vec![b], Some(TabId::new("a").expect("id"))).is_err());
    }
}
