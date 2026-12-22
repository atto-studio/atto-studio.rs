//! Run Atto code easily: check, emit and execute via `attoc`.
//!
//! All subprocesses are argv-only (never a shell), with bounded output and
//! a timeout. Exit-code mapping follows the `atto check` verdict contract:
//! 0 = accepted, 1 = recognized source rejection, anything else (including
//! timeouts and spawn failures) = no verdict, never a false success.
//!
//! `attoc` and `node` are external tools; this module does not vendor
//! them. Tests use fake argv programs, so they never require `attoc`.

use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Maximum captured stdout/stderr per run (256 KiB).
pub const MAX_OUTPUT: usize = 256 * 1024;
/// Default subprocess timeout.
pub const DEFAULT_TIMEOUT_MS: u64 = 30_000;
/// Maximum argument count.
pub const MAX_ARGS: usize = 64;
/// Maximum single argument length.
pub const MAX_ARG_BYTES: usize = 4_096;

/// Runner errors. Messages never include unbounded attacker data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunnerError {
    /// Program path is empty.
    EmptyProgram,
    /// Too many arguments.
    TooManyArgs,
    /// Argument contains a NUL byte or is too long.
    InvalidArgument,
    /// Stdin input exceeds the size bound.
    InputTooLarge,
    /// Program could not be spawned.
    SpawnFailed,
    /// The run exceeded its timeout and was killed.
    TimedOut,
    /// Filesystem operation failed.
    Io,
    /// `attoc --check` did not accept the source; execution was refused.
    NotAccepted,
}

impl fmt::Display for RunnerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::EmptyProgram => "empty program path",
            Self::TooManyArgs => "too many arguments",
            Self::InvalidArgument => "invalid argument",
            Self::InputTooLarge => "stdin input exceeds size limit",
            Self::SpawnFailed => "program could not be spawned",
            Self::TimedOut => "run timed out",
            Self::Io => "filesystem error",
            Self::NotAccepted => "source was not accepted by attoc --check",
        })
    }
}

impl std::error::Error for RunnerError {}

/// Result of one bounded subprocess run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutcome {
    /// Exit code, or `None` if the process was killed on timeout.
    pub exit_code: Option<i32>,
    /// Captured stdout, truncated to [`MAX_OUTPUT`].
    pub stdout: String,
    /// Captured stderr, truncated to [`MAX_OUTPUT`].
    pub stderr: String,
    /// Whether the run was killed for exceeding the timeout.
    pub timed_out: bool,
}

impl RunOutcome {
    /// Whether the process exited successfully.
    #[must_use]
    pub fn succeeded(&self) -> bool {
        self.exit_code == Some(0) && !self.timed_out
    }
}

/// Verdict of `attoc --check`, per the `atto check` contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckVerdict {
    /// Exit 0: source accepted.
    Accepted,
    /// Exit 1: recognized source rejection.
    Rejected,
    /// Any other outcome: no verdict (missing tool, timeout, crash).
    NoVerdict,
}

