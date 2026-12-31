//! Global keyboard shortcut parsing and OS registration seam.
//!
//! [`GlobalShortcutSpec`] is the canonical parser and formatter for a global
//! dictation shortcut string. [`GlobalHotkeyBackend`] is the registration seam
//! the controller and settings wiring talk to; [`SystemGlobalHotkey`] is the
//! production adapter backed by the `global-hotkey` crate and is the only type
//! here that touches the OS.
//!
//! # Who reads this
//!
//! No module in the workspace calls this module yet: it is the framework-free
//! seam that the UI's controller and settings flow are designed to drive
//! through [`GlobalHotkeyBackend`].

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

/// Non-conflicting default global dictation shortcut.
///
/// `Alt+Space` is deliberately not the default because XFCE, GNOME and Windows
/// reserve it for the active window menu.
pub const DEFAULT_GLOBAL_SHORTCUT: &str = "ctrl+alt+space";

const MOD_CTRL: u8 = 1;
const MOD_ALT: u8 = 2;
const MOD_SHIFT: u8 = 4;
const MOD_SUPER: u8 = 8;

/// Modifier bit, canonical lowercase token and display cap, in canonical
/// display order: `ctrl`, `alt`, `shift`, `super`.
const MODIFIER_SPECS: [(u8, &str, &str); 4] = [
    (MOD_CTRL, "ctrl", "Ctrl"),
    (MOD_ALT, "alt", "Alt"),
    (MOD_SHIFT, "shift", "Shift"),
    (MOD_SUPER, "super", "Super"),
];

const LETTER_TOKENS: [&str; 26] = [
    "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s",
    "t", "u", "v", "w", "x", "y", "z",
];

const LETTER_CAPS: [&str; 26] = [
    "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S",
    "T", "U", "V", "W", "X", "Y", "Z",
];

const DIGIT_TOKENS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
const DIGIT_CAPS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

const FUNCTION_TOKENS: [&str; 12] = [
    "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12",
];
const FUNCTION_CAPS: [&str; 12] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
];

const LETTER_CODES: [Code; 26] = [
    Code::KeyA,
    Code::KeyB,
    Code::KeyC,
    Code::KeyD,
    Code::KeyE,
    Code::KeyF,
    Code::KeyG,
    Code::KeyH,
    Code::KeyI,
    Code::KeyJ,
    Code::KeyK,
    Code::KeyL,
    Code::KeyM,
    Code::KeyN,
    Code::KeyO,
    Code::KeyP,
    Code::KeyQ,
    Code::KeyR,
    Code::KeyS,
    Code::KeyT,
    Code::KeyU,
    Code::KeyV,
    Code::KeyW,
    Code::KeyX,
    Code::KeyY,
    Code::KeyZ,
];

const DIGIT_CODES: [Code; 10] = [
    Code::Digit0,
    Code::Digit1,
    Code::Digit2,
    Code::Digit3,
    Code::Digit4,
    Code::Digit5,
    Code::Digit6,
    Code::Digit7,
    Code::Digit8,
    Code::Digit9,
];

const FUNCTION_CODES: [Code; 12] = [
    Code::F1,
    Code::F2,
    Code::F3,
    Code::F4,
    Code::F5,
    Code::F6,
    Code::F7,
    Code::F8,
    Code::F9,
    Code::F10,
    Code::F11,
    Code::F12,
];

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

/// A validated global keyboard shortcut.
///
/// Always stores modifiers in canonical display order (`ctrl`, `alt`, `shift`,
/// `super`) and a supported key token, so equal shortcuts serialize and compare
/// identically regardless of user input casing or modifier order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GlobalShortcutSpec {
    modifiers: u8,
    key: Key,
}

/// A supported shortcut key, stored as an index into the token, cap and
/// `Code` tables so all three stay in lockstep.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    Space,
    Enter,
    Letter(usize),
    Digit(usize),
    Function(usize),
}

impl Key {
    /// Parses one lowercase key token, returning `None` for anything outside
    /// the supported set.
    fn parse(token: &str) -> Option<Self> {
        match token {
            "space" => Some(Self::Space),
            "enter" => Some(Self::Enter),
            _ => {
                if let Some(index) = LETTER_TOKENS.iter().position(|entry| *entry == token) {
                    Some(Self::Letter(index))
                } else if let Some(index) = DIGIT_TOKENS.iter().position(|entry| *entry == token) {
                    Some(Self::Digit(index))
                } else {
                    FUNCTION_TOKENS
                        .iter()
                        .position(|entry| *entry == token)
                        .map(Self::Function)
                }
            }
        }
    }

