//! Unit tests for tool resolution helpers (pure, no environment).

use atto_studio::atto_tools::ToolKind;
use atto_studio::tools::{env_var_for, find_on_path, resolve_in, ToolSource};
use std::path::PathBuf;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("atto-studio-tools-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn env_var_mapping_is_stable() {
    assert_eq!(env_var_for(ToolKind::Attoc), "ATTOC");
    assert_eq!(env_var_for(ToolKind::AttoFormat), "ORESFMT");
    assert_eq!(env_var_for(ToolKind::AttoIndex), "ATTO_INDEX");
    assert_eq!(env_var_for(ToolKind::AttoDebugger), "ATTO_DEBUGGER");
    assert_eq!(env_var_for(ToolKind::AttoCoverage), "ATTO_COVERAGE");
    assert_eq!(env_var_for(ToolKind::AttoProfiler), "ATTO_PROFILER");
}

#[test]
fn resolve_in_finds_files_only() {
    let dir = temp_dir("resolve-in");
    let tool = dir.join("attoc");
    std::fs::write(&tool, "#!/bin/sh\n").unwrap();
    assert_eq!(resolve_in(&dir, "attoc"), Some(tool));
    assert_eq!(resolve_in(&dir, "missing"), None);
    assert_eq!(resolve_in(&dir.join("nope"), "attoc"), None);
}

#[test]
fn find_on_path_scans_in_order() {
    let first = temp_dir("path-first");
    let second = temp_dir("path-second");
    std::fs::write(second.join("oresfmt"), "#!/bin/sh\n").unwrap();
    let path_var = std::env::join_paths([&first, &second])
        .expect("join paths")
        .into_string()
        .expect("path string");
    assert_eq!(
        find_on_path("oresfmt", &path_var),
        Some(second.join("oresfmt"))
    );
    assert_eq!(find_on_path("absent", &path_var), None);
    assert_eq!(find_on_path("oresfmt", ""), None);
}

#[cfg(not(feature = "vendored-tools"))]
#[test]
fn vendored_extraction_is_none_without_feature() {
    assert_eq!(atto_studio::tools::extract_vendored("attoc"), None);
    assert_eq!(atto_studio::tools::extract_vendored("oresfmt"), None);
}

#[test]
fn tool_source_debug_is_stable() {
    assert_eq!(format!("{:?}", ToolSource::Env), "Env");
    assert_eq!(format!("{:?}", ToolSource::Vendored), "Vendored");
}
