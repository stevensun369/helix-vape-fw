//! Async task for the Power Control loop.

use crate::config;
use crate::i2c_bus::request_dac;
use crate::power;
use crate::state::{DEVICE_STATE, FIRE_HELD};
use embassy_time::{Duration, Instant};

#[cfg(any(feature = "esp32c6", feature = "stm32"))]
use esp_hal::gpio::AnyOutput;

#[cfg(any(feature = "esp32c6", feature = "stm32"))]
#[embassy_executor::task]
pub async fn control_task(mut en_pin: AnyOutput<'static>) {
    // PID state lives across iterations to preserve integral behavior while firing.
    let mut pid_state = power::PidState::default();
    let safe_code = power::v_out_to_dac_code(config::VOUT_MIN_V);
    // Ensure the power stage is disabled on task start.
    let _ = en_pin.set_low();
    // Set DAC to the safe inverse-mapped minimum output (1.0V).
    request_dac(safe_code);

    loop {
        let (is_firing, is_probing) = {
            let state = DEVICE_STATE.lock().await;
            (state.is_firing, state.is_probing)
        };

        if !is_firing {
            if is_probing {
                // Enable EN for probe measurement
                let _ = en_pin.set_high();
                // Wait until probing is done
                loop {
                    let probing = {
                        let state = DEVICE_STATE.lock().await;
                        state.is_probing
                    };
                    if !probing {
                        break;
                    }
                    embassy_time::Timer::after_millis(5).await;
                }
                let _ = en_pin.set_low();
                request_dac(safe_code);
                continue;
            }

            // Safety: force off between firing cycles.
            let _ = en_pin.set_low();
            request_dac(safe_code);
            pid_state = power::PidState::default();
            // Wait for FIRE_HELD to be signaled (wake up).
            FIRE_HELD.wait().await;
            continue;
        }

        // Validate that the logic layer authorizes a puff (no fault, valid coil).
        let is_authorized = {
            let state = DEVICE_STATE.lock().await;
            power::should_start_puff(&state)
        };

        if !is_authorized {
            // Abort if the logic rejects the puff.
            // Yield so we don't spin wildly while button is held but not authorized.
            embassy_time::Timer::after_millis(20).await;
            continue;
        }

        // Start timing the puff for UI summary and safety analytics.
        let fire_start = Instant::now();
        let mut peak_temp: f32 = 0.0;
        // Enable the LM5175 power stage.
        let _ = en_pin.set_high();

        // Snapshot coil resistance and wattage target once at start.
        let (r_cold, target_watts) = {
            let state = DEVICE_STATE.lock().await;
            (state.r_cold_ohm, state.config.target_watts)
        };
        // Open-loop DAC code for wattage mode.
        let open_loop_dac_code = power::watts_to_dac_code(target_watts, r_cold);

        loop {
            let is_still_firing = {
                let state = DEVICE_STATE.lock().await;
                state.is_firing
            };
            if !is_still_firing {
                break;
            }
            // Pull latest readings and config without holding the lock long.
            let (readings, config, current_fault) = {
                let s = DEVICE_STATE.lock().await;
                (s.readings, s.config.clone(), s.fault)
            };
            if current_fault.is_some() {
                // Abort output if a safety fault is present.
                break;
            }
            // Track peak temperature for the puff summary.
            peak_temp = peak_temp.max(readings.coil_temp_c);

            // Closed-loop PID for TC modes, open-loop for wattage mode.
            let dac_code = if config.material.is_tc() {
                power::pid_step(
                    config.target_temp_c,
                    readings.coil_temp_c,
                    config.target_watts,
                    r_cold,
                    config.material,
                    &mut pid_state,
                )
            } else {
                open_loop_dac_code
            };

            // Update DAC command to drive the regulator feedback pin.
            request_dac(dac_code);
            // 100Hz control loop pacing.
            embassy_time::Timer::after(Duration::from_millis(10)).await;
        }

        // Compute the puff duration once firing ends.
        let duration = Instant::now().duration_since(fire_start).as_millis() as u32;
        {
            let mut state = DEVICE_STATE.lock().await;
            // Store puff summary and update UI if needed.
            power::finalize_puff(duration, peak_temp, &mut state);
        }
        // Power stage off and DAC reset after every puff.
        let _ = en_pin.set_low();
        request_dac(safe_code);
        // Reset PID state so the next puff starts clean.
        pid_state = power::PidState::default();
    }
}
