//! Async task for Power Management (Deep Sleep timer).

use crate::persist::ConfigStore;
use crate::power::{self, PowerAction};
use crate::state::DEVICE_STATE;
use embassy_time::{Duration, Instant, Timer};

pub async fn power_mgmt_task<S: ConfigStore>(mut store: S) {
    let timeout = Duration::from_secs(60);
    loop {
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
                if let Ok(_) = store.save(&config).await {
                    let mut state = DEVICE_STATE.lock().await;
                    state.config_dirty = false;
                }
            }
            PowerAction::Shutdown => {
                let mut state = DEVICE_STATE.lock().await;
                state.should_shutdown = true;
                Timer::after(Duration::from_secs(10)).await;
            }
            PowerAction::None => {
                Timer::after(Duration::from_secs(1)).await;
            }
        }
    }
}
