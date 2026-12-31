# T0045 — Global shortcut parsing and cross-platform hotkey backend

- **Track**: Rust core
- **Wave**: 1 (independent)
- **Depends on**: nothing
- **Blocks**: T0046
- **Owner**: coding sub-agent, supervised by CTO
- **Started**: 2026-12-31
- **References**:
    - `AGENTS.md` §2 (module boundaries — `speechtt-core` must stay framework-free, no GPUI), §3 (documentation in code), §5 (quality gates), §6 (official docs only)
    - `global-hotkey` crate (v0.11.0): <https://crates.io/crates/global-hotkey> and <https://docs.rs/global-hotkey/latest/global_hotkey/>
    - `GlobalHotKeyManager`: <https://docs.rs/global-hotkey/latest/global_hotkey/struct.GlobalHotKeyManager.html>
    - `HotKey`, `Modifiers`, `Code`: <https://docs.rs/global-hotkey/latest/global_hotkey/hotkey/struct.HotKey.html>

## Context & Goal

In daemon/tray mode, the user starts and stops dictation from any application
using a system-wide keyboard shortcut (for example `Ctrl+Alt+Space`, avoiding
the common `Alt+Space` window-menu collision on XFCE/GNOME/Windows). The
shortcut must be configurable in Settings (wired in T0046) and testable without
an X11/macOS/Windows display server.

Done means `speechtt-core::hotkey` provides:

- a pure, canonical parser/formatter for global shortcut strings (`GlobalShortcutSpec`),
- a non-conflicting default (`DEFAULT_GLOBAL_SHORTCUT = "ctrl+alt+space"`),
- an injectable `GlobalHotkeyBackend` trait and typed `HotkeyError`, and
- a cross-platform `SystemGlobalHotkey` adapter backed by `global-hotkey`.

Pure Wayland sessions cannot capture global shortcuts through X11 grabs; that
limitation is documented honestly on `SystemGlobalHotkey` and surfaces as
`HotkeyError::Unsupported` or `HotkeyError::Backend(_)` rather than panicking.
Native Wayland portal support (`ashpd::desktop::global_shortcuts`) is reserved
for a follow-up ticket.

## Scope Boundary

May create or modify:

- `crates/speechtt-core/src/hotkey.rs` — **new**: `DEFAULT_GLOBAL_SHORTCUT`,
  `GlobalShortcutSpec`, `HotkeyEvent`, `HotkeyError`, `GlobalHotkeyBackend`,
  `SystemGlobalHotkey`.
- `crates/speechtt-core/src/lib.rs` — **append-only**: add `pub mod hotkey;`.
- `crates/speechtt-core/Cargo.toml` — **append-only**: add
  `global-hotkey = "0.11.0"`.

Do **not** touch: anything under `crates/speechtt-ui/`, `src/stt/`, `scripts/`,
`crates/speechtt-core/src/actions.rs` (window-scoped actions remain separate),
`crates/speechtt-core/src/settings.rs` (Settings fields land in T0046),
`DESIGN.md`, or `PRODUCT.md`.

## Contract

### Documented third-party API

From <https://docs.rs/global-hotkey/latest/global_hotkey/> and
<https://docs.rs/global-hotkey/latest/global_hotkey/struct.GlobalHotKeyManager.html>:

```rust
pub struct GlobalHotKeyManager { /* ... */ }
impl GlobalHotKeyManager {
    pub fn new() -> global_hotkey::Result<Self>;
    pub fn register(&self, hotkey: HotKey) -> global_hotkey::Result<()>;
    pub fn unregister(&self, hotkey: HotKey) -> global_hotkey::Result<()>;
    pub fn register_all(&self, hotkeys: &[HotKey]) -> global_hotkey::Result<()>;
    pub fn unregister_all(&self, hotkeys: &[HotKey]) -> global_hotkey::Result<()>;
}

pub struct GlobalHotKeyEvent {
    pub id: u32,
    pub state: HotKeyState,
}
impl GlobalHotKeyEvent {
    pub fn receiver() -> &'static GlobalHotKeyEventReceiver; // supports try_recv()
}

pub enum HotKeyState {
    Pressed,
    Released,
}

// HotKey::new(mods: Option<Modifiers>, key: Code) -> HotKey
// Modifiers bitflags: SHIFT, CONTROL, ALT, SUPER
// Code enum: Space, Enter, KeyA..KeyZ, Digit0..Digit9, F1..F12, ...
```

Check exact docs.rs signatures for v0.11.0 before implementing (in particular
whether `HotKey::id(&self) -> u32` and `global_hotkey::Error` variants match);
if a documented signature differs, stop and report before working around it.

Platform thread constraint (documented by `global-hotkey`):

- On macOS, `GlobalHotKeyManager::new()` must run on the main thread.
- On Windows, it must run on the thread with the Win32 event loop.
- On Linux, it uses X11 and does not require a GTK loop.

### Public API in `crates/speechtt-core/src/hotkey.rs`

