//! Async task for Power Management (Deep Sleep timer).
//!
//! ### 📘 Physical Context:
//! This task runs in the background and monitors user activity.
//! If no buttons are pressed and no firing occurs for 60 seconds,
//! it signals the hardware to enter Deep Sleep to save battery.
//!
//! It also handles the "Safety Save" of settings to Flash before shutdown.

use crate::log_info;
use crate::persist::ConfigStore;
use crate::state::DEVICE_STATE;
use embassy_time::{Duration, Instant, Timer};

pub async fn power_mgmt_task<S: ConfigStore>(mut store: S) {
    // 60 seconds of inactivity allowed before shutdown.
    let timeout = Duration::from_secs(60);

    loop {
        // Snapshot the current activity state and dirty bit.
        let (last_activity, is_dirty, config) = {
            let state = DEVICE_STATE.lock().await;
            (
                state.last_activity,
                state.config_dirty,
                state.config.clone(),
            )
        };

        // --- SMART PERSISTENCE ---
        // If settings were changed but the user hasn't fired recently,
        // we auto-save here to ensure data isn't lost if the battery is pulled.
        if is_dirty {
            if let Ok(_) = store.save(&config).await {
                let mut state = DEVICE_STATE.lock().await;
                state.config_dirty = false;
                log_info!("power: auto-saved settings to flash");
            }
        }

        // --- DEEP SLEEP CHECK ---
        let now = Instant::now();
        if now.duration_since(last_activity) >= timeout {
            log_info!("power: 60s inactivity reached. Signaling shutdown.");

            // Set the global shutdown signal.
            // The platform-specific main loop will see this and enter Deep Sleep.
            {
                let mut state = DEVICE_STATE.lock().await;
                state.should_shutdown = true;
            }

            // Wait for hardware to physically cut power.
            Timer::after(Duration::from_secs(10)).await;
        } else {
            // Check once per second to minimize CPU wakeups.
            Timer::after(Duration::from_secs(1)).await;
        }
    }
}
