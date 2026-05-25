//! Async task for the Power Control loop.

use crate::power;
use crate::state::{DEVICE_STATE, FIRE_HELD};
use embassy_embedded_hal::shared_bus::asynch::i2c::I2cDevice;
use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use embassy_time::{Duration, Instant};

#[cfg(any(feature = "esp32c6", feature = "stm32"))]
use esp_hal::{Async, gpio::AnyOutput, i2c::I2C, peripherals::I2C0};

#[cfg(any(feature = "esp32c6", feature = "stm32"))]
#[embassy_executor::task]
pub async fn control_task(
    mut i2c: I2cDevice<'static, NoopRawMutex, I2C<'static, I2C0, Async>>,
    mut en_pin: AnyOutput<'static>,
) {
    let mut pid_state = power::PidState::default();
    let _ = en_pin.set_low();
    let _ = power::dac_write(&mut i2c, 3723).await;

    loop {
        if !FIRE_HELD.wait().await {
            let _ = en_pin.set_low();
            let _ = power::dac_write(&mut i2c, 3723).await;
            pid_state = power::PidState::default();
            continue;
        }

        let is_authorized = {
            let state = DEVICE_STATE.lock().await;
            power::should_start_puff(&state)
        };

        if !is_authorized {
            FIRE_HELD.reset();
            continue;
        }

        let fire_start = Instant::now();
        let mut peak_temp: f32 = 0.0;
        let _ = en_pin.set_high();

        let (r_cold, target_watts) = {
            let state = DEVICE_STATE.lock().await;
            (state.r_cold_ohm, state.config.target_watts)
        };
        let open_loop_dac_code = power::watts_to_dac_code(target_watts, r_cold);

        while FIRE_HELD.signaled() {
            let (readings, config, current_fault) = {
                let s = DEVICE_STATE.lock().await;
                (s.readings, s.config.clone(), s.fault)
            };
            if current_fault.is_some() {
                break;
            }
            peak_temp = peak_temp.max(readings.coil_temp_c);

            let dac_code = if config.material.is_tc() {
                power::pid_step(
                    config.target_temp_c,
                    readings.coil_temp_c,
                    config.target_watts,
                    r_cold,
                    config.material,
                    &mut pid_state,
                )
            } else {
                open_loop_dac_code
            };

            let _ = power::dac_write(&mut i2c, dac_code).await;
            embassy_time::Timer::after(Duration::from_millis(10)).await;
        }

        let duration = Instant::now().duration_since(fire_start).as_millis() as u32;
        {
            let mut state = DEVICE_STATE.lock().await;
            power::finalize_puff(duration, peak_temp, &mut state);
        }
        let _ = en_pin.set_low();
        let _ = power::dac_write(&mut i2c, 3723).await;
        pid_state = power::PidState::default();
    }
}
