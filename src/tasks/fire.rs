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
    // Click counter for five-click lock toggle.
    let mut click_count = 0;
    // Timestamp of last fire button press.
    let mut last_click = Instant::now();

    loop {
        // Block until the fire button is pressed.
        pin.wait_for_high().await;
        let now = Instant::now();

        // Update the five-click sequence state.
        let (new_count, is_five_click) = input::process_click(last_click, now, click_count);
        click_count = new_count;
        last_click = now;

        if is_five_click {
            // Toggle lock state and log for diagnostics.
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
            // Reset sequence so extra clicks don't retrigger immediately.
            click_count = 0;
            // Wait for release before accepting the next gesture.
            pin.wait_for_low().await;
            continue;
        }

        // Handle fire press and check if firing is allowed.
        let is_allowed = {
            let mut state = DEVICE_STATE.lock().await;
            input::handle_fire_press(&mut state, now)
        };

        if is_allowed {
            {
                let mut state = DEVICE_STATE.lock().await;
                state.is_firing = true;
            }
            // Signal control task to enter firing mode.
            FIRE_HELD.signal(());
            // Block until the button is released.
            pin.wait_for_low().await;
            {
                let mut state = DEVICE_STATE.lock().await;
                state.is_firing = false;
                // Allow UI transitions on release (e.g., exit summary/menu).
                input::handle_fire_release(&mut state, Instant::now());
            }
        } else {
            // Not allowed; just wait for release.
            pin.wait_for_low().await;
        }
    }
}
