//! Menu system logic and navigation state machine.

use crate::config;
use crate::state::PROBE_REQUEST;
use crate::types::{CoilMaterial, DeviceConfig, DeviceState, MenuItem, UiState, UserEvent};
use embassy_time::Instant;

/// Checks if firing is physically and logically allowed based on the current state.
pub fn can_fire(state: &DeviceState) -> bool {
    state.fault.is_none()
        && state.r_cold_ohm > 0.01
        && state.ui != UiState::Locked // Locked UI blocks all firing.
        && state.ui != UiState::NewCoilDetected // Require explicit user confirmation.
        && state.ui != UiState::Measuring // Prevent firing during calibration.
        && state.ui != UiState::NoCoil // No atomizer attached.
}

/// Logic for the 5-click sequence.
pub fn process_click(last_click: Instant, now: Instant, current_count: u8) -> (u8, bool) {
    // Count clicks within a 500ms window to form a "five-click" gesture.
    if now.duration_since(last_click).as_millis() < 500 {
        let new_count = current_count + 1;
        (new_count, new_count >= 5)
    } else {
        // Too much time elapsed; restart the sequence at 1.
        (1, false)
    }
}

/// Evaluates raw pin states and returns a UserEvent if a gesture is completed.
pub fn evaluate_buttons(
    m: bool,
    p: bool,
    b: bool,
    s: bool,
    now: Instant,
    select_pressed_at: &mut Option<Instant>,
    was_pressed: &mut bool,
) -> Option<UserEvent> {
    // "was_pressed" enforces a single event per physical press.
    if *was_pressed {
        if !m && !p && !b && !s {
            *was_pressed = false;
        }
        return None;
    }
    if m {
        // K1: decrement.
        *was_pressed = true;
        return Some(UserEvent::MinusShort);
    }
    if p {
        // K2: increment.
        *was_pressed = true;
        return Some(UserEvent::PlusShort);
    }
    if b {
        // K3: back.
        *was_pressed = true;
        return Some(UserEvent::BackShort);
    }

    if s {
        if select_pressed_at.is_none() {
            // First frame of a select press; start long-press timer.
            *select_pressed_at = Some(now);
        }
        if now.duration_since(select_pressed_at.unwrap()).as_millis() > config::LONG_PRESS_MS {
            // Long-press wins and clears the timer.
            *select_pressed_at = None;
            *was_pressed = true;
            return Some(UserEvent::SelectLong);
        }
    } else if let Some(_) = select_pressed_at {
        // Button released before long-press threshold -> short press.
        *select_pressed_at = None;
        *was_pressed = true;
        return Some(UserEvent::SelectShort);
    }
    None
}

pub fn apply_system_effects(event: &UserEvent, state: &mut DeviceState, now: Instant) {
    // Any input counts as activity for sleep timing.
    state.last_activity = now;
    if state.ui == UiState::NewCoilDetected
        && (*event == UserEvent::BackShort
            || *event == UserEvent::SelectShort
            || *event == UserEvent::SelectLong)
    {
        // User confirmed coil change; clear resistance and trigger a re-probe.
        state.r_cold_ohm = 0.0;
        PROBE_REQUEST.signal(true);
    }
    if state.ui == UiState::NoCoil {
        // Passive mode: only probe again after user interaction.
        PROBE_REQUEST.signal(true);
    }
}

/// Handles a 5-click lock toggle.
pub fn handle_five_click(state: &mut DeviceState) {
    // Lock/unlock toggles the UI state machine and marks config dirty.
    state.ui = transition(state.ui, UserEvent::FireFiveClick, &mut state.config);
    state.config_dirty = true;
}

/// Handles the start of a fire press. Returns true if firing is authorized.
pub fn handle_fire_press(state: &mut DeviceState, now: Instant) -> bool {
    // Any fire press resets inactivity timer.
    state.last_activity = now;
    // Fire presses can also drive UI transitions (e.g., exit menus).
    let old_config = state.config.clone();
    state.ui = transition(state.ui, UserEvent::FireShort, &mut state.config);
    if state.config != old_config {
        state.config_dirty = true;
    }
    apply_system_effects(&UserEvent::FireShort, state, now);
    can_fire(state)
}

/// Handles the release of the fire button.
pub fn handle_fire_release(state: &mut DeviceState, now: Instant) {
    // Release can exit puff summary or menu screens.
    state.ui = transition(state.ui, UserEvent::FireRelease, &mut state.config);
    apply_system_effects(&UserEvent::FireRelease, state, now);
}

