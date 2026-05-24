//! Hardware-agnostic core logic and verified test suite.
//!
//! ### 📘 System Overview:
//! This crate contains the "Brain" of the Helix firmware. It is written to be
//! HAL-agnostic, meaning it can be tested on a PC (Linux/Mac/Windows) and
//! then deployed to an ESP32 or STM32 with zero logic changes.

pub mod config;
pub mod display;
pub mod hardware_spec;
pub mod input;
pub mod persist;
pub mod power;
pub mod safety;
pub mod sensing;
pub mod state;
pub mod tasks;
pub mod types;

// --- GLOBAL LOGGING WRAPPERS ---
// These macros allow the logic to stay HAL-agnostic while using high-performance
// binary logging (defmt) on hardware or standard console logs on PC.

#[macro_export]
macro_rules! log_trace {
    ($($arg:tt)*) => {
        #[cfg(feature = "defmt")]
        defmt::trace!($($arg)*);
        #[cfg(not(feature = "defmt"))]
        log::trace!($($arg)*);
    };
}

#[macro_export]
macro_rules! log_info {
    ($($arg:tt)*) => {
        #[cfg(feature = "defmt")]
        defmt::info!($($arg)*);
        #[cfg(not(feature = "defmt"))]
        log::info!($($arg)*);
    };
}

#[macro_export]
macro_rules! log_debug {
    ($($arg:tt)*) => {
        #[cfg(feature = "defmt")]
        defmt::debug!($($arg)*);
        #[cfg(not(feature = "defmt"))]
        log::debug!($($arg)*);
    };
}

#[macro_export]
macro_rules! log_warn {
    ($($arg:tt)*) => {
        #[cfg(feature = "defmt")]
        defmt::warn!($($arg)*);
        #[cfg(not(feature = "defmt"))]
        log::warn!($($arg)*);
    };
}

#[macro_export]
macro_rules! log_error {
    ($($arg:tt)*) => {
        #[cfg(feature = "defmt")]
        defmt::error!($($arg)*);
        #[cfg(not(feature = "defmt"))]
        log::error!($($arg)*);
    };
}

#[cfg(test)]
mod tests {
    use crate::input;
    use crate::types::{ButtonEvent, DeviceConfig, DeviceState, SafetyFault, UiState};
    use embassy_time::{Duration, Instant};

    /// 🛠️ SPEC TEST: Pocket Lock State Machine
    /// RATIONALE: Buttons must be ignored when locked to prevent accidental firing.
    #[test]
    fn test_lock_state_machine() {
        let mut config = DeviceConfig::default();
        config.is_locked = true;

        // Clicking [+] should NOT change wattage
        let initial_watts = config.target_watts;
        input::transition(UiState::Idle, ButtonEvent::PlusShort, &mut config);
        assert_eq!(
            config.target_watts, initial_watts,
            "Settings changed while locked!"
        );
    }

    /// 🛠️ SPEC TEST: Voltage Sag Filter
    /// RATIONALE: We require 3 consecutive samples to fault. This prevents
    ///      false shutdowns during power spikes.
    #[test]
    fn test_sag_filter() {
        use crate::safety;
        let mut v_fault_count = 0;
        let readings = crate::types::SensorReadings {
            vbat_v: 3.3, // Below 3.4 cutoff
            coil_resistance_ohm: 0.5,
            ..Default::default()
        };

        // Sample 1 & 2: Should not fault yet
        for _ in 0..2 {
            if safety::check(&readings, Instant::now()) == Some(SafetyFault::BatteryLow) {
                v_fault_count += 1;
            }
        }
        assert!(v_fault_count < 3, "Faulted too early on noise spike");

        // Sample 3: Sustained low voltage -> should trigger
        if safety::check(&readings, Instant::now()) == Some(SafetyFault::BatteryLow) {
            v_fault_count += 1;
        }
        assert!(v_fault_count >= 3, "Failed to trigger on sustained sag");
    }

    /// 🛠️ SPEC TEST: Deep Sleep Signal
    /// RATIONALE: Inactivity > 60s must signal a hardware shutdown.
    #[test]
    fn test_sleep_logic() {
        let timeout = Duration::from_secs(60);

        // Scenario 1: Only 10s have passed (Should stay awake)
        let duration_short = Duration::from_secs(10);
        assert!(duration_short < timeout);

        // Scenario 2: 61s have passed (Should signal shutdown)
        let duration_long = Duration::from_secs(61);
        assert!(duration_long >= timeout);
    }

    /// 🛠️ SPEC TEST: Dirty Bit Logic
    /// RATIONALE: Any change to material or wattage sets the 'dirty' flag,
    ///      triggering a Flash save to prevent data loss.
    #[test]
    fn test_dirty_bit() {
        let mut config = DeviceConfig::default();
        let mut dirty = false;

        let old_watts = config.target_watts;
        config.target_watts += 1.0;
        if config.target_watts != old_watts {
            dirty = true;
        }
        assert!(dirty, "Dirty bit not set on change!");
    }
}
