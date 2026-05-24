//! Async task for the Fire Button.
//!
//! ### 📘 Physical Context:
//! Implements the industry-standard "5-Click Lock" pattern.
//! It watches GPIO5 for rapid presses and toggles the `is_locked` bit in RAM.

use crate::log_info;
use crate::state::{DEVICE_STATE, FIRE_HELD};
use embassy_time::Instant;
use embedded_hal_async::digital::Wait;

pub async fn fire_task<P: Wait>(mut pin: P) {
    let mut click_count = 0;
    let mut last_click = Instant::now();

    loop {
        // Step 1: Wait for a press (Active High)
        if let Err(_) = pin.wait_for_high().await {
            continue;
        }

        let now = Instant::now();

        // --- ACTIVITY TRACKING ---
        // Every button press resets the 60s Deep Sleep timer.
        {
            let mut state = DEVICE_STATE.lock().await;
            state.last_activity = now;
        }

        // --- CLICK COUNTING LOGIC (5-Click Lock) ---
        // If this click is within 500ms of the last one, it counts toward a sequence.
        if now.duration_since(last_click).as_millis() < 500 {
            click_count += 1;
        } else {
            click_count = 1; // Sequence broken, reset count to 1
        }
        last_click = now;

        if click_count >= 5 {
            let mut state = DEVICE_STATE.lock().await;
            state.config.is_locked = !state.config.is_locked;
            state.config_dirty = true; // Signal persistence layer to save to flash
            log_info!(
                "safety: Device {}",
                if state.config.is_locked {
                    "LOCKED"
                } else {
                    "UNLOCKED"
                }
            );
            click_count = 0;
            // Wait for release before continuing
            let _ = pin.wait_for_low().await;
            continue;
        }

        // --- NORMAL FIRING LOGIC ---
        // We only allow power if:
        // 1. There are no safety faults (Short, No Coil, Low Bat).
        // 2. The device is not in "Pocket Lock" mode.
        let (can_fire, is_locked) = {
            let state = DEVICE_STATE.lock().await;
            (
                state.fault.is_none() && state.r_cold_ohm > 0.01,
                state.config.is_locked,
            )
        };

        if can_fire && !is_locked {
            FIRE_HELD.signal(true);
            // Wait for user to release the button
            let _ = pin.wait_for_low().await;
            FIRE_HELD.signal(false);
        } else {
            // Wait for release even if lockout is active to prevent noise
            let _ = pin.wait_for_low().await;
        }
    }
}
