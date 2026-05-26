use crate::types::DeviceState;
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, mutex::Mutex, signal::Signal};

// Global state is guarded by a critical-section mutex to ensure IRQ-safe access.
pub static DEVICE_STATE: Mutex<CriticalSectionRawMutex, DeviceState> =
    Mutex::new(DeviceState::boot_default());

// Fire button state communicated between tasks without busy-waiting.
pub static FIRE_HELD: Signal<CriticalSectionRawMutex, ()> = Signal::new();

// Probe requests are signaled by UI and handled by the sensing task.
pub static PROBE_REQUEST: Signal<CriticalSectionRawMutex, bool> = Signal::new();

// Shutdown handshake: request from power_mgmt and completion from shutdown task.
pub static SHUTDOWN_REQUEST: Signal<CriticalSectionRawMutex, ()> = Signal::new();
pub static SHUTDOWN_COMPLETE: Signal<CriticalSectionRawMutex, ()> = Signal::new();
