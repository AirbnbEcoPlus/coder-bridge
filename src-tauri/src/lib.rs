mod adb_local;
mod coder_cli;
mod commands;
mod error;
mod manager;
mod monitor;
mod settings;
mod tray;

use std::sync::Arc;

use manager::BridgeManager;
use tauri::{Manager, RunEvent, WindowEvent};

pub fn run() {
    tauri::Builder::default()
        // A second launch must not open a second tunnel: focus the existing window.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            tray::show_main(app);
        }))
        .setup(|app| {
            let manager = Arc::new(BridgeManager::new(app.handle().clone()));
            app.manage(manager.clone());

            tray::build(app.handle(), manager.clone())?;
            monitor::spawn(manager);

            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window keeps the bridge alive in the tray.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_devices,
            commands::get_workspaces,
            commands::get_bridge_status,
            commands::connect_bridge,
            commands::disconnect_bridge,
            commands::set_auto_connect,
            commands::show_window,
        ])
        .build(tauri::generate_context!())
        .expect("échec au démarrage de Coder Bridge")
        .run(|app, event| {
            // Only an explicit quit (tray → Quitter) may terminate the process.
            if let RunEvent::ExitRequested { api, .. } = event {
                let quitting = app
                    .try_state::<Arc<BridgeManager>>()
                    .map(|manager| manager.is_quitting())
                    .unwrap_or(false);
                if !quitting {
                    api.prevent_exit();
                }
            }
        });
}
