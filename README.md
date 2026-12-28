# atto-studio.rs

Native Rust desktop IDE and integrated agent harness for [Atto Studio](https://github.com/atto-studio).

> Status: desktop IDE core with embedded Atto formatting, an `attoc` runner, upstream-tool integrations, a headless CLI, a window shell with a text-frame renderer (`src/gui.rs`), and a native window front end behind the `native` feature (`src/native.rs`, minifb safe window API over Cocoa/Win32/X11). Nothing is published; Linux CI passed on GitHub Actions for the previous revision; Windows builds and screenshots are NOT_EXECUTED.

## Implementation status

- Bounded versioned `TextBuffer` with undo/redo, content digests and compare-and-swap patch application.
- Equal tab types for source, agent and terminal surfaces, split panes, PTY lifecycle and agent session detach/reattach.
- Versioned adapters for atto-lang tooling and restart state restoration.
- Review flow from the earlier prototype is covered through the current buffer and approval-token APIs: overwriting unsaved edits requires an explicit approval token, stale reviews are rejected without mutation, and the `Atto` fixtures remain validated with `attoc`. The prototype's standalone helper types are superseded.
- Bundled `.atto` demo fixtures (`fixtures/atto-demo/`); `main.atto` checked with local `attoc --check`.
- **Formatting (`src/format.rs`)**: the canonical `atto-format` formatter (`atto-lang/atto-format.rs`, package `oreslang-format`, pinned rev `f456a72ae9e6086a9b759a2303f5d709c300c30d`) is embedded behind the default `canonical-format` feature; `--no-default-features` falls back to a bounded in-crate lexical formatter (indentation/blank-line normalization only, not canonical). `format_on_save` is revision-checked through `TextBuffer::apply` and fails with `StudioError::FormatFailed` (`"format_failed"`) without mutating the buffer. A tokenizer provides syntax-highlighting spans.
- **Obvious compile issues (`src/diagnostics.rs`)**: unbalanced delimiters, unterminated strings/comments, missing return types and tab indentation. This is a pre-check only; `attoc` remains authoritative when available.
- **Easy Atto execution (`src/runner.rs`)**: argv-only `attoc --check` / `--emit=js` plus `node` execution, bounded output (256 KiB), timeout, and exit 0/1/2 verdict mapping (0 accepted, 1 recognized rejection, anything else no verdict). A non-accepted check never reaches execution.
- **Tool resolution and vendoring (`src/tools.rs`, `build.rs`)**: `resolve_tool`/`resolve_attoc`/`resolve_node`/`resolve_oresfmt` search env vars, `ATTO_STUDIO_TOOLS_DIR`, vendored binaries, then `PATH` (no shell). The `vendored-tools` feature embeds `attoc`/`oresfmt`/`node`/`atto-index`/`atto-debugger`/`atto-profiler`/`atto-coverage-pr` named by `ATTOC`/`ORESFMT`/`NODE`/`ATTO_INDEX`/`ATTO_DEBUGGER`/`ATTO_PROFILER`/`ATTO_COVERAGE` at build time via `include_bytes!` and extracts them at runtime; without a source binary at build time the placeholders are empty and resolution falls back. Verified end to end: a build with all seven real binaries embedded resolves and executes them with runtime env vars unset (see the verification record). No release artifacts exist for these tools, so nothing is fetched over the network. `check_file_resolved`/`run_file_resolved`/`format_with_oresfmt_resolved` build on the runner; `atto-studio tools` lists resolved tools.
- **Upstream integrations (`src/integrations.rs`)**: versioned, fail-closed JSON contracts (schema v1, size/entry bounds, duplicate-id and identifier validation) for `atto-index.rs`, `atto-debugger.rs`, `atto-coverage.rs` and `atto-profiler.rs`. These are studio adapter contracts exercised with fixtures; they do not claim the upstream tools emit these exact shapes today. `atto-index` is additionally wired end to end: `src/acol.rs` is a bounded, checksum-verifying reader for the real ACOL v1 columnar format, and `tools::index_functions_report` runs `atto-index ingest` + `columnar export functions` and adapts the decoded `functions` table into an `IndexReport` (id = `key`, path = key prefix, kind `actor`/`fnc` from `owner`); `tools::index_update_functions_report` does the same from `atto-index update` (requiring a `--index`-capable `attoc`). `atto-debugger` is wired end to end too: `src/debugger.rs` parses real `atto-debug-event-v1` TSV captures into a `DebuggerReport` (per-stream sequence monotonicity, digest/kind validation) and the `summarize-v1` `key=value` summary line into a `DebuggerSummary`; `tools::debugger_summarize_v1` feeds a capture on stdin via `runner::run_command_stdin` and parses the real output. `atto-profiler` is wired end to end too: `src/profiler.rs` parses the real `analyze` JSON critical-path report into a dedicated `ProfilerAnalysis` (the samples-based `ProfilerReport` contract does not fit trace segments), and `tools::profiler_analyze` runs the real binary against a trace fixture. `atto-coverage` is wired end to end too: `src/coverage.rs` parses the real `atto-coverage-pr` `atto-pr-coverage-delta-v1` JSON into a dedicated `CoverageDelta` (the obligations-based `CoverageReport` contract does not fit a changed-sites-only delta), and `tools::coverage_pr_delta` runs the real binary against a database populated by `atto-coverage import-map`/`import-run`.
- **Headless CLI (`src/main.rs`)**: `check`, `fmt [--check]`, `highlight`, `run` (resolves `attoc`/`node` via `src/tools.rs`), `gui` (renders one frame of the window shell for a file) and `tools` (lists resolved upstream tools). Headless e2e tests (`tests/e2e.rs`) drive the `Workspace` core through open/edit/format-on-save/diagnostics/terminal/agent/snapshot-restore.
- **Window shell (`src/gui.rs`)**: a `Gui` owns a `Workspace`, accepts `GuiEvent`s (open/activate/insert/format/check/save/close/resize/quit) and renders a bounded `Frame` (title bar, tab bar, editor with line numbers and diagnostic gutter, status bar) plus syntax-highlight spans. `run_script` is the desktop e2e harness; `tests/gui.rs` drives it through open/render/highlight, edit/check/format-on-save, dirty-close refusal, tab activation, resize and quit.
- **Terminal front end (`src/tui.rs`, `src/bin/atto-studio-tui.rs`)**: feature-gated behind `tui` (ratatui 0.29 + crossterm 0.28, off by default). `render_gui` draws the shell with syntax-highlight styles, diagnostic gutter and status bar; `handle_key` maps typing/Ctrl-S/Ctrl-F/Ctrl-C/Ctrl-Q to shell events. `tests/tui.rs` renders through ratatui's `TestBackend` and drives `handle_key`; the live binary was smoke-tested under a PTY (80×24 frame drawn, Ctrl-Q exits 0).
- **Native window front end (`src/native.rs`, `src/bin/atto-studio-native.rs`)**: feature-gated behind `native` (minifb 0.27, off by default). `render_frame_to_buffer` draws a `Frame` into a pixel buffer with a built-in 5x7 bitmap font (title/status bars, red diagnostic gutter) and maps highlight spans onto frame lines by token kind (keyword/string/comment/number/identifier/punct, same palette as the TUI); `key_to_event`/`handle_native_key` map typing/`Escape`/`F1` format/`F2` check/`F3` save to shell events; `run_native` presents the buffer through minifb's safe window API (Cocoa on macOS, Win32 on Windows, X11 on Linux) with no `unsafe` in this crate. `tests/native.rs` covers the renderer and key mapping headlessly; `--smoke N` renders N frames and exits, verified locally on macOS (exit 0). `run_native_scripted`/`--script <keys>` drives keys through the real window loop one per frame and prints the final frame: `a,Escape` inserts `a` and `F2,Escape` on a broken source surfaces a diagnostic gutter, both verified locally on macOS. Screenshots and Windows runs remain NOT_EXECUTED (in this session `screencapture` fails with `could not create image from display` — no display capture available; macOS has no Xvfb/virtual display).

## Build and test

Use a current stable Rust toolchain (verified with rustc/cargo 1.98.0):

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets --all-features
# Lexical-formatter-only configuration (no canonical-format dependency):
cargo clippy --all-targets --no-default-features -- -D warnings
cargo test --all-targets --no-default-features
```

The real `attoc` + `node` end-to-end test is environment-gated: it runs only when `ATTOC` and `NODE` are set, and is skipped otherwise. CI never requires `attoc`.

## Verification record

- Date: 2026-12-21
- Platform: macOS 26.6.2 arm64 (Apple Silicon)
- Toolchain: rustc 1.98.0 (88d9e12ae 2026-08-18), cargo 1.98.0 (797e8a9bc 2026-08-05)
- Implementation revision: `180181d` (real upstream tools CI job; this README status update is the following documentation-only commit)
- Source audit: no `LICENSE` file added (licensing pending); `#![forbid(unsafe_code)]`; crate lints deny `clippy::all` and `missing_docs`; shell-interpolation greps clean; `src` has no `unwrap`/`expect` (test code uses `expect` only in tests).
- Evidence labels: `VERIFIED` = command executed locally with the stated outcome; `FAILED` = executed and failed (none at final verification); `NOT_EXECUTED` = not run or not available.

| Check | Outcome |
| --- | --- |
| Formatting: `cargo fmt --all -- --check` | VERIFIED (pass) |
| Lints: `cargo clippy --all-targets --all-features -- -D warnings` | VERIFIED (pass) |
| Lints: `cargo clippy --all-targets --no-default-features -- -D warnings` | VERIFIED (pass) |
| Tests: `cargo test --all-targets --all-features` | VERIFIED (119 passed, 0 failed, incl. 7 `tests/gui.rs` desktop e2e, 4 `tests/tui.rs` renderer e2e, 11 `tests/native.rs` renderer/key/highlight/scripted e2e, 5 `tests/tools.rs`, 4 `tests/acol.rs`, 5 `tests/debugger.rs`, 4 `tests/profiler.rs`, 4 `tests/coverage.rs` and 19 `tests/real_tools.rs` — the latter skipped unless tool env vars are set, except the 6 vendored tests which skip only when nothing was embedded at build time) |
| Tests: `cargo test --all-targets --no-default-features` | VERIFIED (99 passed, 0 failed) |
| Real upstream tools (`tests/real_tools.rs` with `ATTOC`/`NODE`/`ORESFMT`/`ATTO_INDEX`/`ATTO_DEBUGGER`/`ATTO_COVERAGE`/`ATTO_COVERAGE_MAIN`/`ATTO_PROFILER` set to locally built binaries) | VERIFIED locally (13 passed: attoc check/emit/run, oresfmt format/check, atto-index help/update, atto-index ingest→columnar export→ACOL parse asserting 3 parsed symbols, atto-index `update`→columnar export→ACOL parse asserting `src/simple.atto::main/0` (requires a `--index`-capable attoc, e.g. built from `origin/repair/restore-main-20261218`), atto-debugger help, atto-debugger summarize-v1 parsing a real capture into a summary, atto-coverage-pr usage, atto-coverage-pr delta parsing a real hit-loss report after import-map/import-run, atto-profiler help, atto-profiler analyze parsing a real trace into a critical-path report). In CI the `real-tools` job builds the `--index`-capable attoc and `oresfmt` from public repos and runs the attoc/node/oresfmt subset; the private-tool tests (atto-index, atto-debugger, atto-coverage, atto-profiler) are NOT_EXECUTED in CI until a read-only `ATTO_LANG_TOKEN` secret with access to `atto-lang/*` is added to this repo — the job then clones and builds all four and runs the full 13-test suite |
| Vendored tools (`--features vendored-tools` built with `ATTOC`/`ORESFMT`/`NODE`/`ATTO_INDEX`/`ATTO_DEBUGGER`/`ATTO_PROFILER`/`ATTO_COVERAGE` set) | VERIFIED (built with all seven real binaries embedded, then ran the test binary with all runtime env vars unset: 6 vendored tests passed — extracted `attoc` accepted `simple.atto`, extracted `oresfmt` formatted it, extracted `attoc`+`node` ran it, extracted `atto-index`/`atto-debugger`/`atto-profiler` answered `--help`/`help` and extracted `atto-coverage-pr` reported usage, and `resolve_*` reported `ToolSource::Vendored` for all seven; a placeholder build with no build-time env vars skips the same 6 tests gracefully) |
| TUI binary under PTY (`atto-studio-tui fixtures/atto-demo/simple.atto`, 80×24) | VERIFIED (frame drawn with styled spans; Ctrl-Q exits 0) |
| Window shell: `cargo run -- gui fixtures/atto-demo/simple.atto` | VERIFIED (rendered 80x24 frame with tab bar, line numbers and status bar) |
| Real `attoc` + `node` e2e (`ATTOC`/`NODE` set, `fixtures/atto-demo/simple.atto`) | VERIFIED (passed; `attoc --check` accepted, `--emit=js` + `node` succeeded) |
| `attoc --check fixtures/atto-demo/main.atto` (local attoc from `atto-source.rs`) | VERIFIED (passed) |
| `attoc --emit=js fixtures/atto-demo/main.atto` | FAILED (expected, documented): browser backend rejects namespace-scoped imports (`E_UNSUPPORTED`); `simple.atto` is the runnable fixture |
| `attoc --check` on module-only `.atto` files (`bonus`, `discount`, `fee`, `math`, `tax`) | NOT_EXECUTED standalone: attoc requires a zero-argument `main()` entrypoint for executable sources |
| GitHub Actions CI on `ubuntu-latest` | VERIFIED (runs 51046901104 and 51046901510 passed for revision `180181d`, including the live Win32 window smoke on `windows-latest`, the Xvfb screenshot job, and the new `real-tools` job: it builds a `--index`-capable attoc from `atto-lang/atto-source.rs` `repair/restore-main-20261218`, probes `--index` on `simple.atto`, builds `oresfmt`, and runs `tests/real_tools.rs` — the attoc/node/oresfmt tests execute; the private-tool tests skip with an explicit notice because no `ATTO_LANG_TOKEN` secret is set, see below) |
| Windows builds/tests (`windows-latest`, `native` feature) | VERIFIED (clippy `--features native`, `cargo build --features native --bin atto-studio-native`, and `tests/native.rs` with `ATTO_STUDIO_NATIVE_SMOKE=1` pass: `native_smoke_window` and `native_scripted_window` run a live Win32 window and exit 0, 11 passed) |
| Native GUI renderer/window | VERIFIED locally on macOS (native feature: `atto-studio-native --smoke 2` exits 0 after presenting 2 frames; `--script a,Escape` inserts `a` and `--script F2,Escape` on a broken source shows a diagnostic gutter in the final frame; renderer/key/script covered by `tests/native.rs`) and on Linux CI under Xvfb (live window smoke with `ATTO_STUDIO_NATIVE_SMOKE=1`, scripted run, and a 1024×768 screenshot uploaded as the `native-linux-xvfb-evidence` artifact) and on Windows CI (live Win32 window smoke and scripted run with `ATTO_STUDIO_NATIVE_SMOKE=1`) |

## Known limitations and non-claims

- The native window front end renders the text frame with a built-in 5x7 bitmap font (lowercase drawn with uppercase glyphs) and maps highlight spans onto frame lines by token kind. Desktop e2e coverage is through the scripted `Gui` harness plus the headless native renderer tests; the live window is smoke-tested via `--smoke` on macOS, under Xvfb on Linux CI (where a 1024×768 screenshot is captured as a CI artifact, not reviewed here as a pixel-level UI claim), and on Windows CI via the live Win32 smoke.
- No live model provider or real terminal UI is included; terminal/agent lifecycle is modeled in-process.
- `attoc` and `node` are external tools by default; vendoring is opt-in via `--features vendored-tools` and only embeds binaries present at build time. `run` and the authoritative `check` path require a resolvable `attoc`. The diagnostics pre-check is not a type checker.
- Integration parsers define studio-side adapter contracts; upstream tools have not been observed emitting these exact JSON shapes. Real-tool e2e (`tests/real_tools.rs`) exercises the upstream CLIs directly (help/update/format/check/run) but does not feed their output into the JSON parsers. The `atto-index` ACOL path is the exception: it parses real `columnar export` output into `IndexReport`, both from `atto-index-facts-v1` JSONL ingested via `ingest` and from `atto-index update` (via `tools::index_update_functions_report`), which requires an `attoc` with `--index` support — verified 2026-12-22 against an attoc built from `origin/repair/restore-main-20261218` (`update` exit 0, `rows_written: 3`, export parses to `src/simple.atto::main/0`). Prebuilt attocs and builds of `feat/import-on-fixed-main` reject `--index` (usage, exit 2), and the `--index` wiring on draft stacks (e.g. `84a901d10`) does not compile (54 library errors), so the `update` e2e test is env-gated on a `--index`-capable `ATTOC`. The `atto-debugger` path parses real TSV captures and `summarize-v1` output, but is offline analysis only: no live attachment or listener exists upstream. The `atto-profiler` path parses real `analyze` output, but is offline weighted-DAG critical-path analysis only, not live sampling. The `atto-coverage` path parses real `atto-coverage-pr` delta output, but is a read-only comparison over declared map identities and observed hits: it does not run tests, attest producers, or certify G8, and it requires a database already populated by `atto-coverage import-map`/`import-run`.
- `atto-index update` against an `attoc` without `--index` exits 1 after creating its DB; the help/update probe accepts either that documented capability gap or a clean run, while the dedicated `update` e2e test requires a `--index`-capable `ATTOC`.
- Linux CI passed on GitHub Actions for the previous revision; Windows native-feature builds/tests now run on `windows-latest` (see the verification record), including the live Win32 window smoke.


## Scope and ownership

One Cargo workspace owns all desktop UI, editor, terminal and tool views. No Electron or mandatory webview.

## Planned capabilities

- Files, agent chats and PTY terminals are equal tab types; split, move and restore tabs.
- Versioned buffers, undo, Tree-sitter, LSP and Git review.
- Atto MCP, atto-index.rs, attoc, debugger, profiler and coverage via versioned adapters.
- Agent sessions survive tab closure according to explicit lifecycle policy.

## Security and correctness requirements

Reject stale patches, preserve unsaved edits and distinguish terminal process exit from tab closure. External agents must not silently overwrite dirty buffers. Fail closed on invalid input or missing authorization. Record actionable errors without secrets.

## Initial acceptance criteria

Open/edit/save a file, run a PTY and mock agent concurrently; test stale patches, external edits, terminal resize and restart restoration. Record exact source revisions, commands, platform and actual outcomes; distinguish VERIFIED, FAILED and NOT_EXECUTED.

## Dependencies and integration

- [Desktop IDE](https://github.com/atto-studio/atto-studio.rs)
- [Harness](https://github.com/atto-studio/atto-harness.rs)
- [Agent runtime](https://github.com/atto-studio/atto-agent.rs)
- [Internal protocol](https://github.com/atto-studio/atto-studio-protocol.rs)
- [Atto language and tooling](https://github.com/atto-lang): canonical syntax and upstream compiler services.

Links identify integration boundaries, not released dependencies. Pin compatible revisions once interfaces exist.

## Roadmap

1. Define architecture, interfaces and threat model.
2. Create minimal buildable scaffolding and deterministic fixtures.
3. Implement acceptance criteria and negative tests.
4. Qualify applicable macOS, Linux and Windows targets, including ARM64 and x86-64, before claiming support.

## Contributing and licensing

Use focused pull requests with reproducible evidence. Do not commit secrets or private source. Report suspected vulnerabilities privately to maintainers rather than publishing exploit details. License selection and a dedicated disclosure channel remain pending; public visibility is not a license grant.
