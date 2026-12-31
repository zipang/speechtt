# T0046 — Daemon / system-tray mode and global hotkey dictation

- **Track**: Rust core (`settings`) + Rust UI (`startup`, `controller`, `app`, `tray`, `dialogs/settings`, `components`) + design system + docs
- **Wave**: 2 (integration)
- **Depends on**: T0044, T0045
- **Blocks**: nothing
- **Blocked on design approval before UI step**: Adding two Settings rows
  (`Start in system tray` toggle and `Global shortcut` input) requires
  Designer/CEO approval in `DESIGN.md` (and a reusable toggle component under
  `crates/speechtt-ui/src/components/` if none exists yet).
- **References**:
  - `AGENTS.md` §2 (component rule, view rule, dialog rule, startup seam), §3 (documentation in code), §5 (quality gates including startup & launch gates), §6 (no UI composition tests; official docs only), §9 (secret safety)
  - `PRODUCT.md` §3.3 and §7 (update to document opt-in daemon/tray mode and its single global shortcut alongside the existing window-scoped bindings)
  - `DESIGN.md` §"Settings panel"
  - `tray-icon` crate (v0.29.0, Linux `ksni` backend — pure Rust D-Bus StatusNotifierItem, no GTK loop): <https://crates.io/crates/tray-icon> and <https://docs.rs/tray-icon/latest/tray_icon/>
  - `gpui` `QuitMode` and `App::set_quit_mode` / `App::quit`: <https://docs.rs/gpui/latest/gpui/enum.QuitMode.html> and <https://docs.rs/gpui/latest/gpui/struct.App.html>
  - `gpui-kit` `Checkbox` / `Switch` controlled components: <https://gpui-kit.com/llms.txt>

## Context & Goal

Today SpeechTT always opens its floating window on launch and quits when the
window is closed. Users who dictate frequently across browsers, editors, and
forms want a **daemon / system-tray mode**:

1. Activated either by CLI flag (`--tray` / `--daemon`) **or** by a persistent
   setting (**Start in system tray**).
2. Starts resident in the system tray **without** opening the main window,
   listening for the configured global shortcut (default `Ctrl+Alt+Space`,
   configurable in Settings).
3. Pressing the global shortcut starts a live dictation take automatically
   (without stealing focus or opening the widget).
4. Pressing the global shortcut again stops the take, waits for the final
   transcript, pastes it into the currently focused field of any application,
   and restores the previous plain-text clipboard value (via T0044). If the
   clipboard held non-text data or paste failed, no restore is attempted.
5. Clicking the tray icon opens/shows (or focuses) the widget window; the tray
   context menu offers **Show SpeechTT**, **Settings**, and **Quit**.
6. Closing the widget window in daemon mode hides/removes the window while
   keeping the process alive in the tray (`QuitMode::Explicit`).

Normal launches (no `--tray`/`--daemon` flag and `start_in_tray == false`)
keep their exact existing behaviour and launch handshake
(`[speechtt] startup status=window-open`).

## Scope Boundary

May create or modify:

- `crates/speechtt-core/src/settings.rs` — **modified**: add
  `start_in_tray: bool` (default `false`) and `global_shortcut: String` (default
  empty = `DEFAULT_GLOBAL_SHORTCUT`), `normalize`, `validate`, `Debug`, and
  round-trip tests.
- `crates/speechtt-ui/Cargo.toml` — **append-only**: add `tray-icon = "0.29.0"`
  (with `default-features = false, features = ["ksni"]` on Linux so no GTK loop
  is required; default features on macOS/Windows).
- `crates/speechtt-ui/src/tray.rs` — **new**: `TrayStatus` enum (`Idle`,
  `Recording`, `Transcribing`, `Error`), `TrayAction` enum (`ShowWidget`,
  `OpenSettings`, `Quit`), `TrayBackend` trait (injectable seam), pure icon
  RGBA generator per status (using `crate::tokens` colours), and
  `SystemTray` wrapping `tray-icon`.
- `crates/speechtt-ui/src/startup.rs` — **modified**: pure `LaunchOptions`
  struct + `LaunchOptions::from_args(args)`, `should_start_in_tray(options, settings)`,
  and `quit_mode_for(tray_active) -> QuitMode`. All startup registration stays
  inside `startup::init_app`.
