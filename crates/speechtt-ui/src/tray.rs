//! System-tray status icon and action vocabulary.
//!
//! [`TrayStatus`] is the daemon's visible state, [`TrayAction`] the intents a
//! user can trigger from the tray, and [`TrayBackend`] the seam the app polls.
//! [`SystemTray`] wraps the `tray-icon` crate on the production path and is
//! constructed by `app::SpeechTtApp::new_with_mode` when a tray launch is
//! selected by `lib.rs::run`; headless tests implement [`TrayBackend`] with a
//! fake and never touch a desktop tray. A left click toggles the widget window
//! and the context menu offers Help, Settings and Quit. The icon is drawn for a
//! [`TrayIconTheme`]: an off-white microphone for dark panels or a dark
//! microphone for light panels. The silhouette is cropped tight to the
//! microphone so it fills the tray canvas.
//!
//! `app::SpeechTtApp` drives status and theme updates, the tray-action pump and
//! the global-dictation flow through [`TrayBackend`].

use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

pub use speechtt_core::settings::TrayIconTheme;

use crate::tokens::color;

/// Side length, in pixels, of the RGBA tray icon.
const ICON_SIZE: u32 = 32;

/// Centre of the microphone's tight square crop in `packaging/icon.svg`
/// viewBox units, a small margin around the glyph's `x 80..=176`, `y 52..=192`
/// bounding box.
const CROP_CENTER_X: f32 = 128.0;
const CROP_CENTER_Y: f32 = 122.0;
/// Side length of that square crop; the 140-unit-tall glyph fills ~90% of it.
const CROP_SIDE: f32 = 156.0;

/// Menu event ids for the three context-menu entries.
const MENU_HELP: &str = "help";
const MENU_SETTINGS: &str = "settings";
const MENU_QUIT: &str = "quit";

/// What the tray icon claims about the daemon.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TrayStatus {
    /// Waiting for the next dictation shortcut.
    #[default]
    Idle,
    /// A live take is recording.
    Recording,
    /// Recording stopped and the final transcript is pending or pasting.
    Transcribing,
    /// The last action failed or needs the user's attention.
    Error,
}

/// An intent triggered from the tray icon or its context menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    /// Left click on the tray icon: hide the widget window when it is
    /// presented, or show and focus it when it is hidden or minimized.
    ToggleWidget,
    /// Open the Help dialog.
    OpenHelp,
    /// Open the Settings dialog.
    OpenSettings,
    /// Quit the process.
    Quit,
}

/// What a tray left-click does to the widget window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WidgetToggle {
    /// Show and focus the widget window.
    Show,
    /// Minimize the widget window so it leaves the screen.
    Hide,
}

/// Which half of the toggle a tray left-click applies for the widget window's
/// focus state.
///
/// Called by `app::SpeechTtApp::handle_tray_action` for [`TrayAction::ToggleWidget`]
/// with `Window::is_window_active()`: a focused widget is minimized and any
/// other state — hidden, minimized or behind another window — is shown and
/// focused. `is_window_active` is the platform query a headless window reports
/// deterministically, so the decision stays testable without a display.
#[must_use]
pub fn toggle_for(active: bool) -> WidgetToggle {
    if active {
        WidgetToggle::Hide
    } else {
        WidgetToggle::Show
    }
}

/// Injectable system-tray seam.
///
/// Production wraps `tray-icon` in [`SystemTray`]; headless tests record the
/// status changes and return scripted actions without a desktop tray.
pub trait TrayBackend {
    /// Reflect `status` in the icon and tooltip.
    fn set_status(&mut self, status: TrayStatus);

    /// Re-render the icon for `theme` (dark panels or light panels).
    fn set_theme(&mut self, theme: TrayIconTheme);

    /// Drain the actions requested since the previous call.
    fn take_actions(&mut self) -> Vec<TrayAction>;
}

