# atto-studio.rs

Native Rust desktop IDE and integrated AI harness for [Atto Studio](https://github.com/atto-studio), a native Rust IDE and model-independent AI coding harness.

## Status

Design and bootstrap phase. The capabilities below are planned, not implemented or verified. No production release or passing CI is claimed.

## Scope and ownership

One Cargo workspace owns the complete desktop UI; no Electron or mandatory webview.

## Planned capabilities

- Unified file, agent chat and PTY terminal tabs; split panes and workspace restoration
- Versioned text buffers, undo, syntax highlighting, LSP and Git diffs
- Atto MCP, atto-index.rs, attoc, debugger, profiler and coverage adapters
- Agent review, permissions and unsaved-buffer-aware edits

## First implementation milestone

Open, edit and save a file while an independent terminal and mock agent session run; reject stale patches without data loss.

## Ecosystem

- [Desktop IDE](https://github.com/atto-studio/atto-studio.rs): first-class source, agent chat and terminal tabs.
- [Harness](https://github.com/atto-studio/atto-harness.rs) and [agent runtime](https://github.com/atto-studio/atto-agent.rs): reusable headless execution.
- [Protocol](https://github.com/atto-studio/atto-studio-protocol.rs): versioned internal contracts.
- [Atto language and tooling](https://github.com/atto-lang): canonical syntax, compiler, indexing and developer services.

## Engineering principles

Local-first, model-independent, explicit permissions, bounded resources, recoverable state and reproducible evidence. Keep desktop components in one Rust workspace. Target macOS, Linux and Windows where applicable; platform support must be demonstrated by tests.

## Development roadmap

1. Establish repository documentation (this pass).
2. Define interfaces, architecture, fixtures and minimal buildable scaffolding.
3. Implement and qualify the first milestone with executable positive and negative tests.

## Contributing

Use focused pull requests with tests and documented limitations. Do not claim support without execution evidence. Licensing and contribution policies will be established separately.
