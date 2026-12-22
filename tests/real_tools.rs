//! End-to-end tests against the real upstream tools.
//!
//! Every test is skipped (with a `SKIP` message) unless the relevant
//! binary is provided through the environment: `ATTOC`, `NODE`,
//! `ORESFMT`, `ATTO_INDEX`, `ATTO_DEBUGGER`, `ATTO_COVERAGE`,
//! `ATTO_COVERAGE_MAIN` (the `atto-coverage` importer, used only by
//! the coverage delta test), `ATTO_PROFILER`. CI does not set these;
//! run locally with the upstream tools built, e.g.:
//!
//! ```text
//! ATTOC=.../attoc NODE=$(which node) ORESFMT=.../oresfmt \
//! ATTO_INDEX=.../atto-index ATTO_DEBUGGER=.../atto-debugger \
//! ATTO_COVERAGE=.../atto-coverage-pr \
//! ATTO_COVERAGE_MAIN=.../atto-coverage \
//! ATTO_PROFILER=.../atto-profiler \
//! cargo test --test real_tools
//! ```

use atto_studio::atto_tools::{probe, ToolKind};
use atto_studio::runner::{run_command, CheckVerdict};
use atto_studio::tools::{format_with_oresfmt, run_file_resolved};
use std::path::PathBuf;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/atto-demo")
        .join(name)
}

fn env_path(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_file())
}

fn skip(var: &str) -> bool {
    if env_path(var).is_none() {
        eprintln!("SKIP: {var} not set to an existing file");
        true
    } else {
        false
    }
}

#[test]
fn real_attoc_checks_and_runs_simple() {
    if skip("ATTOC") || skip("NODE") {
        return;
    }
    let attoc = env_path("ATTOC").unwrap();
    let node = env_path("NODE").unwrap();
    assert_eq!(
        atto_studio::runner::check_file(&attoc, &fixture("simple.atto"), 30_000),
        CheckVerdict::Accepted
    );
    // The emitted JS is an ES module exporting `main`; executing it
    // succeeds without printing. Assert the emit step itself carries
    // the program's constant instead.
    let emitted =
        std::env::temp_dir().join(format!("atto-studio-real-emit-{}.js", std::process::id()));
    let emit =
        atto_studio::runner::emit_js(&attoc, &fixture("simple.atto"), &emitted, 30_000).unwrap();
    assert!(emit.succeeded(), "stderr: {}", emit.stderr);
    let js = std::fs::read_to_string(&emitted).unwrap();
    assert!(js.contains("42n"), "{js}");
    let outcome =
        atto_studio::runner::run_file(&attoc, &node, &fixture("simple.atto"), &[], 30_000).unwrap();
    assert!(outcome.succeeded(), "stderr: {}", outcome.stderr);
}

#[test]
fn resolved_run_uses_env_paths() {
    if skip("ATTOC") || skip("NODE") {
        return;
    }
    let outcome = run_file_resolved(&fixture("simple.atto"), &[], 30_000).unwrap();
    assert!(outcome.succeeded(), "stderr: {}", outcome.stderr);
}

#[test]
fn real_oresfmt_formats_and_checks() {
    if skip("ORESFMT") {
        return;
    }
    let oresfmt = env_path("ORESFMT").unwrap();
    assert_eq!(
        probe(ToolKind::AttoFormat, &oresfmt).status,
        atto_studio::atto_tools::ProbeStatus::Available {
            version: atto_studio::atto_tools::Version {
                major: 0,
                minor: 1,
                patch: 0,
            },
        }
    );
    let formatted = format_with_oresfmt(&oresfmt, &fixture("simple.atto"), 30_000).unwrap();
    assert!(formatted.contains("fnc main() -> int"), "{formatted}");
    let check = run_command(
        &oresfmt,
        &["--check", &fixture("simple.atto").to_string_lossy()],
        30_000,
    )
    .unwrap();
    assert_eq!(check.exit_code, Some(1), "fixture is not canonical");
}

