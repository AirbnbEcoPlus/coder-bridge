use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::process::Command;

use crate::error::BridgeError;
use crate::process::configure_command;

const ADB_TIMEOUT: Duration = Duration::from_secs(20);
/// Pairing to a local Waydroid bridge must fail fast when the container boots.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// `adb forward --list` is polled by the bridge; it must never stall it.
const FORWARD_TIMEOUT: Duration = Duration::from_secs(5);

/// How the device is attached to the local adb server.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DeviceKind {
    Usb,
    Waydroid,
    Network,
    Other,
}

/// One entry of `adb devices -l`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AndroidDevice {
    pub serial: String,
    pub state: String,
    pub model: Option<String>,
    pub product: Option<String>,
    pub usb_port: Option<String>,
    pub kind: DeviceKind,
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

    pub fn transport_label(&self) -> String {
        match self.kind {
            DeviceKind::Usb => match self.usb_port.as_deref() {
                Some(port) => format!("USB {port}"),
                None => "USB".to_string(),
            },
            DeviceKind::Waydroid => "Waydroid".to_string(),
            DeviceKind::Network => "Wi-Fi".to_string(),
            DeviceKind::Other => "ADB".to_string(),
        }
    }
}

/// A reverse mapping from the local adb server: the device listens on
/// `device_port` and the host (the machine running the adb server) dials
/// `host_port`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReverseRule {
    pub device_port: u16,
    pub host_port: u16,
}

/// One service discovered via `adb mdns services` (wireless debugging).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MdnsService {
    pub name: String,
    pub service: String,
    pub address: String,
}

/// Network transports and emulators use a TCP serial, never a USB serial.
pub fn is_tcp_serial(serial: &str) -> bool {
    serial.starts_with("emulator-") || serial.contains(':')
}

fn map_spawn(err: std::io::Error, program: &str) -> BridgeError {
    if err.kind() == std::io::ErrorKind::NotFound {
        if program == "adb" {
            BridgeError::AdbMissing(crate::error::adb_install_short().to_string())
        } else {
            BridgeError::CoderMissing
        }
    } else {
        BridgeError::Io(err)
    }
}

async fn run_adb_with_timeout(
    args: &[&str],
    timeout: Duration,
) -> Result<std::process::Output, BridgeError> {
    let mut cmd = Command::new("adb");
    cmd.args(args)
        .env("PATH", crate::paths::search_path())
        .stdin(Stdio::null())
        .kill_on_drop(true);
    configure_command(&mut cmd);

    match tokio::time::timeout(timeout, cmd.output()).await {
        Ok(Ok(output)) => Ok(output),
        Ok(Err(err)) => Err(map_spawn(err, "adb")),
        Err(_) => Err(BridgeError::Command {
            cmd: format!("adb {}", args.join(" ")),
            detail: format!("délai dépassé ({}s)", timeout.as_secs()),
        }),
    }
}

async fn run_adb(args: &[&str]) -> Result<std::process::Output, BridgeError> {
    run_adb_with_timeout(args, ADB_TIMEOUT).await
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

async fn devices_stdout() -> Result<String, BridgeError> {
    let out = run_adb(&["devices", "-l"]).await?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr);

    if !out.status.success() && stdout.trim().is_empty() {
        return Err(BridgeError::Command {
            cmd: "adb devices -l".to_string(),
            detail: friendly_stderr(&stderr),
        });
    }

    Ok(stdout)
}

fn connect_succeeded(success: bool, stdout: &str, stderr: &str) -> bool {
    if !success {
        return false;
    }
    let combined = format!("{stdout}\n{stderr}").to_ascii_lowercase();
    let failed = combined.contains("failed to connect")
        || combined.contains("unable to connect")
        || combined.contains("cannot connect")
        || combined.contains("connection refused")
        || combined.contains("no route to host");
    !failed && combined.contains("connected to")
}

/// Register a TCP device (Waydroid) with the local adb server.
pub async fn connect_network(serial: &str) -> Result<bool, BridgeError> {
    let out = run_adb_with_timeout(&["connect", serial], CONNECT_TIMEOUT).await?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    Ok(connect_succeeded(out.status.success(), &stdout, &stderr))
}

fn is_waydroid_serial(
    serial: &str,
    model: Option<&str>,
    product: Option<&str>,
    waydroid_serial: Option<&str>,
) -> bool {
    waydroid_serial.is_some_and(|target| target == serial)
        || model.is_some_and(|value| value.to_ascii_lowercase().contains("waydroid"))
        || product.is_some_and(|value| value.to_ascii_lowercase().contains("waydroid"))
}

