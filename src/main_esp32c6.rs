//! Entry point for the ESP32-C6 hardware.
//!
//! Responsibilities:
//! 1. Hardware initialization (clocks, pins, I2C).
//! 2. Shared resource allocation.
//! 3. Spawning the background tasks.

#![no_std]
#![no_main]

// defmt provides high-speed, binary logging over the debug probe (RTT).
use defmt::*;
use defmt_rtt as _;
use panic_probe as _; // If the MCU crashes, it sends the crash report over RTT.

use embassy_embedded_hal::shared_bus::asynch::i2c::I2cDevice;
use embassy_executor::Spawner;
use embassy_sync::blocking_mutex::raw::NoopRawMutex;
use embassy_sync::mutex::Mutex;

use esp_hal::{
    gpio::{Input, Output, Pull},
    i2c::I2c,
    peripherals::I2C0,
    prelude::*,
    timer::timg::TimerGroup,
};
// esp_hal_embassy is the bridge that lets us use async/await on ESP32.
use esp_hal_embassy::{self as _, main};

use helix_fw::{config, tasks};

/// The actual entry point of the chip.
#[main]
async fn main(spawner: Spawner) {
    // --- 1. Basic Hardware Boot ---
    let peripherals = esp_hal::init(esp_hal::Config::default());
    let timg0 = TimerGroup::new(peripherals.TIMG0);
    esp_hal_embassy::init(timg0.timer0);

    if config::LOGGING_ENABLED {
        info!("Helix-FW: ESP32-C6 System Initialized");
    }

    // --- 2. GPIO Setup (LM5175 & Buttons) ---

    // LM5175 Enable (GPIO4).
    // CRITICAL: We start it at Low (Disabled) for safety.
    let en_pin = Output::new(peripherals.GPIO4, esp_hal::gpio::Level::Low);

    // Fire Button (GPIO5).
    // Pulled None because the user indicated an external circuit handles this.
    let fire_pin = Input::new(peripherals.GPIO5, Pull::None);

    // UI Navigation Buttons
    let minus_pin = Input::new(peripherals.GPIO0, Pull::None);
    let plus_pin = Input::new(peripherals.GPIO1, Pull::None);
    let back_pin = Input::new(peripherals.GPIO2, Pull::None);
    let select_pin = Input::new(peripherals.GPIO3, Pull::None);

    // --- 3. I2C Bus Setup ---
    // Single shared bus for ADC (0x48), DAC (0x60), and OLED (0x3C).
    let i2c0 = I2c::new(
        peripherals.I2C0,
        peripherals.GPIO6, // SDA
        peripherals.GPIO7, // SCL
        400_kHz(),         // "Fast Mode" I2C
    );

    // This Mutex allows multiple tasks to use the same I2C bus safely.
    let i2c_bus: Mutex<NoopRawMutex, _> = Mutex::new(i2c0);

    // Create virtual I2C "handles" for each task.
    // They look like a real I2C bus but they go through the Mutex.
    let i2c_sensing = I2cDevice::new(&i2c_bus);
    let i2c_control = I2cDevice::new(&i2c_bus);
    // let i2c_display = I2cDevice::new(&i2c_bus);

    // --- 4. Spawning the Workers (Tasks) ---

    // sensing_task: Reads ADC counts and calculates physics.
    spawner
        .spawn(tasks::sensing::sensing_task(i2c_sensing))
        .unwrap();

    // control_task: Manages the DAC and the LM5175 power gate.
    spawner
        .spawn(tasks::control::control_task(i2c_control, en_pin))
        .unwrap();

    // fire_task: Fast-reactive button watcher.
    spawner.spawn(tasks::fire::fire_task(fire_pin)).unwrap();

    // input_task: Handles menu navigation and debouncing.
    spawner
        .spawn(tasks::input::input_task(
            minus_pin, plus_pin, back_pin, select_pin,
        ))
        .unwrap();

    if config::LOGGING_ENABLED {
        info!("All tasks spawned. Firmware is running.");
    }
}
