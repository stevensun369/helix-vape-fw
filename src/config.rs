//! Global hardware constants and firmware configuration.
//!
//! This file acts as the "Settings" sheet for the entire device.
//! All physical values (resistors, voltages, timeouts) are defined here
//! so they can be changed in one place without touching the logic code.
//!
//! ### 📖 Source of Truth:
//! Values here are derived from the project specification (helix-fw-1.0.md).

// ── Debug / Logging ────────────────────────────────────────────────────────

/// Master Switch for all RTT logging.
/// - `true`:  The device sends real-time debug info to your PC (e.g., "Fire Pressed").
/// - `false`: All logging code is removed, making the firmware smaller and faster.
pub const LOGGING_ENABLED: bool = true;

// ── GPIO Pins (ESP32-C6 Hardware Mapping) ──────────────────────────────────

/// The Enable pin for the LM5175 Buck-Boost controller.
/// - Requirement: Must be held Low until firing.
/// - Logic: Active High (3.3V = Power Stage ON, 0V = OFF).
pub const EN_PIN: u8 = 4;

/// The physical button used to fire the heater.
/// - Requirement: Trigger wake-up from deep sleep and initiate firing.
/// - Logic: Active High (connected to GPIO5).
pub const FIRE_PIN: u8 = 5;

// ── Battery Safety ─────────────────────────────────────────────────────────

/// The absolute minimum voltage allowed before the device locks out.
/// - Rationale: Lithium-ion cells are damaged if they drop below ~3.0V.
/// - Requirement: 3.4V floor to account for load sag and cell longevity.
pub const VBAT_CUTOFF_V: f32 = 3.4;

/// The voltage of a fully charged 18650/21700 cell.
pub const VBAT_MAX_V: f32 = 4.2;

// ── Power Stage Limits ─────────────────────────────────────────────────────

/// The lowest voltage the regulator is allowed to output.
pub const VOUT_MIN_V: f32 = 1.0;

/// The maximum voltage the regulator is allowed to output.
pub const VOUT_MAX_V: f32 = 10.0;

/// The minimum wattage the UI allows (safety/comfort floor).
pub const POWER_MIN_W: f32 = 1.0;

/// The hardware's absolute maximum wattage limit.
/// - Requirement: 80W max to protect inductors and MOSFETs.
pub const POWER_MAX_W: f32 = 80.0;

/// The amount the wattage changes per button click in the UI.
pub const WATTS_STEP: f32 = 0.5;

/// Minimum configurable temperature limit (°C).
pub const TEMP_MIN_C: f32 = 100.0;

/// Maximum configurable temperature limit (°C).
pub const TEMP_MAX_C: f32 = 315.0;

// ── DAC / Feedback Injection ───────────────────────────────────────────────

/// The DAC voltage that "tricks" the regulator into outputting its minimum (1.0V).
pub const DAC_FB_MIN_V: f32 = 0.2;

/// The DAC voltage that "tricks" the regulator into outputting its maximum (10.0V).
/// - Requirement: 3.0V target to provide a safety margin below the 3.1V hardware limit.
pub const DAC_FB_MAX_V: f32 = 3.0;

/// The resolution of the MCP4726 DAC (12-bit = 4096 steps).
pub const DAC_BITS: u16 = 4096;

/// The supply voltage for the DAC (used for bit-to-volt scaling).
pub const DAC_VCC: f32 = 3.3;

// ── Timing ─────────────────────────────────────────────────────────────────

/// Automatic shut-off after the button is held for this long.
/// - Requirement: 10 second limit (10,000 ms).
pub const MAX_FIRE_MS: u64 = 10_000;

/// How often we read the sensors while firing.
/// - Frequency: 20Hz (50ms).
pub const SENSING_PERIOD_MS: u64 = 50;

/// How often we check the coil resistance while the device is idle.
/// - Frequency: Every 2 seconds.
pub const COIL_DETECT_PERIOD_MS: u64 = 2_000;

/// UI refresh rate.
/// - Frequency: 10Hz (100ms).
pub const DISPLAY_REFRESH_MS: u64 = 100;

// ── OLED Physical Hardware (SSD1306 GDDRAM — do not change) ───────────────────
/// Physical columns in SSD1306 GDDRAM (always 128 regardless of orientation).
pub const OLED_PHYS_COLS: usize = 128;
/// Physical rows in SSD1306 GDDRAM (always 64 regardless of orientation).
pub const OLED_PHYS_ROWS: usize = 64;
/// Raw framebuffer size in bytes (1bpp, matches physical GDDRAM).
pub const OLED_BUFFER_SIZE: usize = (OLED_PHYS_COLS * OLED_PHYS_ROWS) / 8;
/// Number of 8-row pages in SSD1306 GDDRAM.
pub const OLED_PAGE_COUNT: u8 = (OLED_PHYS_ROWS / 8) as u8;
/// Data chunk size for I2C flushes (kept small for I2C buffer compatibility).
pub const OLED_CHUNK_BYTES: usize = 16;

