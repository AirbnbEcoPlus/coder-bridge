use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::process::{Child, Command};

use crate::error::BridgeError;
use crate::process::{configure_command, own_process_group};

const LIST_TIMEOUT: Duration = Duration::from_secs(30);
const SSH_TIMEOUT: Duration = Duration::from_secs(90);
/// Short budget for environment probes (`coder version`, `coder whoami`).
const ENV_TIMEOUT: Duration = Duration::from_secs(4);

/// Subset of `coder list --output json` we actually need.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoderWorkspace {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub owner_name: String,
    #[serde(default)]
    pub latest_build: Option<LatestBuild>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LatestBuild {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub transition: String,
}

impl CoderWorkspace {
    /// `owner/name`, the identifier accepted by `coder ssh`.
    pub fn full_name(&self) -> String {
        if self.owner_name.is_empty() {
            self.name.clone()
        } else {
            format!("{}/{}", self.owner_name, self.name)
        }
    }

    pub fn status(&self) -> &str {
        self.latest_build
            .as_ref()
            .map(|build| build.status.as_str())
            .unwrap_or("unknown")
    }

    /// Enough to expose the phone: the build is up.
    ///
    /// `latest_build.transition` is the transition kind (`start`, `stop`), never
    /// empty, so only `status` matters here.
    pub fn is_running(&self) -> bool {
        self.status() == "running"
    }
}

fn map_spawn(err: std::io::Error) -> BridgeError {
    if err.kind() == std::io::ErrorKind::NotFound {
        BridgeError::CoderMissing
    } else {
        BridgeError::Io(err)
    }
}

async fn run_coder(args: &[&str]) -> Result<std::process::Output, BridgeError> {
    run_coder_with_timeout(args, LIST_TIMEOUT).await
}

async fn run_coder_with_timeout(
    args: &[&str],
    timeout: Duration,
) -> Result<std::process::Output, BridgeError> {
    let mut cmd = Command::new("coder");
    cmd.args(args)
        .env("PATH", crate::paths::search_path())
        .stdin(Stdio::null())
        .kill_on_drop(true);
    configure_command(&mut cmd);

    match tokio::time::timeout(timeout, cmd.output()).await {
        Ok(Ok(output)) => Ok(output),
        Ok(Err(err)) => Err(map_spawn(err)),
        Err(_) => Err(BridgeError::Command {
            cmd: format!("coder {}", args.join(" ")),
            detail: format!("délai dépassé ({}s)", timeout.as_secs()),
        }),
    }
}

/// Extracts the CLI version from `coder version` (first `vX.Y...` token).
pub fn parse_coder_version(raw: &str) -> Option<String> {
    for line in raw.lines() {
        for token in line.split_whitespace() {
            let token = token.trim_matches(|c| c == ',' || c == ';' || c == '(' || c == ')');
            if let Some(rest) = token.strip_prefix('v') {
                let mut parts = rest.split('.');
                let major = parts.next().unwrap_or_default();
                let minor = parts.next().unwrap_or_default();
                if !major.is_empty()
                    && major.chars().all(|c| c.is_ascii_digit())
                    && !minor.is_empty()
                    && minor.chars().next().is_some_and(|c| c.is_ascii_digit())
                {
                    return Some(token.to_string());
                }
            }
        }
    }
    None
}

/// True when a `coder` failure means the CLI has no active session.
pub fn is_not_logged_in(raw: &str) -> bool {
    let lowered = raw.to_lowercase();
    lowered.contains("not logged in") || lowered.contains("login")
}

/// Version reported by `coder version`, with a short timeout.
pub async fn version() -> Result<String, BridgeError> {
    let out = run_coder_with_timeout(&["version"], ENV_TIMEOUT).await?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    if let Some(parsed) = parse_coder_version(&stdout).or_else(|| parse_coder_version(&stderr)) {
        return Ok(parsed);
    }
    let detail = clean_stderr(&stderr);
    Err(BridgeError::Command {
        cmd: "coder version".to_string(),
        detail: if detail.is_empty() {
            format!("sortie inattendue : {}", stdout.trim())
        } else {
            detail
        },
    })
}

