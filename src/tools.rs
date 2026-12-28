//! Tool resolution: env paths, a bundled tools directory, vendored
//! binaries embedded at build time, and `PATH` — in that order.
//!
//! `attoc`, `node`, `oresfmt` and the upstream `atto-index`,
//! `atto-debugger`, `atto-profiler` and `atto-coverage-pr` tools are
//! external programs. This module only locates them; it never shells
//! out. With the `vendored-tools` feature, `build.rs` copies the
//! binaries named by `ATTOC`, `ORESFMT`, `NODE`, `ATTO_INDEX`,
//! `ATTO_DEBUGGER`, `ATTO_PROFILER` and `ATTO_COVERAGE` into the
//! build output and embeds them with `include_bytes!`;
//! [`extract_vendored`] materializes one into a bounded temp file at
//! runtime. Without the feature (or without a source binary at build
//! time) resolution falls back to env and `PATH`, exactly as before.

use crate::acol;
use crate::atto_tools::ToolKind;
use crate::coverage::{self, CoverageDelta};
use crate::debugger::{self, DebuggerSummary};
use crate::integrations::IndexReport;
use crate::profiler::{self, ProfilerAnalysis};
use crate::runner::{self, CheckVerdict, RunOutcome, RunnerError};
use std::path::{Path, PathBuf};

/// Maximum size of a vendored binary accepted for extraction (512 MiB).
pub const MAX_VENDORED_BYTES: usize = 512 * 1024 * 1024;

/// Where a resolved tool came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolSource {
    /// Explicit environment variable.
    Env,
    /// `ATTO_STUDIO_TOOLS_DIR` bundled directory.
    BundledDir,
    /// Binary embedded at build time via the `vendored-tools` feature.
    Vendored,
    /// Found by scanning `PATH`.
    Path,
}

/// A resolved tool: its executable path and where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedTool {
    /// Executable path.
    pub path: PathBuf,
    /// Resolution source.
    pub source: ToolSource,
}

/// Environment variable consulted for each tool kind.
#[must_use]
pub const fn env_var_for(kind: ToolKind) -> &'static str {
    match kind {
        ToolKind::Attoc => "ATTOC",
        ToolKind::AttoIndex => "ATTO_INDEX",
        ToolKind::AttoProfiler => "ATTO_PROFILER",
        ToolKind::AttoDebugger => "ATTO_DEBUGGER",
        ToolKind::AttoCoverage => "ATTO_COVERAGE",
        ToolKind::AttoMcp => "ATTO_MCP",
        ToolKind::AttoFormat => "ORESFMT",
        ToolKind::AttoLsp => "ATTO_LSP",
        ToolKind::AttoCheck => "ATTO_CHECK",
        ToolKind::AttoRun => "ATTO_RUN",
    }
}

/// Environment variable for the Node runtime.
pub const NODE_ENV_VAR: &str = "NODE";

/// Environment variable naming a directory holding bundled tools.
pub const TOOLS_DIR_ENV_VAR: &str = "ATTO_STUDIO_TOOLS_DIR";

/// Look for `name` inside one directory. Pure: no environment access.
#[must_use]
pub fn resolve_in(dir: &Path, name: &str) -> Option<PathBuf> {
    let candidate = dir.join(name);
    if candidate.is_file() {
        Some(candidate)
    } else {
        None
    }
}

/// Scan a `PATH`-style string for `name`. Pure: no environment access.
#[must_use]
pub fn find_on_path(name: &str, path_var: &str) -> Option<PathBuf> {
    for entry in std::env::split_paths(path_var) {
        if let Some(found) = resolve_in(&entry, name) {
            return Some(found);
        }
    }
    None
}

/// Resolve a tool kind: env var, bundled dir, vendored, then `PATH`.
#[must_use]
pub fn resolve_tool(kind: ToolKind) -> Option<ResolvedTool> {
    let name = kind.executable();
    if let Ok(value) = std::env::var(env_var_for(kind)) {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Some(ResolvedTool {
                path,
                source: ToolSource::Env,
            });
        }
    }
    if let Ok(dir) = std::env::var(TOOLS_DIR_ENV_VAR) {
        if let Some(path) = resolve_in(Path::new(&dir), name) {
            return Some(ResolvedTool {
                path,
                source: ToolSource::BundledDir,
            });
        }
    }
    if let Some(path) = extract_vendored(name) {
        return Some(ResolvedTool {
            path,
            source: ToolSource::Vendored,
        });
    }
    if let Ok(path_var) = std::env::var("PATH") {
        if let Some(path) = find_on_path(name, &path_var) {
            return Some(ResolvedTool {
                path,
                source: ToolSource::Path,
            });
        }
    }
    None
}