    /// The canonical lowercase key token.
    fn token(self) -> &'static str {
        match self {
            Self::Space => "space",
            Self::Enter => "enter",
            Self::Letter(index) => LETTER_TOKENS[index],
            Self::Digit(index) => DIGIT_TOKENS[index],
            Self::Function(index) => FUNCTION_TOKENS[index],
        }
    }

    /// The display cap for the key.
    fn caps(self) -> &'static str {
        match self {
            Self::Space => "Space",
            Self::Enter => "Enter",
            Self::Letter(index) => LETTER_CAPS[index],
            Self::Digit(index) => DIGIT_CAPS[index],
            Self::Function(index) => FUNCTION_CAPS[index],
        }
    }

    /// The `global-hotkey` key code for the key.
    fn code(self) -> Code {
        match self {
            Self::Space => Code::Space,
            Self::Enter => Code::Enter,
            Self::Letter(index) => LETTER_CODES[index],
            Self::Digit(index) => DIGIT_CODES[index],
            Self::Function(index) => FUNCTION_CODES[index],
        }
    }
}

/// Maps a lowercase modifier token (including aliases) to its modifier bit.
fn parse_modifier(token: &str) -> Option<u8> {
    match token {
        "ctrl" | "control" => Some(MOD_CTRL),
        "alt" | "option" | "opt" => Some(MOD_ALT),
        "shift" => Some(MOD_SHIFT),
        "super" | "meta" | "cmd" | "win" => Some(MOD_SUPER),
        _ => None,
    }
}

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
    pub fn parse(raw: &str) -> Result<Self, HotkeyError> {
        if raw.trim().is_empty() {
            return Err(HotkeyError::InvalidShortcut(
                "shortcut is empty".to_string(),
            ));
        }

        let mut modifiers = 0u8;
        let mut key: Option<Key> = None;

        for part in raw.split('+') {
            let token = part.trim().to_ascii_lowercase();
            if token.is_empty() {
                return Err(HotkeyError::InvalidShortcut(format!(
                    "shortcut {raw:?} contains an empty token"
                )));
            }
            if let Some(modifier) = parse_modifier(&token) {
                modifiers |= modifier;
            } else if let Some(parsed_key) = Key::parse(&token) {
                if key.replace(parsed_key).is_some() {
                    return Err(HotkeyError::InvalidShortcut(format!(
                        "shortcut {raw:?} names more than one key"
                    )));
                }
            } else {
                return Err(HotkeyError::InvalidShortcut(format!(
                    "unknown token {token:?}"
                )));
            }
        }

        if modifiers == 0 {
            return Err(HotkeyError::InvalidShortcut(format!(
                "shortcut {raw:?} needs at least one modifier"
            )));
        }
        let key = key
            .ok_or_else(|| HotkeyError::InvalidShortcut(format!("shortcut {raw:?} needs a key")))?;

        Ok(Self { modifiers, key })
    }

    /// Canonical lowercase `+`-joined representation, e.g. `"ctrl+alt+space"`.
    #[must_use]
    pub fn canonical(&self) -> String {
        let mut parts = Vec::with_capacity(5);
        for (bit, token, _) in MODIFIER_SPECS {
            if self.modifiers & bit != 0 {
                parts.push(token);
            }
        }
        parts.push(self.key.token());
        parts.join("+")
    }

    /// Display caps in canonical order, e.g. `["Ctrl", "Alt", "Space"]`.
    #[must_use]
    pub fn display_caps(&self) -> Vec<&'static str> {
        let mut parts = Vec::with_capacity(5);
        for (bit, _, caps) in MODIFIER_SPECS {
            if self.modifiers & bit != 0 {
                parts.push(caps);
            }
        }
        parts.push(self.key.caps());
        parts
    }
}

impl Default for GlobalShortcutSpec {
    fn default() -> Self {
        Self::parse(DEFAULT_GLOBAL_SHORTCUT).expect("default shortcut is valid")
    }
}

/// Converts a parsed shortcut into the `global-hotkey` value registered with
/// the OS.
///
/// The public vocabulary's `super` family maps onto `Modifiers::META`, the
/// non-deprecated flag for the platform's Super/Command/Windows key.
fn to_hotkey(spec: &GlobalShortcutSpec) -> HotKey {
    let mut modifiers = Modifiers::empty();
    if spec.modifiers & MOD_CTRL != 0 {
        modifiers |= Modifiers::CONTROL;
    }
    if spec.modifiers & MOD_ALT != 0 {
        modifiers |= Modifiers::ALT;
    }
    if spec.modifiers & MOD_SHIFT != 0 {
        modifiers |= Modifiers::SHIFT;
    }
    if spec.modifiers & MOD_SUPER != 0 {
        modifiers |= Modifiers::META;
    }
    HotKey::new(Some(modifiers), spec.key.code())
}

