//! Menu system logic and navigation state machine.

use crate::config;
use crate::state::PROBE_REQUEST;
use crate::types::{CoilMaterial, DeviceConfig, DeviceState, MenuItem, UiState, UserEvent};
use embassy_time::Instant;

/// Checks if firing is physically and logically allowed based on the current state.
pub fn can_fire(state: &DeviceState) -> bool {
    state.fault.is_none()
        && state.r_cold_ohm > 0.01
        && state.ui != UiState::Locked
        && state.ui != UiState::NewCoilDetected
        && state.ui != UiState::Measuring
        && state.ui != UiState::NoCoil
}

/// Logic for the 5-click sequence.
pub fn process_click(last_click: Instant, now: Instant, current_count: u8) -> (u8, bool) {
    if now.duration_since(last_click).as_millis() < 500 {
        let new_count = current_count + 1;
        (new_count, new_count >= 5)
    } else {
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
    if *was_pressed {
        if !m && !p && !b && !s {
            *was_pressed = false;
        }
        return None;
    }
    if m {
        *was_pressed = true;
        return Some(UserEvent::MinusShort);
    }
    if p {
        *was_pressed = true;
        return Some(UserEvent::PlusShort);
    }
    if b {
        *was_pressed = true;
        return Some(UserEvent::BackShort);
    }

    if s {
        if select_pressed_at.is_none() {
            *select_pressed_at = Some(now);
        }
        if now.duration_since(select_pressed_at.unwrap()).as_millis() > config::LONG_PRESS_MS {
            *select_pressed_at = None;
            *was_pressed = true;
            return Some(UserEvent::SelectLong);
        }
    } else if let Some(_) = select_pressed_at {
        *select_pressed_at = None;
        *was_pressed = true;
        return Some(UserEvent::SelectShort);
    }
    None
}

pub fn apply_system_effects(event: &UserEvent, state: &mut DeviceState, now: Instant) {
    state.last_activity = now;
    if state.ui == UiState::NewCoilDetected
        && (*event == UserEvent::BackShort
            || *event == UserEvent::SelectShort
            || *event == UserEvent::SelectLong)
    {
        state.r_cold_ohm = 0.0;
        PROBE_REQUEST.signal(true);
    }
    if state.ui == UiState::NoCoil {
        PROBE_REQUEST.signal(true);
    }
}

/// Handles a 5-click lock toggle.
pub fn handle_five_click(state: &mut DeviceState) {
    state.ui = transition(state.ui, UserEvent::FireFiveClick, &mut state.config);
    state.config_dirty = true;
}

/// Handles the start of a fire press. Returns true if firing is authorized.
pub fn handle_fire_press(state: &mut DeviceState, now: Instant) -> bool {
    state.last_activity = now;
    state.ui = transition(state.ui, UserEvent::FireShort, &mut state.config);
    apply_system_effects(&UserEvent::FireShort, state, now);
    can_fire(state)
}

/// Handles the release of the fire button.
pub fn handle_fire_release(state: &mut DeviceState, now: Instant) {
    state.ui = transition(state.ui, UserEvent::FireRelease, &mut state.config);
    apply_system_effects(&UserEvent::FireRelease, state, now);
}

/// The UI transition engine.
pub fn transition(state: UiState, event: UserEvent, config: &mut DeviceConfig) -> UiState {
    if event == UserEvent::FireFiveClick {
        config.is_locked = !config.is_locked;
        return if config.is_locked {
            UiState::Locked
        } else {
            UiState::Idle
        };
    }
    match (state, event) {
        (UiState::Locked, _) => UiState::Locked,
        (_, UserEvent::CoilDetected) => {
            if state != UiState::NewCoilDetected {
                UiState::NewCoilDetected
            } else {
                state
            }
        }
        (_, UserEvent::CoilRemoved) => UiState::NoCoil,
        (_, UserEvent::CoilMeasured) => UiState::Idle,
        (UiState::Measuring, _) => UiState::Measuring,
        (UiState::NewCoilDetected, UserEvent::FireShort) => UiState::NewCoilDetected,
        (
            UiState::NewCoilDetected,
            UserEvent::BackShort | UserEvent::SelectShort | UserEvent::SelectLong,
        ) => {
            config.material = CoilMaterial::Off;
            UiState::Measuring
        }
        (UiState::NewCoilDetected, _) => UiState::Idle,
        (UiState::Menu(_), UserEvent::FireShort) => UiState::Idle,
        (UiState::PuffSummary, UserEvent::FireShort) => UiState::Idle,
        (UiState::Idle, UserEvent::PlusShort) => {
            if config.target_watts < config::POWER_MAX_W {
                config.target_watts += config::WATTS_STEP;
            }
            UiState::Idle
        }
        (UiState::Idle, UserEvent::MinusShort) => {
            if config.target_watts > config::VOUT_MIN_V {
                config.target_watts -= config::WATTS_STEP;
            }
            UiState::Idle
        }
        (UiState::Idle, UserEvent::SelectLong) => UiState::Menu(MenuItem::MaterialSelect),
        (UiState::Idle, UserEvent::SelectShort) => UiState::Measuring,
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
        (UiState::Menu(item), UserEvent::PlusShort) => match item {
            MenuItem::MaterialSelect => {
                config.material = config.material.next();
                UiState::Menu(item)
            }
            MenuItem::TcTemp => {
                if config.target_temp_c < 315.0 {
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
                if config.target_temp_c > 100.0 {
                    config.target_temp_c -= 5.0;
                }
                UiState::Menu(item)
            }
            MenuItem::ReMeasure => UiState::Measuring,
        },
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
}