- `crates/speechtt-ui/src/diagnostics.rs` — **modified**: add
  `tray_started_line()` / `log_tray_started()` for headless observability of
  `--tray`/`--daemon` launches, and redacted shortcut-registration warning line
  (no secret/transcript data).
- `crates/speechtt-ui/src/lib.rs` — **modified**: parse `LaunchOptions` from
  `std::env::args()`, apply `cx.set_quit_mode(startup::quit_mode_for(tray_active))`,
  branch between normal launch (unchanged) and tray launch (start headless
  daemon service + tray + global hotkey, emit `log_tray_started()`). Keep
  `run()` a thin wiring shell — `tests/startup.rs` enforces this.
- `crates/speechtt-ui/src/controller.rs` — **modified**: `SettingsDraft` /
  `SettingsChange` extended with `start_in_tray` and `global_shortcut`; pure
  hotkey toggle transition (`handle_global_hotkey_toggle`) returning an intent
  (`StartLiveTake`, `StopAndPaste`, `OpenRecovery`, `Noop`); pending
  paste-with-restore flag distinct from or reusing `auto_paste`.
- `crates/speechtt-ui/src/app.rs` — **modified**: wire `settings_after_change`
  for `start_in_tray` and `global_shortcut` (remember the §2 trap!), re-register
  the global hotkey when saved, and wire the tray/hotkey polling pump using
  injectable `GlobalHotkeyBackend` and `TrayBackend` seams.
- `crates/speechtt-ui/src/components/` — **new component only after DESIGN.md
  approval**: e.g. `toggle_row.rs` or `Switch` wrapper for the boolean setting.
- `crates/speechtt-ui/src/dialogs/settings.rs` — **modified** (only after
  `DESIGN.md` approval): add **Start in system tray** and **Global shortcut**
  rows plus inline conflict `InfoNote` when registration fails.
- `DESIGN.md` — **modified (with CEO/Designer approval first)**: document the
  two new Settings rows and the toggle component.
- `PRODUCT.md` — **modified**: update §3.3 and §7 to document opt-in daemon/tray
  mode and the single configurable global dictation shortcut.
- `README.md` — **modified**: document `--tray` / `--daemon`, tray mode, and
  Linux Wayland limitations for global hotkeys/paste.
- `crates/speechtt-ui/tests/tray_mode.rs` — **new**: hermetic integration tests
  for CLI flags, quit mode, global hotkey start → stop → paste-and-restore
  cycle, conflict fallback, and window open/close lifecycle with fake tray and
  fake hotkey backends.

Do **not** touch: `src/stt/`, `scripts/`, `crates/speechtt-core/src/actions.rs`,
or `crates/speechtt-ui/src/shortcuts.rs` (the five window-scoped bindings stay
unchanged). Do not add `ashpd` or `libei` in this ticket.

## Contract

### Documented third-party APIs

From <https://docs.rs/gpui/latest/gpui/enum.QuitMode.html> and
<https://docs.rs/gpui/latest/gpui/struct.App.html>:

```rust
pub enum QuitMode {
    Default,
    LastWindowClosed,
    Explicit,
}
impl App {
    pub fn set_quit_mode(&mut self, mode: QuitMode);
    pub fn quit(&mut self);
}
```

From <https://docs.rs/tray-icon/latest/tray_icon/> and
<https://docs.rs/tray-icon/latest/tray_icon/struct.TrayIconBuilder.html>:

```rust
// On Linux: tray-icon = { version = "0.29.0", default-features = false, features = ["ksni"] }
let icon = tray_icon::Icon::from_rgba(rgba, width, height)?;
let menu = tray_icon::menu::Menu::new();
let tray = tray_icon::TrayIconBuilder::new()
    .with_icon(icon)
    .with_tooltip("SpeechTT")
    .with_menu(Box::new(menu))
    .build()?;
// Events polled via tray_icon::TrayIconEvent::receiver().try_recv()
// Menu events polled via tray_icon::menu::MenuEvent::receiver().try_recv()
```

Verify exact v0.29.0 builder/menu signatures against docs.rs before coding; stop
and report any mismatch.

