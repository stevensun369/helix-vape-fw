//! Async task for the Sensor system.

use crate::config;
use crate::i2c_bus::{request_probe, request_sensing};
use crate::safety;
use crate::sensing;
use crate::state::{DEVICE_STATE, FIRE_HELD, PROBE_REQUEST};
use embassy_time::{Duration, Instant, Ticker};

#[cfg(any(feature = "esp32c6", feature = "stm32"))]
#[embassy_executor::task]
pub async fn sensing_task() {
    // 20Hz sensing while firing; also used as the main loop cadence.
    let mut ticker = Ticker::every(Duration::from_millis(config::SENSING_PERIOD_MS));
    // Last time a passive probe was executed.
    let mut last_probe = Instant::now();
    // Battery low filter counter (requires 3 consecutive samples).
    let mut vbat_fault_count = 0u8;
    // Fire start timestamp used for safety timeout tracking.
    let mut fire_started_at: Option<Instant> = None;

    loop {
        let is_firing = {
            let state = DEVICE_STATE.lock().await;
            state.is_firing
        };

        if is_firing {
            let start = fire_started_at.get_or_insert_with(Instant::now);
            // Active firing path: read sensors continuously and update state.
            if let Some(readings) = request_sensing().await {
                let now = Instant::now();
                let mut state = DEVICE_STATE.lock().await;
                sensing::process_firing_readings(
                    readings,
                    &mut state,
                    &mut vbat_fault_count,
                    *start,
                    now,
                );
            }
        } else {
            fire_started_at = None;
            let now = Instant::now();
            // Force probe is triggered by UI actions (e.g., coil re-measure).
            let force_probe = PROBE_REQUEST.signaled();
            let current_ui = {
                let s = DEVICE_STATE.lock().await;
                s.ui
            };

            // Passive probing when idle or explicitly requested.
            if sensing::should_auto_probe(current_ui, last_probe, now, force_probe) {
                PROBE_REQUEST.reset();
                last_probe = now;

                // Perform a low-power probe and validate the coil.
                // Request EN pin enablement from control task.
                {
                    let mut state = DEVICE_STATE.lock().await;
                    state.is_probing = true;
                }
                FIRE_HELD.signal(()); // Wake up control_task

                // Yield to let control_task enable the EN pin
                embassy_time::Timer::after_millis(5).await;

                if let Some(r_cold) = request_probe().await {
                    let mut state = DEVICE_STATE.lock().await;
                    let probe_result = safety::evaluate_probe(r_cold);
                    sensing::handle_probe_result(probe_result, &mut state, now);
                }

                // Release EN pin
                {
                    let mut state = DEVICE_STATE.lock().await;
                    state.is_probing = false;
                }
                FIRE_HELD.signal(()); // Wake up control_task to disable EN
            }
        }
        // Maintain fixed loop cadence.
        ticker.next().await;
    }
}