/// The UI transition engine.
pub fn transition(state: UiState, event: UserEvent, config: &mut DeviceConfig) -> UiState {
    // The five-click lock toggles regardless of current UI state.
    if event == UserEvent::FireFiveClick {
        config.is_locked = !config.is_locked;
        return if config.is_locked {
            UiState::Locked
        } else {
            UiState::Idle
        };
    }
    match (state, event) {
        // Hard lock overrides all other transitions.
        (UiState::Locked, _) => UiState::Locked,
        // Coil detection kicks us into the "new coil" prompt once per insertion.
        (_, UserEvent::CoilDetected) => {
            if state != UiState::NewCoilDetected {
                UiState::NewCoilDetected
            } else {
                state
            }
        }
        // Coil removed cancels any state and shows the "no coil" screen.
        (_, UserEvent::CoilRemoved) => UiState::NoCoil,
        // Coil measured completes the measuring handshake.
        (_, UserEvent::CoilMeasured) => UiState::Idle,
        // Measuring state ignores all inputs until the probe completes.
        (UiState::Measuring, _) => UiState::Measuring,
        // While the "new coil" prompt is active, firing is blocked.
        (UiState::NewCoilDetected, UserEvent::FireShort) => UiState::NewCoilDetected,
        (
            UiState::NewCoilDetected,
            UserEvent::BackShort | UserEvent::SelectShort | UserEvent::SelectLong,
        ) => {
            // Selecting "new coil" resets material and starts measurement.
            config.material = CoilMaterial::Off;
            UiState::Measuring
        }
        // Any other event after the prompt falls back to Idle.
        (UiState::NewCoilDetected, _) => UiState::Idle,
        // Fire exits menus and puff summary.
        (UiState::Menu(_), UserEvent::FireShort) => UiState::Idle,
        (UiState::PuffSummary, UserEvent::FireShort) => UiState::Idle,
        // Idle plus/minus adjusts wattage within safe limits.
        (UiState::Idle, UserEvent::PlusShort) => {
            if config.target_watts < config::POWER_MAX_W {
                config.target_watts += config::WATTS_STEP;
            }
            UiState::Idle
        }
        (UiState::Idle, UserEvent::MinusShort) => {
            if config.target_watts > config::POWER_MIN_W {
                config.target_watts =
                    (config.target_watts - config::WATTS_STEP).max(config::POWER_MIN_W);
            }
            UiState::Idle
        }
        // Idle select enters menu or triggers a measurement.
        (UiState::Idle, UserEvent::SelectLong) => UiState::Menu(MenuItem::MaterialSelect),
        (UiState::Idle, UserEvent::SelectShort) => UiState::Measuring,
        // Menu flow is hierarchical: material -> temp (if TC) -> re-measure.
        (UiState::Menu(item), UserEvent::SelectShort) => match item {
            MenuItem::MaterialSelect => {
                if config.material.is_tc() {
                    UiState::Menu(MenuItem::TcTemp)
                } else {
                    UiState::Menu(MenuItem::ReMeasure)
                }
            }
            MenuItem::TcTemp => UiState::Menu(MenuItem::ReMeasure),
            MenuItem::ReMeasure => UiState::Idle,
        },
        // Back navigation unwinds the menu stack.
        (UiState::Menu(item), UserEvent::BackShort) => match item {
            MenuItem::MaterialSelect => UiState::Idle,
            MenuItem::TcTemp => UiState::Menu(MenuItem::MaterialSelect),
            MenuItem::ReMeasure => {
                if config.material.is_tc() {
                    UiState::Menu(MenuItem::TcTemp)
                } else {
                    UiState::Menu(MenuItem::MaterialSelect)
                }
            }
        },
        (UiState::PuffSummary, UserEvent::BackShort) => UiState::Idle,
        // Menu adjustments (material, temp, and re-measure).
        (UiState::Menu(item), UserEvent::PlusShort) => match item {
            MenuItem::MaterialSelect => {
                config.material = config.material.next();
                UiState::Menu(item)
            }
            MenuItem::TcTemp => {
                if config.target_temp_c < crate::config::TEMP_MAX_C {
                    config.target_temp_c += 5.0;
                }
                UiState::Menu(item)
            }
            MenuItem::ReMeasure => UiState::Measuring,
        },
        (UiState::Menu(item), UserEvent::MinusShort) => match item {
            MenuItem::MaterialSelect => {
                config.material = config.material.prev();
                UiState::Menu(item)
            }
            MenuItem::TcTemp => {
                if config.target_temp_c > crate::config::TEMP_MIN_C {
                    config.target_temp_c -= 5.0;
                }
                UiState::Menu(item)
            }
            MenuItem::ReMeasure => UiState::Measuring,
        },
        // Any unhandled event keeps the current state.
        _ => state,
    }
}

