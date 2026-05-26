//! Central I2C arbiter task.
//!
//! Owns the I2C peripheral and serializes all bus access. DAC updates are
//! prioritized and handled as a "latest wins" signal, while other requests
//! are queued and responded to via dedicated signals.

use crate::config;
use crate::i2c_arbiter::{flush_display, handle_request, init_display};
use crate::i2c_bus::{DAC_COMMAND, DISPLAY_BUFFER, I2C_REQUESTS, I2C_WAKE};
use crate::power;
use embassy_time::Timer;

#[cfg(any(feature = "esp32c6", feature = "stm32"))]
use esp_hal::{Async, i2c::I2C, peripherals::I2C0};

/// Runs the I2C arbiter loop on the ESP32/STM32 target.
#[cfg(any(feature = "esp32c6", feature = "stm32"))]
#[embassy_executor::task]
pub async fn i2c_arbiter_task(mut i2c: I2C<'static, I2C0, Async>) {
    // Initialize DAC to a safe minimum output before any requests are processed.
    let safe_code = power::v_out_to_dac_code(config::VOUT_MIN_V);
    let _ = power::dac_write(&mut i2c, safe_code).await;

    // Initialize SSD1306 display before the first flush arrives.
    init_display(&mut i2c).await;

    loop {
        // Wait until any producer signals that work is ready.
        I2C_WAKE.wait().await;

        loop {
            // Highest priority: apply the most recent DAC command.
            if let Some(code) = DAC_COMMAND.try_take() {
                let _ = power::dac_write(&mut i2c, code).await;
                continue;
            }

            // Next priority: handle queued non-DAC requests.
            if let Ok(req) = I2C_REQUESTS.try_receive() {
                handle_request(&mut i2c, req).await;
                continue;
            }

            // Lowest priority: flush the most recent display buffer if present.
            if let Some(buffer) = DISPLAY_BUFFER.try_take() {
                flush_display(&mut i2c, &buffer).await;
                continue;
            }

            // Nothing left to do until the next wake signal.
            break;
        }

        // Small yield to prevent a tight loop if producers spam wakeups.
        Timer::after_micros(50).await;
    }
}