/// Run an argv-only command with bounded output and a timeout.
pub fn run_command(
    program: &Path,
    args: &[&str],
    timeout_ms: u64,
) -> Result<RunOutcome, RunnerError> {
    if program.as_os_str().is_empty() {
        return Err(RunnerError::EmptyProgram);
    }
    if args.len() > MAX_ARGS {
        return Err(RunnerError::TooManyArgs);
    }
    for arg in args {
        if arg.len() > MAX_ARG_BYTES || arg.contains('\0') {
            return Err(RunnerError::InvalidArgument);
        }
    }
    let mut command = Command::new(program);
    command
        .args(args.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = spawn_with_retry(&mut command)?;
    let deadline = Instant::now() + Duration::from_millis(timeout_ms.max(1));
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut stdout = String::new();
                let mut stderr = String::new();
                if let Some(pipe) = child.stdout.take() {
                    let mut buffer = Vec::new();
                    let _ = pipe.take(MAX_OUTPUT as u64).read_to_end(&mut buffer);
                    stdout = String::from_utf8_lossy(&buffer).into_owned();
                }
                if let Some(pipe) = child.stderr.take() {
                    let mut buffer = Vec::new();
                    let _ = pipe.take(MAX_OUTPUT as u64).read_to_end(&mut buffer);
                    stderr = String::from_utf8_lossy(&buffer).into_owned();
                }
                return Ok(RunOutcome {
                    exit_code: status.code(),
                    stdout,
                    stderr,
                    timed_out: false,
                });
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(RunnerError::TimedOut);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => {
                // Transient wait error (e.g. EINTR): keep polling
                // until the deadline instead of failing the run.
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(RunnerError::TimedOut);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

/// Maximum stdin bytes accepted by [`run_command_stdin`] (1 MiB).
pub const MAX_STDIN: usize = 1024 * 1024;

/// Run an argv-only command with bounded stdin and bounded output.
/// The input is written before polling; callers must keep it within
/// [`MAX_STDIN`] (upstream tools that read stdin fully before
/// printing, such as `atto-debugger summarize-v1`, are the target).
pub fn run_command_stdin(
    program: &Path,
    args: &[&str],
    stdin_data: &[u8],
    timeout_ms: u64,
) -> Result<RunOutcome, RunnerError> {
    if program.as_os_str().is_empty() {
        return Err(RunnerError::EmptyProgram);
    }
    if args.len() > MAX_ARGS {
        return Err(RunnerError::TooManyArgs);
    }
    for arg in args {
        if arg.len() > MAX_ARG_BYTES || arg.contains('\0') {
            return Err(RunnerError::InvalidArgument);
        }
    }
    if stdin_data.len() > MAX_STDIN {
        return Err(RunnerError::InputTooLarge);
    }
    let mut command = Command::new(program);
    command
        .args(args.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = spawn_with_retry(&mut command)?;
    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        let _ = stdin.write_all(stdin_data);
        let _ = stdin.flush();
    }
    let deadline = Instant::now() + Duration::from_millis(timeout_ms.max(1));
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut stdout = String::new();
                let mut stderr = String::new();
                if let Some(pipe) = child.stdout.take() {
                    let mut buffer = Vec::new();
                    let _ = pipe.take(MAX_OUTPUT as u64).read_to_end(&mut buffer);
                    stdout = String::from_utf8_lossy(&buffer).into_owned();
                }
                if let Some(pipe) = child.stderr.take() {
                    let mut buffer = Vec::new();
                    let _ = pipe.take(MAX_OUTPUT as u64).read_to_end(&mut buffer);
                    stderr = String::from_utf8_lossy(&buffer).into_owned();
                }
                return Ok(RunOutcome {
                    exit_code: status.code(),
                    stdout,
                    stderr,
                    timed_out: false,
                });
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(RunnerError::TimedOut);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(RunnerError::TimedOut);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

/// Spawn a command, retrying transient fork failures (e.g. `EAGAIN`
/// under parallel load) a bounded number of times before giving up.
pub(crate) fn spawn_with_retry(command: &mut Command) -> Result<std::process::Child, RunnerError> {
    let mut last_error = None;
    for attempt in 0..3 {
        match command.spawn() {
            Ok(child) => return Ok(child),
            Err(err) => {
                last_error = Some(err);
                if attempt < 2 {
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
    }
    let _ = last_error;
    Err(RunnerError::SpawnFailed)
}

/// Check one `.atto` file with `attoc --check`.
pub fn check_file(attoc: &Path, path: &Path, timeout_ms: u64) -> CheckVerdict {
    match run_command(attoc, &["--check", &path.to_string_lossy()], timeout_ms) {
        Ok(outcome) if outcome.exit_code == Some(0) => CheckVerdict::Accepted,
        Ok(outcome) if outcome.exit_code == Some(1) => CheckVerdict::Rejected,
        _ => CheckVerdict::NoVerdict,
    }
}

/// Emit JavaScript for one `.atto` file with `attoc --emit=js`.
pub fn emit_js(
    attoc: &Path,
    path: &Path,
    out: &Path,
    timeout_ms: u64,
) -> Result<RunOutcome, RunnerError> {
    run_command(
        attoc,
        &[
            "--emit=js",
            &path.to_string_lossy(),
            "-o",
            &out.to_string_lossy(),
        ],
        timeout_ms,
    )
}

/// Run an Atto program easily: check it, emit JS, then execute it with
/// `node`. Fails closed: a non-accepted check never reaches execution.
/// The emitted file is removed afterwards.
pub fn run_file(
    attoc: &Path,
    node: &Path,
    path: &Path,
    args: &[&str],
    timeout_ms: u64,
) -> Result<RunOutcome, RunnerError> {
    if check_file(attoc, path, timeout_ms) != CheckVerdict::Accepted {
        return Err(RunnerError::NotAccepted);
    }
    let dir = std::env::temp_dir().join(format!(
        "atto-studio-run-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).map_err(|_| RunnerError::Io)?;
    let emitted: PathBuf = dir.join("program.js");
    let result = emit_js(attoc, path, &emitted, timeout_ms).and_then(|outcome| {
        if !outcome.succeeded() {
            return Err(RunnerError::SpawnFailed);
        }
        let emitted_arg = emitted.to_string_lossy().into_owned();
        let mut all_args: Vec<&str> = vec![emitted_arg.as_str()];
        all_args.extend_from_slice(args);
        run_command(node, &all_args, timeout_ms)
    });
    let _ = std::fs::remove_dir_all(&dir);
    result
}
