//! Settings dialog, per `mockups/dialogs/settings.png`.
//!
//! Two tabs share the dialog: **AI GATEWAY** and **SYSTEM**, switched through
//! the same underline `TabBar` pattern as the Help dialog.
//!
//! The AI GATEWAY rows read top to bottom: the API key, the two take defaults,
//! **Cleanup Model** and **Dictation Language**. **Transcription Service** sits
//! between the key and the take defaults only while the catalogue offers more
//! than one provider; with a single provider the controller pins it and the row
//! would only restate the decision. Each dropdown is a component owned by
//! `dialogs::window`; this file only composes the rows and passes the current
//! values. The runtime override (`bun_executable`) stays in the settings model
//! but has no row here.
//!
//! The SYSTEM tab holds **Start in system tray** (a controlled gpui-kit
//! `Switch`), **System Tray Icon** (a non-searchable `TrayIconSelect`) and
//! **Global shortcut** (an `Input` with placeholder `ctrl+alt+space`), with the
//! hotkey conflict or validation note below them as an `InfoNote`. The provider
//! row's placeholder and the failure note come from
//! the controller, so an unavailable backend states its cause instead of
//! implying that a catalogue is still loading.
//!
//! All rows use [`SettingRow::dense`] and are passed to the shell as one
//! gap-free child, so each divider has equal space above and below. The API key
//! is [`SettingRow::stacked`], because the masked field needs the full row
//! width. The notes stay separate children of the shell and keep its gap.
//!
//! The footer carries [`BuildStatus`]: the version and the gateway state, the
//! same line the Help dialog draws. No row reports a connection of its own.
//!
//! The dialog edits a draft (see `controller::SettingsDraft`); saving stages a
//! `SettingsChange` through `SpeechTtApp::apply_settings_change`, which writes
//! it to the Rust settings store.
//!
//! Rendered by `dialogs::window`, which dispatches it as
//! `settings::render` for the `Dialog::Settings` window.

use gpui_kit::base::v_flex;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Entity, IntoElement};

use crate::components::{
    ActionButton, AppFooter, BuildStatus, InfoNote, Label, LanguageSelect, ModelSelect,
    ProviderSelect, SettingRow, TrayIconSelect,
};

use crate::controller::SettingsTab;
use crate::dialogs::{DialogShell, DialogWindow};

pub(crate) fn render(dialog: &DialogWindow, cx: &mut Context<DialogWindow>) -> AnyElement {
    let (
        tab,
        has_provider,
        catalogue_loaded,
        connection,
        valid,
        key_env,
        unavailable,
        revealed,
        api_key_input,
        global_shortcut_input,
        start_in_tray,
        hotkey_note,
        backend_note,
        provider_placeholder,
        reveal_enabled,
        stored_key_label,
        stored_key_hint,
        has_cleanup_models,
        resolved_cleanup_model,
        offers_provider_choice,
    ) = {
        let app = dialog.app().read(cx);
        let controller = app.controller();
        let has_provider = app.settings_draft().provider.is_some();
        let catalogue_loaded = controller.catalogue_loaded();
        let unavailable = controller.settings_provider_unavailable();
        (
            app.settings_tab(),
            has_provider,
            catalogue_loaded,
            app.gateway_state(),
            controller.settings_can_save(),
            controller
                .settings_api_key_env()
                .map(std::string::ToString::to_string)
                .unwrap_or_else(|| "The credential your provider reads".to_owned()),
            unavailable,
            app.settings_key_revealed(),
            app.settings_api_key_input().clone(),
            app.settings_global_shortcut_input().clone(),
            app.settings_draft().start_in_tray,
            controller.settings_hotkey_note(),
            controller.settings_backend_note(),
            controller.settings_provider_placeholder(),
            app.settings_key_reveal_enabled(),
            app.settings_stored_key_label(),
            app.settings_stored_key_hint(),
            !controller.cleanup_models().is_empty(),
            controller
                .default_cleanup_model()
                .map(std::string::ToString::to_string),
            controller.settings_offers_provider_choice(),
        )
    };

    let mono = cx.theme().mono_font_family.clone();
    let tabs = TabBar::new("settings-tabs")
        .underline()
        .selected_index(tab.index())
        .on_click(cx.listener(|this, index: &usize, _window, cx| {
            this.select_settings_tab(SettingsTab::from_index(*index), cx);
        }))
        .child(Tab::from("AI GATEWAY").font_family(mono.clone()))
        .child(Tab::from("SYSTEM").font_family(mono));

    let footer = AppFooter::new()
        .leading(BuildStatus::new(connection))
        .action(
            ActionButton::secondary("btn-settings-cancel", "Cancel")
                .on_click(cx.listener(|this, _event, window, cx| this.close(window, cx))),
        )
        .action(
            ActionButton::primary("btn-settings-save", "Save changes")
                .disabled(!valid)
                .on_click(cx.listener(|this, _event, window, cx| this.save(window, cx))),
        );

    let content = match tab {
        SettingsTab::Gateway => gateway_body(
            cx,
            GatewayView {
                has_provider,
                catalogue_loaded,
                key_env,
                unavailable,
                revealed,
                api_key_input,
                provider_placeholder,
                reveal_enabled,
                stored_key_label,
                stored_key_hint,
                has_cleanup_models,
                resolved_cleanup_model,
                offers_provider_choice,
                backend_note,
                dialog,
            },
        ),
        SettingsTab::System => system_body(
            cx,
            SystemView {
                start_in_tray,
                global_shortcut_input,
                hotkey_note,
                dialog,
            },
        ),
    };

    DialogShell::new()
        .body(tabs)
        .body(content)
        .footer(footer)
        .into_any_element()
}