#[cfg(target_os = "linux")]
fn waydroid_device(serial: &str) -> AndroidDevice {
    AndroidDevice {
        serial: serial.to_string(),
        state: "offline".to_string(),
        model: Some("WayDroid".to_string()),
        product: Some("waydroid".to_string()),
        usb_port: None,
        kind: DeviceKind::Waydroid,
    }
}

fn kind_rank(kind: DeviceKind) -> u8 {
    match kind {
        DeviceKind::Usb => 0,
        DeviceKind::Waydroid => 1,
        DeviceKind::Network => 2,
        DeviceKind::Other => 3,
    }
}

/// Available devices: physical USB devices, Waydroid (Linux only) and
/// user-added network devices.
///
/// Other emulators and arbitrary TCP transports stay filtered out. When
/// Waydroid runs, its `adb connect` is issued automatically so no USB device
/// or manual command is needed.
pub async fn list_available_devices(
    network_devices: &[String],
) -> Result<Vec<AndroidDevice>, BridgeError> {
    #[cfg(target_os = "linux")]
    let devices = {
        let waydroid = crate::waydroid::detect().await;
        let target = waydroid.as_ref().map(|item| item.serial.as_str());
        let mut devices =
            parse_devices_with_context(&devices_stdout().await?, target, network_devices);

        if let Some(waydroid) = &waydroid {
            let needs_connect = devices
                .iter()
                .find(|device| device.serial == waydroid.serial)
                .map(|device| !matches!(device.state.as_str(), "device" | "unauthorized"))
                .unwrap_or(true);

            if needs_connect && matches!(connect_network(&waydroid.serial).await, Ok(true)) {
                devices =
                    parse_devices_with_context(&devices_stdout().await?, target, network_devices);
                if !devices
                    .iter()
                    .any(|device| device.serial == waydroid.serial)
                {
                    devices.push(waydroid_device(&waydroid.serial));
                }
            }
        }
        devices
    };
    #[cfg(not(target_os = "linux"))]
    let devices = parse_devices_with_context(&devices_stdout().await?, None, network_devices);

    let mut available: Vec<AndroidDevice> = devices
        .into_iter()
        .filter(|device| {
            matches!(
                device.kind,
                DeviceKind::Usb | DeviceKind::Waydroid | DeviceKind::Network
            )
        })
        .collect();

    // Known network devices stay visible (offline) when their TCP connection is
    // gone, so the user can reconnect them with one click.
    for serial in network_devices {
        if !available.iter().any(|device| &device.serial == serial) {
            available.push(AndroidDevice {
                serial: serial.clone(),
                state: "offline".to_string(),
                model: Some("Appareil réseau".to_string()),
                product: None,
                usb_port: None,
                kind: DeviceKind::Network,
            });
        }
    }

    available.sort_by(|a, b| {
        kind_rank(a.kind)
            .cmp(&kind_rank(b.kind))
            .then_with(|| a.serial.cmp(&b.serial))
    });
    Ok(available)
}

pub async fn find_device(
    serial: &str,
    network_devices: &[String],
) -> Result<AndroidDevice, BridgeError> {
    let devices = list_available_devices(network_devices).await?;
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

/// Validate and normalise a `host:port` network device address.
pub fn normalize_address(raw: &str) -> Result<String, BridgeError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(BridgeError::InvalidNetworkDevice(
            "adresse réseau invalide (format attendu : IP:port)".to_string(),
        ));
    }
    let Some((host, port)) = trimmed.rsplit_once(':') else {
        return Err(BridgeError::InvalidNetworkDevice(
            "adresse réseau invalide (format attendu : IP:port)".to_string(),
        ));
    };
    let host_ok = !host.is_empty()
        && host.len() <= 253
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    let Ok(port) = port.parse::<u16>() else {
        return Err(BridgeError::InvalidNetworkDevice(
            "adresse réseau invalide (format attendu : IP:port)".to_string(),
        ));
    };
    if !host_ok || port == 0 {
        return Err(BridgeError::InvalidNetworkDevice(
            "adresse réseau invalide (format attendu : IP:port)".to_string(),
        ));
    }
    Ok(format!("{host}:{port}"))
}