/// Whether `coder whoami` succeeds (active session). Non-login failures map to `false`.
pub async fn whoami_logged_in() -> Result<bool, BridgeError> {
    let out = run_coder_with_timeout(&["whoami"], ENV_TIMEOUT).await?;
    if out.status.success() {
        return Ok(true);
    }
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if is_not_logged_in(&combined) {
        return Ok(false);
    }
    Err(BridgeError::Command {
        cmd: "coder whoami".to_string(),
        detail: clean_stderr(&String::from_utf8_lossy(&out.stderr)),
    })
}

/// `coder` prints a help banner and a warning before the real error: keep the
/// actionable line so the UI never shows a wall of CLI help.
pub fn clean_stderr(raw: &str) -> String {
    let lines: Vec<&str> = raw
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();

    if let Some(line) = lines.iter().rev().find(|line| line.starts_with("error:")) {
        return line.trim_start_matches("error:").trim().to_string();
    }

    lines
        .last()
        .map(|line| (*line).to_string())
        .unwrap_or_default()
}

fn explain_failure(command: &str, stderr: &str) -> BridgeError {
    let detail = clean_stderr(stderr);
    if detail.to_lowercase().contains("not logged in") {
        return BridgeError::CoderNotLoggedIn;
    }
    BridgeError::Command {
        cmd: command.to_string(),
        detail: if detail.is_empty() {
            "aucune sortie".to_string()
        } else {
            detail
        },
    }
}

/// `coder list --output json`.
///
/// Warnings printed on stderr (including the CLI/server `version mismatch` noise)
/// are ignored on purpose: stdout is the only contract we rely on.
pub async fn list_workspaces() -> Result<Vec<CoderWorkspace>, BridgeError> {
    let out = run_coder(&["list", "--output", "json"]).await?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);

    // `coder` interleaves warnings (version mismatch, outdated client) with the
    // payload and may exit non-zero for them, so the JSON array wins when present.
    if let Some(array) = extract_json_array(&stdout) {
        if let Ok(mut workspaces) = serde_json::from_str::<Vec<CoderWorkspace>>(array) {
            workspaces.sort_by(|a, b| {
                a.owner_name
                    .cmp(&b.owner_name)
                    .then_with(|| a.name.cmp(&b.name))
            });
            return Ok(workspaces);
        }
    }

    Err(explain_failure("coder list", &stderr))
}

/// First `[` … last `]` of the output, so banners printed around the JSON are ignored.
pub fn extract_json_array(raw: &str) -> Option<&str> {
    let start = raw.find('[')?;
    let end = raw.rfind(']')?;
    (end > start).then(|| &raw[start..=end])
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteProbe {
    /// adb protocol version found in the workspace (`1.0.41`), `None` when adb is missing.
    pub adb: Option<String>,
    /// First free loopback port of the workspace.
    pub port: Option<u16>,
    /// Raw preflight output, kept for the diagnostic log.
    pub raw: String,
}

/// One-shot SSH call: checks remote adb and finds a free loopback port.
pub async fn preflight(workspace: &str) -> Result<RemoteProbe, BridgeError> {
    let script = shell_quote(PREFLIGHT_SCRIPT);
    let mut cmd = Command::new("coder");
    cmd.args(["ssh", "--disable-autostart", workspace, "--", "bash", "-c"])
        .arg(&script)
        .env("PATH", crate::paths::search_path())
        .stdin(Stdio::null())
        .kill_on_drop(true);
    configure_command(&mut cmd);

    let output = match tokio::time::timeout(SSH_TIMEOUT, cmd.output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(err)) => return Err(map_spawn(err)),
        Err(_) => {
            return Err(BridgeError::Command {
                cmd: "coder ssh (préflight)".to_string(),
                detail: format!("délai dépassé ({}s)", SSH_TIMEOUT.as_secs()),
            })
        }
    };

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    if !output.status.success() {
        let lowered = stderr.to_lowercase();
        if lowered.contains("not running") || lowered.contains("is stopped") {
            return Err(BridgeError::WorkspaceNotRunning {
                workspace: workspace.to_string(),
                status: "stopped".to_string(),
            });
        }
        return Err(explain_failure(&format!("coder ssh {workspace}"), &stderr));
    }

    Ok(parse_preflight(&stdout))
}

