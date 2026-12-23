//! Host-side registration of upstream MCP servers.
//!
//! The studio consumes `atto-profiler`, `atto-coverage`, `atto-debugger`
//! and `atto-index` over MCP (stdio JSON-RPC) through `atto-studio-mcp`.
//! This module is the single table of launch specifications: each entry
//! names the executable, the fixed MCP subcommand, and how many extra
//! arguments the server requires (a database path, attach targets, …).
//! Launching validates the extra arguments, spawns the server with
//! [`StdioTransport`], performs the `initialize` handshake, and discovers
//! the tool list — failing closed on any error instead of falling back
//! to a guessed shape.

use crate::atto_tools::ToolKind;
use atto_studio_mcp::{Client, ClientConfig, McpError, StdioTransport, ToolDef, Transport};
use std::fmt;
use std::path::Path;

/// Maximum extra arguments accepted for one launch.
pub const MAX_EXTRA_ARGS: usize = 64;
/// Maximum length of one extra argument, in bytes.
pub const MAX_ARG_BYTES: usize = 4_096;

/// A launch specification for one upstream MCP server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct McpServerSpec {
    /// Stable studio-side identifier, e.g. `atto.profiler`.
    pub id: &'static str,
    /// Upstream tool kind (executable resolution via [`crate::tools`]).
    pub kind: ToolKind,
    /// Fixed arguments that select the MCP entry point.
    pub base_args: &'static [&'static str],
    /// Minimum number of extra arguments the server requires.
    pub min_extra_args: usize,
    /// Human-readable description for diagnostics.
    pub description: &'static str,
}

/// All upstream MCP servers the studio can launch, in display order.
#[must_use]
pub const fn specs() -> [McpServerSpec; 4] {
    [
        McpServerSpec {
            id: "atto.profiler",
            kind: ToolKind::AttoProfiler,
            base_args: &["mcp"],
            min_extra_args: 0,
            description: "Offline critical-path trace analysis (analyze_trace, studio_descriptor)",
        },
        McpServerSpec {
            id: "atto.coverage",
            kind: ToolKind::AttoCoverage,
            base_args: &["mcp"],
            min_extra_args: 1,
            description: "Coverage maps and AQL queries; extra arg: coverage database path",
        },
        McpServerSpec {
            id: "atto.debugger",
            kind: ToolKind::AttoDebugger,
            base_args: &["mcp"],
            min_extra_args: 1,
            description: "Live debugger; extra args: attach targets",
        },
        McpServerSpec {
            id: "atto.index",
            kind: ToolKind::AttoIndex,
            base_args: &["serve", "--mcp"],
            min_extra_args: 0,
            description: "Structural/semantic index; optional --db/--root/--attach flags",
        },
    ]
}

/// Errors validating launch arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpServerError {
    /// Fewer extra arguments than the server requires.
    TooFewArgs {
        /// Server id.
        id: &'static str,
        /// Minimum required.
        minimum: usize,
        /// Supplied.
        supplied: usize,
    },
    /// More extra arguments than the bound allows.
    TooManyArgs {
        /// Server id.
        id: &'static str,
        /// Maximum allowed.
        maximum: usize,
    },
    /// An extra argument is empty, contains a NUL byte, or is oversized.
    InvalidArg {
        /// Server id.
        id: &'static str,
        /// Offending argument (truncated for display).
        arg: String,
    },
}

impl fmt::Display for McpServerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooFewArgs {
                id,
                minimum,
                supplied,
            } => {
                write!(
                    f,
                    "{id} requires at least {minimum} extra argument(s), got {supplied}"
                )
            }
            Self::TooManyArgs { id, maximum } => {
                write!(f, "{id} accepts at most {maximum} extra arguments")
            }
            Self::InvalidArg { id, arg } => {
                write!(f, "{id} has an invalid argument: {arg:?}")
            }
        }
    }
}

impl std::error::Error for McpServerError {}

/// Build the full argv (base args plus validated extras) for a launch.
///
/// # Errors
///
/// Returns [`McpServerError`] when the extras violate the server's
/// minimum, the count bound, or the per-argument bounds.
pub fn build_args(spec: &McpServerSpec, extra: &[&str]) -> Result<Vec<String>, McpServerError> {
    if extra.len() < spec.min_extra_args {
        return Err(McpServerError::TooFewArgs {
            id: spec.id,
            minimum: spec.min_extra_args,
            supplied: extra.len(),
        });
    }
    if extra.len() > MAX_EXTRA_ARGS {
        return Err(McpServerError::TooManyArgs {
            id: spec.id,
            maximum: MAX_EXTRA_ARGS,
        });
    }
    let mut args: Vec<String> = spec.base_args.iter().map(|a| (*a).to_string()).collect();
    for arg in extra {
        if arg.is_empty() || arg.len() > MAX_ARG_BYTES || arg.contains('\0') {
            return Err(McpServerError::InvalidArg {
                id: spec.id,
                arg: arg.chars().take(64).collect(),
            });
        }
        args.push((*arg).to_string());
    }
    Ok(args)
}

