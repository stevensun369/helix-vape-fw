//! Async task for the UI Menu and Button inputs.
//!
//! ### 📘 Physical Context:
//! This task manages the 4 navigation buttons (K1-K4).
//! It handles:
//! 1. **Debouncing:** Filtering out electrical noise.
//! 2. **Double-functionality:** Detecting clicks vs. long-holds.
//! 3. **Activity Heartbeat:** Reseting the 60s Deep Sleep timer on every press.
//! 4. **Smart Persistence:** Marking settings as "dirty" so they get saved to Flash.

use crate::config;
use crate::input;
use crate::log_info;
use crate::state::{DEVICE_STATE, PROBE_REQUEST};
use crate::types::{ButtonEvent, UiState};
use embassy_time::{Duration, Instant, Timer};
use embedded_hal::digital::InputPin;
use embedded_hal_async::digital::Wait;

/// Main input loop.
pub async fn input_task<M, P, B, S>(mut minus: M, mut plus: P, mut back: B, mut select: S)
where
    M: Wait + InputPin,
    P: Wait + InputPin,
    B: Wait + InputPin,
    S: Wait + InputPin,
{
    loop {
        // --- STEP 1: DEBOUNCE ---
        Timer::after(Duration::from_millis(config::DEBOUNCE_MS)).await;

        let m_high = minus.is_high().unwrap_or(false);
        let p_high = plus.is_high().unwrap_or(false);
        let b_high = back.is_high().unwrap_or(false);
        let s_high = select.is_high().unwrap_or(false);

        // --- STEP 2: GESTURE DETECTION ---
        let event = if m_high {
            Some(ButtonEvent::MinusShort)
        } else if p_high {
            Some(ButtonEvent::PlusShort)
        } else if b_high {
            Some(ButtonEvent::BackShort)
        } else if s_high {
            // K4 (Select) has a special "Hold to Enter Menu" gesture.
            let start = Instant::now();
            while select.is_high().unwrap_or(false) {
                if Instant::now().duration_since(start).as_millis() as u64 > config::LONG_PRESS_MS {
                    break; // Long press detected (600ms)
                }
                Timer::after(Duration::from_millis(10)).await;
            }

            if Instant::now().duration_since(start).as_millis() as u64 > config::LONG_PRESS_MS {
                Some(ButtonEvent::SelectLong)
            } else {
                Some(ButtonEvent::SelectShort)
            }
        } else {
            None
        };

        // --- STEP 3: LOGIC PROCESSING ---
        if let Some(ev) = event {
            // Heartbeat: Reset the sleep timer.
            {
                let mut state = DEVICE_STATE.lock().await;
                state.last_activity = Instant::now();
            }

            if config::LOGGING_ENABLED {
                log_info!("input: button event detected: {:?}", ev);
            }

            let mut state = DEVICE_STATE.lock().await;
            let old_config = state.config.clone();

            // TRIGGER PROBE ON "YES" (K3/K4) during the New Coil Detected popup.
            if state.ui == UiState::NewCoilDetected
                && (ev == ButtonEvent::BackShort
                    || ev == ButtonEvent::SelectShort
                    || ev == ButtonEvent::SelectLong)
            {
                state.r_cold_ohm = 0.0;
                PROBE_REQUEST.signal(true); // Tell sensing_task to run a physical pulse.
            }

            // Run the state machine transition (Logic is in src/input.rs).
            state.ui = input::transition(state.ui.clone(), ev, &mut state.config);

            // SET DIRTY BIT (If any settings like Watts or Material changed).
            // This tells the persistence task to commit these values to Flash.
            if state.config != old_config {
                state.config_dirty = true;
            }

            // --- STEP 4: RELEASE PROTECTION ---
            // Wait for user to lift their finger before allowing the next click.
            while minus.is_high().unwrap_or(false)
                || plus.is_high().unwrap_or(false)
                || back.is_high().unwrap_or(false)
                || select.is_high().unwrap_or(false)
            {
                Timer::after(Duration::from_millis(10)).await;
            }
        }
    }
}