pub fn parse_preflight(stdout: &str) -> RemoteProbe {
    let mut probe = RemoteProbe {
        adb: None,
        port: None,
        raw: stdout.trim().to_string(),
    };

    for line in stdout.lines() {
        let line = line.trim();
        if let Some(version) = line.strip_prefix("ADB:") {
            let version = version.trim();
            if !version.is_empty() && version != "missing" {
                probe.adb = crate::adb_local::parse_protocol_version(version);
            }
        } else if let Some(port) = line.strip_prefix("PORT:") {
            probe.port = port.trim().parse::<u16>().ok().filter(|port| *port != 0);
        }
    }

    probe
}

pub struct TunnelSpec {
    pub workspace: String,
    pub remote_port: u16,
}

/// Spawn `coder ssh` with a reverse forward of the local adb server, plus a
/// supervision loop that reports the remote device list every few seconds.
pub fn spawn_tunnel(spec: &TunnelSpec) -> Result<Child, BridgeError> {
    let forward = format!("{}:127.0.0.1:5037", spec.remote_port);
    let script = shell_quote(&REMOTE_SCRIPT.replace("__PORT__", &spec.remote_port.to_string()));

    let mut cmd = Command::new("coder");
    cmd.arg("ssh")
        .arg("--disable-autostart")
        .arg("-R")
        .arg(&forward)
        .arg(&spec.workspace)
        .arg("--")
        .arg("bash")
        .arg("-c")
        .arg(&script)
        .env("PATH", crate::paths::search_path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    configure_command(&mut cmd);

    // Own process group: killing the group takes down helpers spawned by the CLI.
    own_process_group(&mut cmd);

    cmd.spawn().map_err(map_spawn)
}

/// Spawn a secondary `coder ssh` mirroring a host TCP port into the workspace
/// loopback. `adb forward` listeners live on the adb server host, so without
/// this mirror a workspace client (Flutter VM service, scrcpy…) gets
/// `Connection refused` on the forwarded port.
pub fn spawn_port_mirror(workspace: &str, port: u16) -> Result<Child, BridgeError> {
    spawn_mirror(workspace, port, "-R")
}

/// Spawn a local `ssh -L` tunnel forwarding a host loopback port into the
/// workspace. Used to mirror `adb reverse` mappings: the local adb server dials
/// `127.0.0.1:<port>` on this machine, and this tunnel hands the connection to
/// the service listening on the same port in the workspace.
pub fn spawn_reverse_mirror(workspace: &str, port: u16) -> Result<Child, BridgeError> {
    spawn_mirror(workspace, port, "-L")
}

fn spawn_mirror(workspace: &str, port: u16, direction: &str) -> Result<Child, BridgeError> {
    let forward = format!("{port}:127.0.0.1:{port}");
    let script = shell_quote(MIRROR_SCRIPT);
    let mut cmd = Command::new("coder");
    cmd.arg("ssh")
        .arg("--disable-autostart")
        .arg(direction)
        .arg(&forward)
        .arg(workspace)
        .arg("--")
        .arg("bash")
        .arg("-c")
        .arg(&script)
        .env("PATH", crate::paths::search_path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    configure_command(&mut cmd);

    // Own process group, like the main tunnel, so teardown kills helpers.
    own_process_group(&mut cmd);

    cmd.spawn().map_err(map_spawn)
}

/// Prefix used by the remote script to send machine-readable events.
pub const BRIDGE_PREFIX: &str = "@@bridge@@";

/// `coder ssh` joins the command arguments with spaces and hands the result to
/// the remote shell, losing argument boundaries. Quote each script so it stays
/// a single `bash -c` operand (otherwise `while …; do …; done` is split and the
/// remote command dies immediately).
pub fn shell_quote(arg: &str) -> String {
    format!("'{}'", arg.replace('\'', "'\\''"))
}

const MIRROR_SCRIPT: &str = "while :; do sleep 3600; done";

const PREFLIGHT_SCRIPT: &str = r#"set -u
if command -v adb >/dev/null 2>&1; then
  printf 'ADB:%s\n' "$(adb version 2>/dev/null | head -n 1)"
else
  printf 'ADB:missing\n'
fi
port=0
for cand in 5037 $(seq 15037 15100); do
  if ! (exec 3<>/dev/tcp/127.0.0.1/$cand) 2>/dev/null; then
    port=$cand
    break
  fi
done
printf 'PORT:%s\n' "$port"
"#;

const REMOTE_SCRIPT: &str = r#"set -u
BRIDGE_ADB_PORT=__PORT__
bridge_adb() { adb -H 127.0.0.1 -P "$BRIDGE_ADB_PORT" "$@"; }
bridge_adb devices >/dev/null 2>&1 || true
printf '@@bridge@@tunnel-up\n'
while :; do
  bridge_adb devices 2>&1 | tr '\n' ';' | sed 's/^/@@bridge@@devices:/'
  printf '\n'
  sleep 5
done
"#;

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = r#"[
      {"id":"a1","name":"api","owner_name":"alice","latest_build":{"status":"running","transition":"start"}},
      {"id":"b2","name":"web","owner_name":"alice","latest_build":{"status":"stopped","transition":"stop"}},
      {"id":"c3","name":"ml","owner_name":"bob","latest_build":{"status":"starting","transition":"start"}},
      {"id":"d4","name":"legacy","owner_name":"bob"}
    ]"#;

    #[test]
    fn deserializes_coder_list_and_filters_running() {
        let workspaces: Vec<CoderWorkspace> = serde_json::from_str(LIST).unwrap();
        assert_eq!(workspaces.len(), 4);
        assert_eq!(workspaces[0].full_name(), "alice/api");
        assert!(
            workspaces[0].is_running(),
            "a running build has transition=start, not an empty transition"
        );
        assert!(!workspaces[1].is_running());
        assert!(!workspaces[2].is_running());
        assert!(
            !workspaces[3].is_running(),
            "no latest_build is not running"
        );
    }

    #[test]
    fn tolerates_warnings_around_the_json() {
        let raw = "version mismatch: client v2.40.1, server v2.39.5\n\
                   download v2.39.5 with: 'curl -fsSL http://example/install.sh | sh'\n\
                   [{\"id\":\"a1\",\"name\":\"api\",\"owner_name\":\"alice\",\"latest_build\":{\"status\":\"running\",\"transition\":\"start\"}}]\n";
        let array = extract_json_array(raw).expect("json array");
        let workspaces: Vec<CoderWorkspace> = serde_json::from_str(array).unwrap();
        assert_eq!(workspaces.len(), 1);
        assert!(workspaces[0].is_running());
    }

    #[test]
    fn missing_json_is_detected() {
        assert_eq!(extract_json_array("error: You are not logged in"), None);
        assert_eq!(extract_json_array("[]"), Some("[]"));
    }

    #[test]
    fn parses_preflight_output() {
        let probe = parse_preflight("ADB:Android Debug Bridge version 1.0.41\nPORT:15042\n");
        assert_eq!(probe.adb.as_deref(), Some("1.0.41"));
        assert_eq!(probe.port, Some(15042));
    }

    #[test]
    fn port_zero_is_rejected() {
        let probe = parse_preflight("ADB:missing\nPORT:0\n");
        assert_eq!(probe.adb, None);
        assert_eq!(probe.port, None);
    }

    #[test]
    fn parses_coder_version_outputs() {
        assert_eq!(
            parse_coder_version("Coder v2.20.1 (build abc123)\n"),
            Some("v2.20.1".to_string())
        );
        assert_eq!(
            parse_coder_version("\nv2.40.1\n"),
            Some("v2.40.1".to_string())
        );
        assert_eq!(parse_coder_version("version inconnue"), None);
        assert_eq!(parse_coder_version(""), None);
    }

    #[test]
    fn detects_logged_out_messages() {
        assert!(is_not_logged_in(
            "error: You are not logged in. Try logging in using 'coder login <url>'."
        ));
        assert!(!is_not_logged_in("network timeout"));
    }

    #[test]
    fn extracts_the_actionable_stderr_line() {
        let raw = "Encountered an error running \"coder list\", see \"coder list --help\" for more information\nerror: You are not logged in. Try logging in using 'coder login <url>'.\n";
        assert_eq!(
            clean_stderr(raw),
            "You are not logged in. Try logging in using 'coder login <url>'."
        );
    }

    #[test]
    fn quotes_remote_scripts_so_coder_ssh_keeps_one_argument() {
        assert_eq!(shell_quote(MIRROR_SCRIPT), "'while :; do sleep 3600; done'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
        // `coder ssh` joins args with spaces: the quoted loop must stay one operand.
        assert_eq!(
            format!("bash -c {}", shell_quote(MIRROR_SCRIPT)),
            "bash -c 'while :; do sleep 3600; done'"
        );
    }
}
