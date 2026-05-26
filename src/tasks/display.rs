//! Async task for the OLED display.
//!
//! Renders into an `OledFramebuffer` (defined in `display_buffer.rs`) and
//! forwards the raw bytes to the I2C arbiter via `request_display_flush` only
//! when the content actually changed. Layout and draw calls live in `display.rs`.

use crate::config;
use crate::display;
use crate::display_buffer::OledFramebuffer;
use crate::i2c_bus::request_display_flush;
use crate::state::DEVICE_STATE;
use embassy_time::{Duration, Ticker};

#[cfg(any(feature = "esp32c6", feature = "stm32"))]
#[embassy_executor::task]
pub async fn display_task() {
    let mut ticker = Ticker::every(Duration::from_millis(config::DISPLAY_REFRESH_MS));
    let mut fb = OledFramebuffer::new();
    let mut prev = [0u8; config::OLED_BUFFER_SIZE];

    loop {
        let state = {
            let s = DEVICE_STATE.lock().await;
            s.clone()
        };

        fb.clear();
        display::render(&mut fb, &state);

        // Only flush when the frame content changed.
        if fb.buffer() != &prev {
            prev.copy_from_slice(fb.buffer());
            request_display_flush(fb.buffer());
        }

        ticker.next().await;
    }
}
