//! Async task for Power Management (Deep Sleep timer).

use crate::persist::ConfigStore;
use crate::power::{self, PowerAction};
use crate::state::{DEVICE_STATE, SHUTDOWN_COMPLETE, SHUTDOWN_REQUEST};
use embassy_time::{Duration, Instant, Timer};

#[embassy_executor::task]
pub async fn power_mgmt_task(
    mut store: crate::persist::FlashConfigStore<esp_storage::FlashStorage>,
) {
    // --- INITIAL BOOT LOAD ---
    // Load persisted settings from Flash and update the global state.
    let initial_config = store.load().await;
    {
        let mut state = DEVICE_STATE.lock().await;
        state.config = initial_config;
    }

    // Use config for inactivity timeout before shutdown.
    let timeout = Duration::from_millis(crate::config::SLEEP_TIMEOUT_MS);

    loop {
        // Snapshot state to keep lock contention low.
        let (last_activity, is_dirty, config) = {
            let state = DEVICE_STATE.lock().await;
            (
                state.last_activity,
                state.config_dirty,
                state.config.clone(),
            )
        };

        match power::evaluate_power_state(Instant::now(), last_activity, is_dirty, timeout) {
            PowerAction::SaveConfig => {
                // Persist to flash; on success clear the dirty flag.
                if let Ok(_) = store.save(&config).await {
                    let mut state = DEVICE_STATE.lock().await;
                    state.config_dirty = false;
                }
                // Avoid busy looping by sleeping for a short duration.
                Timer::after(Duration::from_millis(100)).await;
            }
            PowerAction::Shutdown => {
                // Mark shutdown intent for diagnostics/UI.
                {
                    let mut state = DEVICE_STATE.lock().await;
                    state.should_shutdown = true;
                }
                // Handshake: request shutdown and wait for completion signal.
                SHUTDOWN_REQUEST.signal(());
                SHUTDOWN_COMPLETE.wait().await;
                // If sleep returns, clear the flag so we can retry later.
                let mut state = DEVICE_STATE.lock().await;
                state.should_shutdown = false;
            }
            PowerAction::None => {
                // Idle poll; low-frequency to save CPU.
                Timer::after(Duration::from_secs(1)).await;
            }
        }
    }
}
