# atto-studio.rs

Native Rust desktop IDE and integrated agent harness for [Atto Studio](https://github.com/atto-studio).

**Rust prototype.** The desktop core defines file, chat and terminal tabs and a versioned in-memory buffer. The host must allocate unique document IDs and authenticate review decisions. No window, PTY or disk writes yet. The broader capabilities and acceptance criteria below remain design goals.

## Local checks

With stable Rust and Cargo installed, run `cargo test --all-targets` from the repository root. The first build fetches pinned Git dependencies.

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