```rust
/// Non-conflicting default global dictation shortcut.
///
/// `Alt+Space` is deliberately not the default because XFCE, GNOME and Windows
/// reserve it for the active window menu.
pub const DEFAULT_GLOBAL_SHORTCUT: &str = "ctrl+alt+space";

/// A validated global keyboard shortcut.
///
/// Always stores modifiers in canonical display order (`ctrl`, `alt`, `shift`,
/// `super`) and a supported key token, so equal shortcuts serialize and compare
/// identically regardless of user input casing or modifier order.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GlobalShortcutSpec { /* private fields: modifiers + key */ }

impl GlobalShortcutSpec {
    /// Parses a shortcut string such as `"ctrl+alt+space"`, `"Alt + Space"`,
    /// or `"super+shift+f9"`.
    ///
    /// Rules:
    /// - Splits on `+`, trims whitespace, ASCII-lowercases tokens.
    /// - Recognizes modifiers: `ctrl`/`control`, `alt`/`option`/`opt`, `shift`,
    ///   `super`/`meta`/`cmd`/`win`.
    /// - Requires **at least one modifier** (a bare key would steal normal
    ///   typing from every application).
    /// - Requires **exactly one supported key** (`space`, `enter`, `a`..`z`,
    ///   `0`..`9`, `f1`..`f12`).
    /// - Deduplicates repeated modifiers.
    /// - Rejects empty strings, unknown tokens, modifier-only strings, and
    ///   strings with two non-modifier keys.
    pub fn parse(raw: &str) -> Result<Self, HotkeyError>;

    /// Canonical lowercase `+`-joined representation, e.g. `"ctrl+alt+space"`.
    #[must_use]
    pub fn canonical(&self) -> String;

    /// Display caps in canonical order, e.g. `["Ctrl", "Alt", "Space"]`.
    #[must_use]
    pub fn display_caps(&self) -> Vec<&'static str>;
}

impl Default for GlobalShortcutSpec {
    fn default() -> Self { /* parses DEFAULT_GLOBAL_SHORTCUT */ }
}

/// Event emitted when the registered global shortcut is pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyEvent {
    Pressed,
}

/// Why global shortcut parsing or OS registration failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HotkeyError {
    #[error("invalid global shortcut: {0}")]
    InvalidShortcut(String),
    #[error("global shortcut is already registered by another application or the system")]
    AlreadyRegistered,
    #[error("global shortcuts are not supported on this session: {0}")]
    Unsupported(String),
    #[error("global shortcut backend error: {0}")]
    Backend(String),
}

/// OS global shortcut registration seam.
///
/// The UI and controller talk only to this trait so all registration, rebinding,
/// conflict, and event-handling tests run headlessly with a fake backend.
pub trait GlobalHotkeyBackend: Send {
    /// Registers `spec`, replacing any previously registered shortcut.
    ///
    /// If registering `spec` fails (for example, `AlreadyRegistered`), the
    /// backend must leave no stale half-registered state behind.
    fn register(&mut self, spec: &GlobalShortcutSpec) -> Result<(), HotkeyError>;

    /// Unregisters the active shortcut, if any. Idempotent.
    fn unregister(&mut self) -> Result<(), HotkeyError>;

    /// Non-blocking poll for the next `Pressed` event matching the active
    /// shortcut. Ignores `Released` events and events for other ids.
    fn try_recv(&self) -> Option<HotkeyEvent>;
}

/// Production backend wrapping `global-hotkey` (Linux X11, macOS, Windows).
///
/// Manager creation is lazy (first `register`), so constructing this struct
/// never opens a display connection or fails in headless tests.
pub struct SystemGlobalHotkey { /* manager + active HotKey */ }
```

## TDD Tasks

- [x] **T45.1 — Failing parser & formatter specs**: unit tests in `hotkey.rs`
      covering: - `DEFAULT_GLOBAL_SHORTCUT` parses and round-trips through `canonical()`
      and `display_caps()` (`["Ctrl", "Alt", "Space"]`). - Order and case normalization (`"Shift + CTRL + space"` →
      `"ctrl+shift+space"`). - Modifier aliases (`control`, `option`, `opt`, `meta`, `cmd`, `win`) and
      deduplication (`"ctrl+ctrl+space"` → `"ctrl+space"`). - Supported keys: `space`, `enter`, letters `a`..`z`, digits `0`..`9`,
      function keys `f1`..`f12`. - Rejects: empty string, whitespace only, bare key without modifier
      (`"space"`), modifier-only (`"ctrl+alt"`), two keys (`"ctrl+a+b"`),
      unknown token (`"ctrl+hyper+space"`). - `Default` equals `parse(DEFAULT_GLOBAL_SHORTCUT)`.