#[test]
fn real_atto_index_help_and_update() {
    if skip("ATTO_INDEX") || skip("ATTOC") {
        return;
    }
    let index = env_path("ATTO_INDEX").unwrap();
    let help = run_command(&index, &["help"], 30_000).unwrap();
    assert_eq!(help.exit_code, Some(0), "stderr: {}", help.stderr);
    assert!(help.stdout.contains("atto-index"), "{}", help.stdout);
    let dir = std::env::temp_dir().join(format!("atto-studio-real-index-{}", std::process::id()));
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::copy(fixture("simple.atto"), src.join("simple.atto")).unwrap();
    let db = dir.join("index.db");
    let outcome = run_command(
        &index,
        &[
            "update",
            &dir.to_string_lossy(),
            "--db",
            &db.to_string_lossy(),
            "--attoc",
            &env_path("ATTOC").unwrap().to_string_lossy(),
        ],
        120_000,
    )
    .unwrap();
    // An attoc without `--index` makes `update` exit 1 after
    // creating the DB; a `--index`-capable attoc exits 0. Accept
    // either, but never an unexplained failure.
    if outcome.exit_code != Some(0) {
        assert!(
            outcome.stderr.contains("--index"),
            "unexpected failure: {}",
            outcome.stderr
        );
    }
    assert!(db.is_file() && db.metadata().map(|m| m.len() > 0).unwrap_or(false));
}

