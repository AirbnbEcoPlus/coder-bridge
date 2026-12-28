use std::fmt;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Short installation instruction shown in the `adb` missing error itself.
pub fn adb_install_short() -> &'static str {
    if cfg!(target_os = "windows") {
        "installe Android platform-tools (`winget install Google.PlatformTools`) ou ajoute-le au PATH"
    } else {
        "installe le paquet `android-tools-adb`"
    }
}

/// Longer OS-appropriate advice for the environment hint under the error.
pub fn adb_install_hint() -> &'static str {
    if cfg!(target_os = "windows") {
        "Windows : `winget install Google.PlatformTools` (ou ajoute platform-tools au PATH). Installe le pilote USB Android si le téléphone n'est pas reconnu."
    } else {
        "Debian/Ubuntu : `sudo apt install android-tools-adb`. Pense aussi aux règles udev dans /etc/udev/rules.d/51-android.rules."
    }
}

/// All the ways the bridge can fail, with a stable code and a user-facing hint.
#[derive(Debug, Error)]
pub enum BridgeError {
    #[error("`adb` est introuvable dans le PATH : {0}")]
    AdbMissing(String),

    #[error("le CLI `coder` est introuvable dans le PATH")]
    CoderMissing,

    #[error("le CLI `coder` n'est pas connecté : lance `coder login <url>`")]
    CoderNotLoggedIn,

    #[error("aucun appareil Android n'est détecté")]
    NoDevice,

    #[error("appareil « {serial} » non autorisé : accepte la demande « Autoriser le débogage » sur son écran")]
    Unauthorized { serial: String },

    #[error("appareil « {serial} » en état `{state}` : impossible de démarrer le pont")]
    DeviceNotReady { serial: String, state: String },

    #[error("l'appareil « {serial} » n'est plus détecté")]
    DeviceGone { serial: String },

    #[error("workspace « {workspace} » introuvable : vérifie `coder list`")]
    UnknownWorkspace { workspace: String },

    #[error("le workspace « {workspace} » n'est pas démarré (état `{status}`)")]
    WorkspaceNotRunning { workspace: String, status: String },

    #[error("`adb` est absent du workspace : installe `android-tools-adb` côté workspace")]
    RemoteAdbMissing,

    #[error("versions adb incompatibles (local {local}, workspace {remote}) : aligne les deux pour éviter le redémarrage du serveur adb")]
    AdbVersionMismatch { local: String, remote: String },

    #[error("aucun port libre trouvé dans le workspace")]
    NoRemotePort,

    #[error("l'appareil n'apparaît pas dans le workspace après {secs}s : `adb devices` distant ne le liste pas")]
    ReadyTimeout { secs: u64 },

    #[error("échec de `{cmd}` : {detail}")]
    Command { cmd: String, detail: String },

    #[error("un pont est déjà actif vers « {0} »")]
    AlreadyConnected(String),

    #[error("aucun pont actif")]
    NotConnected,

    #[error("une autre opération est en cours, réessaie dans un instant")]
    Busy,

    #[error("appareil réseau invalide : {0}")]
    InvalidNetworkDevice(String),