### §1 — Launch flags & quit mode (`startup.rs`)

```rust
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LaunchOptions {
    pub tray_mode: bool,
}

impl LaunchOptions {
    /// Recognises `--tray` and `--daemon`; ignores unrelated argv entries.
    #[must_use]
    pub fn from_args<I, S>(args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>;
}

/// True when the CLI flag asked for tray mode OR `settings.start_in_tray` is true.
#[must_use]
pub const fn should_start_in_tray(options: LaunchOptions, start_in_tray_setting: bool) -> bool;

/// Returns `QuitMode::Explicit` in tray mode and `QuitMode::LastWindowClosed`
/// (or `Default`) otherwise.
#[must_use]
pub const fn quit_mode_for(tray_active: bool) -> QuitMode;
```

### §2 — Settings fields (`crates/speechtt-core/src/settings.rs`)

```rust
/// Start resident in the system tray without opening the main window.
#[serde(default)]
pub start_in_tray: bool,

/// System-wide dictation shortcut (for example `"ctrl+alt+space"`).
///
/// Empty means [`crate::hotkey::DEFAULT_GLOBAL_SHORTCUT`]. Normalized to its
/// canonical lowercase `+`-joined form on save.
#[serde(default, skip_serializing_if = "String::is_empty")]
pub global_shortcut: String,
```

- Older settings files without either key load cleanly (`false`, `""`).
- `normalize` trims `global_shortcut`; if valid, stores its canonical form; if
  empty, leaves empty (meaning default).
- `validate` rejects a non-empty `global_shortcut` that fails
  `GlobalShortcutSpec::parse`.
- `Settings::effective_global_shortcut(&self) -> Result<GlobalShortcutSpec, HotkeyError>`
  returns `DEFAULT_GLOBAL_SHORTCUT` when empty.
- `settings_after_change` copies both fields (plus a test pinning round-trip).

### §3 — Tray icon & state mapping (`tray.rs`)

- `TrayStatus::Idle` — brand-neutral / surface tone.
- `TrayStatus::Recording` — `brand.primary` (active recording dot).
- `TrayStatus::Transcribing` — `brand.accent` / subtle active tone while
  waiting for the final transcript before paste.
- `TrayStatus::Error` — error/warning tone (e.g. hotkey conflict or missing key).
- Tooltip reflects state without leaking transcript text or API keys.
- Pure `icon_rgba(status, size) -> Vec<u8>` produces `size * size * 4` bytes,
  deterministic and unit-tested without an OS tray.
- Context menu items: **Show SpeechTT**, **Settings**, **Quit**.
- Clicking the tray icon (left click) triggers `TrayAction::ShowWidget`.

### §4 — Global hotkey dictation flow

When the global hotkey fires (`HotkeyEvent::Pressed`):

- **If `Blank` or `Ready` (idle) and backend + API key are ready**:
  - Automatically configure a live take using the stored default streaming
    model and start recording **without** opening or focusing the widget window.
  - Mark this take as `paste_and_restore_on_finish = true`.
  - Update tray status to `Recording`.
- **If `Recording` or `Paused`**:
  - Stop the take (in tray-triggered flow, stopping works directly from
    `Recording` without requiring an extra Pause press).
  - Wait until the final transcript arrives (`final_transcript_pending == false`).
  - Update tray status to `Transcribing` until paste finishes.
  - Execute `speechtt_core::output::paste::copy_paste_and_restore(...)` with
    `DEFAULT_RESTORE_DELAY`.
  - Reset tray status to `Idle` (or `Error` if paste failed / nothing recorded)
    and return the session state to idle ready for the next shortcut press.
- **If backend is unavailable, API key is missing, or default streaming model
  is unset**:
  - Do not fail silently: open the widget window and Settings with the existing
    recovery `InfoNote`.
- **If hotkey registration fails at startup or after saving Settings**:
  - Log a redacted diagnostic line via `diagnostics.rs`.
  - Keep the app running in the tray (or window) and expose the error in
    Settings as an `InfoNote` naming the conflicting shortcut so the user can
    pick another one (e.g. `Super+Shift+Space`).

### §5 — Launch handshake compatibility

