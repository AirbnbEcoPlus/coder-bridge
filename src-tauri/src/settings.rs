use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

/// Small persisted state: preferences and remembered devices/workspaces.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub auto_connect: bool,
    pub mirror_reverse: bool,
    pub notifications: bool,
    pub last_serial: Option<String>,
    pub last_workspace: Option<String>,
    /// Serial (`host:port`) of network devices explicitly added by the user.
    pub network_devices: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            auto_connect: false,
            mirror_reverse: true,
            notifications: true,
            last_serial: None,
            last_workspace: None,
            network_devices: Vec::new(),
        }
    }
}

impl Settings {
    fn path(app: &AppHandle) -> Option<PathBuf> {
        app.path()
            .app_config_dir()
            .ok()
            .map(|dir| dir.join("settings.json"))
    }

    pub fn load(app: &AppHandle) -> Self {
        let Some(path) = Self::path(app) else {
            return Self::default();
        };
        std::fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, app: &AppHandle) {
        let Some(path) = Self::path(app) else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(raw) = serde_json::to_string_pretty(self) {
            if let Err(err) = std::fs::write(&path, raw) {
                eprintln!("coder-bridge: impossible d'écrire {:?}: {err}", path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_enable_reverse_mirroring() {
        let settings = Settings::default();
        assert!(settings.mirror_reverse);
        assert!(settings.notifications);
        assert!(settings.network_devices.is_empty());
    }

    #[test]
    fn old_settings_files_get_new_defaults() {
        let parsed: Settings =
            serde_json::from_str(r#"{"autoConnect":true,"lastSerial":"abc"}"#).unwrap();
        assert!(parsed.auto_connect);
        assert!(parsed.mirror_reverse);
        assert!(parsed.notifications);
        assert_eq!(parsed.last_serial.as_deref(), Some("abc"));
        assert!(parsed.network_devices.is_empty());
    }
}
