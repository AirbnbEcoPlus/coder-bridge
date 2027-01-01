use std::sync::Arc;

use tauri::State;

use crate::adb_local::{self, AndroidDevice, MdnsService};
use crate::coder_cli::{self, CoderWorkspace};
use crate::environment::{self, EnvironmentInfo};
use crate::manager::{BridgeManager, BridgeStatus, LogLevel};
use crate::tools::ToolManager;

fn describe(err: impl std::fmt::Display) -> String {
    err.to_string()
}

#[tauri::command]
pub async fn get_devices(
    state: State<'_, Arc<BridgeManager>>,
) -> Result<Vec<AndroidDevice>, String> {
    let manager = state.inner().clone();
    let known = manager.network_devices().await;
    adb_local::list_available_devices(&known)
        .await
        .map_err(describe)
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
    tools: State<'_, Arc<ToolManager>>,
    serial: String,
    workspace: String,
) -> Result<(), String> {
    let manager = state.inner().clone();
    let tools = tools.inner().clone();
    tools.stop_all().await;
    manager.connect(serial, workspace).await.map_err(describe)
}

#[tauri::command]
pub async fn disconnect_bridge(
    state: State<'_, Arc<BridgeManager>>,
    tools: State<'_, Arc<ToolManager>>,
) -> Result<(), String> {
    let manager = state.inner().clone();
    let tools = tools.inner().clone();
    let result = manager.disconnect().await;
    tools.stop_all().await;
    result.map_err(describe)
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
pub async fn set_mirror_reverse(
    state: State<'_, Arc<BridgeManager>>,
    enabled: bool,
) -> Result<(), String> {
    let manager = state.inner().clone();
    manager.set_mirror_reverse(enabled).await.map_err(describe)
}

#[tauri::command]
pub async fn set_notifications(
    state: State<'_, Arc<BridgeManager>>,
    enabled: bool,
) -> Result<(), String> {
    let manager = state.inner().clone();
    manager.set_notifications(enabled).await.map_err(describe)
}

#[tauri::command]
pub async fn pair_network_device(address: String, code: String) -> Result<(), String> {
    adb_local::pair_device(&address, &code)
        .await
        .map_err(describe)
}

#[tauri::command]
pub async fn connect_network_device(
    state: State<'_, Arc<BridgeManager>>,
    address: String,
) -> Result<String, String> {
    let normalized = adb_local::normalize_address(&address).map_err(describe)?;
    let connected = adb_local::connect_network(&normalized)
        .await
        .map_err(describe)?;
    if !connected {
        return Err(format!(
            "impossible de se connecter à {normalized} : vérifie l'adresse, le port et que le débogage sans fil est activé"
        ));
    }
    let manager = state.inner().clone();
    manager
        .remember_network_device(&normalized)
        .await
        .map_err(describe)?;
    manager.log(
        LogLevel::Info,
        "adb",
        format!("appareil réseau {normalized} connecté"),
    );
    Ok(normalized)
}

#[tauri::command]
pub async fn forget_network_device(
    state: State<'_, Arc<BridgeManager>>,
    serial: String,
) -> Result<(), String> {
    let manager = state.inner().clone();
    manager
        .forget_network_device(&serial)
        .await
        .map_err(describe)
}

#[tauri::command]
pub async fn discover_network_devices() -> Result<Vec<MdnsService>, String> {
    adb_local::discover_mdns().await.map_err(describe)
}

#[tauri::command]
pub fn show_window(app: tauri::AppHandle) {
    crate::tray::show_main(&app);
}