/// Pure tray icon pixels for `status` and `theme`, as RGBA8 rows of
/// `size * size` pixels.
///
/// Returns exactly `size * size * 4` bytes and nothing for `size == 0`. The
/// pixels rasterise SpeechTT's microphone silhouette (capsule head, U-shaped
/// cradle, stem and base, matching `packaging/icon.svg`) through a square crop
/// centred on the glyph so it fills the canvas, with 4x4-supersampled alpha
/// coverage on a transparent background. The idle silhouette is tinted
/// from [`crate::tokens::color`]: off-white (`TEXT`) for dark panels and black
/// ink (`ON_COLOR`) for light panels. Active states keep the same tint on both
/// themes: brand orange recording, bright accent transcribing, and danger red
/// for errors. Distinct statuses produce distinct pixel data and the function
/// is deterministic.
#[must_use]
pub fn icon_rgba(status: TrayStatus, theme: TrayIconTheme, size: u32) -> Vec<u8> {
    let rgb = match status {
        TrayStatus::Idle => match theme {
            TrayIconTheme::Dark => color::TEXT,
            TrayIconTheme::Light => color::ON_COLOR,
        },
        TrayStatus::Recording => color::BRAND_PRIMARY,
        TrayStatus::Transcribing => color::BRAND_ACCENT,
        TrayStatus::Error => color::DANGER,
    };
    let r = ((rgb >> 16) & 0xff) as u8;
    let g = ((rgb >> 8) & 0xff) as u8;
    let b = (rgb & 0xff) as u8;

    let mut rgba = Vec::with_capacity((size as usize) * (size as usize) * 4);
    if size == 0 {
        return rgba;
    }
    const SUBSAMPLES: u32 = 4;
    for y in 0..size {
        for x in 0..size {
            let mut hits = 0u32;
            for sy in 0..SUBSAMPLES {
                for sx in 0..SUBSAMPLES {
                    let local_x = (x as f32 + (sx as f32 + 0.5) / SUBSAMPLES as f32) / size as f32;
                    let local_y = (y as f32 + (sy as f32 + 0.5) / SUBSAMPLES as f32) / size as f32;
                    let px = CROP_CENTER_X + (local_x - 0.5) * CROP_SIDE;
                    let py = CROP_CENTER_Y + (local_y - 0.5) * CROP_SIDE;
                    if microphone_distance(px, py) < 0.0 {
                        hits += 1;
                    }
                }
            }
            let alpha =
                ((hits * 255 + (SUBSAMPLES * SUBSAMPLES) / 2) / (SUBSAMPLES * SUBSAMPLES)) as u8;
            if alpha == 0 {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                rgba.extend_from_slice(&[r, g, b, alpha]);
            }
        }
    }
    rgba
}

/// Signed distance, in `packaging/icon.svg` viewBox units (256x256), from `(x, y)`
/// to the microphone silhouette; negative inside.
fn microphone_distance(x: f32, y: f32) -> f32 {
    // Capsule head: rect x=106 y=52 w=44 h=86 rx=22.
    let head = rounded_box_distance(x, y, 128.0, 95.0, 22.0, 43.0, 22.0);
    // Cradle: M86 104 v8 a42 42 0 0 0 84 0 v-8, stroke width 12, round caps.
    let cradle_radius = 42.0;
    let cradle_half_stroke = 6.0;
    let left_cap = segment_distance(x, y, 86.0, 104.0, 86.0, 112.0) - cradle_half_stroke;
    let right_cap = segment_distance(x, y, 170.0, 104.0, 170.0, 112.0) - cradle_half_stroke;
    let arc = if y >= 112.0 {
        let dx = x - 128.0;
        let dy = y - 112.0;
        ((dx * dx + dy * dy).sqrt() - cradle_radius).abs() - cradle_half_stroke
    } else {
        f32::INFINITY
    };
    // Stem: rect x=120 y=154 w=16 h=28 rx=4.
    let stem = rounded_box_distance(x, y, 128.0, 168.0, 8.0, 14.0, 4.0);
    // Base: rect x=102 y=180 w=52 h=12 rx=6.
    let base = rounded_box_distance(x, y, 128.0, 186.0, 26.0, 6.0, 6.0);
    head.min(left_cap)
        .min(right_cap)
        .min(arc)
        .min(stem)
        .min(base)
}

