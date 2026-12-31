# T0047 — Remove brittle UI-detail and wording assertions from UI tests

- **Track**: Rust UI (test suite hygiene)
- **Wave**: 1 (independent)
- **Depends on**: nothing (wait for T0046 if touching shared test files)
- **Blocks**: nothing
- **Owner**: coding sub-agent, supervised by CTO
- **Started**: 2026-12-31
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

- [x] T47.1 — Relax exact copy assertions in `error_ux.rs`, `session_flow.rs`, `dialogs.rs`, and `end_to_end.rs`
- [x] T47.2 — Remove `btn-undo-clean` absence check and soften geometry/tone/curve assertions in `widget.rs`
- [x] T47.3 — Relax filename and helper-message assertions in `design_system.rs` and `launch.rs`
- [x] T47.4 — Verify gates: `cargo fmt -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`

## Acceptance Criteria

- No test in `crates/speechtt-ui/tests/` asserts exact UI copy sentences,
  element absence via `debug_bounds`, hardcoded pointer offsets, or specific
  view/dialog filenames in meta-gates.
- All quality gates pass with zero warnings (`cargo fmt -- --check`,
  `cargo clippy --all-targets -- -D warnings`, `cargo test`).
- Test coverage of state transitions, security/redaction, persistence, shortcuts,
  and launch remains unchanged.

## Implementation Notes (added during work)

### Decisions

- T47.1: Replaced exact copy equality with invariant checks as specified:
  dynamic error messages assert the cause substring, a 160-char budget, and no
  doubled trailing period; `UnsupportedFileType` asserts non-empty/budget only;
  `CleanupFailed` asserts the typed variant, non-empty message, and no transcript
  leak; the language menu asserts the empty Auto id and a non-empty label; the
  stored-key label asserts it contains the `vck…89` mask and never the raw key;
  the empty-catalogue note asserts `is_some()` plus non-empty; every
  `output_status()` assertion now checks `.is_some()` instead of exact micro-copy.
- T47.2: Removed the `debug_bounds("btn-undo-clean").is_none()` assertion. The
  mode-card press test derives its pointer point dynamically from the first
  card-corner candidate (inset by 8 px) that lies inside the card and outside
  the button, keeping the ripple start, concentricity, and survival assertions.
  Toggle tests keep state/`is_animating()`/`ToggleState` invariants and disabled
  never-animates behaviour, without pinning `RoundTone` variants. Curve tests
  keep monotonic growth/fade, `[0, 1]` bounds, and clamping while dropping the
  `half_alpha == 0.5` and `TOGGLE_PULSE_PERIOD >= 800ms` literals.
- T47.2 (relocation): Moved the three `ScreenFooter` builder tests into a
  `#[cfg(test)] mod tests` in `crates/speechtt-ui/src/components/screen_footer.rs`
  with their behaviour-focused assertions unchanged; no production code changed.
- T47.3: The spacing meta-gate now asserts that both `views/` and `dialogs/`
  contribute at least one `.rs` file rather than pinning exact filenames. The
  launch helper test now asserts that clean-exit and crash diagnostics are
  non-empty, include the `when` context, and differ from each other, without
  pinning exact wording.
- No contract deviations. All §4 protected coverage (controller state machine,
  error mapping, secret/path redaction, shortcuts, startup/launch, theme
  contract) remains intact, and `theme_contract.rs`, `shortcuts.rs`,
  `startup.rs`, `tickets/planned/T0032-language-reach-honesty.md`, and
  production code outside the permitted unit-test relocation were untouched.

### Gate results

- `cargo fmt -- --check` — passed (no output, exit 0).
- `cargo clippy --all-targets -- -D warnings` — passed (`Finished dev profile`).
- `cargo test` — passed: all suites green with 0 failed / 0 ignored
  (`speechtt-core` 275, `speechtt-ui` 175, design_system 4, dialogs 25,
  end_to_end 37, error_ux 14, launch 5, session_flow 96, shortcuts 22,
  startup 7, theme_contract 4, tray_mode 22, widget 32, plus bridge/bun/
  session/transcript/worker suites).

### Review

- Independent reviewer sub-agent verdict: **APPROVE** (no blockers).
- Non-blocking polish notes recorded for optional follow-up: deriving the
  press-point inset from card size instead of a fixed 8 px literal; asserting
  the two cleanup-flip `output_status()` values differ; extracting a shared
  strip-invariant helper in `error_ux.rs`; echoing the `when` argument as a
  local constant in `launch.rs`.

### Review

- Independent reviewer sub-agent verdict: **APPROVE** (no blockers).
- Non-blocking polish notes recorded for optional follow-up: deriving the
  press-point inset from card size instead of a fixed 8 px literal; asserting
  the two cleanup-flip `output_status()` values differ; extracting a shared
  strip-invariant helper in `error_ux.rs`; echoing the `when` argument as a
  local constant in `launch.rs`.