- [x] **T45.2 — Failing mapping & lifecycle specs**: unit tests for: - Mapping `GlobalShortcutSpec` → `global_hotkey::hotkey::HotKey`
      (`Modifiers` + `Code`) across modifiers and key categories. - Mapping `HotKeyState::Pressed` vs `Released` and matching vs foreign
      hotkey IDs (pure helper function tested without an OS manager). - Constructing `SystemGlobalHotkey::default()` does not connect to the
      OS display server; calling `unregister()` when nothing is registered
      returns `Ok(())`.
- [x] **T45.3 — Implementation**: add `global-hotkey = "0.11.0"` to
      `crates/speechtt-core/Cargo.toml`, add `pub mod hotkey;` to
      `crates/speechtt-core/src/lib.rs`, implement `hotkey.rs`. Keep all
      existing `speechtt-core` tests untouched and green.
- [x] **T45.4 — Gates**: `cargo fmt -- --check`,
      `cargo clippy --all-targets -- -D warnings`, `cargo test`, `bun test`,
      `bun check src/stt`. Zero warnings.

## Acceptance Criteria

1. `GlobalShortcutSpec::parse` accepts valid modifier+key combinations in any
   case/order, normalizes them canonically, and rejects bare keys, unknown
   tokens, modifier-only inputs, and multi-key strings.
2. `DEFAULT_GLOBAL_SHORTCUT` is `"ctrl+alt+space"` and displays as
   `["Ctrl", "Alt", "Space"]`.
3. `SystemGlobalHotkey` compiles cross-platform behind `GlobalHotkeyBackend`,
   connects lazily on first `register`, and does not panic when constructed
   headlessly or on a Wayland session.
4. `speechtt-core` gains zero GPUI or UI dependencies.
5. All `AGENTS.md` §5 Rust gates pass with zero warnings.

## Implementation Notes

- **Files changed**: new `crates/speechtt-core/src/hotkey.rs`; appended
  `global-hotkey = "0.11.0"` to `crates/speechtt-core/Cargo.toml` in
  alphabetical order and `pub mod hotkey;` to `crates/speechtt-core/src/lib.rs`;
  `Cargo.lock` updated transitively. No UI, worker, actions, settings, design, or
  other files touched.
- **TDD**: wrote the 10 `hotkey` unit specs first against stubs; confirmed 8
  failed for the expected reasons (parse stub returning `InvalidShortcut`,
  mapping/helper stubs returning dummy values). The rejection-loop and lazy
  lifecycle specs passed at the stub stage because the stub rejected everything
  and `unregister()` was already idempotent; implementation then kept all 10
  green.
- **Design decisions**:
    - Stored modifiers as a private 4-bit mask and keys as indices into
      token/cap/`Code` tables, so parsing/formatting stays dependency-pure and
      `display_caps()` returns static strings.
    - Mapped the public `super` vocabulary (`super`/`meta`/`cmd`/`win`, canonical
      `super`, caps `Super`) to `Modifiers::META`; avoided deprecated
      `Modifiers::SUPER` per docs.rs 0.11.0.
    - `SystemGlobalHotkey` owns `Option<GlobalHotKeyManager>` + `Option<HotKey>`;
      manager creation is lazy in `register`. Re-registering the same active hotkey
      is a no-op; a different shortcut unregisters the old one before registering
      the new one. A failed unregister keeps the old `active` tracking (so a retry
      can release it); a failed new register leaves `active = None` (no stale
      half-registered state).
    - `AlreadyRegistered` maps to `HotkeyError::AlreadyRegistered`; other
      `global-hotkey` errors map to `HotkeyError::Backend` (including X11/Wayland
      and headless manager-creation failures), never panicking. Wayland limitation
      documented on `SystemGlobalHotkey`.
    - `try_recv` drains the shared receiver non-blockingly until it finds a
      `Pressed` event whose id matches the active hotkey; pure `classify_event`
      handles state/id filtering for tests.
- **Deviations**: none from the contract. `global-hotkey` error variants and
  `Modifiers`/`HotKey`/`Code`/`GlobalHotKeyEvent` signatures were verified
  against docs.rs 0.11.0 before implementation and matched.
- **Gate results**: `cargo fmt -- --check` pass; `cargo clippy --all-targets --
-D warnings` pass (0 warnings); `cargo test` pass — 262 core lib tests (10 new
  `hotkey` tests), all workspace suites green, 0 failures; `bun test` 524 pass /
  0 fail across 18 files; `bun check src/stt` — no type errors in 32 files.
- **Review polish (round 2)**: rewrote the module header's callers note to
  state honestly that no module in the workspace calls `hotkey` yet, and
  replaced the `expect` on `self.manager` in `SystemGlobalHotkey::register`
  with a `let Some(...) else` returning `HotkeyError::Backend`. Re-ran all
  gates: `cargo fmt -- --check` pass, `cargo clippy --all-targets -- -D
warnings` pass (0 warnings), `cargo test` pass (0 failures), `bun test` 524
  pass / 0 fail, `bun check src/stt` no type errors in 32 files. Only
  `crates/speechtt-core/src/hotkey.rs` changed this round.
