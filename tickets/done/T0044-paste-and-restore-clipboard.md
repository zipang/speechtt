# T0044 — Paste with clipboard save and restore

- **Track**: Rust core
- **Wave**: 1 (independent)
- **Depends on**: nothing
- **Blocks**: T0046
- **Owner**: coding sub-agent, supervised by CTO
- **Started**: 2026-12-31
- **References**:
    - `AGENTS.md` §2 (module boundaries), §3 (documentation in code), §5 (quality gates), §6 (official docs only), §9 (secret safety)
    - `crates/speechtt-core/src/output.rs` — `ClipboardSink`, `SystemClipboard`, `PasteSink`, `SystemPaste`, `CopySummary`, `copy_transcript`, `copy_and_paste`
    - `arboard` `Clipboard::get_text`, `Clipboard::set_text`, `arboard::Error`: <https://docs.rs/arboard/latest/arboard/struct.Clipboard.html> and <https://docs.rs/arboard/latest/arboard/enum.Error.html>
    - `arboard` Linux Wayland feature (`wayland-data-control`): <https://docs.rs/arboard/latest/arboard/>

## Context & Goal

In daemon/tray mode, the user dictates into whatever text field currently has
OS focus (form input, editor, chat box) using a global shortcut. The finished
transcript travels through the system clipboard via `Ctrl+V` (`Cmd+V` on macOS).
Without restoring the previous clipboard value, every dictation destroys what
the user had copied beforehand.

Done means `speechtt-core::output` can snapshot the current plain-text
clipboard value, write and paste the transcript, wait a short injectable delay
so the target application reads the pasted value before the clipboard changes
again, and restore the previous text when one existed — without ever blocking
paste or losing the transcript on failure.

## Scope Boundary

May create or modify:

- `crates/speechtt-core/src/output.rs` — **modified**: `ClipboardSink::read_text`, `SystemClipboard::read_text`, `paste::RestoreStatus`, `paste::PasteOutcome`, `paste::DEFAULT_RESTORE_DELAY`, `paste::copy_paste_and_restore`.
- `crates/speechtt-core/Cargo.toml` — **append-only / feature flag**: enable `features = ["wayland-data-control"]` on `arboard` (keep `default-features = false`) so Wayland compositors exposing data-control protocols work cleanly.

Do **not** touch: anything under `crates/speechtt-ui/`, `src/stt/`, `scripts/`,
`DESIGN.md`, `design-tokens.css`, or `PRODUCT.md`. Do not modify the existing
signature or behaviour of `copy_transcript` or `copy_and_paste` (existing
callers and tests keep working untouched).

## Contract

### Documented third-party API

From <https://docs.rs/arboard/latest/arboard/struct.Clipboard.html> and
<https://docs.rs/arboard/latest/arboard/enum.Error.html>:

```rust
pub fn get_text(&mut self) -> Result<String, arboard::Error>;
pub fn set_text<'a, T: Into<Cow<'a, str>>>(&mut self, text: T) -> Result<(), arboard::Error>;
// arboard::Error variants relevant here:
//   ContentNotAvailable — empty clipboard or non-text format (image, files, etc.)
//   ClipboardOccupied   — another process/thread holds the clipboard
//   ClipboardNotSupported
//   ConversionFailure
//   Unknown { description: String }
```

### Public API in `crates/speechtt-core/src/output.rs`

```rust
/// Destination for clipboard reads and writes.
pub trait ClipboardSink: Send {
    /// Places `text` on the clipboard exactly as given.
    fn copy(&mut self, text: &str) -> Result<(), OutputError>;

    /// Reads the current plain-text clipboard value, if any.
    ///
    /// Returns `Ok(None)` when the clipboard is empty or holds non-text data
    /// (such as an image or file list). Default implementation returns
    /// `Ok(None)` so existing test doubles stay concise.
    fn read_text(&mut self) -> Result<Option<String>, OutputError> {
        Ok(None)
    }
}
```

`SystemClipboard::read_text`:

- Lazily initialises `self.handle` using the same helper as `copy`.
- Calls `handle.get_text()`.
- Maps `Err(arboard::Error::ContentNotAvailable)` to `Ok(None)`.
- Maps any other `arboard::Error` to `Err(clipboard_error(err))`.

In `pub mod paste`:

