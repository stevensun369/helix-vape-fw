//! Shared I2C arbitration and request helpers.
//!
//! This module exposes a single request queue and response signals so all I2C
//! traffic is serialized by the arbiter task. It also provides helper functions
//! so tasks can request I2C work without holding the bus themselves.

use crate::{config, types::SensorReadings};
use embassy_sync::{
    blocking_mutex::raw::CriticalSectionRawMutex,
    channel::Channel,
    signal::Signal,
};

/// The kinds of I2C work the arbiter can execute.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum I2cRequest {
    /// Read ADC values and convert to physical units.
    PerformSensing,
    /// Run a low-power probe pulse and return coil resistance.
    ProbeCoil,
    /// Send the SSD1306 OLED "display off" command (0xAE).
    OledOff,
}

/// Wake signal to notify the arbiter that new work is available.
pub static I2C_WAKE: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// Latest DAC command; overwrite semantics keep only the newest value.
pub static DAC_COMMAND: Signal<CriticalSectionRawMutex, u16> = Signal::new();

/// Queue of non-DAC I2C requests.
pub static I2C_REQUESTS: Channel<CriticalSectionRawMutex, I2cRequest, 4> = Channel::new();

/// Response channel for sensing reads.
pub static SENSING_RESPONSE: Signal<CriticalSectionRawMutex, Option<SensorReadings>> = Signal::new();

/// Response channel for probe results.
pub static PROBE_RESPONSE: Signal<CriticalSectionRawMutex, Option<f32>> = Signal::new();

/// Response channel for OLED off command completion.
pub static OLED_RESPONSE: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// Latest OLED framebuffer to be flushed by the arbiter.
pub static DISPLAY_BUFFER: Signal<CriticalSectionRawMutex, [u8; config::OLED_BUFFER_SIZE]> =
    Signal::new();

/// Send a DAC code to the arbiter and wake it immediately.
pub fn request_dac(code: u16) {
    DAC_COMMAND.signal(code);
    I2C_WAKE.signal(());
}

/// Request a sensing cycle and wait for the response.
pub async fn request_sensing() -> Option<SensorReadings> {
    SENSING_RESPONSE.reset();
    I2C_REQUESTS.send(I2cRequest::PerformSensing).await;
    I2C_WAKE.signal(());
    SENSING_RESPONSE.wait().await
}

/// Request a probe cycle and wait for the response.
pub async fn request_probe() -> Option<f32> {
    PROBE_RESPONSE.reset();
    I2C_REQUESTS.send(I2cRequest::ProbeCoil).await;
    I2C_WAKE.signal(());
    PROBE_RESPONSE.wait().await
}

/// Request OLED shutdown and wait for confirmation.
pub async fn request_oled_off() {
    OLED_RESPONSE.reset();
    I2C_REQUESTS.send(I2cRequest::OledOff).await;
    I2C_WAKE.signal(());
    OLED_RESPONSE.wait().await
}

/// Request a display flush with the latest framebuffer contents.
pub fn request_display_flush(buffer: &[u8; config::OLED_BUFFER_SIZE]) {
    DISPLAY_BUFFER.signal(*buffer);
    I2C_WAKE.signal(());
}
