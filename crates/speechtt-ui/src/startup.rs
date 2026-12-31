//! The widget's startup seam: everything the application installs before its
//! first frame, in one callable place.
//!
//! `lib.rs::run` builds the gpui-kit application and hands its closure to the
//! framework, so nothing can call that closure body from a test. This module is
//! the part that can be called: [`init_app`] installs the framework, keymap and
//! theme, and [`window_options`] assembles the window contract.
//!
//! - `lib.rs::run` calls [`init_app`], [`window_options`], [`should_start_in_tray`]
//!   and [`quit_mode_for`]; it only wires.
//! - `app.rs::request_dialog_window` wraps its dialog options in
//!   [`with_window_identity`], so the widget window and every dialog window
//!   declare the same [`APP_ID`] and [`application_icon`].
//! - Every UI integration test that opens the widget calls [`init_app`] through
//!   `tests/common::init_kit`, so the tests install the same startup the binary
//!   does instead of a hand-maintained copy of it. `tests/theme_contract.rs`
//!   installs the framework and theme directly, because it isolates the token
//!   mapping.
//! - `tests/startup.rs` runs [`init_app`] headlessly and pins
//!   [`window_options`]' behaviour, and it reads `lib.rs` to keep startup steps
//!   out of the wiring shell.
//!
//! The launch-mode helpers are pure: [`LaunchOptions::from_args`] inspects only
//! the arguments it is given, [`should_start_in_tray`] combines that flag with
//! the caller-loaded `start_in_tray` setting, and [`quit_mode_for`] maps the
//! mode to the GPUI quit behaviour. No function here reads the filesystem or
//! the environment; the persisted settings are loaded by the caller, which
//! keeps [`window_options`] and the launch-mode helpers pure functions of their
//! arguments and the tests hermetic.

use std::sync::{Arc, OnceLock};

use gpui_kit::{App, Bounds, Pixels, QuitMode, WindowBounds, WindowOptions};
use image::RgbaImage;
use speechtt_core::settings::WindowLayout;

/// The X11 WM class and Wayland app id every SpeechTT window declares.
///
/// Matches the AppImage desktop entry's `StartupWMClass`, so a taskbar groups
/// the widget and its dialogs under the SpeechTT icon.
pub const APP_ID: &str = "speechtt";

/// The window icon embedded in the binary at build time.
const APP_ICON_PNG: &[u8] = include_bytes!("../../../packaging/speechtt.png");

/// The application icon shared by the widget and dialog windows.
///
/// Decoded once from the embedded PNG; needs no display server, so tests call
/// it headlessly like [`window_options`] does.
#[must_use]
pub fn application_icon() -> Arc<RgbaImage> {
    static ICON: OnceLock<Arc<RgbaImage>> = OnceLock::new();
    Arc::clone(ICON.get_or_init(|| {
        let decoded = image::load_from_memory(APP_ICON_PNG)
            .expect("packaging/speechtt.png is a valid PNG embedded at build time");
        Arc::new(decoded.to_rgba8())
    }))
}

/// Applies the window identity shared by the widget and its dialog windows.
///
/// Sets `app_id` to [`APP_ID`] and `icon` to [`application_icon`] on `options`,
/// so every window the application opens reports the same desktop identity.
#[must_use]
pub fn with_window_identity(mut options: WindowOptions) -> WindowOptions {
    options.app_id = Some(APP_ID.to_owned());
    options.icon = Some(application_icon());
    options
}

/// Installs everything the widget needs before its first frame.
///
/// In order: the gpui-kit framework (`gpui_kit::init` — component state, icons
/// and theme keys, and the component key bindings the rest of the keymap is
/// layered over), then the application keymap
/// ([`crate::shortcuts::bind_app_keys`]), then the SpeechTT theme
/// ([`crate::theme::apply`]). The order matters: the keymap and the theme both
/// address state that `gpui_kit::init` registers.
///
/// Every registration the application performs belongs here. A step added at a
/// call site instead is parsed for the first time on the user's machine.
pub fn init_app(cx: &mut App) {
    gpui_kit::init(cx);
    crate::shortcuts::bind_app_keys(cx);
    crate::theme::apply(cx);
}

