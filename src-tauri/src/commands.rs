use std::sync::Arc;

use tauri::State;

use crate::adb_local::{self, AndroidDevice};
use crate::coder_cli::{self, CoderWorkspace};
use crate::environment::{self, EnvironmentInfo};
use crate::manager::{BridgeManager, BridgeStatus};

fn describe(err: impl std::fmt::Display) -> String {
    err.to_string()
}

#[tauri::command]
pub async fn get_devices() -> Result<Vec<AndroidDevice>, String> {
    adb_local::list_available_devices().await.map_err(describe)
}

#[tauri::command]
pub async fn get_workspaces() -> Result<Vec<CoderWorkspace>, String> {
    coder_cli::list_workspaces().await.map_err(describe)
}

#[tauri::command]
pub async fn get_environment() -> EnvironmentInfo {
    environment::collect_environment().await
}

#[tauri::command]
pub async fn get_bridge_status(
    state: State<'_, Arc<BridgeManager>>,
) -> Result<BridgeStatus, String> {
    let manager = state.inner().clone();
    Ok(manager.snapshot().await)
}

#[tauri::command]
pub async fn connect_bridge(
    state: State<'_, Arc<BridgeManager>>,
    serial: String,
    workspace: String,
) -> Result<(), String> {
    let manager = state.inner().clone();
    manager.connect(serial, workspace).await.map_err(describe)
}

#[tauri::command]
pub async fn disconnect_bridge(state: State<'_, Arc<BridgeManager>>) -> Result<(), String> {
    let manager = state.inner().clone();
    manager.disconnect().await.map_err(describe)
}

#[tauri::command]
pub async fn set_auto_connect(
    state: State<'_, Arc<BridgeManager>>,
    enabled: bool,
) -> Result<(), String> {
    let manager = state.inner().clone();
    manager.set_auto_connect(enabled).await.map_err(describe)
}

#[tauri::command]
pub fn show_window(app: tauri::AppHandle) {
    crate::tray::show_main(&app);
}
