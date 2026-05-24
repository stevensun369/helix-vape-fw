//! Async task for the Sensor system.
//!
//! ### 📘 Physical Context:
//! This task is the "Eyes" of the device. It handles:
//! 1. **ADC Monitoring:** Reading Battery (Vbat), Output (Vout), and Current (Shunt).
//! 2. **Temperature Estimation:** Calculating real-time coil temp using TCR math.
//! 3. **Smart Fault Filtering:** To prevent "jittery" shutdowns (where the device
//!    turns off/on rapidly when the battery is near empty), we use a sample buffer.
//!    We require 3 consecutive low readings before triggering a shutdown.

use crate::config;
use crate::power;
use crate::safety;
use crate::sensing;
use crate::state::{DEVICE_STATE, FIRE_HELD, PROBE_REQUEST};
use crate::types::{SafetyFault, UiState};
use embassy_time::{Duration, Instant, Ticker};
use embedded_hal_async::i2c::I2c;

/// Main sensing loop. Runs forever.
pub async fn sensing_task<I: I2c>(mut i2c: I) {
    // A Ticker ensures a rock-steady 20Hz (50ms) sample rate while firing.
    let mut ticker = Ticker::every(Duration::from_millis(config::SENSING_PERIOD_MS));
    let mut last_probe = Instant::now();

    // Counter for the Battery Low debounce logic.
    let mut vbat_fault_count = 0;

    loop {
        // wait() is non-blocking; this task sleeps until the Fire button is pressed.
        let is_firing = FIRE_HELD.wait().await;

        if is_firing {
            // --- HIGH SPEED SAMPLING MODE ---
            if let Ok(mut readings) = sensing::perform_sensing(&mut i2c).await {
                let mut state = DEVICE_STATE.lock().await;

                // 1. Calculate temperature if we are in TC mode and have a cold-res calibration.
                if state.config.material.is_tc() && state.r_cold_ohm > 0.01 {
                    readings.coil_temp_c = power::estimate_temp(
                        readings.coil_resistance_ohm,
                        state.r_cold_ohm,
                        state.config.material,
                    );
                }

                // 2. Perform Safety Checks.
                if let Some(fault) = safety::check(&readings, Instant::now()) {
                    if fault == SafetyFault::BatteryLow {
                        // 🔍 SMART FILTER: Increment count rather than shutting down instantly.
                        vbat_fault_count += 1;
                        if vbat_fault_count >= 3 {
                            state.fault = Some(fault);
                        }
                    } else {
                        // Short Circuit or Timeout are too dangerous to wait; kill power NOW.
                        state.fault = Some(fault);
                    }
                } else {
                    // Reset the filter if the battery voltage recovers.
                    vbat_fault_count = 0;
                }

                // 3. Update the global state with the new physical data.
                state.readings = readings;
            }
        } else {
            // --- IDLE / BACKGROUND MODE ---
            let now = Instant::now();
            let force_probe = PROBE_REQUEST.signaled();

            // Check the coil resistance every 2 seconds (or if the user clicked "NEW COIL").
            if force_probe
                || now.duration_since(last_probe).as_millis() as u64 > config::COIL_DETECT_PERIOD_MS
            {
                PROBE_REQUEST.reset();
                last_probe = now;

                // Briefly pulse the DAC and read the ADC.
                if let Ok(r_cold) = sensing::probe_coil(&mut i2c).await {
                    let mut state = DEVICE_STATE.lock().await;
                    let prev_fault = state.fault;

                    match safety::evaluate_probe(r_cold) {
                        Ok(r) => {
                            // 🔍 AUTO-DETECTION:
                            // If we didn't have a coil before, but we found one now,
                            // trigger the "NEW COIL?" prompt for the user.
                            if prev_fault == Some(SafetyFault::NoCoil) && r > 0.01 {
                                state.ui = UiState::NewCoilDetected;
                            }
                            state.r_cold_ohm = r;
                            state.fault = None;
                        }
                        Err(fault) => {
                            state.fault = Some(fault);
                            state.r_cold_ohm = 0.0;
                        }
                    }
                }
            }
        }

        // Yield back to the executor for the remainder of the 50ms period.
        ticker.next().await;
    }
}