```rust
/// Default wait between synthesising the paste shortcut and restoring the
/// previous clipboard text, giving the target application time to read it.
pub const DEFAULT_RESTORE_DELAY: Duration = Duration::from_millis(200);

/// Whether the previous clipboard text was restored after a successful paste.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreStatus {
    /// The previous plain-text clipboard value was written back.
    Restored,
    /// No plain-text value was captured before pasting (empty, non-text, or
    /// unreadable clipboard), so nothing was restored.
    SkippedNoPreviousText,
    /// Pasting succeeded, but writing the previous value back failed.
    RestoreFailed,
}

/// Outcome of [`copy_paste_and_restore`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PasteOutcome {
    pub summary: CopySummary,
    pub restore: RestoreStatus,
}

/// Snapshots the current plain-text clipboard, copies and pastes the
/// transcript, waits `restore_delay`, and restores the snapshot if one existed.
///
/// Invariants:
/// - An empty transcript returns `Err(OutputError::EmptyTranscript)` before
///   reading, writing, pasting, or waiting.
/// - If `read_text()` returns `Ok(None)` or `Err(_)`, pasting still proceeds
///   and `restore` is `RestoreStatus::SkippedNoPreviousText` (CEO decision:
///   overwrite non-text clipboard and do not attempt to restore).
/// - If `copy_transcript()` fails, paste and restore are skipped.
/// - If `paste.paste()` fails, the transcript remains on the clipboard, `wait`
///   is not called, restore is skipped, and `Err(OutputError::Paste(_))` is
///   returned.
/// - On paste success with `Some(previous)`, `wait(restore_delay)` runs before
///   `clipboard.copy(&previous)`.
/// - If the restore `clipboard.copy(&previous)` fails, the paste is still
///   reported as `Ok(PasteOutcome { summary, restore: RestoreStatus::RestoreFailed })`
///   so a succeeded paste is never reported as a failed dictation.
pub fn copy_paste_and_restore(
    clipboard: &mut dyn ClipboardSink,
    paste: &mut dyn PasteSink,
    committed: &str,
    live: &str,
    restore_delay: Duration,
    wait: impl FnOnce(Duration),
) -> Result<PasteOutcome, OutputError>;
```

Note on secret/transcript safety: `OutputError` and `RestoreStatus` never
include clipboard text or transcript text.

Note on Linux clipboard ownership: while the host stays alive (daemon/tray
mode), `SystemClipboard` keeps serving the restored value to requesting apps.

## TDD Tasks

- [x] **T44.1 — Failing specs for `copy_paste_and_restore`**: unit tests in
      `crates/speechtt-core/src/output.rs` using fake `ClipboardSink`,
      `PasteSink`, and injected `wait` closure (no sleep, no display, no real
      clipboard): - Captures previous text, copies transcript, pastes, waits exact
      `restore_delay`, then restores previous text (`RestoreStatus::Restored`). - Empty or whitespace-only transcript returns `EmptyTranscript` without
      calling `read_text`, `copy`, `paste`, or `wait`. - Non-text / empty clipboard (`read_text` returns `Ok(None)`) still copies
      and pastes, does not call `wait`, does not restore, and returns
      `SkippedNoPreviousText`. - Unreadable clipboard (`read_text` returns `Err(_)`) still copies and
      pastes, does not call `wait`, does not restore, and returns
      `SkippedNoPreviousText`. - Copy failure skips paste, `wait`, and restore, and returns
      `OutputError::Clipboard`. - Paste failure leaves transcript on clipboard, skips `wait` and restore,
      and returns `OutputError::Paste`. - Restore failure returns `Ok(PasteOutcome { summary, restore: RestoreStatus::RestoreFailed })`
      without discarding the succeeded paste summary. - Restoring the exact same string still executes in order
      (`read -> copy -> paste -> wait -> copy`). - `OutputError` messages never contain clipboard or transcript text.
- [x] **T44.2 — Failing spec for `SystemClipboard` helper mapping**: test the
      pure `arboard::Error` → `Result<Option<String>, OutputError>` mapping
      (`ContentNotAvailable` → `Ok(None)`, other variants → `Err(OutputError::Clipboard(_))`).
- [x] **T44.3 — Implementation**: add `read_text`, `RestoreStatus`,
      `PasteOutcome`, `DEFAULT_RESTORE_DELAY`, `copy_paste_and_restore`, and
      enable `wayland-data-control` on `arboard` in
      `crates/speechtt-core/Cargo.toml` (only if it compiles cleanly in this
      environment without adding unavailable system packages; document the
      outcome in `## Implementation Notes`).
