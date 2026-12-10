use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::process::Command;

use crate::error::BridgeError;

const ADB_TIMEOUT: Duration = Duration::from_secs(20);

/// One entry of `adb devices -l`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AndroidDevice {
    pub serial: String,
    pub state: String,
    pub model: Option<String>,
    pub product: Option<String>,
    pub usb_port: Option<String>,
    /// False for emulators and TCP transports (`127.0.0.1:5555`, `localhost:5555`).
    pub is_usb: bool,
}

impl AndroidDevice {
    pub fn is_ready(&self) -> bool {
        self.state == "device"
    }

    pub fn label(&self) -> String {
        match self.model.as_deref() {
            Some(model) if !model.is_empty() => format!("{model} · {}", self.serial),
            _ => self.serial.clone(),
        }
    }
}

/// Emulators and TCP transports must never be mistaken for a physical USB device.
pub fn is_tcp_serial(serial: &str) -> bool {
    serial.starts_with("emulator-") || serial.contains(':')
}

fn map_spawn(err: std::io::Error, program: &str) -> BridgeError {
    if err.kind() == std::io::ErrorKind::NotFound {
        if program == "adb" {
            BridgeError::AdbMissing
        } else {
            BridgeError::CoderMissing
        }
    } else {
        BridgeError::Io(err)
    }
}

async fn run_adb(args: &[&str]) -> Result<std::process::Output, BridgeError> {
    let mut cmd = Command::new("adb");
    cmd.args(args)
        .env("PATH", crate::paths::search_path())
        .stdin(Stdio::null())
        .kill_on_drop(true);

    match tokio::time::timeout(ADB_TIMEOUT, cmd.output()).await {
        Ok(Ok(output)) => Ok(output),
        Ok(Err(err)) => Err(map_spawn(err, "adb")),
        Err(_) => Err(BridgeError::Command {
            cmd: format!("adb {}", args.join(" ")),
            detail: format!("délai dépassé ({}s)", ADB_TIMEOUT.as_secs()),
        }),
    }
}

fn friendly_stderr(stderr: &str) -> String {
    let text = stderr.trim();
    if text.is_empty() {
        return "aucune sortie".to_string();
    }
    if text.contains("no permissions") {
        format!("{text} — vérifie les règles udev Android (voir la doc README)")
    } else {
        text.to_string()
    }
}

/// Start the adb server if needed. Idempotent.
pub async fn ensure_server() -> Result<(), BridgeError> {
    let out = run_adb(&["start-server"]).await?;
    if !out.status.success() {
        return Err(BridgeError::Command {
            cmd: "adb start-server".to_string(),
            detail: friendly_stderr(&String::from_utf8_lossy(&out.stderr)),
        });
    }
    Ok(())
}

/// Protocol version of the local adb, e.g. `1.0.41`.
pub async fn protocol_version() -> Result<String, BridgeError> {
    let out = run_adb(&["version"]).await?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_protocol_version(&stdout).ok_or_else(|| BridgeError::Command {
        cmd: "adb version".to_string(),
        detail: format!("sortie inattendue : {}", stdout.trim()),
    })
}

pub fn parse_protocol_version(raw: &str) -> Option<String> {
    let idx = raw.find("version ")? + "version ".len();
    raw[idx..]
        .split_whitespace()
        .next()
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

pub async fn list_devices() -> Result<Vec<AndroidDevice>, BridgeError> {
    let out = run_adb(&["devices", "-l"]).await?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);

    if !out.status.success() && stdout.trim().is_empty() {
        return Err(BridgeError::Command {
            cmd: "adb devices -l".to_string(),
            detail: friendly_stderr(&stderr),
        });
    }

    Ok(parse_devices(&stdout))
}

/// Physical devices only: emulators and network transports are filtered out.
pub async fn list_usb_devices() -> Result<Vec<AndroidDevice>, BridgeError> {
    let mut devices: Vec<AndroidDevice> = list_devices()
        .await?
        .into_iter()
        .filter(|device| device.is_usb)
        .collect();
    devices.sort_by(|a, b| a.serial.cmp(&b.serial));
    Ok(devices)
}

pub async fn find_usb_device(serial: &str) -> Result<AndroidDevice, BridgeError> {
    let devices = list_usb_devices().await?;
    devices
        .into_iter()
        .find(|device| device.serial == serial)
        .ok_or_else(|| {
            if serial.is_empty() {
                BridgeError::NoDevice
            } else {
                BridgeError::DeviceGone {
                    serial: serial.to_string(),
                }
            }
        })
}

/// Parse the output of `adb devices -l`.
pub fn parse_devices(stdout: &str) -> Vec<AndroidDevice> {
    let mut devices = Vec::new();

    for raw_line in stdout.lines() {
        let line = raw_line.trim_end();
        if line.is_empty()
            || line.starts_with("List of devices")
            || line.starts_with('*')
            || line.starts_with("adb server")
        {
            continue;
        }

        let mut parts = line.split_whitespace();
        let (Some(serial), Some(state)) = (parts.next(), parts.next()) else {
            continue;
        };

        let mut model = None;
        let mut product = None;
        let mut usb_port = None;

        for token in parts {
            if let Some(value) = token.strip_prefix("model:") {
                model = Some(value.replace('_', " "));
            } else if let Some(value) = token.strip_prefix("product:") {
                product = Some(value.to_string());
            } else if let Some(value) = token.strip_prefix("usb:") {
                usb_port = Some(value.to_string());
            }
        }

        devices.push(AndroidDevice {
            serial: serial.to_string(),
            state: state.to_string(),
            model,
            product,
            usb_port,
            is_usb: !is_tcp_serial(serial),
        });
    }

    devices
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
List of devices attached
YDVCEE89RKA6NBQK       device usb:1-2 product:panther model:Pixel_7 device:panther transport_id:1
127.0.0.1:5555         device product:sdk_gphone64_x86_64 model:sdk_gphone64_x86_64 device:emu64xa transport_id:2
emulator-5554          offline
R58M12345AB            unauthorized usb:2-1 transport_id:3
";

    #[test]
    fn parses_usb_and_tcp_entries() {
        let devices = parse_devices(SAMPLE);
        assert_eq!(devices.len(), 4);

        let pixel = &devices[0];
        assert_eq!(pixel.serial, "YDVCEE89RKA6NBQK");
        assert_eq!(pixel.state, "device");
        assert_eq!(pixel.model.as_deref(), Some("Pixel 7"));
        assert_eq!(pixel.usb_port.as_deref(), Some("1-2"));
        assert!(pixel.is_usb);

        assert!(!devices[1].is_usb, "TCP transport must be excluded");
        assert!(!devices[2].is_usb, "emulator must be excluded");
        assert!(devices[3].is_usb);
        assert_eq!(devices[3].state, "unauthorized");
    }

    #[test]
    fn handles_header_only_and_noise() {
        assert!(parse_devices("List of devices attached\n\n").is_empty());
        assert!(parse_devices("* daemon not running; starting now at tcp:5037\n").is_empty());
    }

    #[test]
    fn extracts_protocol_version() {
        assert_eq!(
            parse_protocol_version("Android Debug Bridge version 1.0.41\nVersion 35.0.2-12770284"),
            Some("1.0.41".to_string())
        );
        assert_eq!(parse_protocol_version("garbage"), None);
    }
}
