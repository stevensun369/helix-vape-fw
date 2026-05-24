//! Async task for the OLED Display.
//!
//! Responsibilities:
//! 1. Periodically refreshing the SSD1306 display (10Hz).
//! 2. Fetching the latest system state for the renderer.

use crate::config;
use crate::display;
use crate::state::DEVICE_STATE;
use embassy_time::{Duration, Ticker};
use embedded_graphics::pixelcolor::BinaryColor;
use embedded_graphics::prelude::*;
use ssd1306::{Ssd1306, mode::BufferedGraphicsMode, prelude::*};

/// Main display refresh loop.
///
/// Physical Mapping:
/// - `display`: The physical SSD1306 driver instance.
pub async fn display_task<DI, SIZE>(mut display: Ssd1306<DI, SIZE, BufferedGraphicsMode<SIZE>>)
where
    DI: WriteOnlyDataCommand,
    SIZE: DisplaySize,
{
    // A Ticker ensures exactly 10 updates per second (100ms interval).
    let mut ticker = Ticker::every(Duration::from_millis(config::DISPLAY_REFRESH_MS));

    loop {
        // Step 1: Capture a snapshot of the device state.
        // We use a local clone to minimize the time we hold the Mutex lock.
        let state = {
            let s = DEVICE_STATE.lock().await;
            s.clone()
        };

        // Step 2: Clear the internal memory buffer (OLED RAM).
        display.clear(BinaryColor::Off).unwrap();

        // Step 3: Draw the UI elements into the buffer.
        // (Logic for what to draw is in src/display.rs)
        display::render(&mut display, &state);

        // Step 4: Flush the buffer to the physical OLED screen over I2C.
        display.flush().unwrap();

        // Step 5: Sleep until the next 100ms interval.
        ticker.next().await;
    }
}