/// Resolve `attoc`.
#[must_use]
pub fn resolve_attoc() -> Option<ResolvedTool> {
    resolve_tool(ToolKind::Attoc)
}

/// Resolve `node`.
#[must_use]
pub fn resolve_node() -> Option<ResolvedTool> {
    if let Ok(value) = std::env::var(NODE_ENV_VAR) {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Some(ResolvedTool {
                path,
                source: ToolSource::Env,
            });
        }
    }
    if let Ok(dir) = std::env::var(TOOLS_DIR_ENV_VAR) {
        if let Some(path) = resolve_in(Path::new(&dir), "node") {
            return Some(ResolvedTool {
                path,
                source: ToolSource::BundledDir,
            });
        }
    }
    if let Some(path) = extract_vendored("node") {
        return Some(ResolvedTool {
            path,
            source: ToolSource::Vendored,
        });
    }
    if let Ok(path_var) = std::env::var("PATH") {
        if let Some(path) = find_on_path("node", &path_var) {
            return Some(ResolvedTool {
                path,
                source: ToolSource::Path,
            });
        }
    }
    None
}

/// Resolve `oresfmt` (the canonical `atto-format` binary).
#[must_use]
pub fn resolve_oresfmt() -> Option<ResolvedTool> {
    resolve_tool(ToolKind::AttoFormat)
}

/// Check one `.atto` file with the resolved `attoc`. `NoVerdict` when
/// no `attoc` can be resolved.
#[must_use]
pub fn check_file_resolved(path: &Path, timeout_ms: u64) -> CheckVerdict {
    match resolve_attoc() {
        Some(tool) => runner::check_file(&tool.path, path, timeout_ms),
        None => CheckVerdict::NoVerdict,
    }
}

/// Run an Atto program with the resolved `attoc` and `node`. Fails
/// closed with [`RunnerError::SpawnFailed`] when either is missing.
pub fn run_file_resolved(
    path: &Path,
    args: &[&str],
    timeout_ms: u64,
) -> Result<RunOutcome, RunnerError> {
    let attoc = resolve_attoc().ok_or(RunnerError::SpawnFailed)?;
    let node = resolve_node().ok_or(RunnerError::SpawnFailed)?;
    runner::run_file(&attoc.path, &node.path, path, args, timeout_ms)
}

/// Format one file with the resolved `oresfmt --stdout`. Returns the
/// canonical formatted source. Fails closed when `oresfmt` is missing
/// or exits non-zero.
pub fn format_with_oresfmt_resolved(path: &Path, timeout_ms: u64) -> Result<String, RunnerError> {
    let tool = resolve_oresfmt().ok_or(RunnerError::SpawnFailed)?;
    format_with_oresfmt(&tool.path, path, timeout_ms)
}

/// Format one file with an explicit `oresfmt` binary (`--stdout`).
pub fn format_with_oresfmt(
    oresfmt: &Path,
    path: &Path,
    timeout_ms: u64,
) -> Result<String, RunnerError> {
    let outcome = runner::run_command(oresfmt, &["--stdout", &path.to_string_lossy()], timeout_ms)?;
    if !outcome.succeeded() {
        return Err(RunnerError::SpawnFailed);
    }
    Ok(outcome.stdout)
}

/// Index one `atto-index-facts-v1` JSONL file with a real `atto-index`
/// binary and adapt its `functions` columnar export into an
/// [`IndexReport`]. Runs `ingest` then `columnar export functions`,
/// then parses the ACOL file with [`acol::parse_acol_file`]. Fails
/// closed: any non-zero exit or unparsable export is an error.
pub fn index_functions_report(
    index: &Path,
    facts: &Path,
    db: &Path,
    out: &Path,
    timeout_ms: u64,
) -> Result<IndexReport, RunnerError> {
    let ingest = runner::run_command(
        index,
        &[
            "ingest",
            &facts.to_string_lossy(),
            "--db",
            &db.to_string_lossy(),
        ],
        timeout_ms,
    )?;
    if !ingest.succeeded() {
        return Err(RunnerError::SpawnFailed);
    }
    let export = runner::run_command(
        index,
        &[
            "columnar",
            "export",
            "functions",
            &out.to_string_lossy(),
            "--db",
            &db.to_string_lossy(),
        ],
        timeout_ms,
    )?;
    if !export.succeeded() {
        return Err(RunnerError::SpawnFailed);
    }
    let table = acol::parse_acol_file(out).map_err(|_| RunnerError::Io)?;
    acol::functions_to_index_report(&table).map_err(|_| RunnerError::Io)
}

