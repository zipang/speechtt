//! Hermetic tests for daemon / system-tray mode and global dictation.
//!
//! The tray and global-hotkey adapters are replaced with scripted fakes, the
//! settings store is in memory and the worker is never spawned, so every test
//! runs without a desktop tray, an OS shortcut registration, audio hardware or
//! a display server. They cover the controller transition, the paste-and-
//! restore cycle, conflict handling and the app wiring around the tray pump.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Task};
use speechtt_core::audio::{AudioError, AudioSource, PcmChunk};
use speechtt_core::backend::{BackendError, SttSessionSink};
use speechtt_core::hotkey::{
    DEFAULT_GLOBAL_SHORTCUT, GlobalHotkeyBackend, GlobalShortcutSpec, HotkeyError, HotkeyEvent,
};
use speechtt_core::output::OutputError;
use speechtt_core::output::clipboard::ClipboardSink;
use speechtt_core::output::file::FileOpener;
use speechtt_core::output::paste::{DEFAULT_RESTORE_DELAY, PasteSink, RestoreStatus};
use speechtt_core::protocol::{
    ModelCapabilityInfo, ProviderCapability, SttCommand, SttEvent, TranscriptionMode,
};
use speechtt_core::session::SessionState;
use speechtt_core::settings::{
    DEFAULT_PROVIDER, Settings, SettingsError, SettingsStore, TrayIconTheme,
};
use speechtt_ui::app::{AppServices, SaveAnswer, SavePrompt, SpeechTtApp};
use speechtt_ui::controller::{
    AppError, BackendFailure, Dialog, HotkeyIntent, SAMPLE_RATE, SessionController, SettingsTab,
    SystemClock,
};
use speechtt_ui::startup::{self, LaunchOptions};
use speechtt_ui::tray::{TrayAction, TrayBackend, TrayStatus};

fn catalogue() -> Vec<ProviderCapability> {
    vec![ProviderCapability {
        id: "vercel-ai-gateway".to_string(),
        label: "Vercel AI Gateway".to_string(),
        available: true,
        key_env_vars: vec!["AI_GATEWAY_API_KEY".to_string()],
        models: vec![
            ModelCapabilityInfo {
                id: "openai/gpt-realtime-whisper".to_string(),
                label: "gpt-realtime-whisper".to_string(),
                mode: TranscriptionMode::Streaming,
                description: None,
                pricing: BTreeMap::new(),
            },
            ModelCapabilityInfo {
                id: "openai/gpt-4o-transcribe".to_string(),
                label: "GPT-4o Transcribe".to_string(),
                mode: TranscriptionMode::Segmented,
                description: None,
                pricing: BTreeMap::new(),
            },
        ],
    }]
}

fn ready_settings() -> Settings {
    let mut settings = Settings {
        provider: "vercel-ai-gateway".to_string(),
        model_streaming: "openai/gpt-realtime-whisper".to_string(),
        model_batch: "openai/gpt-4o-transcribe".to_string(),
        auto_paste: false,
        ..Settings::default()
    };
    settings.set_api_key("vercel-ai-gateway", "sk-tray-test");
    settings
}

struct CommandLog {
    commands: Arc<Mutex<Vec<SttCommand>>>,
}