- Normal launch (`tray_active == false`) continues to open the window and emit
  `[speechtt] startup status=window-open`, keeping `tests/launch.rs` green
  unchanged.
- Tray launch (`tray_active == true`) emits
  `[speechtt] startup status=tray-ready` (via `diagnostics::log_tray_started()`)
  without opening the main window, and stays alive headless when tested with
  `--tray` (or a dedicated test in `tests/launch.rs` verifying it does not
  exit immediately).

## TDD Tasks

- [ ] **T46.0 — Design gate**: obtain CEO/Designer approval for the two new
      Settings rows (`Start in system tray`, `Global shortcut`) and the toggle
      component in `DESIGN.md` before writing UI view/dialog code.
- [ ] **T46.1 — Failing `startup` & `settings` specs**: tests for
      `LaunchOptions::from_args` (`--tray`, `--daemon`, mixed args, none),
      `should_start_in_tray`, `quit_mode_for`, `Settings` round-trip/defaults/
      validation for `start_in_tray` and `global_shortcut`, and
      `settings_after_change` preservation.
- [ ] **T46.2 — Failing `tray` specs**: unit tests for `icon_rgba` byte length
      and distinct status icons, tooltip formatting without secrets/transcript,
      and `TrayBackend` fake dispatch (`ShowWidget`, `OpenSettings`, `Quit`).
- [ ] **T46.3 — Failing global-dictation controller specs**: hermetic tests for:
      - Press while idle (configured + healthy) → `StartLiveTake` without opening window.
      - Press while recording → stops, waits for final transcript, runs
        `copy_paste_and_restore`, restores previous clipboard, resets to idle.
      - Press while idle when unconfigured / backend missing / no key →
        `OpenRecovery`.
      - Empty take skips paste and restore.
      - Failed hotkey registration surfaces conflict error without crashing.
      - Saving a new valid `global_shortcut` re-registers it; invalid input is
        rejected.
      - Releasing the main window in tray mode keeps the app alive; choosing
        `Quit` calls app quit.
- [ ] **T46.4 — Implementation**: settings fields, `tray.rs`, `startup.rs`,
      `diagnostics.rs`, `controller.rs`, `app.rs`, `lib.rs`, approved toggle
      component, Settings dialog rows, `DESIGN.md`, `PRODUCT.md`, `README.md`.
- [ ] **T46.5 — Gates**: `cargo fmt -- --check`,
      `cargo clippy --all-targets -- -D warnings`, `cargo test` (including
      `tests/startup.rs`, `tests/launch.rs`, `tests/design_system.rs`),
      `bun test`, `bun check src/stt`, `bun run design:validate`. Zero warnings.
- [ ] **T46.6 — Manual desktop QA (CEO)**: launch `speechtt-ui --tray` on X11
      (XFCE), confirm tray icon appears with no main window, test global
      shortcut start → dictate into browser/editor → stop → verify paste and
      clipboard restoration, test clicking tray icon, closing window stays
      resident, and `Quit` exits cleanly. Also verify conflict handling with
      `Alt+Space`.

## Acceptance Criteria

1. Launching with `--tray`, `--daemon`, or `start_in_tray: true` keeps the
   process alive in the system tray with no main window open and
   `QuitMode::Explicit`.
2. Pressing the global shortcut starts live dictation automatically without
   focusing SpeechTT; pressing it again stops, waits for the final transcript,
   pastes into the active field, and restores the previous plain-text clipboard
   (and skips restore for non-text clipboard or paste failure).
3. Normal launch (no flag, `start_in_tray: false`) opens the widget immediately
   and keeps `tests/launch.rs` green.
4. Clicking the tray icon shows the widget; closing the window in tray mode
   keeps the process running; **Quit** exits cleanly.
5. `start_in_tray` and `global_shortcut` persist in `settings.json`, survive
   `settings_after_change`, and reject invalid shortcuts.
6. Hotkey conflicts never fail silently — the user sees an actionable note in
   Settings.
7. Settings additions conform to `DESIGN.md` with zero ad-hoc styles
   (`tests/design_system.rs` and `bun run design:validate` green).
8. All `AGENTS.md` §5 gates pass with zero warnings.
