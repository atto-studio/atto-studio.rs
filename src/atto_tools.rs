//! Versioned adapters for upstream [atto-lang](https://github.com/atto-lang) tooling.
//!
//! Atto Studio consumes `attoc`, `atto-index.rs`, `atto-profiler.rs`,
//! `atto-debugger.rs` and `atto-coverage.rs`; it does not vendor or duplicate
//! them. Commands are built as argv arrays (never a shell) and probing is bounded.

use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Maximum captured probe output.
pub const MAX_PROBE_OUTPUT: usize = 4_096;
/// Maximum argument count.
pub const MAX_ARGS: usize = 64;
/// Maximum single argument length.
pub const MAX_ARG_BYTES: usize = 4_096;

/// Supported upstream tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKind {
    /// Atto compiler.
    Attoc,
    /// Atto indexer.
    AttoIndex,
    /// Atto profiler.
    AttoProfiler,
    /// Atto debugger.
    AttoDebugger,
    /// Atto coverage.
    AttoCoverage,
    /// Atto MCP server.
    AttoMcp,
    /// Canonical Atto formatter (`oresfmt`).
    AttoFormat,
    /// Atto language server.
    AttoLsp,
    /// `atto check` component.
    AttoCheck,
    /// `atto run` component.
    AttoRun,
}

impl ToolKind {
    /// Canonical executable name.
    #[must_use]
    pub const fn executable(self) -> &'static str {
        match self {
            Self::Attoc => "attoc",
            Self::AttoIndex => "atto-index",
            Self::AttoProfiler => "atto-profiler",
            Self::AttoDebugger => "atto-debugger",
            Self::AttoCoverage => "atto-coverage",
            Self::AttoMcp => "atto-mcp",
            Self::AttoFormat => "oresfmt",
            Self::AttoLsp => "atto-lsp",
            Self::AttoCheck => "atto-check",
            Self::AttoRun => "atto-run",
        }
    }

    /// Minimum supported version for the adapter contract.
    #[must_use]
    pub const fn minimum_version(self) -> Version {
        Version {
            major: 0,
            minor: 1,
            patch: 0,
        }
    }
}

/// Semantic version triple.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    /// Major.
    pub major: u64,
    /// Minor.
    pub minor: u64,
    /// Patch.
    pub patch: u64,
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Parse the first version-like token in a string.
#[must_use]
pub fn parse_version(text: &str) -> Option<Version> {
    for token in text.split(|c: char| !(c.is_ascii_digit() || c == '.')) {
        let parts: Vec<&str> = token.split('.').filter(|part| !part.is_empty()).collect();
        if parts.len() < 2 || parts.len() > 3 {
            continue;
        }
        if !parts
            .iter()
            .all(|part| part.len() <= 9 && part.bytes().all(|b| b.is_ascii_digit()))
        {
            continue;
        }
        let major = parts[0].parse().ok()?;
        let minor = parts[1].parse().ok()?;
        let patch = parts.get(2).and_then(|part| part.parse().ok()).unwrap_or(0);
        return Some(Version {
            major,
            minor,
            patch,
        });
    }
    None
}

/// Result of probing one tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeStatus {
    /// Tool is present and compatible.
    Available {
        /// Reported version.
        version: Version,
    },
    /// Tool could not be executed.
    Unavailable,
    /// Tool exists but is too old or did not report a usable version.
    Incompatible {
        /// Parsed version, if any.
        found: Option<Version>,
        /// Required minimum.
        minimum: Version,
    },
    /// Tool did not answer in time.
    TimedOut,
}

/// Probe result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolProbe {
    /// Tool kind.
    pub kind: ToolKind,
    /// Binary path.
    pub path: PathBuf,
    /// Probe status.
    pub status: ProbeStatus,
}

/// Adapter errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolError {
    /// Program path is empty.
    EmptyProgram,
    /// Too many arguments.
    TooManyArgs,
    /// Argument contains a NUL byte or is too long.
    InvalidArgument,
}

impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::EmptyProgram => "empty program path",
            Self::TooManyArgs => "too many arguments",
            Self::InvalidArgument => "invalid argument",
        })
    }
}

impl std::error::Error for ToolError {}

/// A validated argv-only command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSpec {
    /// Program path.
    pub program: PathBuf,
    /// Arguments.
    pub args: Vec<String>,
}

impl CommandSpec {
    /// Build an argv-only command for an upstream tool.
    pub fn build(kind: ToolKind, program: &Path, args: &[&str]) -> Result<Self, ToolError> {
        let _ = kind;
        if program.as_os_str().is_empty() {
            return Err(ToolError::EmptyProgram);
        }
        if args.len() > MAX_ARGS {
            return Err(ToolError::TooManyArgs);
        }
        let mut owned = Vec::with_capacity(args.len());
        for arg in args {
            if arg.len() > MAX_ARG_BYTES || arg.contains('\0') {
                return Err(ToolError::InvalidArgument);
            }
            owned.push((*arg).to_string());
        }
        Ok(Self {
            program: program.to_path_buf(),
            args: owned,
        })
    }
}

/// Probe a tool with the default two-second timeout.
#[must_use]
pub fn probe(kind: ToolKind, path: &Path) -> ToolProbe {
    probe_with_timeout(kind, path, 2_000)
}

/// Probe a tool's `--version` output with a bounded timeout and output capture.
#[must_use]
pub fn probe_with_timeout(kind: ToolKind, path: &Path, timeout_ms: u64) -> ToolProbe {
    let status = run_probe(kind, path, timeout_ms);
    ToolProbe {
        kind,
        path: path.to_path_buf(),
        status,
    }
}

fn run_probe(kind: ToolKind, path: &Path, timeout_ms: u64) -> ProbeStatus {
    let mut command = Command::new(path);
    command
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = match crate::runner::spawn_with_retry(&mut command) {
        Ok(child) => child,
        Err(_) => return ProbeStatus::Unavailable,
    };
    let deadline = Instant::now() + Duration::from_millis(timeout_ms.max(1));
    loop {
        match child.try_wait() {
            Ok(Some(exit)) => {
                let mut output = String::new();
                if let Some(stdout) = child.stdout.take() {
                    let mut buffer = Vec::new();
                    let _ = stdout
                        .take(MAX_PROBE_OUTPUT as u64)
                        .read_to_end(&mut buffer);
                    output = String::from_utf8_lossy(&buffer).into_owned();
                }
                if !exit.success() {
                    return ProbeStatus::Unavailable;
                }
                let found = parse_version(&output);
                let minimum = kind.minimum_version();
                return match found {
                    Some(version) if version >= minimum => ProbeStatus::Available { version },
                    _ => ProbeStatus::Incompatible { found, minimum },
                };
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return ProbeStatus::TimedOut;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => {
                // Transient wait error (e.g. EINTR): keep polling
                // until the deadline instead of failing the probe.
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return ProbeStatus::TimedOut;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}