/// `adb pair <address> <code>`: pair with Android 11+ wireless debugging.
pub async fn pair_device(address: &str, code: &str) -> Result<(), BridgeError> {
    let address = normalize_address(address)?;
    let code = code.trim();
    if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
        return Err(BridgeError::InvalidNetworkDevice(
            "code d'appairage invalide (6 chiffres attendus)".to_string(),
        ));
    }
    let out = run_adb_with_timeout(&["pair", &address, code], ADB_TIMEOUT).await?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    if pair_succeeded(out.status.success(), &stdout, &stderr) {
        Ok(())
    } else {
        let detail = clean_output(&stderr).unwrap_or_else(|| {
            clean_output(&stdout).unwrap_or_else(|| "échec de l'appairage".to_string())
        });
        Err(BridgeError::Command {
            cmd: format!("adb pair {address}"),
            detail,
        })
    }
}

fn clean_output(raw: &str) -> Option<String> {
    raw.lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}

pub fn pair_succeeded(success: bool, stdout: &str, stderr: &str) -> bool {
    if !success {
        return false;
    }
    let combined = format!("{stdout}\n{stderr}").to_ascii_lowercase();
    combined.contains("successfully paired") && !combined.contains("failed")
}

/// Forget a TCP device on the local adb server.
pub async fn disconnect_network(serial: &str) -> Result<(), BridgeError> {
    let out = run_adb_with_timeout(&["disconnect", serial], CONNECT_TIMEOUT).await?;
    if out.status.success() {
        Ok(())
    } else {
        Err(BridgeError::Command {
            cmd: format!("adb disconnect {serial}"),
            detail: friendly_stderr(&String::from_utf8_lossy(&out.stderr)),
        })
    }
}

/// Wireless-debugging services advertised on the local network.
pub async fn discover_mdns() -> Result<Vec<MdnsService>, BridgeError> {
    let out = run_adb_with_timeout(&["mdns", "services"], FORWARD_TIMEOUT).await?;
    if !out.status.success() {
        return Err(BridgeError::Command {
            cmd: "adb mdns services".to_string(),
            detail: friendly_stderr(&String::from_utf8_lossy(&out.stderr)),
        });
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    Ok(parse_mdns_services(&stdout))
}

pub fn parse_mdns_services(stdout: &str) -> Vec<MdnsService> {
    let mut services = Vec::new();
    for line in stdout.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() < 3 {
            continue;
        }
        let Some(service) = tokens.iter().find(|token| token.contains("._tcp")) else {
            continue;
        };
        let Some(address) = tokens.last().filter(|token| {
            token.rsplit_once(':').is_some_and(|(host, port)| {
                !host.is_empty() && port.parse::<u16>().is_ok_and(|value| value > 0)
            })
        }) else {
            continue;
        };
        let name = tokens
            .iter()
            .find(|token| *token != service && *token != address)
            .map(|token| (*token).to_string())
            .unwrap_or_default();
        let entry = MdnsService {
            name,
            service: (*service).to_string(),
            address: (*address).to_string(),
        };
        if !services.iter().any(|existing| existing == &entry) {
            services.push(entry);
        }
    }
    services
}

/// Local TCP ports the adb server forwards to `serial`, parsed from
/// `adb forward --list` (`<serial> tcp:<host_port> tcp:<device_port>`).
///
/// `adb forward` listeners bind on the adb server host, so the workspace needs
/// a mirrored reverse tunnel to reach them (Flutter's VM service, scrcpy…).
pub fn parse_forward_ports(stdout: &str, serial: &str) -> Vec<u16> {
    let mut ports = Vec::new();
    for line in stdout.lines() {
        let mut parts = line.split_whitespace();
        let (Some(entry_serial), Some(local)) = (parts.next(), parts.next()) else {
            continue;
        };
        if entry_serial != serial {
            continue;
        }
        let Some(port) = local
            .strip_prefix("tcp:")
            .and_then(|raw| raw.parse::<u16>().ok())
        else {
            continue;
        };
        if port != 0 && !ports.contains(&port) {
            ports.push(port);
        }
    }
    ports
}

