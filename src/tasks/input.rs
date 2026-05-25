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
    let mut select_pressed_at = None;
    let mut was_pressed = false;

    loop {
        Timer::after(Duration::from_millis(config::DEBOUNCE_MS)).await;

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
            let mut state = DEVICE_STATE.lock().await;
            let old_config = state.config.clone();
            input::apply_system_effects(&ev, &mut state, Instant::now());
            state.ui = input::transition(state.ui.clone(), ev, &mut state.config);
            if state.config != old_config {
                state.config_dirty = true;
            }
        }
    }
}
