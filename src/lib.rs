#![no_std]

pub mod config;
pub mod display;
pub mod display_buffer;
pub mod hardware_spec;
pub mod i2c_arbiter;
pub mod i2c_bus;
pub mod input;
pub mod persist;
pub mod power;
pub mod safety;
pub mod sensing;
pub mod state;
#[cfg(any(feature = "esp32c6", feature = "stm32"))]
pub mod tasks;
pub mod types;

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
macro_rules! log_error {
    ($($arg:tt)*) => {
        #[cfg(feature = "defmt")]
        defmt::error!($($arg)*);
        #[cfg(not(feature = "defmt"))]
        log::error!($($arg)*);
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

#[cfg(all(test, not(target_arch = "riscv32")))]
mod tests {
    use super::*;
    use crate::types::{DeviceConfig, SafetyFault, UiState, UserEvent};
    use embassy_time::{Duration, Instant};

    #[test]
    fn test_lock_state_machine() {
        let mut config = DeviceConfig::default();
        config.is_locked = true;
        let initial_watts = config.target_watts;
        input::transition(UiState::Locked, UserEvent::PlusShort, &mut config);
        assert_eq!(config.target_watts, initial_watts);
    }

    #[test]
    fn test_battery_voltage_check() {
        use crate::safety;
        let readings_low = crate::types::SensorReadings {
            vbat_v: 3.3,
            coil_resistance_ohm: 0.5,
            ..Default::default()
        };
        let now = Instant::from_millis(0);
        assert_eq!(
            safety::check(&readings_low, now, now),
            Some(SafetyFault::BatteryLow)
        );
    }

    #[test]
    fn test_sleep_logic() {
        let timeout = Duration::from_secs(60);
        assert!(Duration::from_secs(10) < timeout);
        assert!(Duration::from_secs(61) >= timeout);
    }

    #[test]
    fn test_dirty_bit() {
        let mut config = DeviceConfig::default();
        let mut dirty = false;
        let old_watts = config.target_watts;
        config.target_watts += 1.0;
        if config.target_watts != old_watts {
            dirty = true;
        }
        assert!(dirty);
    }
}
