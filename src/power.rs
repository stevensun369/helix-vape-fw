//! Logic for power control, temperature estimation, and DAC communication.
//!
//! ### 📘 Physical Context:
//! This module acts as the "Accelerator" of the device. It calculates exactly how
//! much voltage the Buck-Boost regulator should output based on the user's settings.
//! 1. **Wattage Mode:** Simple square-root math to find the target voltage.
//! 2. **TC Mode:** A PID (Proportional-Integral-Derivative) controller that monitors
//!    coil temperature in real-time and adjusts power to keep it at a setpoint.

use crate::config;
use crate::log_trace;
use crate::types::CoilMaterial;
use embedded_hal_async::i2c::I2c;

/// Estimate coil temperature using the Temperature Coefficient of Resistance (TCR).
///
/// ### 🧮 Physical Principle:
/// Most metals (like SS316L or Nickel) increase in resistance as they get hotter.
/// If we know how much the resistance has changed from its "Cold" state (Ambient),
/// we can calculate exactly how hot the wire is.
///
/// **Formula:** `T_final = T_ambient + (R_now - R_cold) / (R_cold * TCR_ppm * 10^-6)`
pub fn estimate_temp(r_ohm: f32, r_cold_ohm: f32, material: CoilMaterial) -> f32 {
    // If we haven't measured a cold resistance yet, we can't do the math.
    if r_cold_ohm < 0.01 || !material.is_tc() {
        return 0.0;
    }

    // TCR is parts-per-million. Example: SS316L is 880ppm, which is 0.00088.
    let tcr_factor = material.tcr_ppm() * 1e-6;
    if tcr_factor == 0.0 {
        return 0.0;
    }

    // dT = (Change in Ohms) / (Base Ohms * Coefficient)
    let delta_t = (r_ohm - r_cold_ohm) / (r_cold_ohm * tcr_factor);

    // Final Temperature = Room Temp (25C) + Rise
    config::AMBIENT_TEMP_C + delta_t
}

/// Computes the 12-bit DAC code needed to produce a specific target Wattage.
///
/// ### 🧮 Computation:
/// Power formula: `P = V^2 / R`.
/// To find Voltage: `V = sqrt(P * R)`.
pub fn watts_to_dac_code(target_w: f32, r_cold_ohm: f32) -> u16 {
    if r_cold_ohm < 0.01 {
        return 0;
    }
    // Calculate target output voltage
    let v_target = (target_w * r_cold_ohm).sqrt();

    // Convert physical Volts to the bit-code the DAC understands
    v_out_to_dac_code(v_target)
}

/// Maps a target Regulator Output (1.0V - 10.0V) to the DAC bit-code.
///
/// ### 📘 Hardware Mapping (LM5175 FB Injection):
/// The Buck-Boost regulator looks at its Feedback (FB) pin to decide the voltage.
/// By injecting current from our DAC into this pin, we "trick" the regulator.
/// - Injecting **0.2V** results in **1.0V** Output.
/// - Injecting **3.1V** results in **10.0V** Output.
///
/// **Safety Buffer:** We use `config::DAC_FB_MAX_V` (3.0V) to provide a 0.1V
/// margin below the physical 3.1V limit. This ensures we never "over-drive"
/// the regulator or the MCU pin.
pub fn v_out_to_dac_code(v_out: f32) -> u16 {
    // Clamp output to safe hardware limits (1V to 10V)
    let v_out_clamped = v_out.clamp(config::VOUT_MIN_V, config::VOUT_MAX_V);

    // Linear Scaling (Slope-Intercept form: y = mx + b)
    // Slope (m) = (3.1 - 0.2) / (10.0 - 1.0) = 2.9 / 9.0 = 0.3222
    let v_fb = 0.2 + (v_out_clamped - 1.0) * (3.1 - 0.2) / (10.0 - 1.0);

    v_fb_to_dac_code(v_fb)
}

/// Scales a target DAC pin voltage (0V-3.3V) to a 12-bit integer (0-4095).
pub fn v_fb_to_dac_code(v_fb: f32) -> u16 {
    // Strictly clamp to the configured safety limit (3.0V)
    let v_fb_clamped = v_fb.clamp(config::DAC_FB_MIN_V, config::DAC_FB_MAX_V);

    // Formula: (V_target / V_supply) * 4096
    ((v_fb_clamped / config::DAC_VCC) * config::DAC_BITS as f32) as u16
}

/// Runs one step of the PID algorithm for Temperature Control.
pub fn pid_step(
    setpoint_c: f32,
    measured_c: f32,
    material: CoilMaterial,
    state: &mut PidState,
) -> u16 {
    let error = setpoint_c - measured_c;

    let kp = match material {
        CoilMaterial::SS316L => config::PID_KP_SS316L,
        CoilMaterial::Ni200 => config::PID_KP_NI200,
        CoilMaterial::Titanium => config::PID_KP_TI,
        _ => 0.0,
    };

    state.integral += error;
    let output_v = (error * kp) + (state.integral * 0.01);

    v_out_to_dac_code(output_v.max(0.0))
}

/// Holds the "memory" of the PID loop between cycles.
#[derive(Default)]
pub struct PidState {
    pub integral: f32,
    pub prev_error: f32,
}

/// Sends a 12-bit command to the MCP4726 DAC over I2C.
///
/// ### 🔍 MCP4726 Protocol (from Datasheet):
/// To update the voltage, we send 3 bytes:
/// 1. **Command Byte (0x40):** Configures VREF=VDD, PD=Normal, Gain=1x.
/// 2. **Data High (Bits 11-4):** Top 8 bits of the value.
/// 3. **Data Low (Bits 3-0):** Bottom 4 bits, left-shifted.
pub async fn dac_write<I: I2c>(i2c: &mut I, code: u16) -> Result<(), I::Error> {
    if config::LOGGING_ENABLED {
        log_trace!("dac: writing code {}", code);
    }

    let code = code & 0x0FFF; // Force 12-bit range

    let bytes = [
        0x40,
        (code >> 4) as u8,          // High 8 bits
        ((code << 4) & 0xF0) as u8, // Low 4 bits
    ];

    i2c.write(config::I2C_ADDR_MCP4725, &bytes).await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 🛠️ SPEC TEST: Stainless Steel TCR (880ppm)
    /// Simulate a 20% rise in resistance (0.5 to 0.6 ohm).
    #[test]
    fn test_temp_estimation_ss() {
        let temp = estimate_temp(0.6, 0.5, CoilMaterial::SS316L);
        assert!((temp - 252.27).abs() < 0.1);
    }

    /// 🛠️ SPEC TEST: DAC Safety Clamping (3.0V Margin)
    /// Verify that we never exceed the 3.0V safety margin as defined in helix-fw-1.0.md.
    #[test]
    fn test_dac_safety_clamping() {
        // Minimum (1.0V Out -> 0.2V FB)
        let code_min = v_out_to_dac_code(1.0);
        assert_eq!(code_min, 248);

        // Maximum (10.0V Out -> 3.1V FB clipped to 3.0V)
        let code_max = v_out_to_dac_code(10.0);
        assert_eq!(code_max, 3723); // (3.0 / 3.3) * 4096 = 3723.6
    }

    /// 🛠️ SPEC TEST: MCP4726 I2C Byte Alignment
    #[test]
    fn test_mcp4726_byte_packing() {
        let code: u16 = 0xAF1; // 1010 1111 0001
        let h_byte = (code >> 4) as u8;
        let l_byte = ((code << 4) & 0xF0) as u8;
        assert_eq!(h_byte, 0xAF);
        assert_eq!(l_byte, 0x10);
    }
}
