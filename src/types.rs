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
    pub const fn is_tc(&self) -> bool {
        match self {
            Self::Off => false,
            _ => true,
        }
    }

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
    pub material: CoilMaterial,
    pub target_watts: f32,
    pub target_temp_c: f32,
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
    pub config: DeviceConfig,
    pub r_cold_ohm: f32,
    pub readings: SensorReadings,
    pub last_puff: PuffData,
    pub is_firing: bool,
    pub fault: Option<SafetyFault>,
    pub ui: UiState,
    pub config_dirty: bool,
    pub last_activity: embassy_time::Instant,
    pub should_shutdown: bool,
}

impl DeviceState {
    pub const fn boot_default() -> Self {
        Self {
            config: DeviceConfig::default(),
            r_cold_ohm: 0.0,
            readings: SensorReadings {
                current_a: 0.0,
                vout_v: 0.0,
                vbat_v: 0.0,
                coil_resistance_ohm: 0.0,
                coil_temp_c: 0.0,
                power_w: 0.0,
            },
            last_puff: PuffData {
                duration_ms: 0,
                peak_temp_c: 0.0,
            },
            is_firing: false,
            fault: Some(SafetyFault::NoCoil),
            ui: UiState::Idle,
            config_dirty: false,
            last_activity: embassy_time::Instant::from_ticks(0),
            should_shutdown: false,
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
