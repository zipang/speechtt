//! System-tray icon theme dropdown for the Settings dialog.
//!
//! Rendered by `dialogs::settings` inside its **System Tray Icon** row.
//! `dialogs::window` owns one [`TrayIconSelect`] state through
//! [`crate::components::SettingsSelectFields`] and refreshes it from a
//! [`crate::components::SettingsSnapshot`], so no view builds a select.
//!
//! Implements `DESIGN.md` § "Settings panel": two entries, **Dark** (value
//! `dark`, off-white microphone for dark panels) and **Light** (value `light`,
//! dark microphone for light panels). The menu is not searchable: a row is one
//! word.

use gpui_kit::component::Sizable as _;
use gpui_kit::component::select::{SearchableVec, Select, SelectItem, SelectState};
use gpui_kit::{App, ElementId, Entity, IntoElement, RenderOnce, SharedString, Window, rems};

use crate::components::model_select::offered_value;
use crate::controller::SelectOption;

/// One system-tray icon theme row in the picker. `Value` is the canonical
/// theme value (`dark` or `light`).
#[derive(Debug, Clone)]
pub struct TrayIconItem {
    pub id: SharedString,
    pub label: SharedString,
}

impl SelectItem for TrayIconItem {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.id
    }

    fn matches(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        query.is_empty()
            || self.id.to_lowercase().contains(&query)
            || self.label.to_lowercase().contains(&query)
    }
}

impl From<&SelectOption> for TrayIconItem {
    fn from(option: &SelectOption) -> Self {
        Self {
            id: option.id.as_str().into(),
            label: option.label.as_str().into(),
        }
    }
}

/// System-tray icon theme dropdown for the Settings dialog.
///
/// Non-searchable: the list has two single-word entries. Defaults to the
/// `Dark` placeholder and an enabled trigger; the selected value is always
/// supplied by the Settings snapshot.
#[derive(IntoElement)]
pub struct TrayIconSelect {
    id: ElementId,
    state: Entity<SelectState<SearchableVec<TrayIconItem>>>,
    placeholder: SharedString,
    disabled: bool,
}

impl TrayIconSelect {
    pub fn new(
        id: impl Into<ElementId>,
        state: &Entity<SelectState<SearchableVec<TrayIconItem>>>,
    ) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            placeholder: "Dark".into(),
            disabled: false,
        }
    }

    #[must_use]
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for TrayIconSelect {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        Select::new(&self.state)
            .id(self.id)
            .small()
            .accessibility_label("System tray icon")
            .placeholder(self.placeholder)
            .disabled(self.disabled)
            .menu_width(rems(14.0))
    }
}

/// Replaces a tray-icon menu's items and selection.
///
/// A selection the menu no longer offers is cleared rather than left dangling,
/// so a refresh cannot show a value that is not in the list.
pub(crate) fn apply_tray_icon_themes(
    state: &Entity<SelectState<SearchableVec<TrayIconItem>>>,
    options: &[SelectOption],
    selected: &Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let items: Vec<TrayIconItem> = options.iter().map(TrayIconItem::from).collect();
    let value = offered_value(selected, options);
    state.update(cx, |state, cx| {
        state.set_items(SearchableVec::new(items), window, cx);
        match &value {
            Some(value) => state.set_selected_value(value, window, cx),
            None => state.set_selected_index(None, window, cx),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, label: &str) -> TrayIconItem {
        TrayIconItem {
            id: id.into(),
            label: label.into(),
        }
    }

    #[test]
    fn a_tray_icon_row_commits_its_theme_value() {
        assert_eq!(item("dark", "Dark").value().as_ref(), "dark");
        assert_eq!(item("light", "Light").value().as_ref(), "light");
    }

    #[test]
    fn a_tray_icon_row_shows_its_label_and_matches_case_insensitively() {
        let light = item("light", "Light");
        assert_eq!(light.title().as_ref(), "Light");
        assert!(light.matches("LIGHT"));
        assert!(light.matches("light"));
        assert!(!light.matches("dark"));
    }

    #[test]
    fn a_tray_icon_option_converts_to_its_row() {
        let option = SelectOption {
            id: "dark".to_string(),
            label: "Dark".to_string(),
            mode: None,
        };

        let row = TrayIconItem::from(&option);

        assert_eq!(row.value().as_ref(), "dark");
        assert_eq!(row.title().as_ref(), "Dark");
    }
}