/// Launch options parsed from the process arguments.
///
/// Only the flags that change how the process starts are kept; unrelated
/// arguments are ignored so a desktop launcher's extra argv entries cannot
/// break startup.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LaunchOptions {
    /// `--tray` or `--daemon` was passed on the command line.
    pub tray_mode: bool,
}

impl LaunchOptions {
    /// Parses the launch flags from `args` (including `argv[0]`).
    ///
    /// Recognises `--tray` and `--daemon`; ignores every other entry.
    #[must_use]
    pub fn from_args<I, S>(args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let tray_mode = args
            .into_iter()
            .any(|arg| matches!(arg.as_ref(), "--tray" | "--daemon"));
        Self { tray_mode }
    }
}

/// Whether this launch starts resident in the system tray.
///
/// True when the CLI flag asked for tray mode or the persisted
/// `start_in_tray` setting is enabled.
#[must_use]
pub const fn should_start_in_tray(options: LaunchOptions, start_in_tray_setting: bool) -> bool {
    options.tray_mode || start_in_tray_setting
}

/// The application quit mode for a launch.
///
/// Tray mode keeps the process alive when its last window closes; a normal
/// launch quits with its window.
#[must_use]
pub const fn quit_mode_for(tray_active: bool) -> QuitMode {
    if tray_active {
        QuitMode::Explicit
    } else {
        QuitMode::LastWindowClosed
    }
}

/// The window contract the widget opens with.
///
/// `layout` is the persisted geometry the caller loaded (or `None`), and
/// `displays` the visible display rectangles the caller read, used to pull an
/// off-screen window back into view. Passing `&[]` keeps the persisted size but
/// skips the display clamp, which is what a headless test wants.
///
/// Pure: the same arguments always yield the same options, and nothing is read
/// from disk or from the environment.
#[must_use]
pub fn window_options(layout: Option<WindowLayout>, displays: &[Bounds<Pixels>]) -> WindowOptions {
    with_window_identity(WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(crate::restored_window_bounds(
            layout, displays,
        ))),
        window_min_size: Some(crate::minimum_window_size()),
        ..WindowOptions::default()
    })
}

#[cfg(test)]
mod tests {
    use super::{LaunchOptions, quit_mode_for, should_start_in_tray};
    use gpui_kit::QuitMode;

    #[test]
    fn launch_flags_recognise_tray_and_daemon_and_ignore_other_args() {
        assert!(!LaunchOptions::from_args(["speechtt-ui"]).tray_mode);
        assert!(LaunchOptions::from_args(["speechtt-ui", "--tray"]).tray_mode);
        assert!(LaunchOptions::from_args(["speechtt-ui", "--daemon"]).tray_mode);
        assert!(
            LaunchOptions::from_args(["speechtt-ui", "--verbose", "--daemon", "path"]).tray_mode
        );
        assert!(!LaunchOptions::from_args(["speechtt-ui", "--trayish"]).tray_mode);
    }

    #[test]
    fn tray_mode_is_either_the_flag_or_the_persisted_setting() {
        let none = LaunchOptions::default();
        let flag = LaunchOptions { tray_mode: true };
        assert!(!should_start_in_tray(none, false));
        assert!(should_start_in_tray(none, true));
        assert!(should_start_in_tray(flag, false));
        assert!(should_start_in_tray(flag, true));
    }

    #[test]
    fn tray_launches_keep_running_without_a_window() {
        assert_eq!(quit_mode_for(true), QuitMode::Explicit);
        assert_eq!(quit_mode_for(false), QuitMode::LastWindowClosed);
    }
}
