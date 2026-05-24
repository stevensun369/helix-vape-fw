//! Menu system logic and navigation state machine.
//!
//! ### 📘 Physical Context:
//! This module handles the "Human-Machine Interface." It determines what the
//! device should do when buttons are pressed. It uses a purely mathematical
//! approach: `(Current_Screen + Button_Click) = New_Screen`.
//!
//! Key Logic:
//! 1. **Wattage Mapping:** The same "SET WATTS" screen handles both Power mode
//!    and the TC power ceiling, reducing menu clutter.
//! 2. **Coil Detection:** Transitions to `NewCoilDetected` when a valid coil
//!    is found after a `NoCoil` fault.
//! 3. **Button Logic:**
//!    - K1/K2: Adjustment / "NO"
//!    - K3: Back / "YES"
//!    - K4: Next / "YES"

use crate::config;
use crate::types::{ButtonEvent, CoilMaterial, DeviceConfig, MenuItem, UiState};

/// The UI transition engine.
///
/// Physical Mapping:
/// - `state`: The current screen the user is looking at.
/// - `event`: The button that was clicked or held.
/// - `config`: The RAM settings that we want to change.
///
/// Returns: The new screen state to display.
pub fn transition(state: UiState, event: ButtonEvent, config: &mut DeviceConfig) -> UiState {
    // If the device is locked, ignore ALL buttons except those handled by fire_task
    if config.is_locked {
        return UiState::Idle;
    }

    match state {
        // --- 🏠 IDLE (HOME) SCREEN ---
        // Shows current power/temp.
        // Logic: Up/Down clicks adjust wattage directly for convenience.
        UiState::Idle => match event {
            ButtonEvent::MinusShort => {
                config.target_watts =
                    (config.target_watts - config::WATTS_STEP).max(config::VOUT_MIN_V);
                UiState::Idle
            }
            ButtonEvent::PlusShort => {
                config.target_watts =
                    (config.target_watts + config::WATTS_STEP).min(config::POWER_MAX_W);
                UiState::Idle
            }
            // Entering the settings menu requires a long hold of [>] (600ms).
            ButtonEvent::SelectLong => UiState::Menu(MenuItem::WattControl),
            _ => UiState::Idle,
        },

        // --- ❓ NEW COIL PROMPT ---
        // Displayed when a new atomizer is detected.
        // K1/K2 (Left) are "NO", K3/K4 (Right) are "YES".
        UiState::NewCoilDetected => match event {
            ButtonEvent::MinusShort | ButtonEvent::PlusShort => {
                // User said "NO" (Same coil, just reconnected)
                UiState::Idle
            }
            ButtonEvent::BackShort | ButtonEvent::SelectShort | ButtonEvent::SelectLong => {
                // User said "YES" (New coil, trigger a probe or calibration)
                // Returning Idle for now; input_task handles the physical PROBE_REQUEST signal.
                UiState::Idle
            }
        },

        // --- 📊 PUFF SUMMARY ---
        // Shows puff duration and peak temp. Any button returns home.
        UiState::PuffSummary => UiState::Idle,

        // --- ⚙️ MENU SYSTEM ---
        UiState::Menu(item) => match event {
            // Button [<] always escapes back to the status screen.
            ButtonEvent::BackShort => UiState::Idle,

            // Button [>] cycles forward through the settings list.
            ButtonEvent::SelectShort => {
                let next_item = match item {
                    MenuItem::WattControl => MenuItem::MaterialSelect,
                    MenuItem::MaterialSelect => {
                        // Skip TC settings if the user is in simple Wattage mode.
                        if config.material.is_tc() {
                            MenuItem::TcTemp
                        } else {
                            MenuItem::WattControl // Loop back to start
                        }
                    }
                    MenuItem::TcTemp => MenuItem::WattControl, // Loop back
                };
                UiState::Menu(next_item)
            }

            // Buttons [-] and [+] adjust the numerical value on the screen.
            ButtonEvent::MinusShort | ButtonEvent::PlusShort => {
                let delta = if event == ButtonEvent::PlusShort {
                    1.0
                } else {
                    -1.0
                };
                match item {
                    MenuItem::WattControl => {
                        // This screen handles both Target Watts AND TC Power Ceiling!
                        config.target_watts = (config.target_watts + delta * config::WATTS_STEP)
                            .clamp(config::VOUT_MIN_V, config::POWER_MAX_W);
                    }
                    MenuItem::MaterialSelect => {
                        // Loop through wire types: Off -> SS -> Ni -> Ti -> Off
                        config.material = match config.material {
                            CoilMaterial::Off => {
                                if delta > 0.0 {
                                    CoilMaterial::SS316L
                                } else {
                                    CoilMaterial::Titanium
                                }
                            }
                            CoilMaterial::SS316L => {
                                if delta > 0.0 {
                                    CoilMaterial::Ni200
                                } else {
                                    CoilMaterial::Off
                                }
                            }
                            CoilMaterial::Ni200 => {
                                if delta > 0.0 {
                                    CoilMaterial::Titanium
                                } else {
                                    CoilMaterial::SS316L
                                }
                            }
                            CoilMaterial::Titanium => {
                                if delta > 0.0 {
                                    CoilMaterial::Off
                                } else {
                                    CoilMaterial::Ni200
                                }
                            }
                        };
                    }
                    MenuItem::TcTemp => {
                        config.target_temp_c =
                            (config.target_temp_c + delta * 5.0).clamp(100.0, 315.0);
                    }
                }
                UiState::Menu(item) // Stay on the current screen
            }
            _ => UiState::Menu(item),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 🧪 TEST: Unified Wattage Control
    /// RATIONALE: The user should use the same adjustment logic for power regardless
    /// of whether they are in Wattage or TC mode.
    #[test]
    fn test_unified_wattage() {
        let mut config = DeviceConfig::default();
        config.material = CoilMaterial::SS316L; // In TC Mode
        config.target_watts = 30.0;

        // Adjust in Menu
        transition(
            UiState::Menu(MenuItem::WattControl),
            ButtonEvent::PlusShort,
            &mut config,
        );
        assert_eq!(config.target_watts, 30.5);
    }

    /// 🧪 TEST: New Coil Logic
    /// RATIONALE: K1/K2 must return Idle (NO), K3/K4 must return Idle (YES).
    #[test]
    fn test_new_coil_prompt() {
        let mut config = DeviceConfig::default();

        // "NO" response
        assert_eq!(
            transition(
                UiState::NewCoilDetected,
                ButtonEvent::MinusShort,
                &mut config
            ),
            UiState::Idle
        );

        // "YES" response
        assert_eq!(
            transition(
                UiState::NewCoilDetected,
                ButtonEvent::SelectShort,
                &mut config
            ),
            UiState::Idle
        );
    }

    /// 🛠️ HARDENED TEST: Wattage Adjustment
    /// RATIONALE: Verify that buttons change the RAM configuration and respect hardware limits.
    #[test]
    fn test_wattage_clamping() {
        let mut config = DeviceConfig::default();
        config.target_watts = config::POWER_MAX_W;

        // Try to go above max (80W)
        transition(UiState::Idle, ButtonEvent::PlusShort, &mut config);
        assert_eq!(config.target_watts, config::POWER_MAX_W);

        config.target_watts = config::VOUT_MIN_V;
        // Try to go below min (1V equivalent)
        transition(UiState::Idle, ButtonEvent::MinusShort, &mut config);
        assert_eq!(config.target_watts, config::VOUT_MIN_V);
    }

    /// 🛠️ HARDENED TEST: TC Menu Logic
    /// RATIONALE: The user should not have to see "Target Temp"
    /// if they have a non-TC wire (Kanthal/Off mode) selected.
    #[test]
    fn test_tc_context_hiding() {
        let mut config = DeviceConfig::default();
        config.material = CoilMaterial::Off;

        // From Material selection, click [>]
        let next = transition(
            UiState::Menu(MenuItem::MaterialSelect),
            ButtonEvent::SelectShort,
            &mut config,
        );

        // Should loop back to start because TC is off
        assert_eq!(next, UiState::Menu(MenuItem::WattControl));

        // Now enable TC (SS316L) and try again
        config.material = CoilMaterial::SS316L;
        let next_tc = transition(
            UiState::Menu(MenuItem::MaterialSelect),
            ButtonEvent::SelectShort,
            &mut config,
        );

        // Should go to TcTemp because TC is enabled.
        assert_eq!(next_tc, UiState::Menu(MenuItem::TcTemp));
    }

    /// 🛠️ HARDENED TEST: Full User Workflow Audit
    /// RATIONALE: To ensure that a user can enter the menu, change a value, and get back
    /// to the home screen without the firmware getting "stuck" in a state.
    #[test]
    fn test_full_navigation_cycle() {
        let mut config = DeviceConfig::default();
        let mut state = UiState::Idle;

        // 1. User Long-Presses [>] to enter menu
        state = transition(state, ButtonEvent::SelectLong, &mut config);
        assert_eq!(state, UiState::Menu(MenuItem::WattControl));

        // 2. User Clicks [>] to get to Material selection
        state = transition(state, ButtonEvent::SelectShort, &mut config);
        assert_eq!(state, UiState::Menu(MenuItem::MaterialSelect));

        // 3. User Clicks [+] to change material to SS316L
        state = transition(state, ButtonEvent::PlusShort, &mut config);
        assert_eq!(config.material, CoilMaterial::SS316L);

        // 4. User Clicks [<] (Back) to return home
        state = transition(state, ButtonEvent::BackShort, &mut config);
        assert_eq!(state, UiState::Idle);

        // RATIONALE: User is back on the home screen, and the material is now SS316L.
        // This confirms the UI and Settings RAM are synchronized.
    }
}
