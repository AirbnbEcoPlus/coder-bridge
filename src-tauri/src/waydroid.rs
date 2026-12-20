use std::net::Ipv4Addr;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;

/// Budget for `waydroid status`; the app must never block on a stuck daemon.
const STATUS_TIMEOUT: Duration = Duration::from_secs(2);
const WAYDROID_IFACE: &str = "/sys/class/net/waydroid0";
const LEASE_FILE: &str = "/var/lib/misc/dnsmasq.waydroid0.leases";
/// Waydroid's adbd listens on the default adb TCP port.
const ADB_PORT: u16 = 5555;

/// A running Waydroid container reachable through the host's adb server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaydroidTarget {
    pub ip: String,
    pub serial: String,
}

impl WaydroidTarget {
    fn new(ip: String) -> Self {
        let serial = format!("{ip}:{ADB_PORT}");
        Self { ip, serial }
    }
}

/// Detect a running Waydroid container and resolve its adb serial.
///
/// The `waydroid0` bridge only exists while the container runs, so its
/// presence avoids spawning the CLI on machines where Waydroid is stopped.
pub async fn detect() -> Option<WaydroidTarget> {
    if !Path::new(WAYDROID_IFACE).exists() {
        return None;
    }

    // Reading the dnsmasq lease is instant; fall back to the CLI when the file
    // is missing or unreadable (different permissions, older versions, ...).
    let ip = lease_ip().or(status_ip().await)?;
    Some(WaydroidTarget::new(ip))
}

fn lease_ip() -> Option<String> {
    let raw = std::fs::read_to_string(LEASE_FILE).ok()?;
    parse_lease_ip(&raw)
}

/// Extract the first IPv4 address from a dnsmasq lease file.
pub fn parse_lease_ip(raw: &str) -> Option<String> {
    raw.lines().find_map(|line| {
        line.split_whitespace()
            .find_map(|token| token.parse::<Ipv4Addr>().ok())
            .map(|ip| ip.to_string())
    })
}

async fn status_ip() -> Option<String> {
    let mut cmd = Command::new("waydroid");
    cmd.arg("status")
        .env("PATH", crate::paths::search_path())
        .stdin(Stdio::null())
        .kill_on_drop(true);

    let output = tokio::time::timeout(STATUS_TIMEOUT, cmd.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }

    parse_status_ip(&String::from_utf8_lossy(&output.stdout))
}

/// Extract the container IP from `waydroid status`, only when the session runs.
pub fn parse_status_ip(raw: &str) -> Option<String> {
    let mut running = false;
    let mut ip = None;

    for line in raw.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();

        if key.eq_ignore_ascii_case("Session") {
            running = value.eq_ignore_ascii_case("RUNNING");
        } else if key.eq_ignore_ascii_case("IP address")
            && value.parse::<Ipv4Addr>().is_ok()
        {
            ip = Some(value.to_string());
        }
    }

    if running {
        ip
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_lease_ip, parse_status_ip};

    const RUNNING: &str = "\
Session:\tRUNNING
Container:\tRUNNING
Vendor type:\tMAINLINE
IP address:\t192.168.240.112
Session user:\tuser(1000)
Wayland display:\twayland-0
";

    #[test]
    fn extracts_ip_when_session_runs() {
        assert_eq!(
            parse_status_ip(RUNNING),
            Some("192.168.240.112".to_string())
        );
    }

    #[test]
    fn ignores_stopped_or_unknown_sessions() {
        assert_eq!(
            parse_status_ip("Session:\tSTOPPED\nIP address:\t192.168.240.112\n"),
            None
        );
        assert_eq!(
            parse_status_ip("Session:\tRUNNING\nIP address:\tUNKNOWN\n"),
            None
        );
        assert_eq!(parse_status_ip(""), None);
    }

    #[test]
    fn extracts_ip_from_dnsmasq_lease() {
        let lease = "1790000000 00:16:3e:aa:bb:cc 192.168.240.112 waydroid *\n";
        assert_eq!(parse_lease_ip(lease), Some("192.168.240.112".to_string()));
        assert_eq!(parse_lease_ip(""), None);
    }
}
