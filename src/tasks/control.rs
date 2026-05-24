//! Async task for the Power Control loop.
//!
//! ### 📘 Safety Architecture:
//! This task is the "Executioner." It is the ONLY part of the code allowed
//! to enable the LM5175 power stage. It implements a Hardware Interlock:
//! 1. Physical Lockdown: EN pin is Low by default.
//! 2. Decision Logic: PID or Open-loop wattage control.
//! 3. Instant Kill: Shutdowns happen in <10ms if a fault is detected.

use crate::power;
use crate::state::{DEVICE_STATE, FIRE_HELD};
use crate::types::{PuffData, UiState};
use embassy_time::{Duration, Instant};
use embedded_hal::digital::OutputPin;
use embedded_hal_async::i2c::I2c;

/// Main control loop. Manages the DAC and the EN pin.
pub async fn control_task<I: I2c, EN: OutputPin>(mut i2c: I, mut en_pin: EN) {
    let mut pid_state = power::PidState::default();

    // --- GUARANTEED SAFE BOOT ---
    let _ = en_pin.set_low();
    let _ = power::dac_write(&mut i2c, 0).await;

    loop {
        // Sleep until `fire_task` detects a physical press.
        if !FIRE_HELD.wait().await {
            // Button released: Disable hardware and reset PID memory.
            let _ = en_pin.set_low();
            let _ = power::dac_write(&mut i2c, 0).await;
            pid_state = power::PidState::default();
            continue;
        }

        // --- PRE-FIRE VALIDATION ---
        let (r_cold, fault, _config) = {
            let state = DEVICE_STATE.lock().await;
            (state.r_cold_ohm, state.fault, state.config.clone())
        };

        // Safety Gate: If the coil is missing or faulted, don't even start.
        if fault.is_some() || r_cold < 0.01 {
            FIRE_HELD.reset();
            continue;
        }

        // Start tracking stats for the post-puff summary screen.
        let fire_start = Instant::now();
        let mut peak_temp: f32 = 0.0;
        let mut energy_accum: f32 = 0.0;

        // --- POWER STAGE ENABLE ---
        let _ = en_pin.set_high();

        while FIRE_HELD.signaled() {
            let (readings, config, current_fault) = {
                let s = DEVICE_STATE.lock().await;
                (s.readings, s.config.clone(), s.fault)
            };

            // IN-FLIGHT SAFETY: Kill power if sensing_task detected a problem.
            if current_fault.is_some() {
                break;
            }

            // Accumulate Puff Data.
            peak_temp = peak_temp.max(readings.coil_temp_c);
            energy_accum += readings.power_w * 0.01; // (Power * 10ms step)

            // Calculate Target Voltage.
            let dac_code = if config.material.is_tc() {
                // TC Mode: Use the PID loop to maintain target temp.
                let pid_out = power::pid_step(
                    config.target_temp_c,
                    readings.coil_temp_c,
                    config.material,
                    &mut pid_state,
                );
                // Safety: Limit TC power to the user-selected wattage ceiling.
                let watt_limit = power::watts_to_dac_code(config.target_watts, r_cold);
                pid_out.min(watt_limit)
            } else {
                // Power Mode: Straight voltage output based on V = sqrt(P*R).
                power::watts_to_dac_code(config.target_watts, r_cold)
            };

            // Write to the physical DAC (MCP4726).
            if let Err(_) = power::dac_write(&mut i2c, dac_code).await {
                break; // Emergency shutdown on I2C failure.
            }

            // 100Hz frequency provides a smooth, consistent experience.
            embassy_time::Timer::after(Duration::from_millis(10)).await;
        }

        // --- END OF PUFF ---
        let duration = Instant::now().duration_since(fire_start).as_millis() as u32;

        {
            let mut state = DEVICE_STATE.lock().await;
            state.last_puff = PuffData {
                duration_ms: duration,
                peak_temp_c: peak_temp,
                energy_joules: energy_accum,
            };

            // If it was a meaningful puff (>0.5s), show the summary screen.
            if duration > 500 {
                state.ui = UiState::PuffSummary;
            }
        }

        // Physically disable power stage.
        let _ = en_pin.set_low();
        let _ = power::dac_write(&mut i2c, 0).await;
        pid_state = power::PidState::default();
    }
}