/// [`index_functions_report`] with the resolved `atto-index` binary.
/// Fails closed with [`RunnerError::SpawnFailed`] when none resolves.
pub fn index_functions_report_resolved(
    facts: &Path,
    db: &Path,
    out: &Path,
    timeout_ms: u64,
) -> Result<IndexReport, RunnerError> {
    let tool = resolve_tool(ToolKind::AttoIndex).ok_or(RunnerError::SpawnFailed)?;
    index_functions_report(&tool.path, facts, db, out, timeout_ms)
}

/// Export the `functions` table from an existing `atto-index`
/// database and adapt it into an [`IndexReport`].
fn export_functions_report(
    index: &Path,
    db: &Path,
    out: &Path,
    timeout_ms: u64,
) -> Result<IndexReport, RunnerError> {
    let export = runner::run_command(
        index,
        &[
            "columnar",
            "export",
            "functions",
            &out.to_string_lossy(),
            "--db",
            &db.to_string_lossy(),
        ],
        timeout_ms,
    )?;
    if !export.succeeded() {
        return Err(RunnerError::SpawnFailed);
    }
    let table = acol::parse_acol_file(out).map_err(|_| RunnerError::Io)?;
    acol::functions_to_index_report(&table).map_err(|_| RunnerError::Io)
}

/// Index a source tree with a real `atto-index` binary and adapt its
/// `functions` columnar export into an [`IndexReport`]. Runs
/// `update <root> --db <db> --attoc <attoc>` (which requires an
/// `attoc` with `--index` support) then `columnar export functions`,
/// then parses the ACOL file. Fails closed: any non-zero exit or
/// unparsable export is an error.
pub fn index_update_functions_report(
    index: &Path,
    attoc: &Path,
    root: &Path,
    db: &Path,
    out: &Path,
    timeout_ms: u64,
) -> Result<IndexReport, RunnerError> {
    let update = runner::run_command(
        index,
        &[
            "update",
            &root.to_string_lossy(),
            "--db",
            &db.to_string_lossy(),
            "--attoc",
            &attoc.to_string_lossy(),
        ],
        timeout_ms,
    )?;
    if !update.succeeded() {
        return Err(RunnerError::SpawnFailed);
    }
    export_functions_report(index, db, out, timeout_ms)
}

/// [`index_update_functions_report`] with the resolved `atto-index`
/// and `attoc` binaries. Fails closed with
/// [`RunnerError::SpawnFailed`] when either does not resolve.
pub fn index_update_functions_report_resolved(
    root: &Path,
    db: &Path,
    out: &Path,
    timeout_ms: u64,
) -> Result<IndexReport, RunnerError> {
    let index = resolve_tool(ToolKind::AttoIndex).ok_or(RunnerError::SpawnFailed)?;
    let attoc = resolve_attoc().ok_or(RunnerError::SpawnFailed)?;
    index_update_functions_report(&index.path, &attoc.path, root, db, out, timeout_ms)
}

/// Summarize one `atto-debug-event-v1` capture with a real
/// `atto-debugger` binary: feed the capture on stdin to
/// `summarize-v1` and parse its `key=value` summary line. Fails
/// closed on a missing/oversized capture, a non-zero exit, or an
/// unparsable summary.
pub fn debugger_summarize_v1(
    debugger: &Path,
    capture: &Path,
    timeout_ms: u64,
) -> Result<DebuggerSummary, RunnerError> {
    let metadata = std::fs::metadata(capture).map_err(|_| RunnerError::Io)?;
    if metadata.len() > debugger::MAX_CAPTURE_BYTES as u64 {
        return Err(RunnerError::InputTooLarge);
    }
    let data = std::fs::read(capture).map_err(|_| RunnerError::Io)?;
    let outcome = runner::run_command_stdin(debugger, &["summarize-v1"], &data, timeout_ms)?;
    if !outcome.succeeded() {
        return Err(RunnerError::SpawnFailed);
    }
    debugger::parse_summary(&outcome.stdout).map_err(|_| RunnerError::Io)
}

/// [`debugger_summarize_v1`] with the resolved `atto-debugger`
/// binary. Fails closed with [`RunnerError::SpawnFailed`] when none
/// resolves.
pub fn debugger_summarize_v1_resolved(
    capture: &Path,
    timeout_ms: u64,
) -> Result<DebuggerSummary, RunnerError> {
    let tool = resolve_tool(ToolKind::AttoDebugger).ok_or(RunnerError::SpawnFailed)?;
    debugger_summarize_v1(&tool.path, capture, timeout_ms)
}