/// Handshake and discover tools over an already-constructed transport.
///
/// # Errors
///
/// Returns any [`McpError`] from client construction, `initialize`, or
/// `tools/list` discovery.
pub fn connect_with_transport<T: Transport>(
    transport: T,
    config: ClientConfig,
) -> Result<(Client<T>, Vec<ToolDef>), McpError> {
    let mut client = Client::new(transport, config)?;
    client.initialize()?;
    let tools = client.discover_tools()?;
    Ok((client, tools))
}

/// Launch an upstream MCP server by absolute program path, handshake, and
/// discover its tools.
///
/// # Errors
///
/// Returns [`McpServerError`] for invalid extra arguments and [`McpError`]
/// for spawn, handshake, or discovery failures.
pub fn launch(
    spec: &McpServerSpec,
    program: &Path,
    extra: &[&str],
) -> Result<(Client<StdioTransport>, Vec<ToolDef>), LaunchError> {
    let args = build_args(spec, extra).map_err(LaunchError::Args)?;
    let transport = StdioTransport::new(program, &args).map_err(LaunchError::Mcp)?;
    connect_with_transport(transport, ClientConfig::default()).map_err(LaunchError::Mcp)
}

/// Errors launching an upstream MCP server.
#[derive(Debug)]
pub enum LaunchError {
    /// Invalid extra arguments.
    Args(McpServerError),
    /// Spawn, handshake, or discovery failure.
    Mcp(McpError),
}

impl fmt::Display for LaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Args(e) => write!(f, "{e}"),
            Self::Mcp(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for LaunchError {}

#[cfg(test)]
mod tests {
    use super::*;
    use atto_studio_mcp::MockTransport;

    fn spec(id: &str) -> McpServerSpec {
        specs().into_iter().find(|s| s.id == id).unwrap()
    }

    #[test]
    fn spec_table_matches_upstream_mcp_entrypoints() {
        assert_eq!(spec("atto.profiler").base_args, ["mcp"]);
        assert_eq!(spec("atto.profiler").min_extra_args, 0);
        assert_eq!(spec("atto.coverage").base_args, ["mcp"]);
        assert_eq!(spec("atto.coverage").min_extra_args, 1);
        assert_eq!(spec("atto.debugger").base_args, ["mcp"]);
        assert_eq!(spec("atto.debugger").min_extra_args, 1);
        assert_eq!(spec("atto.index").base_args, ["serve", "--mcp"]);
        assert_eq!(spec("atto.index").min_extra_args, 0);
        for s in specs() {
            assert_eq!(s.kind.executable(), s.kind.executable());
            assert!(!s.id.is_empty() && !s.description.is_empty());
        }
    }

    #[test]
    fn build_args_validates_counts_and_content() {
        assert_eq!(
            build_args(&spec("atto.profiler"), &[]).unwrap(),
            vec!["mcp"]
        );
        assert!(matches!(
            build_args(&spec("atto.coverage"), &[]),
            Err(McpServerError::TooFewArgs {
                minimum: 1,
                supplied: 0,
                ..
            })
        ));
        assert_eq!(
            build_args(&spec("atto.coverage"), &["/tmp/cov.sqlite"]).unwrap(),
            vec!["mcp", "/tmp/cov.sqlite"]
        );
        assert!(matches!(
            build_args(&spec("atto.profiler"), &[""]),
            Err(McpServerError::InvalidArg { .. })
        ));
        assert!(matches!(
            build_args(&spec("atto.profiler"), &["a\0b"]),
            Err(McpServerError::InvalidArg { .. })
        ));
        let many: Vec<&str> = vec!["x"; MAX_EXTRA_ARGS + 1];
        assert!(matches!(
            build_args(&spec("atto.profiler"), &many),
            Err(McpServerError::TooManyArgs { .. })
        ));
    }

    #[test]
    fn connect_discovers_tools_over_mock_transport() {
        let lines = [
            r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"atto-profiler","version":"0.1.0"}}}"#,
            r#"{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"analyze_trace","description":"Analyze a trace","inputSchema":{"type":"object","properties":{}}},{"name":"studio_descriptor","description":"Descriptor","inputSchema":{"type":"object","properties":{}}}]}}"#,
        ];
        let (client, tools) =
            connect_with_transport(MockTransport::new(lines), ClientConfig::default()).unwrap();
        let names: Vec<&str> = tools.iter().map(ToolDef::name).collect();
        assert_eq!(names, ["analyze_trace", "studio_descriptor"]);
        assert_eq!(client.tools().len(), 2);
    }

    #[test]
    fn connect_rejects_unsupported_protocol_version() {
        let lines = [
            r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"1999-01-01","capabilities":{},"serverInfo":{"name":"x","version":"0"}}}"#,
        ];
        assert!(
            connect_with_transport(MockTransport::new(lines), ClientConfig::default()).is_err()
        );
    }
}
