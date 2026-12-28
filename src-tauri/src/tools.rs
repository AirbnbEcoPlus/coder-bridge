use std::collections::VecDeque;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, Mutex};

use crate::process::{configure_command, kill_group, own_process_group, SIGKILL, SIGTERM};

pub const EVENT_LOGCAT: &str = "logcat-lines";
pub const EVENT_SCRCPY: &str = "scrcpy-state";

const LOGCAT_BUFFER_CAP: usize = 5000;
const LOGCAT_SPAWN_TIMEOUT: Duration = Duration::from_millis(800);
const SHELL_TIMEOUT: Duration = Duration::from_secs(20);
const SCREENSHOT_TIMEOUT: Duration = Duration::from_secs(20);
const INSTALL_TIMEOUT: Duration = Duration::from_secs(180);
const MAX_OUTPUT_CHARS: usize = 100_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LogcatEntry {
    /// `HH:MM:SS.mmm` from the device logcat timestamp.
    pub time: String,
    /// One-letter level (`V`, `D`, `I`, `W`, `E`, `F`, `S`).
    pub level: String,
    pub tag: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellResult {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolState {
    pub logcat_running: bool,
    pub scrcpy_running: bool,
}

struct LogcatSession {
    child: Child,
    pid: u32,
}

pub struct ToolManager {
    app: AppHandle,
    logcat: Mutex<Option<LogcatSession>>,
    lines: Arc<std::sync::Mutex<VecDeque<LogcatEntry>>>,
    line_tx: mpsc::UnboundedSender<LogcatEntry>,
    logcat_active: Arc<AtomicBool>,
    logcat_pid: AtomicU32,
    scrcpy_pid: Arc<std::sync::Mutex<Option<u32>>>,
    scrcpy_active: Arc<AtomicBool>,
}

impl ToolManager {
    pub fn new(app: AppHandle) -> Self {
        let (line_tx, line_rx) = mpsc::unbounded_channel();
        let lines = Arc::new(std::sync::Mutex::new(VecDeque::with_capacity(
            LOGCAT_BUFFER_CAP,
        )));
        spawn_logcat_flusher(app.clone(), line_rx, lines.clone());

        Self {
            app,
            logcat: Mutex::new(None),
            lines,
            line_tx,
            logcat_active: Arc::new(AtomicBool::new(false)),
            logcat_pid: AtomicU32::new(0),
            scrcpy_pid: Arc::new(std::sync::Mutex::new(None)),
            scrcpy_active: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn state(&self) -> ToolState {
        ToolState {
            logcat_running: self.logcat_active.load(Ordering::SeqCst),
            scrcpy_running: self.scrcpy_active.load(Ordering::SeqCst),
        }
    }

    pub fn snapshot_logcat(&self) -> Vec<LogcatEntry> {
        self.lines
            .lock()
            .map(|guard| guard.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn clear_logcat_buffer(&self) {
        if let Ok(mut guard) = self.lines.lock() {
            guard.clear();
        }
    }

    pub async fn start_logcat(&self, serial: &str) -> Result<(), String> {
        self.stop_logcat().await;
        self.clear_logcat_buffer();

        let mut cmd = adb_command(serial);
        cmd.args(["logcat", "-v", "threadtime"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        own_process_group(&mut cmd);
        let mut child = cmd.spawn().map_err(|err| spawn_error("adb", err))?;
        let pid = child.id().unwrap_or_default();

        if let Some(stdout) = child.stdout.take() {
            let tx = self.line_tx.clone();
            tokio::spawn(async move {
                read_logcat_stream(stdout, tx).await;
            });
        }
        if let Some(stderr) = child.stderr.take() {
            let tx = self.line_tx.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let message = line.trim().to_string();
                    if message.is_empty() {
                        continue;
                    }
                    let _ = tx.send(LogcatEntry {
                        time: String::new(),
                        level: "E".to_string(),
                        tag: "logcat".to_string(),
                        message,
                    });
                }
            });
        }

        *self.logcat.lock().await = Some(LogcatSession { child, pid });
        self.logcat_pid.store(pid, Ordering::SeqCst);
        self.logcat_active.store(true, Ordering::SeqCst);
        Ok(())
    }

    pub async fn stop_logcat(&self) {
        let session = self.logcat.lock().await.take();
        self.logcat_active.store(false, Ordering::SeqCst);
        self.logcat_pid.store(0, Ordering::SeqCst);
        if let Some(mut session) = session {
            if session.pid > 0 {
                kill_group(session.pid, SIGTERM);
            }
            if tokio::time::timeout(LOGCAT_SPAWN_TIMEOUT, session.child.wait())
                .await
                .is_err()
            {
                if session.pid > 0 {
                    kill_group(session.pid, SIGKILL);
                }
                let _ = session.child.kill().await;
                let _ = session.child.wait().await;
            }
        }
    }

    pub async fn start_scrcpy(&self, serial: &str) -> Result<(), String> {
        if self.scrcpy_active.load(Ordering::SeqCst) {
            return Ok(());
        }

        let mut cmd = Command::new("scrcpy");
        cmd.arg("-s")
            .arg(serial)
            .env("PATH", crate::paths::search_path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        configure_command(&mut cmd);
        own_process_group(&mut cmd);

        let mut child = cmd.spawn().map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                if cfg!(target_os = "windows") {
                    "scrcpy est introuvable dans le PATH : installe-le (`winget install Genymobile.scrcpy` ou `scoop install scrcpy`)".to_string()
                } else {
                    "scrcpy est introuvable dans le PATH : installe-le (paquet `scrcpy`)".to_string()
                }
            } else {
                format!("impossible de lancer scrcpy : {err}")
            }
        })?;
        let pid = child.id().unwrap_or_default();

        if let Ok(mut guard) = self.scrcpy_pid.lock() {
            *guard = Some(pid);
        }
        self.scrcpy_active.store(true, Ordering::SeqCst);
        let _ = self.app.emit(EVENT_SCRCPY, true);

        let app = self.app.clone();
        let pids = self.scrcpy_pid.clone();
        let active = self.scrcpy_active.clone();
        tauri::async_runtime::spawn(async move {
            let _ = child.wait().await;
            let still_ours = pids
                .lock()
                .map(|mut guard| {
                    if *guard == Some(pid) {
                        *guard = None;
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(false);
            if still_ours {
                active.store(false, Ordering::SeqCst);
                let _ = app.emit(EVENT_SCRCPY, false);
            }
        });

        Ok(())
    }

    pub async fn stop_scrcpy(&self) {
        self.stop_scrcpy_sync();
    }

    fn stop_scrcpy_sync(&self) {
        let pid = self
            .scrcpy_pid
            .lock()
            .ok()
            .and_then(|mut guard| guard.take());
        if let Some(pid) = pid {
            if pid > 0 {
                kill_group(pid, SIGTERM);
            }
            self.scrcpy_active.store(false, Ordering::SeqCst);
            let _ = self.app.emit(EVENT_SCRCPY, false);
        }
    }

    pub async fn stop_all(&self) {
        self.stop_logcat().await;
        self.stop_scrcpy().await;
    }

    /// Best-effort synchronous cleanup used when the app quits from the tray.
    pub fn shutdown(&self) {
        let pid = self.logcat_pid.swap(0, Ordering::SeqCst);
        self.logcat_active.store(false, Ordering::SeqCst);
        if pid > 0 {
            kill_group(pid, SIGTERM);
        }
        self.stop_scrcpy_sync();
    }
}

fn spawn_logcat_flusher(
    app: AppHandle,
    mut rx: mpsc::UnboundedReceiver<LogcatEntry>,
    buffer: Arc<std::sync::Mutex<VecDeque<LogcatEntry>>>,
) {
    tauri::async_runtime::spawn(async move {
        let mut batch: Vec<LogcatEntry> = Vec::with_capacity(64);
        while let Some(first) = rx.recv().await {
            batch.push(first);
            tokio::time::sleep(Duration::from_millis(150)).await;
            while let Ok(entry) = rx.try_recv() {
                batch.push(entry);
                if batch.len() >= 200 {
                    break;
                }
            }
            if let Ok(mut guard) = buffer.lock() {
                for entry in &batch {
                    if guard.len() >= LOGCAT_BUFFER_CAP {
                        guard.pop_front();
                    }
                    guard.push_back(entry.clone());
                }
            }
            let payload = std::mem::take(&mut batch);
            let _ = app.emit(EVENT_LOGCAT, &payload);
        }
    });
}

async fn read_logcat_stream<R>(reader: R, tx: mpsc::UnboundedSender<LogcatEntry>)
where
    R: tokio::io::AsyncRead + Unpin,
{
    let mut lines = BufReader::new(reader).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if tx.send(parse_logcat_line(&line)).is_err() {
            break;
        }
    }
}

/// Parse one `logcat -v threadtime` line:
/// `MM-DD HH:MM:SS.mmm  PID  TID L TAG: message`.
pub fn parse_logcat_line(raw: &str) -> LogcatEntry {
    let line = raw.trim_end_matches('\r');
    let tokens: Vec<&str> = line.split_whitespace().collect();
    let looks_like_entry = tokens.len() >= 6
        && tokens[0].contains('-')
        && tokens[1].contains(':')
        && tokens[2].chars().all(|c| c.is_ascii_digit())
        && tokens[3].chars().all(|c| c.is_ascii_digit())
        && is_logcat_level(tokens[4]);
    if !looks_like_entry {
        return LogcatEntry {
            time: String::new(),
            level: "I".to_string(),
            tag: String::new(),
            message: line.trim().to_string(),
        };
    }

    let tag = tokens[5].trim_end_matches(':').to_string();
    let message = if tokens.len() > 6 {
        tokens[6..].join(" ")
    } else {
        String::new()
    };
    LogcatEntry {
        time: tokens[1].to_string(),
        level: tokens[4].to_string(),
        tag,
        message,
    }
}

fn is_logcat_level(token: &str) -> bool {
    token.len() == 1
        && matches!(
            token.chars().next(),
            Some('V' | 'D' | 'I' | 'W' | 'E' | 'F' | 'S' | 'A')
        )
}

fn adb_command(serial: &str) -> Command {
    let mut cmd = Command::new("adb");
    cmd.arg("-s")
        .arg(serial)
        .env("PATH", crate::paths::search_path())
        .stdin(Stdio::null())
        .kill_on_drop(true);
    configure_command(&mut cmd);
    cmd
}

fn spawn_error(program: &str, err: std::io::Error) -> String {
    if err.kind() == std::io::ErrorKind::NotFound {
        if program == "adb" {
            format!(
                "`adb` est introuvable dans le PATH : {}",
                crate::error::adb_install_short()
            )
        } else {
            format!("`{program}` est introuvable dans le PATH")
        }
    } else {
        format!("impossible de lancer `{program}` : {err}")
    }
}

fn truncate_text(mut text: String, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text;
    }
    let mut cut = text
        .char_indices()
        .nth(max_chars)
        .map(|(index, _)| index)
        .unwrap_or(text.len());
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    text.truncate(cut);
    text.push_str("\n… (sortie tronquée)");
    text
}

fn combined_output(stdout: &[u8], stderr: &[u8]) -> String {
    let out = String::from_utf8_lossy(stdout);
    let err = String::from_utf8_lossy(stderr);
    let mut parts = Vec::new();
    if !out.trim().is_empty() {
        parts.push(out.trim().to_string());
    }
    if !err.trim().is_empty() {
        parts.push(err.trim().to_string());
    }
    parts.join("\n")
}

async fn take_screenshot(serial: &str) -> Result<String, String> {
    let mut cmd = adb_command(serial);
    cmd.args(["exec-out", "screencap", "-p"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let output = tokio::time::timeout(SCREENSHOT_TIMEOUT, cmd.output())
        .await
        .map_err(|_| "capture d'écran : délai dépassé".to_string())?
        .map_err(|err| spawn_error("adb", err))?;
    if !output.status.success() {
        let detail = combined_output(&output.stdout, &output.stderr);
        return Err(if detail.is_empty() {
            "échec de la capture d'écran".to_string()
        } else {
            detail
        });
    }
    if !output.stdout.starts_with(&[0x89, b'P', b'N', b'G']) {
        return Err("sortie inattendue de screencap (PNG attendu)".to_string());
    }
    Ok(format!(
        "data:image/png;base64,{}",
        base64_encode(&output.stdout)
    ))
}

async fn run_shell_command(serial: &str, command: &str) -> Result<ShellResult, String> {
    let command = command.trim();
    if command.is_empty() {
        return Err("commande vide".to_string());
    }
    let started = Instant::now();
    let mut cmd = adb_command(serial);
    cmd.arg("shell")
        .arg(command)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let output = tokio::time::timeout(SHELL_TIMEOUT, cmd.output())
        .await
        .map_err(|_| format!("commande interrompue après {}s", SHELL_TIMEOUT.as_secs()))?
        .map_err(|err| spawn_error("adb", err))?;
    Ok(ShellResult {
        stdout: truncate_text(
            String::from_utf8_lossy(&output.stdout).into_owned(),
            MAX_OUTPUT_CHARS,
        ),
        stderr: truncate_text(
            String::from_utf8_lossy(&output.stderr).into_owned(),
            MAX_OUTPUT_CHARS,
        ),
        exit_code: output.status.code(),
        duration_ms: started.elapsed().as_millis() as u64,
    })
}

async fn install_apk(serial: &str, path: &str) -> Result<String, String> {
    let path = path.trim();
    if path.is_empty() {
        return Err("chemin d'APK vide".to_string());
    }
    if !Path::new(path).is_file() {
        return Err(format!("fichier introuvable : {path}"));
    }
    if !path.to_ascii_lowercase().ends_with(".apk") {
        return Err("le fichier choisi n'est pas un APK (.apk)".to_string());
    }
    let mut cmd = adb_command(serial);
    cmd.arg("install")
        .arg("-r")
        .arg(path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let output = tokio::time::timeout(INSTALL_TIMEOUT, cmd.output())
        .await
        .map_err(|_| {
            format!(
                "installation interrompue après {}s",
                INSTALL_TIMEOUT.as_secs()
            )
        })?
        .map_err(|err| spawn_error("adb", err))?;
    let text = combined_output(&output.stdout, &output.stderr);
    if output.status.success() && text.contains("Success") {
        Ok(text)
    } else if text.is_empty() {
        Err("échec de l'installation".to_string())
    } else {
        Err(text)
    }
}

/// Base64 encoder (standard alphabet, padded) so screenshots need no extra crate.
pub fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[tauri::command]
pub async fn start_logcat(
    state: State<'_, Arc<ToolManager>>,
    serial: String,
) -> Result<(), String> {
    state.inner().start_logcat(&serial).await
}

#[tauri::command]
pub async fn stop_logcat(state: State<'_, Arc<ToolManager>>) -> Result<(), String> {
    state.inner().stop_logcat().await;
    Ok(())
}

#[tauri::command]
pub async fn clear_logcat(state: State<'_, Arc<ToolManager>>) -> Result<(), String> {
    state.inner().clear_logcat_buffer();
    Ok(())
}

#[tauri::command]
pub async fn get_logcat(state: State<'_, Arc<ToolManager>>) -> Result<Vec<LogcatEntry>, String> {
    Ok(state.inner().snapshot_logcat())
}

#[tauri::command]
pub async fn get_tool_state(state: State<'_, Arc<ToolManager>>) -> Result<ToolState, String> {
    Ok(state.inner().state())
}

#[tauri::command]
pub async fn take_screenshot_command(serial: String) -> Result<String, String> {
    take_screenshot(&serial).await
}

#[tauri::command]
pub async fn run_shell_command_command(
    serial: String,
    command: String,
) -> Result<ShellResult, String> {
    run_shell_command(&serial, &command).await
}

#[tauri::command]
pub async fn install_apk_command(serial: String, path: String) -> Result<String, String> {
    install_apk(&serial, &path).await
}

#[tauri::command]
pub async fn start_scrcpy(
    state: State<'_, Arc<ToolManager>>,
    serial: String,
) -> Result<(), String> {
    state.inner().start_scrcpy(&serial).await
}

#[tauri::command]
pub async fn stop_scrcpy(state: State<'_, Arc<ToolManager>>) -> Result<(), String> {
    state.inner().stop_scrcpy().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_threadtime_logcat_lines() {
        let entry = parse_logcat_line(
            "12-22 10:30:01.123  1234  1234 W ActivityManager: Slow operation: 42ms",
        );
        assert_eq!(entry.time, "10:30:01.123");
        assert_eq!(entry.level, "W");
        assert_eq!(entry.tag, "ActivityManager");
        assert_eq!(entry.message, "Slow operation: 42ms");

        let raw = parse_logcat_line("--------- beginning of main");
        assert_eq!(raw.level, "I");
        assert_eq!(raw.message, "--------- beginning of main");
    }

    #[test]
    fn truncates_output_on_char_boundary() {
        let text = "é".repeat(10);
        let cut = truncate_text(text, 4);
        assert!(cut.starts_with("éééé"));
        assert!(cut.contains("tronquée"));
    }

    #[test]
    fn base64_matches_known_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64_encode(&[0x89, b'P', b'N', b'G']), "iVBORw==");
    }
}
