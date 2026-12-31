# T0047 — Remove brittle UI-detail and wording assertions from UI tests

- **Track**: Rust UI (test suite hygiene)
- **Wave**: 1 (independent)
- **Depends on**: nothing (wait for T0046 if touching shared test files)
- **Blocks**: nothing
- **References**:
  - `AGENTS.md` §6 (Don't write UI composition or UI-detail tests)
  - `AGENTS.md` §5 (quality gates)

## Context & Goal

An audit of `crates/speechtt-ui/tests/` confirmed that most tests properly cover
controller rules, state transitions, shortcuts, and wiring. However, a small set
of tests still pin **volatile UI details**: exact user-facing wording (error
sentences, hints, option labels, status strings), element absence via
`debug_bounds`, hardcoded geometry/pointer offsets, visual tones, animation
curves, and hardcoded source paths inside meta-gates.

These assertions break whenever copy is refined, translated, or elements are
moved without indicating any functional regression.

Done means: every UI-detail assertion listed in the Contract is either removed
or relaxed to assert the underlying invariant (typed variant, redaction, length
budget, state transition, or behavioural outcome), while keeping every real
behavioural, security, and contract gate intact.

## Scope Boundary

Allowed to modify:

- `crates/speechtt-ui/tests/error_ux.rs`
- `crates/speechtt-ui/tests/session_flow.rs`
- `crates/speechtt-ui/tests/dialogs.rs`
- `crates/speechtt-ui/tests/end_to_end.rs`
- `crates/speechtt-ui/tests/widget.rs`
- `crates/speechtt-ui/tests/design_system.rs`
- `crates/speechtt-ui/tests/launch.rs`
- `tickets/README.md` and this ticket

Out of scope — do **not** touch:

- Production code under `crates/speechtt-ui/src/**` or `crates/speechtt-core/**`
  (unless a component unit test is cleanly moved as noted below, without
  changing behaviour)
- `crates/speechtt-ui/tests/theme_contract.rs` (deliberate CSS↔Rust token
  contract)
- `crates/speechtt-ui/tests/shortcuts.rs` (already behaviour-focused)
- `crates/speechtt-ui/tests/startup.rs`

## Contract

### 1. Relax exact UI copy / wording assertions

Replace exact sentence equality with invariant checks (typed variant, non-empty,
length budget, contains dynamic detail, no secret/path leak):

- `error_ux.rs` — `dynamic_messages_name_the_cause_and_stay_within_the_strip_budget`:
  assert `contains("provider down")`, `contains("bad line")`,
  `contains("permission denied")`, no doubled trailing period (`!ends_with("..")`),
  and length `<= 160` instead of exact English sentences.
- `error_ux.rs` — `an_unsupported_file_type_logs_one_line_without_the_path`:
  remove the exact assertion on `"That is not an audio or video file."` (keep
  non-empty / redaction / diagnostic format checks).
- `session_flow.rs` — `a_failed_cleanup_keeps_the_transcript_and_reports_a_typed_error`:
  assert `matches!(app_error(), Some(AppError::CleanupFailed))`, non-empty message,
  and `!message.contains("dict")` instead of exact sentence equality.
- `session_flow.rs` — `the_capabilities_event_installs_the_cleanup_catalogue_and_languages`:
  assert `options[0].id.is_empty()` and `!options[0].label.is_empty()` instead of
  `options[0].label == "Auto (detect)"`.
- `dialogs.rs` — `stored_key_mask_is_surfaced_without_revealing_the_key` and
  `end_to_end.rs` — `a_stored_key_shows_only_its_mask_and_reveal_stays_disabled`:
  assert that `settings_stored_key_label()` contains the mask (`"vck…89"`) and
  never contains the raw key, instead of exact `"Stored key: vck…89"`.
- `dialogs.rs` — `an_empty_catalogue_says_it_reported_no_providers`:
  assert `settings_backend_note().is_some()` (and non-empty) instead of exact
  sentence equality.
- `session_flow.rs` / `end_to_end.rs` — `output_status()` checks:
  assert `output_status().is_some()` (or changed state) rather than exact micro-copy
  strings (`"Saved"`, `"Copied"`, `"Opened"`, `"Cleaned"`, `"Original restored"`).

### 2. Remove element-absence and fragile geometry/visual assertions

- `widget.rs` — `the_clean_button_repairs_and_then_flips_between_both_texts`:
  remove `assert!(visual.debug_bounds("btn-undo-clean").is_none(), ...)`. Keep
  all state/command/clipboard assertions.
- `widget.rs` — `pressing_a_mode_card_starts_a_wave_centred_on_it_that_outlives_the_screen_change`:
  avoid the hardcoded offset `card.center() - point(60.0, 40.0)`; derive a safe
  corner point inside `card` and outside `button` dynamically (or focus the test
  purely on ripple start, concentricity with `button.center()`, and survival
  across navigation without asserting painted `ripple-ring` bounds width).
- `widget.rs` — `the_toggle_off_state_is_still_and_dark` and
  `the_toggle_on_state_pulses_in_the_brand_tone`:
  stop pinning exact `RoundTone` variants (`Secondary`/`Primary`) if only the
  active/animating state invariant matters (`is_animating()` and `ToggleState`).
- `widget.rs` — `ripple_frames_expand_and_fade_monotonically` and
  `the_record_wave_starts_at_the_button_and_fades_out`:
  drop brittle numeric literals (`half_alpha == 0.5`, `TOGGLE_PULSE_PERIOD >= 800ms`)
  and keep only structural invariants (monotonic expansion/fade, bounded in
  `[0, 1]`, clamping for out-of-range inputs).
- `widget.rs` — `ScreenFooter` builder tests (`a_fresh_screen_footer_is_empty`,
  `back_fills_the_leading_zone`, `each_builder_fills_only_its_own_zone`):
  leave out of the integration suite or relocate as unit tests alongside
  `components/screen_footer.rs` if desired.

### 3. Relax meta-gate file paths and helper message assertions

- `design_system.rs` — `the_spacing_gate_checks_the_dialogs_too`:
  assert that both `views/` and `dialogs/` contribute at least one `.rs` file
  instead of pinning exact filenames (`"dialogs/settings.rs"`,
  `"views/session_setup.rs"`).
- `launch.rs` — `an_exit_inside_the_window_fails_the_launch`:
  assert the behavioural distinction (clean exit vs crash produce distinct
  diagnostics) or remove exact wording checks on the private `exited(...)` helper.

### 4. Keep intact (do NOT remove)

- Controller state-machine and error-mapping invariants (`session_flow.rs`,
  `error_ux.rs`).
- Secret/key redaction and byte-for-byte preservation (`dialogs.rs`,
  `end_to_end.rs`, `error_ux.rs`).
- Keyboard shortcut dispatch tests (`shortcuts.rs`).
- Startup seam and headless binary launch gates (`startup.rs`, `launch.rs`).
- Intentional design-token mirror (`theme_contract.rs`).

## TDD Tasks

- [ ] T47.1 — Relax exact copy assertions in `error_ux.rs`, `session_flow.rs`, `dialogs.rs`, and `end_to_end.rs`
- [ ] T47.2 — Remove `btn-undo-clean` absence check and soften geometry/tone/curve assertions in `widget.rs`
- [ ] T47.3 — Relax filename and helper-message assertions in `design_system.rs` and `launch.rs`
- [ ] T47.4 — Verify gates: `cargo fmt -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`

## Acceptance Criteria

- No test in `crates/speechtt-ui/tests/` asserts exact UI copy sentences,
  element absence via `debug_bounds`, hardcoded pointer offsets, or specific
  view/dialog filenames in meta-gates.
- All quality gates pass with zero warnings (`cargo fmt -- --check`,
  `cargo clippy --all-targets -- -D warnings`, `cargo test`).
- Test coverage of state transitions, security/redaction, persistence, shortcuts,
  and launch remains unchanged.

## Implementation Notes (added during work)

_(to be filled during implementation)_
