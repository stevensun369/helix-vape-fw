//! Async task for the Sensor system.

use crate::config;
use crate::safety;
use crate::sensing;
use crate::state::{DEVICE_STATE, FIRE_HELD, PROBE_REQUEST};
use embassy_embedded_hal::shared_bus::asynch::i2c::I2cDevice;
use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use embassy_time::{Duration, Instant, Ticker};

#[cfg(any(feature = "esp32c6", feature = "stm32"))]
use esp_hal::{Async, i2c::I2C, peripherals::I2C0};

#[cfg(any(feature = "esp32c6", feature = "stm32"))]
#[embassy_executor::task]
pub async fn sensing_task(mut i2c: I2cDevice<'static, NoopRawMutex, I2C<'static, I2C0, Async>>) {
    let mut ticker = Ticker::every(Duration::from_millis(config::SENSING_PERIOD_MS));
    let mut last_probe = Instant::now();
    let mut vbat_fault_count = 0u8;

    loop {
        let is_firing = FIRE_HELD.wait().await;

        if is_firing {
            if let Ok(readings) = sensing::perform_sensing(&mut i2c).await {
                let mut state = DEVICE_STATE.lock().await;
                sensing::process_firing_readings(readings, &mut state, &mut vbat_fault_count);
            }
        } else {
            let now = Instant::now();
            let force_probe = PROBE_REQUEST.signaled();
            let current_ui = {
                let s = DEVICE_STATE.lock().await;
                s.ui
            };

            if sensing::should_auto_probe(current_ui, last_probe, now, force_probe) {
                PROBE_REQUEST.reset();
                last_probe = now;

                if let Ok(r_cold) = sensing::probe_coil(&mut i2c).await {
                    let mut state = DEVICE_STATE.lock().await;
                    let probe_result = safety::evaluate_probe(r_cold);
                    sensing::handle_probe_result(probe_result, &mut state, now);
                }
            }
        }
        ticker.next().await;
    }
}