/// What the AI GATEWAY tab needs to draw its rows.
struct GatewayView<'a> {
    has_provider: bool,
    catalogue_loaded: bool,
    key_env: String,
    unavailable: bool,
    revealed: bool,
    api_key_input: Entity<InputState>,
    provider_placeholder: &'static str,
    reveal_enabled: bool,
    stored_key_label: Option<String>,
    stored_key_hint: Option<&'static str>,
    has_cleanup_models: bool,
    resolved_cleanup_model: Option<String>,
    offers_provider_choice: bool,
    backend_note: Option<String>,
    dialog: &'a DialogWindow,
}

/// What the SYSTEM tab needs to draw its rows.
struct SystemView<'a> {
    start_in_tray: bool,
    global_shortcut_input: Entity<InputState>,
    hotkey_note: Option<String>,
    dialog: &'a DialogWindow,
}

fn gateway_body(cx: &mut Context<DialogWindow>, view: GatewayView<'_>) -> AnyElement {
    let GatewayView {
        has_provider,
        catalogue_loaded,
        key_env,
        unavailable,
        revealed,
        api_key_input,
        provider_placeholder,
        reveal_enabled,
        stored_key_label,
        stored_key_hint,
        has_cleanup_models,
        resolved_cleanup_model,
        offers_provider_choice,
        backend_note,
        dialog,
    } = view;

    let provider_select =
        ProviderSelect::new("field-settings-provider", dialog.selects().provider())
            .placeholder(provider_placeholder)
            .disabled(!catalogue_loaded);
    let model_placeholder = if has_provider {
        "Choose model"
    } else {
        "Choose provider first"
    };
    // A pinned provider makes `has_provider` true before any catalogue arrives,
    // and a menu with no models must not open: the catalogue is what fills it.
    let model_menus_disabled = !has_provider || !catalogue_loaded;
    let streaming_select =
        ModelSelect::new("field-settings-streaming", dialog.selects().streaming())
            .placeholder(model_placeholder)
            .disabled(model_menus_disabled);
    let batch_select = ModelSelect::new("field-settings-batch", dialog.selects().batch())
        .placeholder(model_placeholder)
        .disabled(model_menus_disabled);

    let streaming_control = streaming_select.into_any_element();
    let batch_control = batch_select.into_any_element();

    let language_select =
        LanguageSelect::new("field-settings-language", dialog.selects().language());

    // A worker that discovered no language model leaves the row without a
    // menu: the resolved default id is shown instead, so the setting still
    // reads as configured.
    let cleanup_control = if has_cleanup_models {
        // The trigger names the model that would actually be used, so the row
        // reads as configured on an install that never chose one. The stored
        // value stays empty in that case: the worker keeps owning its default.
        let placeholder = resolved_cleanup_model.map_or_else(
            || "Use DEFAULT_LANGUAGE_MODEL".to_owned(),
            |model| format!("Use {model} (default)"),
        );
        ModelSelect::new("field-settings-cleanup", dialog.selects().cleanup())
            .placeholder(placeholder)
            .into_any_element()
    } else {
        Label::new(resolved_cleanup_model.unwrap_or_else(|| "Not configured".to_owned()))
            .mono()
            .into_any_element()
    };

    let mut reveal = Button::new("btn-settings-reveal")
        .ghost()
        .small()
        .label(if revealed && reveal_enabled {
            "Hide"
        } else {
            "Reveal"
        })
        .on_click(cx.listener(|this, _event, window, cx| this.toggle_key_reveal(window, cx)));
    if !reveal_enabled {
        reveal = reveal.disabled(true);
    }

    let mut api_key_control = v_flex().w_full().gap_1().child(
        Input::new(&api_key_input)
            .id("field-settings-api-key")
            .w_full()
            .suffix(reveal),
    );

    if let Some(stored_key) = stored_key_label {
        let mut stored = v_flex().gap_1().child(Label::new(stored_key).mono());
        if let Some(hint) = stored_key_hint {
            stored = stored.child(Label::new(hint).muted());
        }
        api_key_control = api_key_control.child(stored);
    }

    let api_key_row = SettingRow::new("API key", key_env)
        .prominent()
        .dense()
        .stacked()
        .mono_description()
        .control(api_key_control);

    let mut rows: Vec<AnyElement> = vec![api_key_row.into_any_element()];

    if offers_provider_choice {
        rows.push(
            SettingRow::new("Transcription Service", "The default backend API provider")
                .prominent()
                .dense()
                .control(provider_select)
                .into_any_element(),
        );
    }

    rows.push(
        SettingRow::new("Default Streaming Model", "Used for live dictation")
            .prominent()
            .dense()
            .control(streaming_control)
            .into_any_element(),
    );
    rows.push(
        SettingRow::new("Default Batch Model", "Used for audio and video files")
            .prominent()
            .dense()
            .control(batch_control)
            .into_any_element(),
    );
    rows.push(
        SettingRow::new(
            "Cleanup Model",
            "Repairs typos and broken sentences after transcription",
        )
        .prominent()
        .dense()
        .control(cleanup_control)
        .into_any_element(),
    );
    rows.push(
        SettingRow::new(
            "Dictation Language",
            "The language you speak; improves cleanup accuracy",
        )
        .prominent()
        .dense()
        .control(language_select)
        .into_any_element(),
    );

    let mut body = v_flex()
        .w_full()
        .gap_2()
        .child(v_flex().w_full().children(rows));

    // The note explains why this provider cannot be used yet, so it is drawn
    // only while the worker reports the provider as unavailable: with the
    // provider connected there is nothing left to explain.
    if unavailable {
        body = body.child(
            InfoNote::new("This provider is not connected. Add an API key to enable it.")
                .id("note-settings-provider"),
        );
    }

    // A backend that never started cannot deliver a catalogue, so the note
    // names the cause instead of leaving the provider row loading forever.
    if let Some(note) = backend_note {
        body = body.child(InfoNote::new(note).id("note-settings-backend"));
    }

    body.into_any_element()
}