- [x] **T44.4 — Gates**: run `cargo fmt -- --check`,
      `cargo clippy --all-targets -- -D warnings`, `cargo test`, `bun test`,
      `bun check src/stt`. Zero warnings.

## Acceptance Criteria

1. `copy_paste_and_restore` restores the previous plain-text clipboard strictly
   after `paste` succeeds and `wait(restore_delay)` returns.
2. When the previous clipboard was empty, non-text, or unreadable, the
   transcript is still copied and pasted and no restore is attempted.
3. When pasting fails, the transcript remains on the clipboard and no restore
   occurs.
4. When restoring fails after a successful paste, `PasteOutcome` reports
   `RestoreFailed` without turning a successful paste into an error.
5. Existing `copy_transcript` and `copy_and_paste` callers and tests remain
   unchanged and green.
6. All tests are 100% hermetic (no display, no real clipboard, no `thread::sleep`).
7. All `AGENTS.md` §5 Rust gates pass with zero warnings.

## Implementation Notes

### Decisions

- `ClipboardSink::read_text` was added to the existing `clipboard::ClipboardSink`
  trait with a default `Ok(None)` implementation, so existing UI fakes and tests
  compile unchanged.
- `SystemClipboard` now funnels lazy handle creation through a private
  `handle()` helper used by both `copy` and `read_text`; the handle stays alive
  for the sink's lifetime so a restored value keeps being served while the host
  process runs.
- `arboard::Error` mapping is factored into a pure `map_read_result` helper
  (`ContentNotAvailable` → `Ok(None)`, any other variant → `Err(OutputError::Clipboard)`),
  unit-tested without constructing a `Clipboard`. Only `ContentNotAvailable`
  is special-cased; the catch-all `Err(error)` arm also covers future
  non-exhaustive variants.
- `copy_paste_and_restore` checks `compose(committed, live).is_empty()` before
  touching any sink (so an empty transcript never calls `read_text`), then reads
  the previous text (`Err` treated as `None`), copies, pastes, and on `Some`
  waits `restore_delay` before restoring. Restore failure is swallowed into
  `RestoreStatus::RestoreFailed`. `copy_transcript` and `copy_and_paste`
  signatures and behaviour are untouched; `compose` was widened to `pub(super)`
  for the pre-read empty check.
- Tests use `RestoreClipboard`/`RestorePaste` fakes sharing a log and an
  injected `wait` closure that records the requested delay; no sleep, display,
  or real clipboard is touched.

### Deviations

- Enabling `features = ["wayland-data-control"]` on `arboard` (keeping
  `default-features = false`) compiled cleanly in this environment. Cargo
  automatically updated the tracked `Cargo.lock` (adds `wl-clipboard-rs` and its
  transitive deps) as a direct consequence of the feature change; it is kept
  so `--locked` builds remain reproducible. No system packages were needed.

### Review polish

Applied after independent review returned POLISH_REQUIRED (no logic/contract
blockers):

- Updated documentation to match reality: `SystemClipboard` connects on first
  clipboard use (copy or read), the paste module header states the UI calls
  `copy_transcript` directly so both paste entry points currently have
  test-only callers, `copy_paste_and_restore` describes itself as the
  daemon/tray entry point currently exercised by tests, and `ClipboardSink`
  documents itself as implemented by `SystemClipboard` and UI/test fakes and
  consumed by the three copy/paste functions.
- Extraction of `trimmed_parts` and `is_empty_transcript` in `clipboard` keeps
  the trim/emptiness rule in one place; `copy_paste_and_restore` now calls
  `is_empty_transcript` instead of composing twice.
- Replaced the `expect` in `SystemClipboard::handle` with a typed
  `OutputError::Clipboard` fallback.
- Added a hermetic test asserting copy-failure and paste-failure `OutputError`
  messages never contain a known transcript or clipboard secret.

### Gate results

- `cargo fmt -- --check` — pass.
- `cargo clippy --all-targets -- -D warnings` — pass, zero warnings.
- `cargo test` — pass: 252 core lib tests (62 output), 158 UI unit tests, plus
  integration suites (5, 11, 14, 5, 11, 4, 24, 37, 14, 5, 96, 22, 5, 4, 35),
  doc-tests 0; zero failures.
- `bun test` — pass: 524 tests across 18 files, 0 fail.
- `bun check src/stt` — pass: no type errors in 32 files.