#[cfg(all(test, not(target_arch = "riscv32")))]
mod tests {
    use super::*;
    use crate::types::{CoilMaterial, DeviceConfig, MenuItem, SafetyFault, UiState, UserEvent};

    #[test]
    fn test_firing_authorization() {
        let mut state = DeviceState::boot_default();
        state.r_cold_ohm = 0.5;
        state.fault = None;
        state.ui = UiState::Idle;
        assert!(can_fire(&state));
        state.ui = UiState::Locked;
        assert!(!can_fire(&state));
        state.ui = UiState::Measuring;
        assert!(!can_fire(&state));
        state.fault = Some(SafetyFault::ShortCircuit);
        state.ui = UiState::Idle;
        assert!(!can_fire(&state));
    }

    #[test]
    fn test_fire_handlers() {
        let mut state = DeviceState::boot_default();
        state.r_cold_ohm = 0.5;
        state.fault = None;
        state.ui = UiState::Idle;
        let t0 = Instant::from_millis(0);
        assert!(handle_fire_press(&mut state, t0));
        assert_eq!(state.last_activity, t0);
        handle_fire_release(&mut state, Instant::from_millis(100));
        assert_eq!(state.last_activity, Instant::from_millis(100));
    }

    #[test]
    fn test_five_click_handler() {
        let mut state = DeviceState::boot_default();
        state.config.is_locked = false;
        handle_five_click(&mut state);
        assert!(state.config.is_locked);
        assert_eq!(state.ui, UiState::Locked);
    }

    #[test]
    fn test_click_logic() {
        let t0 = Instant::from_millis(0);
        let (count, five) = process_click(t0, Instant::from_millis(100), 1);
        assert_eq!(count, 2);
        assert!(!five);
        let (count, five) = process_click(Instant::from_millis(200), Instant::from_millis(400), 4);
        assert_eq!(count, 5);
        assert!(five);
    }

    #[test]
    fn test_unified_wattage() {
        let mut config = DeviceConfig::default();
        config.target_watts = 30.0;
        transition(UiState::Idle, UserEvent::PlusShort, &mut config);
        assert_eq!(config.target_watts, 30.5);
    }

    #[test]
    fn test_new_coil_prompt_rules() {
        let mut config = DeviceConfig::default();
        config.material = CoilMaterial::SS316L;
        assert_eq!(
            transition(
                UiState::NewCoilDetected,
                UserEvent::SelectShort,
                &mut config
            ),
            UiState::Measuring
        );
        assert_eq!(config.material, CoilMaterial::Off);
        config.material = CoilMaterial::SS316L;
        assert_eq!(
            transition(UiState::NewCoilDetected, UserEvent::MinusShort, &mut config),
            UiState::Idle
        );
        assert_eq!(config.material, CoilMaterial::SS316L);
    }

    #[test]
    fn test_measuring_flow_sync() {
        let mut config = DeviceConfig::default();
        assert_eq!(
            transition(UiState::Measuring, UserEvent::CoilMeasured, &mut config),
            UiState::Idle
        );
        assert_eq!(
            transition(UiState::Measuring, UserEvent::CoilRemoved, &mut config),
            UiState::NoCoil
        );
    }

    #[test]
    fn test_hierarchical_navigation_logic() {
        let mut config = DeviceConfig::default();
        config.material = CoilMaterial::SS316L;
        let mut state = UiState::Menu(MenuItem::ReMeasure);
        state = transition(state, UserEvent::BackShort, &mut config);
        assert_eq!(state, UiState::Menu(MenuItem::TcTemp));
        state = transition(state, UserEvent::BackShort, &mut config);
        assert_eq!(state, UiState::Menu(MenuItem::MaterialSelect));
        state = transition(state, UserEvent::BackShort, &mut config);
        assert_eq!(state, UiState::Idle);
    }

    #[test]
    fn test_handshake_interrupt_rules() {
        let mut config = DeviceConfig::default();
        assert_eq!(
            transition(UiState::Measuring, UserEvent::FireFiveClick, &mut config),
            UiState::Locked
        );
        assert_eq!(
            transition(UiState::Measuring, UserEvent::CoilRemoved, &mut config),
            UiState::NoCoil
        );
        assert_eq!(
            transition(
                UiState::NewCoilDetected,
                UserEvent::CoilRemoved,
                &mut config
            ),
            UiState::NoCoil
        );
    }

