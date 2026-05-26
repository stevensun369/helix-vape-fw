//! Async task for the UI Menu and Button inputs.

use crate::config;
use crate::input;
use crate::log_info;
use crate::state::DEVICE_STATE;
use embassy_time::{Duration, Instant, Timer};

#[cfg(any(feature = "esp32c6", feature = "stm32"))]
use esp_hal::gpio::AnyInput;

#[cfg(any(feature = "esp32c6", feature = "stm32"))]
#[embassy_executor::task]
pub async fn input_task(
    minus: AnyInput<'static>,
    plus: AnyInput<'static>,
    back: AnyInput<'static>,
    select: AnyInput<'static>,
) {
    // Tracks select-button press timing for long-press detection.
    let mut select_pressed_at = None;
    // Debounce guard to avoid multiple events from one press.
    let mut was_pressed = false;

    loop {
        // Debounce period for mechanical button bounce.
        Timer::after(Duration::from_millis(config::DEBOUNCE_MS)).await;

        // Sample all buttons and evaluate the gesture.
        let event = input::evaluate_buttons(
            minus.is_high(),
            plus.is_high(),
            back.is_high(),
            select.is_high(),
            Instant::now(),
            &mut select_pressed_at,
            &mut was_pressed,
        );

        if let Some(ev) = event {
            if config::LOGGING_ENABLED {
                log_info!("input: event: {:?}", ev);
            }
            // Snapshot config to detect changes.
            let mut state = DEVICE_STATE.lock().await;
            let old_config = state.config.clone();
            // Update global side effects (last activity, probe requests).
            input::apply_system_effects(&ev, &mut state, Instant::now());
            // Drive UI state machine transitions.
            state.ui = input::transition(state.ui.clone(), ev, &mut state.config);
            if state.config != old_config {
                // Mark config dirty so power manager can persist it.
                state.config_dirty = true;
            }
        }
    }
}