impl CommandLog {
    fn new() -> Self {
        Self {
            commands: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn take(&self) -> Vec<SttCommand> {
        std::mem::take(&mut *self.commands.lock().expect("command log"))
    }
}

impl SttSessionSink for CommandLog {
    fn send(&mut self, command: SttCommand) -> Result<(), BackendError> {
        self.commands.lock().expect("command log").push(command);
        Ok(())
    }
}

fn ready_controller(settings: Settings, capabilities: bool) -> (SessionController, CommandLog) {
    let mut controller = SessionController::new();
    if capabilities {
        controller.set_capabilities(catalogue());
    }
    controller.apply_settings(settings);
    let sink = CommandLog::new();
    controller.set_sink(Box::new(CommandLog {
        commands: Arc::clone(&sink.commands),
    }));
    (controller, sink)
}

#[derive(Clone, Default)]
struct FakeClipboard {
    state: Arc<Mutex<ClipboardState>>,
}

#[derive(Default)]
struct ClipboardState {
    current: Option<String>,
    log: Vec<String>,
}

impl FakeClipboard {
    fn with_text(text: &str) -> Self {
        let clipboard = Self::default();
        clipboard.state.lock().expect("clipboard state").current = Some(text.to_string());
        clipboard
    }

    fn log(&self) -> Vec<String> {
        self.state.lock().expect("clipboard state").log.clone()
    }

    fn current(&self) -> Option<String> {
        self.state.lock().expect("clipboard state").current.clone()
    }
}

impl ClipboardSink for FakeClipboard {
    fn copy(&mut self, text: &str) -> Result<(), OutputError> {
        let mut state = self.state.lock().expect("clipboard state");
        state.current = Some(text.to_string());
        state.log.push(format!("copy:{text}"));
        Ok(())
    }

    fn read_text(&mut self) -> Result<Option<String>, OutputError> {
        Ok(self.current())
    }
}

#[derive(Clone, Default)]
struct FakePaste {
    calls: Arc<Mutex<usize>>,
}

impl FakePaste {
    fn calls(&self) -> usize {
        *self.calls.lock().expect("paste calls")
    }
}

impl PasteSink for FakePaste {
    fn paste(&mut self) -> Result<(), OutputError> {
        *self.calls.lock().expect("paste calls") += 1;
        Ok(())
    }
}

// ----- Launch flags and quit mode ----------------------------------------

#[test]
fn launch_flags_select_tray_mode_and_explicit_quit() {
    assert!(!LaunchOptions::from_args(["speechtt-ui"]).tray_mode);
    assert!(LaunchOptions::from_args(["speechtt-ui", "--tray"]).tray_mode);
    assert!(LaunchOptions::from_args(["speechtt-ui", "--daemon", "--other"]).tray_mode);
    assert!(startup::should_start_in_tray(
        LaunchOptions { tray_mode: true },
        false
    ));
    assert!(startup::should_start_in_tray(
        LaunchOptions::default(),
        true
    ));
    assert!(!startup::should_start_in_tray(
        LaunchOptions::default(),
        false
    ));
    assert_eq!(startup::quit_mode_for(true), gpui_kit::QuitMode::Explicit);
    assert_eq!(
        startup::quit_mode_for(false),
        gpui_kit::QuitMode::LastWindowClosed
    );
}

#[test]
fn tray_backend_fake_dispatches_queued_actions_once() {
    let mut tray = FakeTray::default();
    tray.set_status(TrayStatus::Recording);
    tray.push_action(TrayAction::ToggleWidget);
    tray.push_action(TrayAction::OpenHelp);
    tray.push_action(TrayAction::OpenSettings);

    assert_eq!(tray.statuses(), &[TrayStatus::Recording]);
    assert_eq!(
        tray.take_actions(),
        vec![
            TrayAction::ToggleWidget,
            TrayAction::OpenHelp,
            TrayAction::OpenSettings
        ]
    );
    assert!(tray.take_actions().is_empty());
}

// ----- Controller global-dictation transitions ---------------------------

#[test]
fn hotkey_press_while_idle_starts_a_live_take_without_opening_the_widget() {
    let (mut controller, sink) = ready_controller(ready_settings(), true);

    assert_eq!(
        controller.handle_global_hotkey_toggle(),
        HotkeyIntent::StartLiveTake
    );

    assert_eq!(controller.session_state(), SessionState::Recording);
    assert!(controller.paste_and_restore_requested());
    let commands = sink.take();
    assert_eq!(commands.len(), 1);
    match &commands[0] {
        SttCommand::Start {
            provider, model, ..
        } => {
            assert_eq!(provider, "vercel-ai-gateway");
            assert_eq!(model, "openai/gpt-realtime-whisper");
        }
        other => panic!("expected Start, got {other:?}"),
    }
    assert_eq!(controller.active_dialog(), None);
}

#[test]
fn hotkey_stop_waits_for_final_transcript_then_pastes_and_restores() {
    let (mut controller, _sink) = ready_controller(ready_settings(), true);
    let session = "take-1".to_string();
    assert_eq!(
        controller.handle_global_hotkey_toggle(),
        HotkeyIntent::StartLiveTake
    );
    assert_eq!(controller.session_label(), session);

    assert_eq!(
        controller.handle_global_hotkey_toggle(),
        HotkeyIntent::StopAndPaste
    );
    assert!(controller.auto_paste_is_pending());
    assert!(
        !controller.take_auto_paste_request(),
        "paste waits for the worker's final Stopped event"
    );

    controller.handle_stt_event(SttEvent::Stopped {
        session_id: session,
        full_text: "hello from the tray".to_string(),
    });
    assert!(controller.take_auto_paste_request());

    let mut clipboard = FakeClipboard::with_text("previous clipboard");
    let mut paste = FakePaste::default();
    let mut waits = Vec::new();
    let outcome = controller
        .paste_and_restore_finished_take(&mut clipboard, &mut paste, |delay| waits.push(delay));

    let outcome = outcome
        .expect("global dictation paste was armed")
        .expect("paste succeeds");
    assert_eq!(outcome.restore, RestoreStatus::Restored);
    assert_eq!(paste.calls(), 1);
    assert_eq!(waits, vec![DEFAULT_RESTORE_DELAY]);
    assert_eq!(
        clipboard.log(),
        vec![
            "copy:hello from the tray".to_string(),
            "copy:previous clipboard".to_string()
        ]
    );
    assert_eq!(clipboard.current().as_deref(), Some("previous clipboard"));
    assert!(!controller.paste_and_restore_requested());
    assert!(!controller.auto_paste_is_pending());

    // The session is ready for the next shortcut press.
    assert_eq!(
        controller.handle_global_hotkey_toggle(),
        HotkeyIntent::StartLiveTake
    );
}

#[test]
fn empty_global_dictation_take_skips_paste_and_restore() {
    let (mut controller, _sink) = ready_controller(ready_settings(), true);
    let session = "take-1".to_string();
    assert_eq!(
        controller.handle_global_hotkey_toggle(),
        HotkeyIntent::StartLiveTake
    );
    assert_eq!(
        controller.handle_global_hotkey_toggle(),
        HotkeyIntent::StopAndPaste
    );
    controller.handle_stt_event(SttEvent::Stopped {
        session_id: session,
        full_text: String::new(),
    });
    assert!(controller.take_auto_paste_request());

    let mut clipboard = FakeClipboard::with_text("previous");
    let mut paste = FakePaste::default();
    let mut waits = Vec::new();
    let outcome = controller
        .paste_and_restore_finished_take(&mut clipboard, &mut paste, |delay| waits.push(delay));

    assert!(matches!(outcome, Some(Err(AppError::NothingRecorded))));
    assert_eq!(paste.calls(), 0);
    assert!(waits.is_empty());
    assert_eq!(clipboard.current().as_deref(), Some("previous"));
    assert!(clipboard.log().is_empty());
}

#[test]
fn hotkey_while_idle_requests_recovery_when_dictation_cannot_start() {
    // No API key.
    let mut no_key = ready_settings();
    no_key.api_keys.remove(&no_key.provider);
    let (mut controller, _) = ready_controller(no_key, true);
    assert_eq!(
        controller.handle_global_hotkey_toggle(),
        HotkeyIntent::OpenRecovery
    );
    assert_ne!(controller.session_state(), SessionState::Recording);

    // Backend unavailable.
    let (mut missing_backend, _) = ready_controller(ready_settings(), true);
    missing_backend.note_backend_failure(BackendFailure::Unavailable);
    assert_eq!(
        missing_backend.handle_global_hotkey_toggle(),
        HotkeyIntent::OpenRecovery
    );

    // No streaming default model.
    let mut no_streaming = ready_settings();
    no_streaming.model_streaming.clear();
    let (mut no_model, _) = ready_controller(no_streaming, true);
    assert_eq!(
        no_model.handle_global_hotkey_toggle(),
        HotkeyIntent::OpenRecovery
    );

    // No catalogue yet.
    let (mut no_catalogue, _) = ready_controller(ready_settings(), false);
    assert_eq!(
        no_catalogue.handle_global_hotkey_toggle(),
        HotkeyIntent::OpenRecovery
    );
}

#[test]
fn settings_tab_defaults_to_gateway_and_resets_when_the_dialog_closes() {
    let (mut controller, _) = ready_controller(ready_settings(), true);

    controller.open_settings_from_stored();
    assert_eq!(controller.settings_tab(), SettingsTab::Gateway);
    controller.set_settings_tab(SettingsTab::System);
    assert_eq!(controller.settings_tab(), SettingsTab::System);
    controller.close_dialog();
    assert_eq!(controller.settings_tab(), SettingsTab::Gateway);

    controller.open_settings_from_stored();
    assert_eq!(controller.settings_tab(), SettingsTab::Gateway);
}

#[test]
fn invalid_global_shortcut_blocks_save_and_names_the_problem() {
    let (mut controller, _) = ready_controller(ready_settings(), true);
    controller.open_settings_from_stored();
    controller.set_settings_tab(SettingsTab::System);

    controller.set_settings_global_shortcut("not a shortcut");
    assert!(!controller.settings_can_save());
    assert!(controller.settings_change().is_none());
    let note = controller
        .settings_hotkey_note()
        .expect("an invalid shortcut has an actionable note");
    assert!(note.contains("not a shortcut"), "{note}");

    controller.set_settings_global_shortcut("  Alt + Ctrl + B  ");
    assert!(controller.settings_can_save());
    assert_eq!(controller.settings_hotkey_note(), None);
    let change = controller
        .settings_change()
        .expect("a valid shortcut saves");
    assert_eq!(change.global_shortcut, "ctrl+alt+b");
    assert!(!change.start_in_tray);
}

#[test]
fn settings_change_round_trips_tray_and_shortcut_fields() {
    let (mut controller, _) = ready_controller(ready_settings(), true);
    controller.open_settings_from_stored();
    controller.set_settings_start_in_tray(true);
    assert!(controller.set_settings_tray_icon_theme(" Light "));
    assert!(!controller.set_settings_tray_icon_theme("midnight"));
    controller.set_settings_global_shortcut("super+shift+f9");

    let change = controller
        .settings_change()
        .expect("the stored defaults plus the new fields save");
    assert!(change.start_in_tray);
    assert_eq!(change.tray_icon_theme, "light");
    assert_eq!(change.global_shortcut, "shift+super+f9");
    assert_eq!(change.provider, DEFAULT_PROVIDER);
}

// ----- App fixture ------------------------------------------------------

struct MemoryStore {
    settings: Arc<Mutex<Settings>>,
    path: PathBuf,
}

impl MemoryStore {
    fn new(settings: Settings) -> Self {
        Self {
            settings: Arc::new(Mutex::new(settings)),
            path: PathBuf::from("/tmp/speechtt-tray-headless-settings.json"),
        }
    }

    fn handle(&self) -> Arc<Mutex<Settings>> {
        Arc::clone(&self.settings)
    }
}

impl SettingsStore for MemoryStore {
    fn load(&self) -> Result<Settings, SettingsError> {
        Ok(self.settings.lock().expect("settings lock").clone())
    }

    fn save(&self, settings: &Settings) -> Result<(), SettingsError> {
        *self.settings.lock().expect("settings lock") = settings.clone();
        Ok(())
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

struct SilentAudio;

impl AudioSource for SilentAudio {
    fn next_chunk(&mut self) -> Result<Option<PcmChunk>, AudioError> {
        Ok(None)
    }
}

struct NullSink;

impl SttSessionSink for NullSink {
    fn send(&mut self, _cmd: SttCommand) -> Result<(), BackendError> {
        Ok(())
    }
}

struct NoopOpener;

impl FileOpener for NoopOpener {
    fn open(&mut self, _path: &Path) -> Result<(), OutputError> {
        Ok(())
    }
}

struct CancelledPrompt;

impl SavePrompt for CancelledPrompt {
    fn pick_save_path(&mut self, _cx: &mut gpui_kit::App, _suggested: &str) -> Task<SaveAnswer> {
        Task::ready(SaveAnswer::Cancelled)
    }
}

/// A scripted tray backend for tests: records status changes and serves queued
/// actions without touching a desktop tray.
#[derive(Default)]
struct FakeTray {
    statuses: Vec<TrayStatus>,
    themes: Vec<TrayIconTheme>,
    actions: Vec<TrayAction>,
}

impl FakeTray {
    fn push_action(&mut self, action: TrayAction) {
        self.actions.push(action);
    }

    fn statuses(&self) -> &[TrayStatus] {
        &self.statuses
    }

    fn themes(&self) -> &[TrayIconTheme] {
        &self.themes
    }
}

impl TrayBackend for FakeTray {
    fn set_status(&mut self, status: TrayStatus) {
        self.statuses.push(status);
    }

    fn set_theme(&mut self, theme: TrayIconTheme) {
        self.themes.push(theme);
    }

    fn take_actions(&mut self) -> Vec<TrayAction> {
        std::mem::take(&mut self.actions)
    }
}

#[derive(Clone, Default)]
struct SharedTray {
    inner: Arc<Mutex<FakeTray>>,
}

impl SharedTray {
    fn push_action(&self, action: TrayAction) {
        self.inner.lock().expect("shared tray").push_action(action);
    }

    fn statuses(&self) -> Vec<TrayStatus> {
        self.inner.lock().expect("shared tray").statuses().to_vec()
    }

    fn themes(&self) -> Vec<TrayIconTheme> {
        self.inner.lock().expect("shared tray").themes().to_vec()
    }
}

impl TrayBackend for SharedTray {
    fn set_status(&mut self, status: TrayStatus) {
        self.inner.lock().expect("shared tray").set_status(status);
    }

    fn set_theme(&mut self, theme: TrayIconTheme) {
        self.inner.lock().expect("shared tray").set_theme(theme);
    }

    fn take_actions(&mut self) -> Vec<TrayAction> {
        self.inner.lock().expect("shared tray").take_actions()
    }
}

#[derive(Clone)]
struct FakeHotkey {
    state: Arc<Mutex<HotkeyState>>,
}

#[derive(Default)]
struct HotkeyState {
    registered: Vec<String>,
    fail: Option<HotkeyError>,
    fail_shortcut: Option<(String, HotkeyError)>,
    active: Option<String>,
    pressed: bool,
}

impl FakeHotkey {
    fn new() -> Self {
        Self::default()
    }

    fn fail_with(&self, error: HotkeyError) {
        self.state.lock().expect("hotkey state").fail = Some(error);
    }

    fn fail_shortcut(&self, shortcut: &str, error: HotkeyError) {
        self.state.lock().expect("hotkey state").fail_shortcut = Some((shortcut.to_owned(), error));
    }

    fn allow(&self) {
        let mut state = self.state.lock().expect("hotkey state");
        state.fail = None;
        state.fail_shortcut = None;
    }

    fn registered(&self) -> Vec<String> {
        self.state.lock().expect("hotkey state").registered.clone()
    }

    fn active(&self) -> Option<String> {
        self.state.lock().expect("hotkey state").active.clone()
    }

    fn press(&self) {
        self.state.lock().expect("hotkey state").pressed = true;
    }
}

impl Default for FakeHotkey {
    fn default() -> Self {
        Self {
            state: Arc::new(Mutex::new(HotkeyState::default())),
        }
    }
}

impl GlobalHotkeyBackend for FakeHotkey {
    fn register(&mut self, spec: &GlobalShortcutSpec) -> Result<(), HotkeyError> {
        let mut state = self.state.lock().expect("hotkey state");
        let canonical = spec.canonical();
        state.registered.push(canonical.clone());
        let rejected = state.fail.clone().or_else(|| {
            state
                .fail_shortcut
                .as_ref()
                .filter(|(shortcut, _)| shortcut == &canonical)
                .map(|(_, error)| error.clone())
        });
        if let Some(error) = rejected {
            state.active = None;
            return Err(error);
        }
        state.active = Some(canonical);
        Ok(())
    }

    fn unregister(&mut self) -> Result<(), HotkeyError> {
        self.state.lock().expect("hotkey state").active = None;
        Ok(())
    }

    fn try_recv(&self) -> Option<HotkeyEvent> {
        let mut state = self.state.lock().expect("hotkey state");
        if std::mem::take(&mut state.pressed) {
            Some(HotkeyEvent::Pressed)
        } else {
            None
        }
    }
}

type EventSender = speechtt_core::async_channel::Sender<Result<SttEvent, BackendError>>;

struct TrayFixture {
    window: gpui_kit::WindowHandle<gpui_kit::base::Root>,
    app: gpui_kit::Entity<SpeechTtApp>,
    clipboard: FakeClipboard,
    paste: FakePaste,
    hotkey: FakeHotkey,
    tray: SharedTray,
    events: EventSender,
    stored: Arc<Mutex<Settings>>,
}

impl TrayFixture {
    fn open(cx: &mut gpui_kit::TestAppContext, settings: Settings) -> Self {
        cx.update(common::init_kit);
        let (events_sender, events) = speechtt_core::async_channel::unbounded();
        let store = MemoryStore::new(settings);
        let stored = store.handle();
        let clipboard = FakeClipboard::with_text("previous clipboard");
        let paste = FakePaste::default();
        let hotkey = FakeHotkey::new();
        let tray = SharedTray::default();

        let services = AppServices {
            audio: Box::new(SilentAudio),
            analyzer: speechtt_core::fft::SpectrumAnalyzer::new(SAMPLE_RATE),
            sink: Box::new(NullSink),
            events,
            settings: Box::new(store),
            clipboard: Box::new(clipboard.clone()),
            paste: Box::new(paste.clone()),
            opener: Box::new(NoopOpener),
            save_prompt: Box::new(CancelledPrompt),
            clock: Box::new(SystemClock),
        };
        let (window, app) = common::open_window(cx, None, |window, cx| {
            window.set_window_title(speechtt_ui::app::APP_TITLE);
            let view = cx.new(|cx| SpeechTtApp::with_services(services, window, cx));
            view.update(cx, |app, cx| app.apply_capabilities(catalogue(), cx));
            view
        });
        cx.update(|cx| {
            app.update(cx, |app, cx| {
                app.set_tray_backend(Box::new(tray.clone()));
                app.set_hotkey_backend(Box::new(hotkey.clone()));
                app.activate_tray_mode(cx);
            });
        });
        Self {
            window,
            app,
            clipboard,
            paste,
            hotkey,
            tray,
            events: events_sender,
            stored,
        }
    }
}

// ----- App wiring, conflict handling and tray actions --------------------

#[gpui_kit::test]
fn failed_hotkey_registration_surfaces_a_conflict_note_in_settings(
    cx: &mut gpui_kit::TestAppContext,
) {
    let fixture = TrayFixture::open(cx, ready_settings());
    let failing = FakeHotkey::new();
    failing.fail_with(HotkeyError::AlreadyRegistered);

    cx.update(|cx| {
        fixture.app.update(cx, |app, cx| {
            assert_eq!(app.tray_status(), TrayStatus::Idle);
            assert!(app.settings_hotkey_note().is_none());
            app.set_hotkey_backend(Box::new(failing));
            app.activate_tray_mode(cx);
        });
    });

    let note = cx.update(|cx| fixture.app.read(cx).settings_hotkey_note());
    let note = note.expect("registration failure is surfaced");
    assert!(note.contains("Ctrl+Alt+Space"), "{note}");
    assert!(note.contains("already registered"), "{note}");
    assert_eq!(
        cx.update(|cx| fixture.app.read(cx).tray_status()),
        TrayStatus::Error
    );
    assert!(cx.update(|cx| fixture.app.read(cx).tray_active()));

    // Opening Settings seeds the shortcut field; the note must survive that
    // seed so the user actually sees the conflict.
    cx.update_window(fixture.window.into(), |_, window, cx| {
        fixture.app.update(cx, |app, cx| {
            app.open_settings(window, cx);
            app.set_settings_tab(SettingsTab::System, cx);
            assert!(app.settings_hotkey_note().is_some());
        });
        window.render_frame(cx);
        fixture
            .app
            .update(cx, |app, _| assert!(app.settings_hotkey_note().is_some()));
    })
    .unwrap();
}

#[gpui_kit::test]
fn saving_a_new_valid_shortcut_re_registers_it_and_conflict_keeps_settings_open(
    cx: &mut gpui_kit::TestAppContext,
) {
    let fixture = TrayFixture::open(cx, ready_settings());
    let hotkey = FakeHotkey::new();

    cx.update(|cx| {
        fixture.app.update(cx, |app, cx| {
            app.set_hotkey_backend(Box::new(hotkey.clone()));
            app.activate_tray_mode(cx);
        });
    });
    assert_eq!(
        hotkey.registered(),
        vec![DEFAULT_GLOBAL_SHORTCUT.to_string()]
    );
    assert_eq!(hotkey.active().as_deref(), Some(DEFAULT_GLOBAL_SHORTCUT));

    cx.update_window(fixture.window.into(), |_, window, cx| {
        fixture.app.update(cx, |app, cx| {
            app.open_settings(window, cx);
            app.set_settings_tab(SettingsTab::System, cx);
            app.set_settings_global_shortcut("super+shift+space", window, cx);
        });
        window.render_frame(cx);

        hotkey.fail_shortcut("shift+super+space", HotkeyError::AlreadyRegistered);
        fixture
            .app
            .update(cx, |app, cx| assert!(!app.save_settings(cx)));
        let app = fixture.app.read(cx);
        assert_eq!(
            app.active_dialog(),
            Some(Dialog::Settings),
            "a conflict keeps Settings open so the note is visible"
        );
        assert_eq!(app.settings_tab(), SettingsTab::System);
        let note = app.settings_hotkey_note().expect("conflict note");
        assert!(note.contains("Shift+Super+Space"), "{note}");
        assert_eq!(app.tray_status(), TrayStatus::Error);
        assert_eq!(
            app.settings_draft().global_shortcut,
            "super+shift+space",
            "the draft keeps the shortcut the user typed"
        );
        assert_eq!(
            fixture
                .stored
                .lock()
                .expect("stored settings")
                .global_shortcut,
            "",
            "a conflicting shortcut is not persisted"
        );
        assert_eq!(
            hotkey.active().as_deref(),
            Some(DEFAULT_GLOBAL_SHORTCUT),
            "the previous registration survives a failed replacement"
        );

        hotkey.allow();
        fixture
            .app
            .update(cx, |app, cx| assert!(app.save_settings(cx)));
        let app = fixture.app.read(cx);
        assert_eq!(app.active_dialog(), None);
        assert!(app.settings_hotkey_note().is_none());
        assert_eq!(app.tray_status(), TrayStatus::Idle);
    })
    .unwrap();

    assert_eq!(
        hotkey.registered().last().map(String::as_str),
        Some("shift+super+space")
    );
    assert_eq!(
        fixture
            .stored
            .lock()
            .expect("stored settings")
            .global_shortcut,
        "shift+super+space"
    );
}

#[gpui_kit::test]
fn saving_a_tray_icon_theme_pushes_it_to_the_tray_backend(cx: &mut gpui_kit::TestAppContext) {
    let fixture = TrayFixture::open(cx, ready_settings());
    assert_eq!(
        cx.update(|cx| fixture.app.read(cx).tray_icon_theme()),
        TrayIconTheme::Dark
    );
    assert_eq!(fixture.tray.themes(), vec![TrayIconTheme::Dark]);

    cx.update_window(fixture.window.into(), |_, window, cx| {
        fixture.app.update(cx, |app, cx| {
            app.open_settings(window, cx);
            app.set_settings_tab(SettingsTab::System, cx);
            assert!(app.set_settings_tray_icon_theme("light", cx));
            assert!(app.save_settings(cx));
            assert_eq!(app.tray_icon_theme(), TrayIconTheme::Light);
        });
    })
    .unwrap();

    assert_eq!(
        fixture
            .stored
            .lock()
            .expect("stored settings")
            .tray_icon_theme,
        "light"
    );
    assert_eq!(
        fixture.tray.themes().last(),
        Some(&TrayIconTheme::Light),
        "saving the theme updates the tray immediately"
    );
}

#[gpui_kit::test]
fn stored_light_theme_constructs_the_tray_in_light(cx: &mut gpui_kit::TestAppContext) {
    let mut settings = ready_settings();
    settings.tray_icon_theme = "light".to_string();
    let fixture = TrayFixture::open(cx, settings);

    assert_eq!(
        cx.update(|cx| fixture.app.read(cx).tray_icon_theme()),
        TrayIconTheme::Light
    );
    assert_eq!(fixture.tray.themes(), vec![TrayIconTheme::Light]);
}

#[gpui_kit::test]
fn tray_toggle_decision_switches_between_show_and_hide(cx: &mut gpui_kit::TestAppContext) {
    use speechtt_ui::tray::{WidgetToggle, toggle_for};

    assert_eq!(
        toggle_for(true),
        WidgetToggle::Hide,
        "an active widget window minimizes on a tray click"
    );
    assert_eq!(
        toggle_for(false),
        WidgetToggle::Show,
        "a hidden, minimized or unfocused widget window is shown on a tray click"
    );

    // The headless window reports inactive, so the same action runs the show
    // half of the toggle through the real dispatch path.
    let fixture = TrayFixture::open(cx, ready_settings());
    fixture.tray.push_action(TrayAction::ToggleWidget);
    cx.update_window(fixture.window.into(), |_, window, cx| {
        assert!(!window.is_window_active());
        fixture.app.update(cx, |app, cx| {
            app.pump_tray_and_hotkey(window, cx);
            assert_eq!(app.active_dialog(), None);
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn tray_help_action_opens_the_help_dialog(cx: &mut gpui_kit::TestAppContext) {
    let fixture = TrayFixture::open(cx, ready_settings());
    fixture.tray.push_action(TrayAction::OpenHelp);

    cx.update_window(fixture.window.into(), |_, window, cx| {
        fixture.app.update(cx, |app, cx| {
            app.pump_tray_and_hotkey(window, cx);
            assert_eq!(app.active_dialog(), Some(Dialog::Help));
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn tray_settings_action_opens_the_settings_dialog(cx: &mut gpui_kit::TestAppContext) {
    let fixture = TrayFixture::open(cx, ready_settings());
    fixture.tray.push_action(TrayAction::OpenSettings);

    cx.update_window(fixture.window.into(), |_, window, cx| {
        fixture.app.update(cx, |app, cx| {
            app.pump_tray_and_hotkey(window, cx);
            assert_eq!(app.active_dialog(), Some(Dialog::Settings));
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn tray_quit_action_requests_quit(cx: &mut gpui_kit::TestAppContext) {
    let fixture = TrayFixture::open(cx, ready_settings());
    assert!(!cx.update(|cx| fixture.app.read(cx).quit_requested()));
    cx.update_window(fixture.window.into(), |_, window, cx| {
        fixture.app.update(cx, |app, cx| {
            app.handle_tray_action(TrayAction::Quit, window, cx);
        });
    })
    .unwrap();
    assert!(
        cx.update(|cx| fixture.app.read(cx).quit_requested()),
        "the Quit tray action requests application quit"
    );
    assert!(fixture.tray.statuses().contains(&TrayStatus::Idle));
}

#[gpui_kit::test]
fn window_close_request_in_tray_mode_keeps_the_app_resident(cx: &mut gpui_kit::TestAppContext) {
    let fixture = TrayFixture::open(cx, ready_settings());
    assert!(
        !cx.update(|cx| fixture.app.read(cx).allows_window_close()),
        "tray mode refuses the window close so the process stays resident"
    );
    assert!(cx.update(|cx| fixture.app.read(cx).tray_active()));
}

#[gpui_kit::test]
fn saving_an_unrelated_field_with_a_preexisting_conflict_succeeds(
    cx: &mut gpui_kit::TestAppContext,
) {
    let fixture = TrayFixture::open(cx, ready_settings());
    let failing = FakeHotkey::new();
    failing.fail_with(HotkeyError::AlreadyRegistered);

    cx.update(|cx| {
        fixture.app.update(cx, |app, cx| {
            app.set_hotkey_backend(Box::new(failing.clone()));
            app.activate_tray_mode(cx);
        });
    });
    assert!(cx.update(|cx| fixture.app.read(cx).settings_hotkey_note().is_some()));
    assert_eq!(failing.registered().len(), 1);

    cx.update_window(fixture.window.into(), |_, window, cx| {
        fixture.app.update(cx, |app, cx| {
            app.open_settings(window, cx);
            app.set_settings_tab(SettingsTab::System, cx);
            app.set_settings_start_in_tray(true, cx);
        });
        window.render_frame(cx);
        fixture.app.update(cx, |app, cx| {
            assert!(
                app.settings_hotkey_note().is_some(),
                "the conflict note stays visible on the SYSTEM tab"
            );
            assert!(app.save_settings(cx));
            assert_eq!(app.active_dialog(), None);
            assert!(
                app.settings_hotkey_note().is_some(),
                "the conflict note remains for the next Settings open"
            );
        });
    })
    .unwrap();

    assert!(
        fixture
            .stored
            .lock()
            .expect("stored settings")
            .start_in_tray
    );
    assert_eq!(
        failing.registered().len(),
        1,
        "an unchanged shortcut is not re-registered when saving another field"
    );
}

#[gpui_kit::test]
fn hotkey_press_in_app_starts_and_stops_dictation_with_paste_and_restore(
    cx: &mut gpui_kit::TestAppContext,
) {
    let fixture = TrayFixture::open(cx, ready_settings());

    cx.update_window(fixture.window.into(), |_, window, cx| {
        fixture.hotkey.press();
        fixture.app.update(cx, |app, cx| {
            app.pump_tray_and_hotkey(window, cx);
            assert_eq!(app.session_state(), SessionState::Recording);
            assert_eq!(app.tray_status(), TrayStatus::Recording);
        });
    })
    .unwrap();

    cx.update_window(fixture.window.into(), |_, window, cx| {
        fixture.hotkey.press();
        fixture.app.update(cx, |app, cx| {
            app.pump_tray_and_hotkey(window, cx);
            assert_eq!(app.tray_status(), TrayStatus::Transcribing);
        });
    })
    .unwrap();

    fixture
        .events
        .send_blocking(Ok(SttEvent::Stopped {
            session_id: "take-1".to_string(),
            full_text: "dictated text".to_string(),
        }))
        .expect("event channel open");
    cx.run_until_parked();

    assert_eq!(fixture.paste.calls(), 1);
    assert_eq!(
        fixture.clipboard.current().as_deref(),
        Some("previous clipboard")
    );
    assert_eq!(
        cx.update(|cx| fixture.app.read(cx).tray_status()),
        TrayStatus::Idle
    );
    assert!(
        fixture
            .clipboard
            .log()
            .iter()
            .any(|entry| entry == "copy:dictated text")
    );
}

#[gpui_kit::test]
fn hotkey_press_without_configuration_opens_recovery_settings(cx: &mut gpui_kit::TestAppContext) {
    let mut settings = ready_settings();
    settings.api_keys.clear();
    let fixture = TrayFixture::open(cx, settings);

    cx.update_window(fixture.window.into(), |_, window, cx| {
        fixture.hotkey.press();
        fixture.app.update(cx, |app, cx| {
            app.pump_tray_and_hotkey(window, cx);
            assert_eq!(app.active_dialog(), Some(Dialog::Settings));
            assert_eq!(app.tray_status(), TrayStatus::Error);
        });
    })
    .unwrap();
}

/// Starts the built binary with `--tray` headless and a throwaway settings
/// root, waits for the tray-ready handshake, and fails if it exits before or
/// shortly after that line.
#[test]
fn tray_launch_emits_the_handshake_and_stays_alive() {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant, SystemTime};

    let unique = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let root = std::env::temp_dir().join(format!(
        "speechtt-tray-launch-{}-{unique}",
        std::process::id()
    ));
    let home = root.join("home");
    let config = root.join("config");
    std::fs::create_dir_all(&home).expect("create home");
    std::fs::create_dir_all(&config).expect("create config");

    let mut command = Command::new(env!("CARGO_BIN_EXE_speechtt-ui"));
    command
        .arg("--tray")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", &config)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .env_remove("XDG_RUNTIME_DIR");
    let mut child = command.spawn().expect("spawn tray-mode widget");
    let stderr = child.stderr.take().expect("stderr pipe");
    let captured: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let reader_capture = Arc::clone(&captured);
    let reader = thread::spawn(move || {
        for line in BufReader::new(stderr).lines() {
            let Ok(line) = line else { break };
            reader_capture.lock().expect("capture lock").push(line);
        }
    });

    let signal = speechtt_ui::diagnostics::tray_started_line();
    let deadline = Instant::now() + Duration::from_secs(20);
    let saw_signal = loop {
        if captured
            .lock()
            .expect("capture lock")
            .iter()
            .any(|line| line.contains(&signal))
        {
            break true;
        }
        if child.try_wait().expect("poll child").is_some() {
            break false;
        }
        if Instant::now() >= deadline {
            break false;
        }
        thread::sleep(Duration::from_millis(100));
    };

    // The process must stay alive in the tray after the handshake.
    let mut alive_after_settle = false;
    if saw_signal {
        let settle = Instant::now() + Duration::from_secs(2);
        while Instant::now() < settle {
            if child.try_wait().expect("poll child").is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        alive_after_settle = child.try_wait().expect("poll child").is_none();
    }

    let _ = child.kill();
    let _ = child.wait();
    let _ = reader.join();
    let _ = std::fs::remove_dir_all(&root);

    assert!(
        saw_signal,
        "tray launch never wrote `{signal}`; stderr: {:?}",
        captured.lock().expect("capture lock")
    );
    assert!(
        alive_after_settle,
        "tray launch exited instead of staying resident in the tray"
    );
}

mod common;
