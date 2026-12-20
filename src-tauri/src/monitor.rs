use std::sync::Arc;
use std::time::Duration;

use tokio::time::MissedTickBehavior;

use crate::manager::BridgeManager;

/// Polls the local devices and the auto-connect preference every two seconds.
///
/// The remote side is not polled from here: the tunnel's own supervision loop
/// reports the workspace device list, which avoids one SSH session per tick.
pub fn spawn(manager: Arc<BridgeManager>) {
    tauri::async_runtime::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(2));
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);

        loop {
            ticker.tick().await;
            manager.tick().await;
        }
    });
}
