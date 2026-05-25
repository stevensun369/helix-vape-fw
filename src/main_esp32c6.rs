//! Entry point for the ESP32-C6 hardware.
//!
//! Responsibilities:
//! 1. Hardware initialization (clocks, pins, I2C).
//! 2. Shared resource allocation.
//! 3. Spawning the background tasks.

#![no_std]
#![no_main]

use esp_backtrace as _;

// Configuring shared bus for I2C
use embassy_embedded_hal::shared_bus::asynch::i2c::I2cDevice;
use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use embassy_sync::mutex::Mutex;

// Basic esp_hal imports
use embassy_time::{Duration, Timer};
use esp_hal::{
    clock::ClockControl,
    gpio::{AnyInput, AnyOutput, Io, Level, Pull},
    i2c::I2C,
    peripherals::Peripherals,
    prelude::*,
    rtc_cntl::{
        Rtc,
        sleep::{RtcSleepConfig, RtioWakeupSource, WakeupLevel},
    },
    system::SystemControl,
    timer::timg::TimerGroup,
};

use helix_fw::{config, log_info, persist::NoopConfigStore, state::DEVICE_STATE, tasks};
use static_cell::StaticCell;

/// Platform-specific task to handle the actual hardware shutdown sequence.
#[embassy_executor::task]
pub async fn esp32c6_shutdown_task(
    mut i2c: I2cDevice<'static, NoopRawMutex, I2C<'static, esp_hal::peripherals::I2C0, Async>>,
    mut rtc: Rtc<'static>,
    wakeup_pin: AnyInput<'static>,
) {
    loop {
        let should_shutdown = {
            let state = DEVICE_STATE.lock().await;
            state.should_shutdown
        };

        if should_shutdown {
            log_info!("System: Executing Deep Sleep Sequence");

            // 1. Turn OFF the OLED Display (0xAE command)
            let _ = i2c.write(config::I2C_ADDR_SSD1306, &[0x00, 0xAE]).await;

            // 2. Configure Wake-up Source (Fire Button on GPIO5)
            // Note: We need a slight delay to let I2C finish before pulling the plug.
            Timer::after(Duration::from_millis(50)).await;

            let wakeup_source = RtioWakeupSource::new(wakeup_pin, WakeupLevel::High);
            let sleep_config = RtcSleepConfig::deep();

            // 3. Enter Deep Sleep (This function does not return)
            rtc.sleep(&sleep_config, &[&wakeup_source]);
        }

        // Check every 100ms
        Timer::after(Duration::from_millis(100)).await;
    }
}

/// The entry point of the program.
/// We use the manual entry/executor setup to avoid symbol conflicts between
/// esp-hal-embassy and embassy-executor macros.
#[entry]
fn main() -> ! {
    // --- 1. Basic Hardware Boot ---
    let peripherals = Peripherals::take();
    let system = SystemControl::new(peripherals.SYSTEM);
    let clocks = ClockControl::boot_defaults(system.clock_control).freeze();

    // Initialize Embassy Timer
    let timg0 = TimerGroup::new_async(peripherals.TIMG0, &clocks);
    esp_hal_embassy::init(&clocks, timg0);

    let rtc = Rtc::new(peripherals.LPWR);

    if config::LOGGING_ENABLED {
        log_info!("Helix-FW: ESP32-C6 System Initialized");
    }

    // --- 2. GPIO Setup ---
    let io = Io::new(peripherals.GPIO, peripherals.IO_MUX);
    let en_pin = AnyOutput::new(io.pins.gpio4, Level::Low);

    // We need to clone the fire pin so it can be used for both tasks (monitoring and wakeup)
    // In esp-hal, AnyInput implements Clone.
    let fire_pin = AnyInput::new(io.pins.gpio5, Pull::None);
    let wakeup_pin = fire_pin.clone();

    let minus_pin = AnyInput::new(io.pins.gpio0, Pull::None);
    let plus_pin = AnyInput::new(io.pins.gpio1, Pull::None);
    let back_pin = AnyInput::new(io.pins.gpio2, Pull::None);
    let select_pin = AnyInput::new(io.pins.gpio3, Pull::None);

    // --- 3. I2C Bus Setup ---
    let i2c0 = I2C::new_async(
        peripherals.I2C0,
        io.pins.gpio6, // SDA
        io.pins.gpio7, // SCL
        400.kHz(),
        &clocks,
    );

    static I2C_BUS: StaticCell<
        Mutex<NoopRawMutex, I2C<esp_hal::peripherals::I2C0, esp_hal::Async>>,
    > = StaticCell::new();
    let i2c_bus = I2C_BUS.init(Mutex::new(i2c0));

    let i2c_sensing = I2cDevice::new(i2c_bus);
    let i2c_control = I2cDevice::new(i2c_bus);
    let i2c_shutdown = I2cDevice::new(i2c_bus);

    // --- 4. Executor Setup ---
    // We use esp_hal_embassy's executor which is optimized for the chip.
    static EXECUTOR: StaticCell<esp_hal_embassy::Executor> = StaticCell::new();
    let executor = EXECUTOR.init(esp_hal_embassy::Executor::new());

    executor.run(|spawner| {
        // --- 5. Spawning the Workers (Tasks) ---
        spawner
            .spawn(tasks::sensing::sensing_task(i2c_sensing))
            .unwrap();
        spawner
            .spawn(tasks::control::control_task(i2c_control, en_pin))
            .unwrap();
        spawner.spawn(tasks::fire::fire_task(fire_pin)).unwrap();
        spawner
            .spawn(tasks::input::input_task(
                minus_pin, plus_pin, back_pin, select_pin,
            ))
            .unwrap();

        // Spawn Power Management and Shutdown tasks
        spawner
            .spawn(tasks::power_mgmt::power_mgmt_task(NoopConfigStore))
            .unwrap();
        spawner
            .spawn(esp32c6_shutdown_task(i2c_shutdown, rtc, wakeup_pin))
            .unwrap();

        if config::LOGGING_ENABLED {
            log_info!("All tasks spawned. Firmware is running.");
        }
    })
}
