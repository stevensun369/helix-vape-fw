//! Logic for power control, temperature estimation, and DAC communication.

use crate::config;
use crate::log_trace;
use crate::types::{CoilMaterial, DeviceState, PuffData, UiState};
use embassy_time::{Duration, Instant};
use embedded_hal_async::i2c::I2c;

#[allow(unused_imports)]
use micromath::F32Ext;

/// Estimate coil temperature using the Temperature Coefficient of Resistance (TCR).
pub fn estimate_temp(r_ohm: f32, r_cold_ohm: f32, material: CoilMaterial) -> f32 {
    if r_cold_ohm < 0.01 || !material.is_tc() {
        return 0.0;
    }
    let tcr_factor = material.tcr_ppm() * 1e-6;
    if tcr_factor == 0.0 {
        return 0.0;
    }
    let delta_t = (r_ohm - r_cold_ohm) / (r_cold_ohm * tcr_factor);
    config::AMBIENT_TEMP_C + delta_t
}

/// Actions determined by the power management brain.
#[derive(Debug, PartialEq)]
pub enum PowerAction {
    None,
    SaveConfig,
    Shutdown,
}

/// Pure logic for power transitions.
pub fn evaluate_power_state(
    now: Instant,
    last_activity: Instant,
    is_dirty: bool,
    timeout: Duration,
) -> PowerAction {
    if now.duration_since(last_activity) >= timeout {
        PowerAction::Shutdown
    } else if is_dirty {
        PowerAction::SaveConfig
    } else {
        PowerAction::None
    }
}

/// Checks if a puff should be allowed to start.
pub fn should_start_puff(state: &DeviceState) -> bool {
    state.fault.is_none() && state.r_cold_ohm > 0.01
}

/// Logic for finalizing a puff and deciding if it was meaningful.
pub fn finalize_puff(duration_ms: u32, peak_temp: f32, state: &mut DeviceState) {
    state.last_puff = PuffData {
        duration_ms,
        peak_temp_c: peak_temp,
    };

    // If it was a meaningful puff (>500ms), show the summary screen.
    if duration_ms > 500 {
        state.ui = UiState::PuffSummary;
    }
}

pub fn watts_to_dac_code(target_w: f32, r_cold_ohm: f32) -> u16 {
    if r_cold_ohm < 0.01 {
        return 3723; // Minimum power (1.0V) in inverse mapping
    }
    let v_target = (target_w * r_cold_ohm).sqrt();
    v_out_to_dac_code(v_target)
}

pub fn v_out_to_dac_code(v_out: f32) -> u16 {
    let v_out_clamped = v_out.clamp(config::VOUT_MIN_V, config::VOUT_MAX_V);
    let v_fb = 3.1 - (v_out_clamped - 1.0) * (3.1 - 0.2) / (10.0 - 1.0);
    v_fb_to_dac_code(v_fb)
}

pub fn v_fb_to_dac_code(v_fb: f32) -> u16 {
    let v_fb_clamped = v_fb.clamp(config::DAC_FB_MIN_V, config::DAC_FB_MAX_V);
    ((v_fb_clamped / config::DAC_VCC) * config::DAC_BITS as f32) as u16
}

pub fn pid_step(
    setpoint_c: f32,
    measured_c: f32,
    max_watts: f32,
    r_cold_ohm: f32,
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
    let ki = match material {
        CoilMaterial::SS316L => config::PID_KI_SS316L,
        CoilMaterial::Ni200 => config::PID_KI_NI200,
        CoilMaterial::Titanium => config::PID_KI_TI,
        _ => 0.0,
    };

    let p_term = error * kp;
    let i_term = state.integral * ki;
    let mut output_v = p_term + i_term;
    let v_ceiling = (max_watts * r_cold_ohm).sqrt();

    if output_v > v_ceiling {
        output_v = v_ceiling;
    } else {
        state.integral += error;
    }

    v_out_to_dac_code(output_v.max(0.0))
}

#[derive(Default)]
pub struct PidState {
    pub integral: f32,
    pub prev_error: f32,
}

pub async fn dac_write<I: I2c>(i2c: &mut I, code: u16) -> Result<(), I::Error> {
    if config::LOGGING_ENABLED {
        log_trace!("dac: writing code {}", code);
    }
    let code = code & 0x0FFF;
    let packet = (0u16 << 14) | (0u16 << 12) | code;
    let bytes = [(packet >> 8) as u8, (packet & 0xFF) as u8];
    i2c.write(config::I2C_ADDR_MCP4725, &bytes).await
}

#[cfg(all(test, not(target_arch = "riscv32")))]
mod tests {
    use super::*;
    use crate::types::SafetyFault;

    #[test]
    fn test_puff_authorization() {
        let mut state = DeviceState::boot_default();
        state.r_cold_ohm = 0.5;
        state.fault = None;
        assert!(should_start_puff(&state));

        state.fault = Some(SafetyFault::ShortCircuit);
        assert!(!should_start_puff(&state));
    }

    #[test]
    fn test_puff_finalization() {
        let mut state = DeviceState::boot_default();
        finalize_puff(1000, 220.0, &mut state);
        assert_eq!(state.ui, UiState::PuffSummary);
    }

    #[test]
    fn test_temp_estimation_ss() {
        let temp = estimate_temp(0.6, 0.5, CoilMaterial::SS316L);
        assert!((temp - 252.27).abs() < 0.1);
    }

    #[test]
    fn test_dac_safety_clamping() {
        let code_min_out = v_out_to_dac_code(1.0);
        assert_eq!(code_min_out, 3723);
        let code_max_out = v_out_to_dac_code(10.0);
        assert_eq!(code_max_out, 248);
    }

    #[test]
    fn test_power_evaluation_logic() {
        let timeout = Duration::from_secs(60);
        let t0 = Instant::from_millis(0);
        assert_eq!(
            evaluate_power_state(t0, t0, false, timeout),
            PowerAction::None
        );
        assert_eq!(
            evaluate_power_state(t0, t0, true, timeout),
            PowerAction::SaveConfig
        );
    }
}
