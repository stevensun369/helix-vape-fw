// Task modules are the "nervous system" that orchestrate hardware.
pub mod control; // DAC + EN pin power control loop.
pub mod i2c_arbiter; // Central I2C arbiter.
pub mod display; // OLED renderer task.
pub mod fire; // Fire button + five-click lock gesture.
pub mod input; // K1-K4 menu input task.
pub mod power_mgmt; // Config persistence + sleep timer.
pub mod sensing; // ADC reads + probe scheduling.
