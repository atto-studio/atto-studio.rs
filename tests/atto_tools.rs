//! Tests for the atto-lang tool adapters.

#![cfg(unix)]

use atto_studio::atto_tools::{
    parse_version, probe, probe_with_timeout, CommandSpec, ProbeStatus, ToolError, ToolKind,
    Version,
};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "atto-tools-{tag}-{}-{}",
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
fn parses_versions_from_tool_banners() {
    assert_eq!(
        parse_version("attoc 0.4.2"),
        Some(Version {
            major: 0,
            minor: 4,
            patch: 2
        })
    );
    assert_eq!(
        parse_version("atto-index.rs v1.2"),
        Some(Version {
            major: 1,
            minor: 2,
            patch: 0
        })
    );
    assert_eq!(parse_version("no version here"), None);
    assert_eq!(parse_version("1"), None);
}

#[test]
fn probes_compatible_tool() {
    let dir = temp_dir("available");
    let binary = script(&dir, "attoc", "echo 'attoc 0.2.0'");
    let result = probe(ToolKind::Attoc, &binary);
    assert_eq!(
        result.status,
        ProbeStatus::Available {
            version: Version {
                major: 0,
                minor: 2,
                patch: 0
            }
        }
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn rejects_incompatible_tool_versions() {
    let dir = temp_dir("old");
    let binary = script(&dir, "attoc", "echo 'attoc 0.0.9'");
    let result = probe(ToolKind::Attoc, &binary);
    assert_eq!(
        result.status,
        ProbeStatus::Incompatible {
            found: Some(Version {
                major: 0,
                minor: 0,
                patch: 9
            }),
            minimum: ToolKind::Attoc.minimum_version()
        }
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn rejects_unparseable_version() {
    let dir = temp_dir("unparseable");
    let binary = script(&dir, "attoc", "echo 'unknown build'");
    assert!(matches!(
        probe(ToolKind::Attoc, &binary).status,
        ProbeStatus::Incompatible { found: None, .. }
    ));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn missing_tool_is_unavailable() {
    let dir = temp_dir("missing");
    let result = probe(ToolKind::AttoIndex, &dir.join("does-not-exist"));
    assert_eq!(result.status, ProbeStatus::Unavailable);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn hanging_tool_times_out_and_is_killed() {
    let dir = temp_dir("timeout");
    let binary = script(&dir, "attoc", "sleep 5");
    let result = probe_with_timeout(ToolKind::Attoc, &binary, 150);
    assert_eq!(result.status, ProbeStatus::TimedOut);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn command_specs_are_argv_only_and_bounded() {
    let spec = CommandSpec::build(
        ToolKind::Attoc,
        Path::new("/usr/local/bin/attoc"),
        &["--check", "src/main.atto"],
    )
    .expect("spec");
    assert_eq!(spec.args, vec!["--check", "src/main.atto"]);
    assert_eq!(
        CommandSpec::build(ToolKind::Attoc, Path::new(""), &[]).expect_err("empty"),
        ToolError::EmptyProgram
    );
    assert_eq!(
        CommandSpec::build(ToolKind::Attoc, Path::new("/bin/attoc"), &["bad\0arg"])
            .expect_err("nul"),
        ToolError::InvalidArgument
    );
    let many = vec!["x"; 65];
    assert_eq!(
        CommandSpec::build(ToolKind::Attoc, Path::new("/bin/attoc"), &many).expect_err("many"),
        ToolError::TooManyArgs
    );
}

#[test]
fn executable_names_are_canonical() {
    assert_eq!(ToolKind::Attoc.executable(), "attoc");
    assert_eq!(ToolKind::AttoIndex.executable(), "atto-index");
    assert_eq!(ToolKind::AttoProfiler.executable(), "atto-profiler");
    assert_eq!(ToolKind::AttoDebugger.executable(), "atto-debugger");
    assert_eq!(ToolKind::AttoCoverage.executable(), "atto-coverage");
    assert_eq!(ToolKind::AttoMcp.executable(), "atto-mcp");
}