/// Signed distance to an axis-aligned rounded box centred at `(cx, cy)` with
/// half-extents `(hx, hy)` and corner radius `radius`.
fn rounded_box_distance(x: f32, y: f32, cx: f32, cy: f32, hx: f32, hy: f32, radius: f32) -> f32 {
    let qx = (x - cx).abs() - (hx - radius);
    let qy = (y - cy).abs() - (hy - radius);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - radius
}

/// Signed distance to the line segment from `(ax, ay)` to `(bx, by)`.
fn segment_distance(x: f32, y: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = x - ax;
    let pay = y - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let denom = bax * bax + bay * bay;
    let h = if denom == 0.0 {
        0.0
    } else {
        ((pax * bax + pay * bay) / denom).clamp(0.0, 1.0)
    };
    let dx = pax - bax * h;
    let dy = pay - bay * h;
    (dx * dx + dy * dy).sqrt()
}

/// Tooltip text for `status`.
///
/// Carries only the fixed status vocabulary: never transcript text, provider
/// names or API keys.
#[must_use]
pub fn tray_tooltip(status: TrayStatus) -> &'static str {
    match status {
        TrayStatus::Idle => "SpeechTT — idle",
        TrayStatus::Recording => "SpeechTT — recording",
        TrayStatus::Transcribing => "SpeechTT — transcribing",
        TrayStatus::Error => "SpeechTT — attention needed",
    }
}

/// Production tray icon backed by `tray-icon`.
pub struct SystemTray {
    icon: TrayIcon,
    status: TrayStatus,
    theme: TrayIconTheme,
}

impl SystemTray {
    /// Builds the tray icon with its Help / Settings / Quit menu, rendered for
    /// `theme`. A left click on the icon toggles the widget window.
    ///
    /// Returns the platform error as a string so the caller can log a redacted
    /// warning and keep running without a tray icon.
    ///
    /// # Errors
    ///
    /// Returns an error when the icon pixels are rejected, the menu cannot be
    /// built, or the platform tray refuses the icon (for example no D-Bus
    /// StatusNotifier host on the session).
    pub fn new(status: TrayStatus, theme: TrayIconTheme) -> Result<Self, String> {
        let icon = Icon::from_rgba(icon_rgba(status, theme, ICON_SIZE), ICON_SIZE, ICON_SIZE)
            .map_err(|error| error.to_string())?;
        let help = MenuItem::with_id(MENU_HELP, "Help", true, None);
        let settings = MenuItem::with_id(MENU_SETTINGS, "Settings", true, None);
        let quit = MenuItem::with_id(MENU_QUIT, "Quit", true, None);
        let menu =
            Menu::with_items(&[&help, &settings, &quit]).map_err(|error| error.to_string())?;
        let icon = TrayIconBuilder::new()
            .with_icon(icon)
            .with_title(tray_tooltip(status))
            .with_tooltip(tray_tooltip(status))
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .map_err(|error| error.to_string())?;
        Ok(Self {
            icon,
            status,
            theme,
        })
    }

    /// Re-renders the icon for the current status and theme.
    fn apply_status(&mut self, status: TrayStatus) {
        self.status = status;
        if let Ok(icon) = Icon::from_rgba(
            icon_rgba(status, self.theme, ICON_SIZE),
            ICON_SIZE,
            ICON_SIZE,
        ) {
            let _ = self.icon.set_icon(Some(icon));
        }
        self.icon.set_title(Some(tray_tooltip(status)));
        let _ = self.icon.set_tooltip(Some(tray_tooltip(status)));
    }

    /// The currently displayed status.
    #[must_use]
    pub fn status(&self) -> TrayStatus {
        self.status
    }

    /// The theme the icon is currently rendered for.
    #[must_use]
    pub fn theme(&self) -> TrayIconTheme {
        self.theme
    }
}

impl TrayBackend for SystemTray {
    fn set_status(&mut self, status: TrayStatus) {
        if self.status != status {
            self.apply_status(status);
        }
    }

