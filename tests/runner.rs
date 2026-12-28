//! Tests for the attoc runner using fake argv programs (no attoc needed).

#![cfg(unix)]

use atto_studio::runner::{check_file, run_command, run_file, CheckVerdict, RunnerError};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "atto-runner-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write script");
    let mut permissions = std::fs::metadata(&path).expect("metadata").permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&path, permissions).expect("chmod");
    path
}

#[test]
fn run_command_captures_output_and_exit_code() {
    let dir = temp_dir("capture");
    let program = script(&dir, "fake", "echo hello; echo err >&2; exit 3");
    let outcome = run_command(&program, &[], 5_000).expect("run");
    assert_eq!(outcome.exit_code, Some(3));
    assert!(outcome.stdout.contains("hello"));
    assert!(outcome.stderr.contains("err"));
    assert!(!outcome.succeeded());
}

#[test]
fn run_command_rejects_bad_arguments() {
    let dir = temp_dir("args");
    let program = script(&dir, "fake", "exit 0");
    assert_eq!(
        run_command(&program, &["bad\0arg"], 1_000),
        Err(RunnerError::InvalidArgument)
    );
    assert_eq!(
        run_command(Path::new(""), &[], 1_000),
        Err(RunnerError::EmptyProgram)
    );
    assert_eq!(
        run_command(&program, &[], 1_000).map(|o| o.exit_code),
        Ok(Some(0))
    );
}

#[test]
fn run_command_times_out_and_kills() {
    let dir = temp_dir("timeout");
    let program = script(&dir, "slow", "sleep 5");
    assert_eq!(run_command(&program, &[], 200), Err(RunnerError::TimedOut));
}

#[test]
fn check_file_maps_exit_codes_to_verdicts() {
    let dir = temp_dir("verdicts");
    let ok = script(&dir, "attoc-ok", "exit 0");
    let bad = script(&dir, "attoc-bad", "exit 1");
    let crash = script(&dir, "attoc-crash", "exit 2");
    let file = dir.join("main.atto");
    std::fs::write(&file, "fnc main(): int { return 1; }\n").expect("fixture");
    assert_eq!(check_file(&ok, &file, 5_000), CheckVerdict::Accepted);
    assert_eq!(check_file(&bad, &file, 5_000), CheckVerdict::Rejected);
    assert_eq!(check_file(&crash, &file, 5_000), CheckVerdict::NoVerdict);
    assert_eq!(
        check_file(Path::new("/nonexistent/attoc"), &file, 1_000),
        CheckVerdict::NoVerdict
    );
}

#[test]
fn run_file_refuses_unaccepted_source() {
    let dir = temp_dir("refuse");
    let attoc = script(&dir, "attoc", "exit 1");
    let node = script(&dir, "node", "echo should-not-run");
    let file = dir.join("main.atto");
    std::fs::write(&file, "fnc main(): int { return 1; }\n").expect("fixture");
    assert_eq!(
        run_file(&attoc, &node, &file, &[], 5_000),
        Err(RunnerError::NotAccepted)
    );
}

#[test]
fn run_file_executes_emitted_program() {
    let dir = temp_dir("execute");
    // Fake attoc: --check succeeds; --emit=js writes a JS file.
    let attoc = script(
        &dir,
        "attoc",
        "if [ \"$1\" = \"--check\" ]; then exit 0; fi\nprintf 'console.log(\"ran\");\\n' > \"$4\"",
    );
    let node = script(&dir, "node", "cat \"$1\"");
    let file = dir.join("main.atto");
    std::fs::write(&file, "fnc main(): int { return 1; }\n").expect("fixture");
    let outcome = run_file(&attoc, &node, &file, &[], 5_000).expect("run file");
    assert!(outcome.succeeded());
    assert!(outcome.stdout.contains("console.log"));
}

#[test]
fn real_attoc_and_node_e2e_when_configured() {
    // NOT_EXECUTED unless ATTOC and NODE are set (e.g. local attoc build).
    let (Ok(attoc), Ok(node)) = (std::env::var("ATTOC"), std::env::var("NODE")) else {
        eprintln!("SKIP: ATTOC/NODE not set");
        return;
    };
    // The demo main.atto uses namespace-scoped imports, which the browser
    // backend rejects at --emit=js time; simple.atto is the runnable case.
    let file = PathBuf::from("fixtures/atto-demo/simple.atto");
    assert_eq!(
        check_file(Path::new(&attoc), &file, 30_000),
        CheckVerdict::Accepted
    );
    let outcome = run_file(Path::new(&attoc), Path::new(&node), &file, &[], 30_000);
    assert!(outcome.is_ok(), "real attoc+node run failed: {outcome:?}");
    assert!(outcome.expect("run").succeeded());
}