/// Analyze one profiler trace with a real `atto-profiler` binary
/// (`analyze TRACE.json`) and parse its critical-path report.
/// Fails closed on a non-zero exit or unparsable output.
pub fn profiler_analyze(
    profiler: &Path,
    trace: &Path,
    timeout_ms: u64,
) -> Result<ProfilerAnalysis, RunnerError> {
    let outcome =
        runner::run_command(profiler, &["analyze", &trace.to_string_lossy()], timeout_ms)?;
    if !outcome.succeeded() {
        return Err(RunnerError::SpawnFailed);
    }
    profiler::parse_analysis(&outcome.stdout).map_err(|_| RunnerError::Io)
}

/// [`profiler_analyze`] with the resolved `atto-profiler` binary.
/// Fails closed with [`RunnerError::SpawnFailed`] when none resolves.
pub fn profiler_analyze_resolved(
    trace: &Path,
    timeout_ms: u64,
) -> Result<ProfilerAnalysis, RunnerError> {
    let tool = resolve_tool(ToolKind::AttoProfiler).ok_or(RunnerError::SpawnFailed)?;
    profiler_analyze(&tool.path, trace, timeout_ms)
}

/// Compare two exact candidate maps with a real `atto-coverage-pr`
/// binary and parse its `atto-pr-coverage-delta-v1` report. The
/// database must already contain both maps and their runs (imported
/// with `atto-coverage import-map` / `import-run`). Fails closed on
/// a non-zero exit or unparsable output.
#[allow(clippy::too_many_arguments)]
pub fn coverage_pr_delta(
    coverage_pr: &Path,
    db: &Path,
    base_map: &str,
    head_map: &str,
    base_tree: &str,
    head_tree: &str,
    base_manifest: &str,
    head_manifest: &str,
    timeout_ms: u64,
) -> Result<CoverageDelta, RunnerError> {
    let outcome = runner::run_command(
        coverage_pr,
        &[
            &db.to_string_lossy(),
            base_map,
            head_map,
            base_tree,
            head_tree,
            base_manifest,
            head_manifest,
        ],
        timeout_ms,
    )?;
    if !outcome.succeeded() {
        return Err(RunnerError::SpawnFailed);
    }
    coverage::parse_delta(&outcome.stdout).map_err(|_| RunnerError::Io)
}

/// [`coverage_pr_delta`] with the resolved `atto-coverage-pr`
/// binary. Fails closed with [`RunnerError::SpawnFailed`] when none
/// resolves.
#[allow(clippy::too_many_arguments)]
pub fn coverage_pr_delta_resolved(
    db: &Path,
    base_map: &str,
    head_map: &str,
    base_tree: &str,
    head_tree: &str,
    base_manifest: &str,
    head_manifest: &str,
    timeout_ms: u64,
) -> Result<CoverageDelta, RunnerError> {
    let tool = resolve_tool(ToolKind::AttoCoverage).ok_or(RunnerError::SpawnFailed)?;
    coverage_pr_delta(
        &tool.path,
        db,
        base_map,
        head_map,
        base_tree,
        head_tree,
        base_manifest,
        head_manifest,
        timeout_ms,
    )
}

#[cfg(feature = "vendored-tools")]
fn vendored_bytes(name: &str) -> Option<&'static [u8]> {
    let bytes: &'static [u8] = match name {
        "attoc" => include_bytes!(concat!(env!("OUT_DIR"), "/attoc")),
        "oresfmt" => include_bytes!(concat!(env!("OUT_DIR"), "/oresfmt")),
        "node" => include_bytes!(concat!(env!("OUT_DIR"), "/node")),
        "atto-index" => include_bytes!(concat!(env!("OUT_DIR"), "/atto-index")),
        "atto-debugger" => include_bytes!(concat!(env!("OUT_DIR"), "/atto-debugger")),
        "atto-profiler" => include_bytes!(concat!(env!("OUT_DIR"), "/atto-profiler")),
        "atto-coverage" => include_bytes!(concat!(env!("OUT_DIR"), "/atto-coverage")),
        _ => return None,
    };
    if bytes.is_empty() || bytes.len() > MAX_VENDORED_BYTES {
        return None;
    }
    Some(bytes)
}

#[cfg(not(feature = "vendored-tools"))]
fn vendored_bytes(_name: &str) -> Option<&'static [u8]> {
    None
}

/// Materialize a vendored binary into a bounded temp file and return
/// its path. Returns `None` when the feature is off, the binary was
/// not embedded at build time, or extraction fails.
#[must_use]
pub fn extract_vendored(name: &str) -> Option<PathBuf> {
    let bytes = vendored_bytes(name)?;
    let dir = std::env::temp_dir().join(format!(
        "atto-studio-vendored-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).ok()?;
    let dest = dir.join(name);
    std::fs::write(&dest, bytes).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755)).ok()?;
    }
    Some(dest)
}
