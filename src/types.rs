//! Core data structures and hardware enums.

use crate::config;
use serde::{Deserialize, Serialize};

/// Supported coil materials for Temperature Control (TC).
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum CoilMaterial {
    Off,
    SS316L,
    Ni200,
    Titanium,
}

impl CoilMaterial {
    /// Returns true when a material uses temperature control (TCR) instead of raw wattage.
    pub const fn is_tc(&self) -> bool {
        match self {
            Self::Off => false,
            _ => true,
        }
    }

    /// Temperature coefficient (ppm/°C) used for resistance-to-temperature conversion.
    pub const fn tcr_ppm(&self) -> f32 {
        match self {
            Self::SS316L => config::TCR_SS316L,
            Self::Ni200 => config::TCR_NI200,
            Self::Titanium => config::TCR_TITANIUM,
            Self::Off => 0.0,
        }
    }

    /// Cycles forward through materials.
    pub fn next(&self) -> Self {
        match self {
            Self::Off => Self::SS316L,
            Self::SS316L => Self::Ni200,
            Self::Ni200 => Self::Titanium,
            Self::Titanium => Self::Off,
        }
    }

    /// Cycles backward through materials.
    pub fn prev(&self) -> Self {
        match self {
            Self::Off => Self::Titanium,
            Self::SS316L => Self::Off,
            Self::Ni200 => Self::SS316L,
            Self::Titanium => Self::Ni200,
        }
    }
}

/// User-triggered actions and hardware events.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum UserEvent {
    MinusShort,
    PlusShort,
    BackShort,
    SelectShort,
    SelectLong,
    FireShort,
    FireRelease,
    FireFiveClick,
    CoilDetected,
    CoilRemoved,
    CoilMeasured,
}

/// A snapshot of all physical readings from the hardware.
#[derive(Clone, Copy, Default, Debug)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub struct SensorReadings {
    pub current_a: f32,
    pub vout_v: f32,
    pub vbat_v: f32,
    pub coil_resistance_ohm: f32,
    pub coil_temp_c: f32,
    pub power_w: f32,
}

/// Data recorded during a single fire event (a "Puff").
#[derive(Clone, Copy, Default, Debug)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub struct PuffData {
    pub duration_ms: u32,
    pub peak_temp_c: f32,
}

/// The settings that a user wants to keep between power cycles.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub struct DeviceConfig {
    /// Selected coil material (Off = Wattage mode).
    pub material: CoilMaterial,
    /// User-selected power setpoint when not in TC mode.
    pub target_watts: f32,
    /// User-selected target temperature in TC mode.
    pub target_temp_c: f32,
    /// UI lock state toggled by five-click.
    pub is_locked: bool,
}

impl DeviceConfig {
    pub const fn default() -> Self {
        Self {
            material: CoilMaterial::Off,
            target_watts: 18.0, // Safe "Medium" default (~3.7V on a 0.75 ohm coil)
            target_temp_c: 200.0,
            is_locked: false,
        }
    }
}

impl Default for DeviceConfig {
    fn default() -> Self {
        Self::default()
    }
}

/// The "Global State" of the device in RAM.
#[derive(Clone, Debug)]
pub struct DeviceState {
    /// Persisted user settings (loaded at boot or defaults).
    pub config: DeviceConfig,
    /// Cold coil resistance captured during probe (Ohms).
    pub r_cold_ohm: f32,
    /// Latest sensor snapshot (volts, amps, resistance, power).
    pub readings: SensorReadings,
    /// Summary of the last puff (duration/peak temp).
    pub last_puff: PuffData,
    /// True while a firing cycle is active.
    pub is_firing: bool,
    /// Active safety fault that blocks firing.
    pub fault: Option<SafetyFault>,
    /// Current UI state (idle/menu/locked/etc).
    pub ui: UiState,
    /// Dirty flag for persistence; set when config changes.
    pub config_dirty: bool,
    /// Last user interaction time for sleep timeout.
    pub last_activity: embassy_time::Instant,
    /// Power manager sets this to trigger deep sleep.
    pub should_shutdown: bool,
    /// Flag to request temporary EN pin enablement during probing.
    pub is_probing: bool,
}

