use crate::types::DeviceState;
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, mutex::Mutex, signal::Signal};

pub static DEVICE_STATE: Mutex<CriticalSectionRawMutex, DeviceState> =
    Mutex::new(DeviceState::boot_default());

pub static FIRE_HELD: Signal<CriticalSectionRawMutex, bool> = Signal::new();

pub static PROBE_REQUEST: Signal<CriticalSectionRawMutex, bool> = Signal::new();