fn system_body(cx: &mut Context<DialogWindow>, view: SystemView<'_>) -> AnyElement {
    let SystemView {
        start_in_tray,
        global_shortcut_input,
        hotkey_note,
        dialog,
    } = view;

    let tray_switch = Switch::new("field-settings-start-in-tray")
        .checked(start_in_tray)
        .on_change(cx.listener(|this, checked: &bool, _window, cx| {
            this.set_start_in_tray(*checked, cx);
        }));

    let tray_icon_select =
        TrayIconSelect::new("field-settings-tray-icon", dialog.selects().tray_icon());

    let shortcut_input = Input::new(&global_shortcut_input)
        .id("field-settings-global-shortcut")
        .w_full();

    let rows = v_flex()
        .w_full()
        .child(
            SettingRow::new(
                "Start in system tray",
                "Keep SpeechTT in the tray and dictate from any application",
            )
            .dense()
            .control(tray_switch),
        )
        .child(
            SettingRow::new(
                "System Tray Icon",
                "The icon that reads best on your system panel",
            )
            .dense()
            .control(tray_icon_select),
        )
        .child(
            SettingRow::new(
                "Global shortcut",
                "System-wide shortcut to start and stop dictation. Leave empty for Ctrl+Alt+Space",
            )
            .dense()
            .control(shortcut_input),
        );

    let mut body = v_flex().w_full().gap_2().child(rows);
    if let Some(note) = hotkey_note {
        body = body.child(InfoNote::new(note).id("note-settings-hotkey"));
    }
    body.into_any_element()
}
