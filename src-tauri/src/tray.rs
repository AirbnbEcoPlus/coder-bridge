use std::sync::Arc;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIcon;
use tauri::{AppHandle, Manager, Wry};

use crate::manager::{BridgeManager, BridgeStatus, LogLevel, Phase};

pub struct TrayHandles {
    tray: TrayIcon<Wry>,
    status_item: MenuItem<Wry>,
    connect_item: MenuItem<Wry>,
    disconnect_item: MenuItem<Wry>,
}

impl TrayHandles {
    pub fn update(&self, status: &BridgeStatus) {
        let _ = self
            .status_item
            .set_text(format!("Statut : {}", phase_label(status)));
        let tooltip = format!("Coder Bridge — {}", status.message);
        let _ = self.tray.set_tooltip(Some(tooltip.as_str()));
        let _ = self.connect_item.set_enabled(!status.phase.is_active());
        let _ = self.disconnect_item.set_enabled(status.phase.is_active());
    }
}

fn phase_label(status: &BridgeStatus) -> String {
    match status.phase {
        Phase::Idle => "déconnecté".to_string(),
        Phase::Detecting => "détection appareil".to_string(),
        Phase::Preparing => "préparation".to_string(),
        Phase::Tunneling => "tunnel en cours".to_string(),
        Phase::Ready => match &status.workspace {
            Some(workspace) => format!("connecté ({workspace})"),
            None => "connecté".to_string(),
        },
        Phase::Disconnecting => "déconnexion".to_string(),
        Phase::Error => "erreur".to_string(),
    }
}

pub fn build(app: &AppHandle, manager: Arc<BridgeManager>) -> tauri::Result<()> {
    let status_item = MenuItem::with_id(app, "status", "Statut : déconnecté", false, None::<&str>)?;
    let connect_item = MenuItem::with_id(app, "connect", "Connecter", true, None::<&str>)?;
    let disconnect_item = MenuItem::with_id(app, "disconnect", "Déconnecter", false, None::<&str>)?;
    let open_item = MenuItem::with_id(app, "open", "Ouvrir l'interface", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quitter", true, None::<&str>)?;
    let first_separator = PredefinedMenuItem::separator(app)?;
    let second_separator = PredefinedMenuItem::separator(app)?;

    let menu = Menu::with_items(
        app,
        &[
            &status_item,
            &first_separator,
            &connect_item,
            &disconnect_item,
            &second_separator,
            &open_item,
            &quit_item,
        ],
    )?;

    let mut builder = tauri::tray::TrayIconBuilder::with_id("main")
        .menu(&menu)
        .tooltip("Coder Bridge — déconnecté")
        .on_menu_event(handle_menu_event);

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    let tray = builder.build(app)?;

    manager.set_tray(TrayHandles {
        tray,
        status_item,
        connect_item,
        disconnect_item,
    });

    Ok(())
}

fn handle_menu_event(app: &AppHandle, event: tauri::menu::MenuEvent) {
    let id = event.id().as_ref().to_string();

    match id.as_str() {
        "open" => show_main(app),
        "quit" => {
            if let Some(manager) = app.try_state::<Arc<BridgeManager>>() {
                manager.shutdown();
            }
            if let Some(tools) = app.try_state::<Arc<crate::tools::ToolManager>>() {
                tools.shutdown();
            }
            app.exit(0);
        }
        "connect" | "disconnect" => {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let manager = app.state::<Arc<BridgeManager>>().inner().clone();

                if id == "disconnect" {
                    if let Err(err) = manager.disconnect().await {
                        manager.log(LogLevel::Warn, "tray", err.to_string());
                    }
                    return;
                }

                let status = manager.snapshot().await;
                match (status.last_serial, status.last_workspace) {
                    (Some(serial), Some(workspace)) => {
                        if let Err(err) = manager.connect(serial, workspace).await {
                            manager.log(LogLevel::Error, "tray", err.to_string());
                        }
                    }
                    _ => show_main(&app),
                }
            });
        }
        _ => {}
    }
}

/// Bring the window back (tray click, second launch, tray menu).
pub fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}
