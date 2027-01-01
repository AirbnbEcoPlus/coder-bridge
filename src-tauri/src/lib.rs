mod adb_local;
mod coder_cli;
mod commands;
mod environment;
mod error;
mod manager;
mod monitor;
mod notifications;
mod paths;
mod process;
mod settings;
mod tools;
mod tray;
#[cfg(target_os = "linux")]
mod waydroid;

use std::sync::Arc;

use manager::BridgeManager;
use tauri::{Manager, RunEvent, WindowEvent};
use tools::ToolManager;

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        // A second launch must not open a second tunnel: focus the existing window.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            tray::show_main(app);
        }))
        .setup(|app| {
            notifications::register_click_handler(app.handle());
            let manager = Arc::new(BridgeManager::new(app.handle().clone()));
            app.manage(manager.clone());
            let tools = Arc::new(ToolManager::new(app.handle().clone()));
            app.manage(tools);

            // A missing tray host must not prevent the bridge from working.
            if let Err(err) = tray::build(app.handle(), manager.clone()) {
                eprintln!("coder-bridge: barre système indisponible : {err}");
            }
            monitor::spawn(manager);

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let has_tray = window
                    .app_handle()
                    .try_state::<Arc<BridgeManager>>()
                    .map(|manager| manager.has_tray())
                    .unwrap_or(false);

                // Closing the window keeps the bridge alive in the tray, but
                // without a tray the window must not become unreachable.
                if has_tray {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_devices,
            commands::get_environment,
            commands::get_workspaces,
            commands::get_bridge_status,
            commands::connect_bridge,
            commands::disconnect_bridge,
            commands::set_auto_connect,
            commands::set_mirror_reverse,
            commands::set_notifications,
            commands::pair_network_device,
            commands::connect_network_device,
            commands::forget_network_device,
            commands::discover_network_devices,
            commands::show_window,
            tools::start_logcat,
            tools::stop_logcat,
            tools::clear_logcat,
            tools::get_logcat,
            tools::get_tool_state,
            tools::take_screenshot_command,
            tools::run_shell_command_command,
            tools::install_apk_command,
            tools::start_scrcpy,
            tools::stop_scrcpy,
        ])
        .build(tauri::generate_context!())
        .expect("échec au démarrage de Coder Bridge")
        .run(|app, event| {
            // Only an explicit quit (tray → Quitter) may terminate the process,
            // and only while the tray can actually bring the app back.
            if let RunEvent::ExitRequested { api, .. } = event {
                let keep_alive = app
                    .try_state::<Arc<BridgeManager>>()
                    .map(|manager| manager.has_tray() && !manager.is_quitting())
                    .unwrap_or(false);
                if keep_alive {
                    api.prevent_exit();
                }
            }
        });
}