impl DeviceState {
    pub const fn boot_default() -> Self {
        Self {
            config: DeviceConfig::default(),
            r_cold_ohm: 0.0, // Unknown until probe completes.
            readings: SensorReadings {
                current_a: 0.0,           // No current at boot.
                vout_v: 0.0,              // Output rail off.
                vbat_v: 0.0,              // Battery unknown until sensing.
                coil_resistance_ohm: 0.0, // No coil reading yet.
                coil_temp_c: 0.0,         // Only computed during TC firing.
                power_w: 0.0,             // Derived from vout/current.
            },
            last_puff: PuffData {
                duration_ms: 0, // No puff recorded yet.
                peak_temp_c: 0.0,
            },
            is_firing: false,                 // Fire button not held.
            fault: Some(SafetyFault::NoCoil), // Conservative until a probe proves otherwise.
            ui: UiState::Idle,                // Boot into idle screen.
            config_dirty: false,              // No unsaved changes at boot.
            last_activity: embassy_time::Instant::from_ticks(0), // Allows immediate sleep timing.
            should_shutdown: false,           // Sleep only when power manager decides.
            is_probing: false,
        }
    }
}

/// Critical hardware errors that prevent firing.
#[derive(Clone, Copy, PartialEq, Debug)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum SafetyFault {
    BatteryLow,
    Timeout,
    ShortCircuit,
    NoCoil,
}

/// Menu Screens for the UI state machine.
#[derive(Clone, Copy, PartialEq, Debug)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum UiState {
    Idle,
    Locked,
    NoCoil,
    Measuring,
    NewCoilDetected,
    PuffSummary,
    Menu(MenuItem),
}

#[derive(Clone, Copy, PartialEq, Debug)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum MenuItem {
    MaterialSelect,
    TcTemp,
    ReMeasure,
}

#[cfg(all(test, not(target_arch = "riscv32")))]
mod tests {
    use super::*;
    use crate::config;

    #[test]
    fn test_is_tc_classification() {
        assert!(!CoilMaterial::Off.is_tc());
        assert!(CoilMaterial::SS316L.is_tc());
        assert!(CoilMaterial::Ni200.is_tc());
        assert!(CoilMaterial::Titanium.is_tc());
    }

    #[test]
    fn test_tcr_ppm_values() {
        assert_eq!(CoilMaterial::Off.tcr_ppm(), 0.0);
        assert_eq!(CoilMaterial::SS316L.tcr_ppm(), config::TCR_SS316L);
        assert_eq!(CoilMaterial::Ni200.tcr_ppm(), config::TCR_NI200);
        assert_eq!(CoilMaterial::Titanium.tcr_ppm(), config::TCR_TITANIUM);
    }

    #[test]
    fn test_material_next_cycle() {
        assert_eq!(CoilMaterial::Off.next(), CoilMaterial::SS316L);
        assert_eq!(CoilMaterial::SS316L.next(), CoilMaterial::Ni200);
        assert_eq!(CoilMaterial::Ni200.next(), CoilMaterial::Titanium);
        assert_eq!(CoilMaterial::Titanium.next(), CoilMaterial::Off);
    }

    #[test]
    fn test_material_prev_cycle() {
        assert_eq!(CoilMaterial::Off.prev(), CoilMaterial::Titanium);
        assert_eq!(CoilMaterial::Titanium.prev(), CoilMaterial::Ni200);
        assert_eq!(CoilMaterial::Ni200.prev(), CoilMaterial::SS316L);
        assert_eq!(CoilMaterial::SS316L.prev(), CoilMaterial::Off);
    }
}