    #[error(transparent)]
    Io(#[from] std::io::Error),

    #[error("réponse JSON invalide : {0}")]
    Json(#[from] serde_json::Error),
}

impl BridgeError {
    /// Stable machine-readable code, used by the frontend to pick an icon or a shortcut.
    pub fn code(&self) -> &'static str {
        match self {
            BridgeError::AdbMissing(_) => "adb-missing",
            BridgeError::CoderMissing => "coder-missing",
            BridgeError::CoderNotLoggedIn => "coder-not-logged-in",
            BridgeError::NoDevice => "no-device",
            BridgeError::Unauthorized { .. } => "unauthorized",
            BridgeError::DeviceNotReady { .. } => "device-not-ready",
            BridgeError::DeviceGone { .. } => "device-gone",
            BridgeError::UnknownWorkspace { .. } => "unknown-workspace",
            BridgeError::WorkspaceNotRunning { .. } => "workspace-not-running",
            BridgeError::RemoteAdbMissing => "remote-adb-missing",
            BridgeError::AdbVersionMismatch { .. } => "adb-version-mismatch",
            BridgeError::NoRemotePort => "no-remote-port",
            BridgeError::ReadyTimeout { .. } => "ready-timeout",
            BridgeError::Command { .. } => "command",
            BridgeError::AlreadyConnected(_) => "already-connected",
            BridgeError::NotConnected => "not-connected",
            BridgeError::Busy => "busy",
            BridgeError::InvalidNetworkDevice(_) => "invalid-network-device",
            BridgeError::Io(_) => "io",
            BridgeError::Json(_) => "json",
        }
    }

    /// Actionable advice shown under the error message.
    pub fn hint(&self) -> Option<&'static str> {
        match self {
            BridgeError::AdbMissing(_) => Some(adb_install_hint()),
            BridgeError::CoderMissing => Some(
                "Installe le CLI Coder (https://coder.com/docs/install) puis lance `coder login`.",
            ),
            BridgeError::CoderNotLoggedIn => Some(
                "Dans un terminal : `coder login https://ton-instance-coder`, puis `coder whoami` pour vérifier.",
            ),
            BridgeError::NoDevice => Some(if cfg!(target_os = "windows") {
                "Branche un téléphone (débogage USB activé) ou ajoute un appareil réseau en débogage sans fil."
            } else {
                "Branche un téléphone (débogage USB activé) ou démarre Waydroid (`waydroid session start`)."
            }),
            BridgeError::Unauthorized { .. } => Some(if cfg!(target_os = "windows") {
                "Déverrouille le téléphone, débranche/rebranche le câble et accepte « Autoriser le débogage USB » (coche « Toujours autoriser »)."
            } else {
                "Déverrouille le téléphone, débranche/rebranche le câble et accepte « Autoriser le débogage USB » (coche « Toujours autoriser »). Pour Waydroid, vérifie que la session est prête."
            }),
            BridgeError::DeviceNotReady { .. } => Some(if cfg!(target_os = "windows") {
                "Vérifie le débogage USB, le pilote USB Android (Google USB Driver) et l'autorisation sur le téléphone."
            } else {
                "Sur Linux, l'erreur `no permissions` vient presque toujours des règles udev (vendor id du téléphone). Pour Waydroid, attends la fin du démarrage ou vérifie `adb connect <IP>:5555`."
            }),
            BridgeError::DeviceGone { .. } => Some(if cfg!(target_os = "windows") {
                "Rebranche le câble : le pont a été fermé pour éviter un tunnel fantôme."
            } else {
                "Rebranche le câble ou relance Waydroid : le pont a été fermé pour éviter un tunnel fantôme."
            }),
            BridgeError::WorkspaceNotRunning { .. } => Some("Démarre le workspace depuis le dashboard Coder, puis réessaie."),
            BridgeError::RemoteAdbMissing => Some(
                "Dans le workspace : `sudo apt install android-tools-adb` (ou l'équivalent de ta distribution).",
            ),
            BridgeError::AdbVersionMismatch { .. } => Some(
                "Aligne les versions d'adb local et distant : un client plus récent tue le serveur adb qu'il trouve sur le tunnel.",
            ),
            BridgeError::ReadyTimeout { .. } => Some(
                "Diagnostic : dans le workspace, lance `adb -P <port> devices`. Vérifie que l'appareil est déverrouillé et autorisé.",
            ),
            BridgeError::NoRemotePort => Some("Un autre processus occupe toute la plage de ports testée. Libère un port ou relance le workspace."),
            BridgeError::Busy => Some("Attends la fin de l'opération en cours."),
            _ => None,
        }
    }
}

impl fmt::Display for ErrorPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// Serialized form of an error, exposed through `BridgeStatus` and IPC results.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ErrorPayload {
    pub code: String,
    pub message: String,
    pub hint: Option<String>,
}

impl From<&BridgeError> for ErrorPayload {
    fn from(err: &BridgeError) -> Self {
        Self {
            code: err.code().to_string(),
            message: err.to_string(),
            hint: err.hint().map(str::to_string),
        }
    }
}

impl From<BridgeError> for ErrorPayload {
    fn from(err: BridgeError) -> Self {
        ErrorPayload::from(&err)
    }
}