    #[test]
    fn test_button_gesture_logic() {
        let mut pressed_at = None;
        let mut was_pressed = false;
        let t0 = Instant::from_millis(0);
        assert_eq!(
            evaluate_buttons(
                false,
                true,
                false,
                false,
                t0,
                &mut pressed_at,
                &mut was_pressed
            ),
            Some(UserEvent::PlusShort)
        );
        was_pressed = false;
        assert_eq!(
            evaluate_buttons(
                false,
                false,
                false,
                true,
                t0,
                &mut pressed_at,
                &mut was_pressed
            ),
            None
        );
        assert_eq!(
            evaluate_buttons(
                false,
                false,
                false,
                true,
                Instant::from_millis(601),
                &mut pressed_at,
                &mut was_pressed
            ),
            Some(UserEvent::SelectLong)
        );

        let mut p2 = None;
        assert_eq!(
            evaluate_buttons(
                false,
                false,
                false,
                false,
                Instant::from_millis(700),
                &mut p2,
                &mut was_pressed
            ),
            None
        );
    }

    #[test]
    fn test_select_long_press_boundary() {
        let mut pressed_at = None;
        let mut was_pressed = false;
        let t0 = Instant::from_millis(0);
        assert_eq!(
            evaluate_buttons(
                false,
                false,
                false,
                true,
                t0,
                &mut pressed_at,
                &mut was_pressed
            ),
            None
        );
        assert_eq!(
            evaluate_buttons(
                false,
                false,
                false,
                true,
                Instant::from_millis(config::LONG_PRESS_MS),
                &mut pressed_at,
                &mut was_pressed
            ),
            None
        );
        assert_eq!(
            evaluate_buttons(
                false,
                false,
                false,
                true,
                Instant::from_millis(config::LONG_PRESS_MS + 1),
                &mut pressed_at,
                &mut was_pressed
            ),
            Some(UserEvent::SelectLong)
        );
    }

    #[test]
    fn test_state_machine_edge_cases_flow() {
        let mut config = DeviceConfig::default();
        assert_eq!(
            transition(
                UiState::Menu(MenuItem::MaterialSelect),
                UserEvent::FireShort,
                &mut config
            ),
            UiState::Idle
        );
        assert_eq!(
            transition(UiState::PuffSummary, UserEvent::FireShort, &mut config),
            UiState::Idle
        );
        assert_eq!(
            transition(
                UiState::NewCoilDetected,
                UserEvent::CoilDetected,
                &mut config
            ),
            UiState::NewCoilDetected
        );
    }

    #[test]
    fn test_wattage_clamping() {
        let mut config = DeviceConfig::default();

        config.target_watts = config::POWER_MAX_W;
        transition(UiState::Idle, UserEvent::PlusShort, &mut config);
        assert_eq!(
            config.target_watts,
            config::POWER_MAX_W,
            "must not exceed max"
        );

        config.target_watts = config::POWER_MIN_W;
        transition(UiState::Idle, UserEvent::MinusShort, &mut config);
        assert_eq!(
            config.target_watts,
            config::POWER_MIN_W,
            "must not go below min"
        );
    }

    #[test]
    fn test_temp_clamping() {
        let mut config = DeviceConfig::default();

        config.target_temp_c = config::TEMP_MAX_C;
        transition(
            UiState::Menu(MenuItem::TcTemp),
            UserEvent::PlusShort,
            &mut config,
        );
        assert_eq!(
            config.target_temp_c,
            config::TEMP_MAX_C,
            "must not exceed max temp"
        );

        config.target_temp_c = config::TEMP_MIN_C;
        transition(
            UiState::Menu(MenuItem::TcTemp),
            UserEvent::MinusShort,
            &mut config,
        );
        assert_eq!(
            config.target_temp_c,
            config::TEMP_MIN_C,
            "must not go below min temp"
        );
    }

    // process_click uses `< 500`, so exactly 499ms is still within window, 500ms is not.
    #[test]
    fn test_click_timeout_boundary() {
        let t0 = Instant::from_millis(0);

        let (count, _) = process_click(t0, Instant::from_millis(499), 2);
        assert_eq!(count, 3, "499ms is within window");

        let (count, _) = process_click(t0, Instant::from_millis(500), 2);
        assert_eq!(count, 1, "500ms resets window");
    }
}