/// Decides whether an event id/state pair is the press of the active shortcut.
///
/// Pure so event filtering is unit-tested without an OS event channel.
fn classify_event(id: u32, state: HotKeyState, active_id: u32) -> Option<HotkeyEvent> {
    if id != active_id {
        return None;
    }
    match state {
        HotKeyState::Pressed => Some(HotkeyEvent::Pressed),
        HotKeyState::Released => None,
    }
}

/// Maps a `global-hotkey` failure to the typed core error.
///
/// `AlreadyRegistered` keeps its dedicated variant so callers can tell a
/// conflict with another application from a general backend failure.
fn map_backend_error(error: global_hotkey::Error) -> HotkeyError {
    match error {
        global_hotkey::Error::AlreadyRegistered(_) => HotkeyError::AlreadyRegistered,
        global_hotkey::Error::FailedToRegister(message) => HotkeyError::Backend(message),
        other => HotkeyError::Backend(other.to_string()),
    }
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
///
/// Platform constraints inherited from `global-hotkey`: on macOS the manager
/// must be created on the main thread, and on Windows on the thread that owns
/// the Win32 event loop; on Linux it uses X11 and needs no GTK loop. A pure
/// Wayland session cannot capture global shortcuts through X11 grabs, so
/// `register` returns [`HotkeyError::Backend`] instead of panicking. While a
/// shortcut is active, `register` keeps the OS registration and tracked
/// `active` hotkey in agreement: a failed replacement leaves nothing tracked as
/// active, and a failed unregister keeps the previous shortcut tracked so a
/// retry can release it.
#[derive(Default)]
pub struct SystemGlobalHotkey {
    manager: Option<GlobalHotKeyManager>,
    active: Option<HotKey>,
}

impl GlobalHotkeyBackend for SystemGlobalHotkey {
    fn register(&mut self, spec: &GlobalShortcutSpec) -> Result<(), HotkeyError> {
        let hotkey = to_hotkey(spec);

        if self.manager.is_none() {
            self.manager = Some(GlobalHotKeyManager::new().map_err(map_backend_error)?);
        }
        let Some(manager) = self.manager.as_ref() else {
            return Err(HotkeyError::Backend(
                "global hotkey manager is unavailable".to_string(),
            ));
        };

        if let Some(active) = self.active {
            if active == hotkey {
                return Ok(());
            }
            manager.unregister(active).map_err(map_backend_error)?;
            self.active = None;
        }

        manager.register(hotkey).map_err(map_backend_error)?;
        self.active = Some(hotkey);
        Ok(())
    }

    fn unregister(&mut self) -> Result<(), HotkeyError> {
        if let (Some(manager), Some(active)) = (self.manager.as_ref(), self.active) {
            manager.unregister(active).map_err(map_backend_error)?;
            self.active = None;
        }
        Ok(())
    }

    fn try_recv(&self) -> Option<HotkeyEvent> {
        let active = self.active?;
        let receiver = GlobalHotKeyEvent::receiver();
        loop {
            let event = receiver.try_recv().ok()?;
            if let Some(hotkey_event) = classify_event(event.id, event.state, active.id()) {
                return Some(hotkey_event);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn parse(raw: &str) -> GlobalShortcutSpec {
        GlobalShortcutSpec::parse(raw).expect("shortcut should parse")
    }

    #[test]
    fn default_shortcut_round_trips() {
        let spec = parse(DEFAULT_GLOBAL_SHORTCUT);
        assert_eq!(spec.canonical(), DEFAULT_GLOBAL_SHORTCUT);
        assert_eq!(spec.display_caps(), vec!["Ctrl", "Alt", "Space"]);
        assert_eq!(GlobalShortcutSpec::default(), spec);
    }

    #[test]
    fn order_and_case_are_normalized() {
        let spec = parse("Shift + CTRL + space");
        assert_eq!(spec.canonical(), "ctrl+shift+space");
        assert_eq!(spec.display_caps(), vec!["Ctrl", "Shift", "Space"]);
    }

    #[test]
    fn modifier_aliases_map_to_canonical_modifiers() {
        assert_eq!(parse("control+space").canonical(), "ctrl+space");
        assert_eq!(parse("option+space").canonical(), "alt+space");
        assert_eq!(parse("opt+space").canonical(), "alt+space");
        assert_eq!(parse("super+space").canonical(), "super+space");
        assert_eq!(parse("meta+space").canonical(), "super+space");
        assert_eq!(parse("cmd+space").canonical(), "super+space");
        assert_eq!(parse("win+space").canonical(), "super+space");
        assert_eq!(parse("meta+space").display_caps(), vec!["Super", "Space"]);
    }

    #[test]
    fn repeated_modifiers_are_deduplicated() {
        assert_eq!(parse("ctrl+ctrl+space").canonical(), "ctrl+space");
        assert_eq!(
            parse("ctrl+control+alt+option+space").canonical(),
            "ctrl+alt+space"
        );
    }

    #[test]
    fn supported_keys_parse() {
        assert_eq!(parse("ctrl+enter").canonical(), "ctrl+enter");
        assert_eq!(parse("ctrl+enter").display_caps(), vec!["Ctrl", "Enter"]);
        for letter in 'a'..='z' {
            let raw = format!("ctrl+{letter}");
            let spec = parse(&raw);
            assert_eq!(spec.canonical(), raw);
            let cap = letter.to_ascii_uppercase().to_string();
            assert_eq!(spec.display_caps(), vec!["Ctrl", cap.as_str()]);
        }
        for digit in '0'..='9' {
            let raw = format!("ctrl+{digit}");
            let spec = parse(&raw);
            assert_eq!(spec.canonical(), raw);
            let cap = digit.to_string();
            assert_eq!(spec.display_caps(), vec!["Ctrl", cap.as_str()]);
        }
        for number in 1..=12 {
            let raw = format!("super+f{number}");
            let spec = parse(&raw);
            assert_eq!(spec.canonical(), raw);
            let cap = format!("F{number}");
            assert_eq!(spec.display_caps(), vec!["Super", cap.as_str()]);
        }
    }

    #[test]
    fn invalid_shortcuts_are_rejected() {
        for raw in [
            "",
            "   ",
            "space",
            "enter",
            "a",
            "ctrl+alt",
            "ctrl",
            "ctrl+a+b",
            "ctrl++space",
            "ctrl+",
            "ctrl+hyper+space",
            "ctrl+f13",
            "ctrl+aa",
            "+space",
        ] {
            let result = GlobalShortcutSpec::parse(raw);
            assert!(
                matches!(result, Err(HotkeyError::InvalidShortcut(_))),
                "{raw:?} should be rejected, got {result:?}"
            );
        }
    }

    #[test]
    fn equal_shortcuts_compare_and_hash_identically() {
        let first = parse("shift+ctrl+space");
        let second = parse("control + SHIFT + Space");
        assert_eq!(first, second);
        let set: HashSet<_> = [first, second].into_iter().collect();
        assert_eq!(set.len(), 1);
    }

    #[test]
    fn spec_maps_to_global_hotkey_across_modifiers_and_keys() {
        let space = to_hotkey(&parse("ctrl+alt+space"));
        assert_eq!(space.mods, Modifiers::CONTROL | Modifiers::ALT);
        assert_eq!(space.key, Code::Space);

        let super_f9 = to_hotkey(&parse("super+shift+f9"));
        assert_eq!(super_f9.mods, Modifiers::META | Modifiers::SHIFT);
        assert_eq!(super_f9.key, Code::F9);

        let enter = to_hotkey(&parse("ctrl+enter"));
        assert_eq!(enter.mods, Modifiers::CONTROL);
        assert_eq!(enter.key, Code::Enter);

        assert_eq!(to_hotkey(&parse("ctrl+a")).key, Code::KeyA);
        assert_eq!(to_hotkey(&parse("ctrl+z")).key, Code::KeyZ);
        assert_eq!(to_hotkey(&parse("ctrl+0")).key, Code::Digit0);
        assert_eq!(to_hotkey(&parse("ctrl+9")).key, Code::Digit9);
        assert_eq!(to_hotkey(&parse("ctrl+f1")).key, Code::F1);
        assert_eq!(to_hotkey(&parse("ctrl+f12")).key, Code::F12);
    }

    #[test]
    fn event_classification_filters_state_and_id() {
        assert_eq!(
            classify_event(7, HotKeyState::Pressed, 7),
            Some(HotkeyEvent::Pressed)
        );
        assert_eq!(classify_event(7, HotKeyState::Released, 7), None);
        assert_eq!(classify_event(8, HotKeyState::Pressed, 7), None);
        assert_eq!(classify_event(8, HotKeyState::Released, 7), None);
    }

    #[test]
    fn constructing_default_does_not_connect_and_unregister_is_idempotent() {
        fn assert_send<T: Send>() {}
        assert_send::<SystemGlobalHotkey>();

        let mut backend = SystemGlobalHotkey::default();
        assert_eq!(backend.unregister(), Ok(()));
        assert_eq!(backend.unregister(), Ok(()));
        assert!(backend.try_recv().is_none());
    }
}