#[test]
fn real_atto_index_ingest_export_parses_functions() {
    if skip("ATTO_INDEX") {
        return;
    }
    let index = env_path("ATTO_INDEX").unwrap();
    let dir = std::env::temp_dir().join(format!(
        "atto-studio-real-index-acol-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("index.db");
    let out = dir.join("functions.acol");
    // `fixtures/atto-demo/actors.jsonl` is real `attoc --index`
    // output (from atto-index's own acceptance fixtures).
    let report = atto_studio::tools::index_functions_report(
        &index,
        &fixture("actors.jsonl"),
        &db,
        &out,
        60_000,
    )
    .unwrap();
    assert_eq!(report.schema_version, 1);
    assert_eq!(report.symbols.len(), 3, "{report:?}");
    let by_id = |id: &str| {
        report
            .symbols
            .iter()
            .find(|s| s.id == id)
            .unwrap_or_else(|| panic!("missing {id} in {report:?}"))
    };
    assert_eq!(by_id("src/actors.atto::boost/1").kind, "fnc");
    assert_eq!(by_id("src/actors.atto::boost/1").line, 10);
    assert_eq!(by_id("src/actors.atto::boost/1").path, "src/actors.atto");
    assert_eq!(by_id("src/actors.atto::main/0").line, 14);
    assert_eq!(by_id("src/actors.atto::Counter.receive/1").kind, "actor");
    assert_eq!(by_id("src/actors.atto::Counter.receive/1").line, 3);
}

#[test]
fn real_atto_index_update_parses_functions() {
    if skip("ATTO_INDEX") || skip("ATTOC") {
        return;
    }
    let index = env_path("ATTO_INDEX").unwrap();
    let attoc = env_path("ATTOC").unwrap();
    let dir = std::env::temp_dir().join(format!(
        "atto-studio-real-index-update-{}",
        std::process::id()
    ));
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::copy(fixture("simple.atto"), src.join("simple.atto")).unwrap();
    let db = dir.join("index.db");
    let out = dir.join("functions.acol");
    // Requires an `attoc` with `--index` support (e.g. built from
    // origin/repair/restore-main-20261218); older attocs make
    // `update` exit 1 after creating an empty database.
    let report =
        atto_studio::tools::index_update_functions_report(&index, &attoc, &dir, &db, &out, 60_000)
            .unwrap();
    assert_eq!(report.schema_version, 1);
    assert_eq!(report.symbols.len(), 1, "{report:?}");
    assert_eq!(report.symbols[0].id, "src/simple.atto::main/0");
    assert_eq!(report.symbols[0].kind, "fnc");
    assert_eq!(report.symbols[0].path, "src/simple.atto");
    assert_eq!(report.symbols[0].line, 1);
}

#[test]
fn real_atto_debugger_help() {
    if skip("ATTO_DEBUGGER") {
        return;
    }
    let debugger = env_path("ATTO_DEBUGGER").unwrap();
    let outcome = run_command(&debugger, &["--help"], 30_000).unwrap();
    assert_eq!(outcome.exit_code, Some(0), "stderr: {}", outcome.stderr);
    assert!(
        outcome.stdout.contains("AttoDebugger") || outcome.stderr.contains("usage"),
        "stdout: {} stderr: {}",
        outcome.stdout,
        outcome.stderr
    );
}

#[test]
fn real_atto_debugger_summarize_v1_parses_capture() {
    if skip("ATTO_DEBUGGER") {
        return;
    }
    let debugger = env_path("ATTO_DEBUGGER").unwrap();
    let capture = fixture("debug-capture.tsv");
    // Studio-side parse of the same real capture format.
    let report = atto_studio::debugger::parse_capture_file(&capture).unwrap();
    assert_eq!(report.events.len(), 3);
    assert_eq!(report.events[1].kind, "restart");
    // Real binary: feed the capture on stdin, parse its summary.
    let summary = atto_studio::tools::debugger_summarize_v1(&debugger, &capture, 30_000).unwrap();
    assert_eq!(summary.events, 3);
    assert_eq!(summary.streams, 2);
    assert_eq!(summary.actor_incarnations, 3);
    assert_eq!(summary.sequence_gap_intervals, 1);
    assert_eq!(summary.declared_builds, 1);
    assert_eq!(summary.declared_site_observations, 1);
    assert_eq!(summary.provenance, "unverified");
    assert_eq!(summary.completeness, "unknown");
}

#[test]
fn real_atto_coverage_pr_usage() {
    if skip("ATTO_COVERAGE") {
        return;
    }
    let coverage = env_path("ATTO_COVERAGE").unwrap();
    let outcome = run_command(&coverage, &[], 30_000).unwrap();
    assert_eq!(outcome.exit_code, Some(1), "stderr: {}", outcome.stderr);
    assert!(outcome.stderr.contains("usage"), "{}", outcome.stderr);
}

#[test]
fn real_atto_coverage_pr_delta_parses_hit_loss() {
    if skip("ATTO_COVERAGE") || skip("ATTO_COVERAGE_MAIN") {
        return;
    }
    let coverage_pr = env_path("ATTO_COVERAGE").unwrap();
    let coverage = env_path("ATTO_COVERAGE_MAIN").unwrap();
    let dir =
        std::env::temp_dir().join(format!("atto-studio-real-coverage-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("coverage.sqlite");
    let import_map = |map: &str| -> String {
        let outcome = run_command(
            &coverage,
            &[
                "import-map",
                &db.to_string_lossy(),
                &fixture(map).to_string_lossy(),
            ],
            30_000,
        )
        .unwrap();
        assert!(outcome.succeeded(), "stderr: {}", outcome.stderr);
        outcome.stdout.trim().to_string()
    };
    let base_map = import_map("base.map.json");
    let head_map = import_map("head.map.json");
    let import_run = |run_id: &str, map_id: &str, hits: u32| {
        let run = dir.join(format!("{run_id}.run.json"));
        std::fs::write(
            &run,
            format!(
                r#"{{"version":1,"run_id":"{run_id}","map_id":"{map_id}","test_id":"test","complete":true,"passed":true,"lost_events":0,"hits":[{hits}]}}"#
            ),
        )
        .unwrap();
        let outcome = run_command(
            &coverage,
            &["import-run", &db.to_string_lossy(), &run.to_string_lossy()],
            30_000,
        )
        .unwrap();
        assert!(outcome.succeeded(), "stderr: {}", outcome.stderr);
    };
    import_run("base", &base_map, 1);
    import_run("head", &head_map, 0);
    let delta = atto_studio::tools::coverage_pr_delta(
        &coverage_pr,
        &db,
        &base_map,
        &head_map,
        &"1".repeat(40),
        &"2".repeat(40),
        &"3".repeat(64),
        &"4".repeat(64),
        30_000,
    )
    .unwrap();
    assert_eq!(delta.schema, "atto-pr-coverage-delta-v1");
    assert_eq!(delta.base_map, base_map);
    assert_eq!(delta.head_map, head_map);
    assert!(delta.base_has_eligible_run && delta.head_has_eligible_run);
    assert!(!delta.merge_eligible);
    assert_eq!(delta.changes.len(), 1);
    assert_eq!(delta.changes[0].semantic_id, "k");
    assert_eq!(delta.changes[0].before, "observed");
    assert_eq!(delta.changes[0].after, "not_observed");
    assert!(delta.changes[0].observed_hit_loss);
    assert!(delta.changes[0].same_test_id_set_hit_loss);
    assert!(delta.changes[0].clean_cohort_hit_loss);
}

#[test]
fn real_atto_profiler_analyze_parses_trace() {
    if skip("ATTO_PROFILER") {
        return;
    }
    let profiler = env_path("ATTO_PROFILER").unwrap();
    let analysis =
        atto_studio::tools::profiler_analyze(&profiler, &fixture("trace.json"), 30_000).unwrap();
    assert!(analysis.complete);
    assert_eq!(analysis.dropped, 0);
    assert_eq!(analysis.segment_count, 3);
    assert_eq!(analysis.total_work_ns, 35);
    assert_eq!(analysis.critical_path_work_ns, Some(30));
    assert_eq!(analysis.critical_path, Some(vec![1, 3]));
}

#[test]
fn real_atto_profiler_help() {
    if skip("ATTO_PROFILER") {
        return;
    }
    let profiler = env_path("ATTO_PROFILER").unwrap();
    let outcome = run_command(&profiler, &["--help"], 30_000).unwrap();
    assert_eq!(outcome.exit_code, Some(0), "stderr: {}", outcome.stderr);
    assert!(
        outcome.stdout.contains("atto-profiler"),
        "{}",
        outcome.stdout
    );
}

#[cfg(feature = "vendored-tools")]
#[test]
fn vendored_attoc_extracts_and_checks() {
    let Some(attoc) = atto_studio::tools::extract_vendored("attoc") else {
        eprintln!("SKIP: no attoc embedded at build time (set ATTOC when building with --features vendored-tools)");
        return;
    };
    assert_eq!(
        atto_studio::runner::check_file(&attoc, &fixture("simple.atto"), 30_000),
        CheckVerdict::Accepted
    );
}

#[cfg(feature = "vendored-tools")]
#[test]
fn vendored_oresfmt_extracts_and_formats() {
    let Some(oresfmt) = atto_studio::tools::extract_vendored("oresfmt") else {
        eprintln!("SKIP: no oresfmt embedded at build time (set ORESFMT when building with --features vendored-tools)");
        return;
    };
    let formatted = format_with_oresfmt(&oresfmt, &fixture("simple.atto"), 30_000).unwrap();
    assert!(formatted.contains("fnc main() -> int"), "{formatted}");
}

#[cfg(feature = "vendored-tools")]
#[test]
fn vendored_attoc_and_node_extract_and_run() {
    let (Some(attoc), Some(node)) = (
        atto_studio::tools::extract_vendored("attoc"),
        atto_studio::tools::extract_vendored("node"),
    ) else {
        eprintln!("SKIP: attoc/node not embedded at build time (set ATTOC/NODE when building with --features vendored-tools)");
        return;
    };
    let outcome =
        atto_studio::runner::run_file(&attoc, &node, &fixture("simple.atto"), &[], 30_000).unwrap();
    assert!(outcome.succeeded(), "stderr: {}", outcome.stderr);
}

#[cfg(feature = "vendored-tools")]
#[test]
fn vendored_resolution_reports_vendored_source() {
    // Only meaningful when no runtime env var can shadow the
    // vendored copy: run the test binary with ATTOC/NODE/ORESFMT
    // and ATTO_STUDIO_TOOLS_DIR unset after building with them set.
    if ["ATTOC", "NODE", "ORESFMT", "ATTO_STUDIO_TOOLS_DIR"]
        .iter()
        .any(|var| std::env::var_os(var).is_some())
    {
        eprintln!("SKIP: runtime env vars set; vendored resolution would be shadowed");
        return;
    }
    for (name, resolved) in [
        ("attoc", atto_studio::tools::resolve_attoc()),
        ("node", atto_studio::tools::resolve_node()),
        ("oresfmt", atto_studio::tools::resolve_oresfmt()),
    ] {
        let Some(tool) = resolved else {
            eprintln!("SKIP: {name} not embedded at build time");
            return;
        };
        assert_eq!(
            tool.source,
            atto_studio::tools::ToolSource::Vendored,
            "{name} should resolve from the vendored copy"
        );
    }
    // The resolved (vendored) paths must actually execute.
    assert_eq!(
        atto_studio::tools::check_file_resolved(&fixture("simple.atto"), 30_000),
        CheckVerdict::Accepted
    );
    let formatted =
        atto_studio::tools::format_with_oresfmt_resolved(&fixture("simple.atto"), 30_000).unwrap();
    assert!(formatted.contains("fnc main() -> int"), "{formatted}");
    let outcome = run_file_resolved(&fixture("simple.atto"), &[], 30_000).unwrap();
    assert!(outcome.succeeded(), "stderr: {}", outcome.stderr);
}

#[cfg(feature = "vendored-tools")]
#[test]
fn vendored_upstream_tools_extract_and_respond() {
    // Each upstream tool is probed through its extracted vendored
    // copy; a missing embedding skips that tool, not the test.
    let mut probed = 0;
    if let Some(index) = atto_studio::tools::extract_vendored("atto-index") {
        let outcome = run_command(&index, &["help"], 30_000).unwrap();
        assert_eq!(outcome.exit_code, Some(0), "stderr: {}", outcome.stderr);
        probed += 1;
    }
    if let Some(debugger) = atto_studio::tools::extract_vendored("atto-debugger") {
        let outcome = run_command(&debugger, &["--help"], 30_000).unwrap();
        assert_eq!(outcome.exit_code, Some(0), "stderr: {}", outcome.stderr);
        probed += 1;
    }
    if let Some(profiler) = atto_studio::tools::extract_vendored("atto-profiler") {
        let outcome = run_command(&profiler, &["--help"], 30_000).unwrap();
        assert_eq!(outcome.exit_code, Some(0), "stderr: {}", outcome.stderr);
        probed += 1;
    }
    if let Some(coverage) = atto_studio::tools::extract_vendored("atto-coverage") {
        // The vendored coverage binary is `atto-coverage-pr`; with
        // no arguments it reports usage and exits 1.
        let outcome = run_command(&coverage, &[], 30_000).unwrap();
        assert_eq!(outcome.exit_code, Some(1), "stdout: {}", outcome.stdout);
        probed += 1;
    }
    if probed == 0 {
        eprintln!("SKIP: no upstream tools embedded at build time (set ATTO_INDEX/ATTO_DEBUGGER/ATTO_PROFILER/ATTO_COVERAGE when building with --features vendored-tools)");
    }
}

#[cfg(feature = "vendored-tools")]
#[test]
fn vendored_upstream_tools_resolve_vendored_source() {
    if [
        "ATTO_INDEX",
        "ATTO_DEBUGGER",
        "ATTO_PROFILER",
        "ATTO_COVERAGE",
        "ATTO_STUDIO_TOOLS_DIR",
    ]
    .iter()
    .any(|var| std::env::var_os(var).is_some())
    {
        eprintln!("SKIP: runtime env vars set; vendored resolution would be shadowed");
        return;
    }
    for (name, kind) in [
        ("atto-index", atto_studio::atto_tools::ToolKind::AttoIndex),
        (
            "atto-debugger",
            atto_studio::atto_tools::ToolKind::AttoDebugger,
        ),
        (
            "atto-profiler",
            atto_studio::atto_tools::ToolKind::AttoProfiler,
        ),
        (
            "atto-coverage",
            atto_studio::atto_tools::ToolKind::AttoCoverage,
        ),
    ] {
        if atto_studio::tools::extract_vendored(name).is_none() {
            eprintln!("SKIP: {name} not embedded at build time");
            return;
        }
        let tool = atto_studio::tools::resolve_tool(kind).unwrap();
        assert_eq!(
            tool.source,
            atto_studio::tools::ToolSource::Vendored,
            "{name} should resolve from the vendored copy"
        );
    }
}

#[test]
fn resolved_tools_report_env_sources() {
    if skip("ATTOC") {
        return;
    }
    let tool = atto_studio::tools::resolve_attoc().unwrap();
    assert_eq!(tool.source, atto_studio::tools::ToolSource::Env);
    assert_eq!(tool.path, env_path("ATTOC").unwrap());
}
