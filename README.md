# atto-studio.rs

Native Rust desktop IDE and integrated agent harness for [Atto Studio](https://github.com/atto-studio).

> Status: local hardened scaffold of the headless workspace core. The native renderer/window is not implemented; the crate is an editor/agent/terminal model with executable local tests. Nothing is published; remote CI and non-host platforms are NOT_EXECUTED.

## Implementation status

- Bounded versioned `TextBuffer` with undo/redo, content digests and compare-and-swap patch application.
- Equal tab types for source, agent and terminal surfaces, split panes, PTY lifecycle and agent session detach/reattach.
- Versioned adapters for atto-lang tooling and restart state restoration.
- Review flow from the earlier prototype is covered through the current buffer and approval-token APIs: overwriting unsaved edits requires an explicit approval token, stale reviews are rejected without mutation, and the `Atto` fixtures remain validated with `attoc`. The prototype's standalone helper types are superseded.
- Bundled `.atto` demo fixtures (`fixtures/atto-demo/`); `main.atto` checked with local `attoc --check`.

## Build and test

Use a current stable Rust toolchain (verified with rustc/cargo 1.98.0):

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets --all-features
```

## Verification record

- Date: 2026-12-20
- Platform: macOS 26.6.2 arm64 (Apple Silicon)
- Toolchain: rustc 1.98.0 (88d9e12ae 2026-08-18), cargo 1.98.0 (797e8a9bc 2026-08-05)
- Implementation revision: `b38fda5ebefc19e547c2b0401adfad9802fe9a48` (this README status update is the following documentation-only commit)
- Source audit: no `LICENSE` file added (licensing pending); `#![forbid(unsafe_code)]`; crate lints deny `clippy::all` and `missing_docs`; shell-interpolation greps clean; production source outside test modules has no `unwrap`/`expect`; the source grep counts 19 matches, all inside inline `#[cfg(test)]` test code.
- Evidence labels: `VERIFIED` = command executed locally with the stated outcome; `FAILED` = executed and failed (none at final verification); `NOT_EXECUTED` = not run or not available.

| Check | Outcome |
| --- | --- |
| Formatting: `cargo fmt --all -- --check` | VERIFIED (pass) |
| Lints: `cargo clippy --all-targets --all-features -- -D warnings` | VERIFIED (pass) |
| Tests: `cargo test --all-targets --all-features` | VERIFIED (23 (15 in `tests/studio.rs`, 8 in `tests/atto_tools.rs`) passed, 0 failed) |
| `attoc --check fixtures/atto-demo/main.atto` (local attoc from `atto-source.rs`) | VERIFIED (passed) |
| `attoc --check` on module-only `.atto` files (`bonus`, `discount`, `fee`, `math`, `tax`) | NOT_EXECUTED standalone: attoc requires a zero-argument `main()` entrypoint for executable sources |
| GitHub Actions CI on remote runners | NOT_EXECUTED (workflow added; no remote run observed at verification time) |
| Linux and Windows builds/tests | NOT_EXECUTED (not run) |

## Known limitations and non-claims

- Native GUI renderer and window shell are not implemented; there are no screenshots or desktop UI claims.
- No live model provider or real terminal UI is included; terminal/agent lifecycle is modeled in-process.
- Linux and Windows builds/tests and remote GitHub Actions CI are NOT_EXECUTED.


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