// ── OLED Logical Canvas (portrait orientation, 90° CW from hardware) ──────────
/// Logical display width seen by embedded-graphics (horizontal pixels).
pub const OLED_WIDTH: usize = 64;
/// Logical display height seen by embedded-graphics (vertical pixels).
pub const OLED_HEIGHT: usize = 128;

/// Prevents mechanical "bouncing" from being registered as multiple clicks.
pub const DEBOUNCE_MS: u64 = 20;

/// How long to hold the [>] button to enter the settings menu.
pub const LONG_PRESS_MS: u64 = 600;

/// Deep Sleep inactivity limit.
/// - Requirement: 60 seconds of zero activity.
pub const SLEEP_TIMEOUT_MS: u64 = 60_000;

// ── Sensing Hardware (Resistors) ───────────────────────────────────────────

/// The resistance of the current shunt resistor (10 mΩ).
pub const SHUNT_OHM: f32 = 0.010;

/// Below this resistance, we assume a Short Circuit.
/// - Requirement: 0.05 ohm threshold.
pub const SHORT_CIRCUIT_OHM: f32 = 0.05;

/// Above this resistance, we assume No Atomizer is attached.
/// - Requirement: 3.0 ohm threshold.
pub const NO_COIL_OHM: f32 = 3.0;

// Voltage Dividers (Derived from PCB Schematic)
// Formula: V_adc = V_actual * (R_bot / (R_top + R_bot))

/// Battery Divider resistors (100k top / 200k bottom).
pub const VBAT_DIVIDER_TOP_OHM: f32 = 100_000.0;
pub const VBAT_DIVIDER_BOT_OHM: f32 = 200_000.0;

/// Output Voltage Divider resistors (120k top / 47k bottom).
pub const VOUT_DIVIDER_TOP_OHM: f32 = 120_000.0;
pub const VOUT_DIVIDER_BOT_OHM: f32 = 47_000.0;

// ── ADC Full-Scale Ranges (Must match PGA settings in perform_sensing) ───────

/// ADC Full-Scale Range for the Shunt (differential measurement).
/// - Matches PGA setting 0x0A00 (±0.256V) in perform_sensing().
pub const SHUNT_FSR: f32 = 0.256;

/// ADC Full-Scale Range for the Output Voltage divider.
/// - Matches PGA setting 0x0200 (±4.096V) in perform_sensing().
pub const VOUT_FSR: f32 = 4.096;

/// ADC Full-Scale Range for the Battery Voltage divider.
/// - Matches PGA setting 0x0200 (±4.096V) in perform_sensing().
pub const VBAT_FSR: f32 = 4.096;

/// The DAC code sent during an idle "Ohm Check" pulse.
/// Inverse mapping: 3723 corresponds to ~1.0V output.
pub const PROBE_DAC_CODE: u16 = 3723;

/// How long the "Ohm Check" pulse lasts.
pub const PROBE_PULSE_MS: u64 = 100;

// ── TCR Constants (Wire Material Coefficients) ──────────────────────────────
// Unit: ppm/°C (parts per million increase in resistance per degree Celsius).

pub const TCR_SS316L: f32 = 880.0;
pub const TCR_NI200: f32 = 5_000.0;
pub const TCR_TITANIUM: f32 = 3_500.0;

pub const AMBIENT_TEMP_C: f32 = 25.0;

// ── PID Coefficients (Control Loop Tuning) ─────────────────────────────────

pub const PID_KP_SS316L: f32 = 0.05;
pub const PID_KI_SS316L: f32 = 0.01;
pub const PID_KD_SS316L: f32 = 0.001;

pub const PID_KP_NI200: f32 = 0.02;
pub const PID_KI_NI200: f32 = 0.005;
pub const PID_KD_NI200: f32 = 0.0005;

pub const PID_KP_TI: f32 = 0.03;
pub const PID_KI_TI: f32 = 0.008;
pub const PID_KD_TI: f32 = 0.0008;

// ── I2C Bus Addresses ──────────────────────────────────────────────────────

pub const I2C_ADDR_ADS1015: u8 = 0x48;
pub const I2C_ADDR_MCP4725: u8 = 0x60;
pub const I2C_ADDR_SSD1306: u8 = 0x3C;

pub const I2C_FREQ_HZ: u32 = 400_000;
