# T0048 — Update the hotkey module header to name its real callers

- **Track**: Rust core (documentation)
- **Wave**: 1 (independent)
- **Depends on**: nothing
- **Blocks**: nothing
- **References**:
    - `AGENTS.md` §3 (documentation in code — name real callers, present tense)

## Context & Goal

`crates/speechtt-core/src/hotkey.rs` still opens with a "Who reads this"
section claiming that no module in the workspace calls the module yet. The UI
now drives it from `app.rs` and `settings.rs`, so the header misdescribes the
code. Done means the header names the real callers and no stale claim remains.

## Scope Boundary

May create or modify:

- `crates/speechtt-core/src/hotkey.rs` (module header only)

Do **not** touch any other file.

## Contract

The module header states its real callers in the present tense: `settings.rs`
(as the home of the persisted `global_shortcut` and `start_in_tray`
settings) and the UI's `app.rs` / `controller.rs` global-dictation flow through
`GlobalHotkeyBackend`. No ticket IDs, no change history, no future-tense
promises.

## TDD Tasks

- [ ] T48.1 — Rewrite the "Who reads this" section of `hotkey.rs` with the real
      callers; run `cargo fmt -- --check` and `cargo test`.

## Acceptance Criteria

- The `hotkey.rs` module header names the actual callers and contains no
  "no module calls this yet" claim.
- `cargo fmt -- --check` and `cargo test` pass with zero warnings.