/// Host TCP ports currently forwarded by the local adb server for `serial`.
pub async fn forwarded_ports(serial: &str) -> Result<Vec<u16>, BridgeError> {
    let out = run_adb_with_timeout(&["forward", "--list"], FORWARD_TIMEOUT).await?;
    if !out.status.success() {
        return Err(BridgeError::Command {
            cmd: "adb forward --list".to_string(),
            detail: friendly_stderr(&String::from_utf8_lossy(&out.stderr)),
        });
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    Ok(parse_forward_ports(&stdout, serial))
}

/// Reverse mappings declared on the local adb server for `serial`, parsed from
/// `adb reverse --list` (`<serial> tcp:<device_port> tcp:<host_port>`).
///
/// The device listens on `device_port` and the adb server (on this machine)
/// connects to `host_port` on its own loopback. To expose a service running in
/// the workspace, the app opens a local `ssh -L host_port:127.0.0.1:host_port`.
pub fn parse_reverse_rules(stdout: &str, serial: &str) -> Vec<ReverseRule> {
    let mut rules = Vec::new();
    for line in stdout.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let Some(serial_idx) = tokens.iter().position(|token| *token == serial) else {
            continue;
        };
        let (Some(remote), Some(local)) = (tokens.get(serial_idx + 1), tokens.get(serial_idx + 2))
        else {
            continue;
        };
        let (Some(device_port), Some(host_port)) = (
            remote
                .strip_prefix("tcp:")
                .and_then(|raw| raw.parse::<u16>().ok()),
            local
                .strip_prefix("tcp:")
                .and_then(|raw| raw.parse::<u16>().ok()),
        ) else {
            continue;
        };
        if device_port == 0 || host_port == 0 {
            continue;
        }
        let rule = ReverseRule {
            device_port,
            host_port,
        };
        if !rules.contains(&rule) {
            rules.push(rule);
        }
    }
    rules
}

