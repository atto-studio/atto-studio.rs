# atto-studio.rs architecture

Status: design notes for the current prototype. The README remains the
authority on scope; this file explains how the code is arranged and why.

## Shape of the crate

The crate is a headless workspace core: the editor/agent/terminal model with
no GUI toolkit. `src/lib.rs` holds the workspace core; sibling modules hold
the atto-lang integration seams:

- `src/lib.rs` — `Workspace`, `TextBuffer`, `TabId`, `PaneId`, `MockPty`,
  `AgentSession`, snapshots, and the stable `StudioError` taxonomy.
- `src/atto_tools.rs` — versioned argv adapters for upstream atto-lang
  tools (`attoc`, `atto-index.rs`, `atto-profiler.rs`, `atto-debugger.rs`,
  `atto-coverage.rs`). Nothing is vendored or duplicated here.
- `src/diagnostics.rs` — fast, bounded pre-compiler checks (unbalanced
  delimiters, unterminated strings/comments, missing return types, tab
  indentation). Not a type checker.
- `src/format.rs` — formatting and syntax highlighting. The *canonical*
  formatter is the pinned `oreslang-format` git dependency behind the
  default `canonical-format` feature; the in-crate lexical formatter is the
  dependency-free fallback (`--no-default-features`).
- `src/integrations.rs` — fail-closed, versioned JSON report parsers for the
  upstream tools.
- `src/runner.rs` — check/emit/execute via `attoc`, argv-only subprocesses
  with bounded output and timeouts; exit-code mapping follows the
  `atto check` verdict contract (0 accepted, 1 rejected, anything else no
  verdict).
- `src/main.rs` — the headless CLI entry point (check, format, highlight,
  run). Same bounded subprocess rules as the library.

Dependencies are serde/serde_json, sha2, and the optional pinned
`oreslang-format`. There is no windowing toolkit, no Electron, and no
mandatory webview.

## Core types

### `TextBuffer`

A versioned, undoable text buffer with an on-disk baseline. `TextBuffer::new`
/ `load` bound input to `MAX_BUFFER_BYTES` and record a SHA-256 of the saved
bytes. `apply(expected_revision, edits)` is optimistic concurrency: a wrong
revision yields `StudioError::StalePatch`. `apply_agent_patch` additionally
requires an `ApprovalToken` (minted by `user_approved()`) before overwriting
a dirty buffer, so agent writes are always explicit user grants. `undo`/`redo`
are bounded by `MAX_UNDO`; `check_external_change` detects the file moving
underneath the buffer; `save` rewrites the baseline and revision.

### `TabId` and `PaneId`

Opaque, validated identifiers. `TabId::new` / `PaneId::new` accept at most 64
characters of ASCII alphanumerics plus `.` `_` `:` `-`, and reject anything
else with `StudioError::NotFound`. Both serialize as their string form. Tab
and pane kinds (`TabKind::File`, `TabKind::Terminal`, agent tabs) are
distinguished by variant, not by comparing raw ids across kinds.

### `Workspace`

The single aggregate. It owns tabs, panes, terminals, and agent sessions:
`open_file` (deduplicating by path), `open_terminal`, `open_agent` with an
`AgentSessionPolicy`, `split` (`Orientation`), `move_tab`, and `close_tab`
with an explicit `CloseDecision` for dirty buffers. Tab count is bounded by
`MAX_TABS`. `snapshot` / `save_snapshot` / `restore` produce and read
restart state bounded by `MAX_SNAPSHOT_BYTES`; a corrupt snapshot is
`StudioError::SnapshotCorrupt`.

### `MockPty` and agent sessions

`MockPty` models a pseudo-terminal (`spawn`, `write`, `resize`, `push_output`,
`exit`, `close`) with bounded retained output (`MAX_TERMINAL_OUTPUT`) and
state transitions the UI can rely on. `AgentSession` pairs a session id with
its policy so the workspace can detach and reattach agent conversations.

## Error taxonomy

Every fallible core operation returns `StudioError`, and `StudioError::code`
exposes a stable snake_case code (`stale_patch`, `dirty_buffer_conflict`,
`invalid_range`, `too_large`, `not_found`, `unsaved_changes`,
`terminal_exited`, `invalid_terminal_size`, `external_change`, `tab_limit`,
`snapshot_corrupt`, `io`, `format_failed`). Downstream hosts should match on
`code()` rather than on the Rust enum shape.

## Test layout

- `tests/contract.rs` — pins the stable surface: README section contract,
  error codes, limit constants, and id validation rules.
- `tests/studio.rs` — behavioral coverage: buffer round-trips, stale and
  agent patches, close decisions, external changes, tabs/panes, PTY, agent
  sessions, restart, snapshots, undo/redo, and the on-disk fixtures.
- `tests/e2e.rs` — a full editor-session round trip.

CI (`.github/workflows/`) runs `cargo test --all-targets`, fmt and clippy on
every push and pull request.