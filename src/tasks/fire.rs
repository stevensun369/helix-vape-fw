//! Async task for the Fire Button.

use crate::input;
use crate::log_info;
use crate::state::{DEVICE_STATE, FIRE_HELD};
use embassy_time::Instant;

#[cfg(any(feature = "esp32c6", feature = "stm32"))]
use esp_hal::gpio::AnyInput;

#[cfg(any(feature = "esp32c6", feature = "stm32"))]
#[embassy_executor::task]
pub async fn fire_task(mut pin: AnyInput<'static>) {
    let mut click_count = 0;
    let mut last_click = Instant::now();

    loop {
        pin.wait_for_high().await;
        let now = Instant::now();

        let (new_count, is_five_click) = input::process_click(last_click, now, click_count);
        click_count = new_count;
        last_click = now;

        if is_five_click {
            let mut state = DEVICE_STATE.lock().await;
            input::handle_five_click(&mut state);
            log_info!(
                "safety: Device {}",
                if state.config.is_locked {
                    "LOCKED"
                } else {
                    "UNLOCKED"
                }
            );
            click_count = 0;
            pin.wait_for_low().await;
            continue;
        }

        let is_allowed = {
            let mut state = DEVICE_STATE.lock().await;
            input::handle_fire_press(&mut state, now)
        };

        if is_allowed {
            FIRE_HELD.signal(true);
            pin.wait_for_low().await;
            FIRE_HELD.signal(false);
            let mut state = DEVICE_STATE.lock().await;
            input::handle_fire_release(&mut state, Instant::now());
        } else {
            pin.wait_for_low().await;
        }
    }
}