    fn set_theme(&mut self, theme: TrayIconTheme) {
        if self.theme != theme {
            self.theme = theme;
            self.apply_status(self.status);
        }
    }

    fn take_actions(&mut self) -> Vec<TrayAction> {
        let mut actions = Vec::new();

        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                actions.push(TrayAction::ToggleWidget);
            }
        }

        while let Ok(event) = MenuEvent::receiver().try_recv() {
            match event.id().as_ref() {
                MENU_HELP => actions.push(TrayAction::OpenHelp),
                MENU_SETTINGS => actions.push(TrayAction::OpenSettings),
                MENU_QUIT => actions.push(TrayAction::Quit),
                _ => {}
            }
        }

        actions
    }
}

#[cfg(test)]
mod tests {
    use super::{TrayIconTheme, TrayStatus, icon_rgba, tray_tooltip};

    #[test]
    fn icon_bytes_cover_the_requested_square() {
        for size in [1, 8, 32] {
            let bytes = icon_rgba(TrayStatus::Idle, TrayIconTheme::Dark, size);
            assert_eq!(bytes.len(), (size * size * 4) as usize);
            if size >= 8 {
                let pixels = bytes.as_chunks::<4>().0;
                // The glyph floats on a transparent background: the corners are empty.
                assert_eq!(pixels[0][3], 0);
                assert_eq!(pixels[pixels.len() - 1][3], 0);
                assert!(pixels.iter().any(|pixel| pixel[3] > 0));
                if size >= 32 {
                    assert!(
                        pixels.iter().any(|pixel| pixel[3] == 255),
                        "the microphone has solid pixels at size {size}"
                    );
                }
            }
        }
        assert!(icon_rgba(TrayStatus::Idle, TrayIconTheme::Dark, 0).is_empty());
        assert!(icon_rgba(TrayStatus::Idle, TrayIconTheme::Light, 0).is_empty());
    }

    #[test]
    fn icon_pixels_are_deterministic_and_distinct_per_status() {
        let idle = icon_rgba(TrayStatus::Idle, TrayIconTheme::Dark, 16);
        assert_eq!(idle, icon_rgba(TrayStatus::Idle, TrayIconTheme::Dark, 16));

        let statuses = [
            TrayStatus::Idle,
            TrayStatus::Recording,
            TrayStatus::Transcribing,
            TrayStatus::Error,
        ];
        for (index, first) in statuses.iter().enumerate() {
            for second in &statuses[index + 1..] {
                assert_ne!(
                    icon_rgba(*first, TrayIconTheme::Dark, 16),
                    icon_rgba(*second, TrayIconTheme::Dark, 16),
                    "{first:?} and {second:?} must be distinguishable"
                );
            }
        }
    }

    #[test]
    fn the_idle_icon_differs_between_themes_but_active_states_do_not() {
        let dark = icon_rgba(TrayStatus::Idle, TrayIconTheme::Dark, 16);
        let light = icon_rgba(TrayStatus::Idle, TrayIconTheme::Light, 16);
        assert_ne!(dark, light, "idle must read on dark and light panels");

        for status in [
            TrayStatus::Recording,
            TrayStatus::Transcribing,
            TrayStatus::Error,
        ] {
            assert_eq!(
                icon_rgba(status, TrayIconTheme::Dark, 16),
                icon_rgba(status, TrayIconTheme::Light, 16),
                "{status:?} keeps its active tint on both themes"
            );
        }
    }

    #[test]
    fn tooltips_carry_only_the_fixed_status_vocabulary() {
        for status in [
            TrayStatus::Idle,
            TrayStatus::Recording,
            TrayStatus::Transcribing,
            TrayStatus::Error,
        ] {
            let tooltip = tray_tooltip(status);
            assert!(tooltip.starts_with("SpeechTT"));
            assert!(!tooltip.contains("sk-"));
            assert_eq!(tooltip.lines().count(), 1);
        }
        assert_ne!(
            tray_tooltip(TrayStatus::Idle),
            tray_tooltip(TrayStatus::Recording)
        );
    }
}