/// Reverse mappings currently registered on the local adb server for `serial`.
pub async fn reversed_rules(serial: &str) -> Result<Vec<ReverseRule>, BridgeError> {
    let out = run_adb_with_timeout(&["reverse", "--list"], FORWARD_TIMEOUT).await?;
    if !out.status.success() {
        return Err(BridgeError::Command {
            cmd: "adb reverse --list".to_string(),
            detail: friendly_stderr(&String::from_utf8_lossy(&out.stderr)),
        });
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    Ok(parse_reverse_rules(&stdout, serial))
}

/// Parse the output of `adb devices -l`.
#[cfg(test)]
pub fn parse_devices(stdout: &str) -> Vec<AndroidDevice> {
    parse_devices_with_context(stdout, None, &[])
}

fn parse_devices_with_context(
    stdout: &str,
    waydroid_serial: Option<&str>,
    network_serials: &[String],
) -> Vec<AndroidDevice> {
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

        let is_waydroid = cfg!(target_os = "linux")
            && is_waydroid_serial(
                serial,
                model.as_deref(),
                product.as_deref(),
                waydroid_serial,
            );
        let kind = if is_waydroid {
            DeviceKind::Waydroid
        } else if is_tcp_serial(serial) {
            if network_serials.iter().any(|known| known == serial) {
                DeviceKind::Network
            } else {
                DeviceKind::Other
            }
        } else {
            DeviceKind::Usb
        };

        devices.push(AndroidDevice {
            serial: serial.to_string(),
            state: state.to_string(),
            model,
            product,
            usb_port,
            kind,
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
192.168.240.112:5555   device product:waydroid_arm64 model:WayDroid device:waydroid transport_id:4
";

    #[test]
    fn parses_usb_waydroid_and_excluded_entries() {
        let devices = parse_devices(SAMPLE);
        assert_eq!(devices.len(), 5);

        let pixel = &devices[0];
        assert_eq!(pixel.serial, "YDVCEE89RKA6NBQK");
        assert_eq!(pixel.state, "device");
        assert_eq!(pixel.model.as_deref(), Some("Pixel 7"));
        assert_eq!(pixel.usb_port.as_deref(), Some("1-2"));
        assert_eq!(pixel.kind, DeviceKind::Usb);

        assert_eq!(devices[1].kind, DeviceKind::Other);
        assert_eq!(devices[2].kind, DeviceKind::Other);
        assert_eq!(devices[3].kind, DeviceKind::Usb);
        assert_eq!(devices[3].state, "unauthorized");

        #[cfg(target_os = "linux")]
        {
            let waydroid = &devices[4];
            assert_eq!(waydroid.serial, "192.168.240.112:5555");
            assert_eq!(waydroid.kind, DeviceKind::Waydroid);
            assert_eq!(waydroid.model.as_deref(), Some("WayDroid"));
            assert_eq!(waydroid.transport_label(), "Waydroid");
            assert_eq!(waydroid.usb_port, None);
        }
        #[cfg(not(target_os = "linux"))]
        assert_eq!(devices[4].kind, DeviceKind::Other);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn recognizes_offline_waydroid_from_detected_serial() {
        let raw = "List of devices attached\n192.168.240.42:5555\toffline\n";
        let devices = parse_devices_with_context(raw, Some("192.168.240.42:5555"), &[]);
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].kind, DeviceKind::Waydroid);
    }

    #[test]
    fn classifies_known_network_devices_and_keeps_emulators_filtered() {
        let raw = "List of devices attached\n192.168.1.42:5555\tdevice product:panther model:Pixel_7\nemulator-5554\toffline\n";
        let known = vec!["192.168.1.42:5555".to_string()];
        let devices = parse_devices_with_context(raw, None, &known);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].kind, DeviceKind::Network);
        assert_eq!(devices[0].transport_label(), "Wi-Fi");
        assert_eq!(devices[1].kind, DeviceKind::Other);
    }

    #[test]
    fn parses_reverse_rules_for_the_selected_serial() {
        let raw = "\
YDVCEE89RKA6NBQK tcp:8080 tcp:3000
R58M12345AB tcp:8081 tcp:3001
YDVCEE89RKA6NBQK tcp:8080 tcp:3000
(accessory) YDVCEE89RKA6NBQK tcp:9000 tcp:9000
YDVCEE89RKA6NBQK localabstract:foo tcp:1234
";
        let rules = parse_reverse_rules(raw, "YDVCEE89RKA6NBQK");
        assert_eq!(
            rules,
            vec![
                ReverseRule {
                    device_port: 8080,
                    host_port: 3000
                },
                ReverseRule {
                    device_port: 9000,
                    host_port: 9000
                }
            ]
        );
        assert!(parse_reverse_rules(raw, "unknown").is_empty());
        assert!(parse_reverse_rules("error: no server\n", "YDVCEE89RKA6NBQK").is_empty());
    }

    #[test]
    fn validates_network_addresses_and_pairing_codes() {
        assert_eq!(
            normalize_address(" 192.168.1.20:5555 ").unwrap(),
            "192.168.1.20:5555"
        );
        assert_eq!(
            normalize_address("phone.local:37000").unwrap(),
            "phone.local:37000"
        );
        assert!(normalize_address("192.168.1.20").is_err());
        assert!(normalize_address("192.168.1.20:0").is_err());
        assert!(normalize_address("192.168.1.20:70000").is_err());
        assert!(normalize_address("bad host:5555").is_err());
        assert!(normalize_address("192.168.1.20;rm -rf /:5555").is_err());
    }

    #[test]
    fn parses_pairing_results() {
        assert!(pair_succeeded(
            true,
            "Successfully paired to 192.168.1.42:37099 [guid=adb-abc]",
            ""
        ));
        assert!(!pair_succeeded(
            true,
            "Failed: Unable to start pairing client.",
            ""
        ));
        assert!(!pair_succeeded(false, "Successfully paired", ""));
    }

    #[test]
    fn parses_mdns_discovered_services() {
        let raw = "\
List of discovered mdns services
adb-2A111FDJ30059P-K7Yh0P\t_adb-tls-connect._tcp\t192.168.1.42:36907
adb-2A111FDJ30059P-K7Yh0P\t_adb-tls-pairing._tcp\t192.168.1.42:37655
not a service
";
        let services = parse_mdns_services(raw);
        assert_eq!(services.len(), 2);
        assert_eq!(services[0].name, "adb-2A111FDJ30059P-K7Yh0P");
        assert_eq!(services[0].service, "_adb-tls-connect._tcp");
        assert_eq!(services[0].address, "192.168.1.42:36907");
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

    #[test]
    fn parses_forwarded_ports_for_the_selected_serial() {
        let raw = "\
YDVCEE89RKA6NBQK tcp:44268 tcp:37219
R58M12345AB tcp:40000 tcp:1234
YDVCEE89RKA6NBQK localabstract:scrcpy localabstract:scrcpy
192.168.240.112:5555 tcp:49040 tcp:5555
YDVCEE89RKA6NBQK tcp:44268 tcp:37219
";
        assert_eq!(parse_forward_ports(raw, "YDVCEE89RKA6NBQK"), vec![44268]);
        assert_eq!(
            parse_forward_ports(raw, "192.168.240.112:5555"),
            vec![49040]
        );
        assert!(parse_forward_ports(raw, "unknown").is_empty());
        assert!(parse_forward_ports("error: no server\n", "YDVCEE89RKA6NBQK").is_empty());
    }

    #[test]
    fn parses_adb_connect_results() {
        assert!(connect_succeeded(
            true,
            "connected to 192.168.240.112:5555",
            ""
        ));
        assert!(connect_succeeded(
            true,
            "already connected to 192.168.240.112:5555",
            ""
        ));
        assert!(!connect_succeeded(
            true,
            "failed to connect to '192.168.240.112:5555': Connection refused",
            ""
        ));
        assert!(!connect_succeeded(
            true,
            "unable to connect to 192.168.240.112:5555: Connection refused",
            ""
        ));
        assert!(!connect_succeeded(false, "connected to 1.2.3.4:5555", ""));
    }
}
