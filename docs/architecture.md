# atto-studio.rs architecture

Status: design notes for the current prototype. The README remains the
authority on scope; this file explains how the code is arranged and why.

## Shape of the crate

The crate is deliberately small and dependency-light:

- `atto-studio-protocol.rs` supplies `Patch` and the `Conflict` taxonomy
  (`WrongDocument`, `Stale`, `TooLarge`, `Exhausted`).
- `atto-studio-sandbox.rs` supplies `Approval`: a value-level grant binding
  one document id, one revision and one exact text payload. `Approval::consume`
  takes the grant by value, so one approval permits exactly one edit.
- Everything else is local: `Tab`, `Buffer`, `Rejection`.

There is no windowing, PTY or disk code yet. That is intentional: the
versioned-buffer contract must be right before any host shell is built on it.

## Core types

### `Tab`

`Tab::{File, Chat, Terminal}` are three equal tab kinds distinguished by both
variant and id. The type exists so the future host can route events without
comparing raw ids across kinds.

### `Buffer`

A `Buffer` owns `(id, revision, text, limit)`:

- `open` allocates the buffer; ids are the host's responsibility and must be
  unique for the document's lifetime (never reused).
- `snapshot` exposes `(id, revision, &str)` — the read-only view every
  consumer (harness, review UI, tests) works against.
- `edit` is the local path: the buffer builds its own patch at its current
  revision and commits it. Local edits are never denied; they can only
  conflict on `limit`.
- `apply` is the external path: a patch plus an optional `Approval`.
  Denial order is: missing approval → `Rejection::Denied`; approval whose
  coordinates or text do not match the patch → `Rejection::Denied`; then the
  protocol check (`next_revision`) → `Rejection::Conflict(Conflict)`.

### Invariants the tests pin

1. A rejected patch leaves no trace: text and revision are unchanged.
2. A stale review conflicts rather than silently overwriting an intervening
   local edit (`tests/contract.rs` and the inline test in `src/lib.rs`).
3. `Rejection::Denied` and `Rejection::Conflict` are never conflated: denial
   is about authorization, conflict is about state.
4. Limits are measured in bytes (`Patch::next_revision`), matching the
   protocol crate.

## Why no framework

The README commits to "No Electron or mandatory webview": one Cargo workspace
owns all UI, editor, terminal and tool views. The prototype honours that by
having no UI dependency at all — the buffer contract is testable with
`cargo test` alone. When a host shell arrives it should be a Rust GUI
toolkit (or a thin native shell), not a bundled web runtime, so the same
crate remains the single source of desktop behaviour.

## Relationship to the other crates

```
protocol ──► sandbox ◄── studio (this crate)
    ▲                        ▲
    └──────── harness ───────┘
```

`studio` is the only crate that combines protocol and sandbox. The
integration crate (`atto-studio-integration.rs`) exercises the full graph;
this crate's own tests stop at its two direct dependencies.