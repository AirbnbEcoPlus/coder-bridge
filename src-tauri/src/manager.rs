use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::Child;
use tokio::sync::{mpsc, oneshot, watch, Mutex, RwLock};
use tokio::time::MissedTickBehavior;

use crate::adb_local;
use crate::coder_cli::{self, TunnelSpec};
use crate::error::{BridgeError, ErrorPayload};
use crate::notifications::{self, Notifier};
use crate::process::{kill_group, SIGKILL, SIGTERM};
use crate::settings::Settings;
use crate::tray::TrayHandles;

pub const EVENT_STATE: &str = "state-changed";
pub const EVENT_LOG: &str = "tunnel-log";

/// How long the phone may take to show up in the workspace.
pub const READY_TIMEOUT: Duration = Duration::from_secs(45);
/// Minimum delay between two automatic attempts for the same pair.
const AUTO_RETRY_COOLDOWN: Duration = Duration::from_secs(30);
/// How often local `adb forward --list` is scanned for ports to mirror.
const MIRROR_POLL_INTERVAL: Duration = Duration::from_secs(1);
/// Delay before retrying a failed port mirror.
const MIRROR_RETRY_COOLDOWN: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Idle,
    Detecting,
    Preparing,
    Tunneling,
    Ready,
    Disconnecting,
    Error,
}

impl Phase {
    pub fn is_active(self) -> bool {
        matches!(
            self,
            Phase::Detecting
                | Phase::Preparing
                | Phase::Tunneling
                | Phase::Ready
                | Phase::Disconnecting
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Info,
    Warn,
    Error,
    Success,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogLine {
    pub level: LogLevel,
    pub source: String,
    pub line: String,
    /// Milliseconds since the Unix epoch, formatted by the frontend.
    pub ts: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MirrorDirection {
    Forward,
    Reverse,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortMirrorInfo {
    pub direction: MirrorDirection,
    /// Forward: host port mirrored into the workspace.
    /// Reverse: host loopback port reached by the device.
    pub port: u16,
    /// Reverse only: device-side listening port.
    pub device_port: Option<u16>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeStatus {
    pub phase: Phase,
    pub message: String,
    pub serial: Option<String>,
    pub workspace: Option<String>,
    pub remote_port: Option<u16>,
    pub auto_connect: bool,
    pub mirror_reverse: bool,
    pub notifications: bool,
    pub last_serial: Option<String>,
    pub last_workspace: Option<String>,
    pub error: Option<ErrorPayload>,
    /// Milliseconds since the Unix epoch when the bridge became ready, `None` otherwise.
    pub connected_since: Option<u64>,
    /// Active adb forward/reverse mirrors for this session.
    pub mirrors: Vec<PortMirrorInfo>,
}

impl BridgeStatus {
    fn initial(settings: &Settings) -> Self {
        Self {
            phase: Phase::Idle,
            message: "Prêt".to_string(),
            serial: None,
            workspace: None,
            remote_port: None,
            auto_connect: settings.auto_connect,
            mirror_reverse: settings.mirror_reverse,
            notifications: settings.notifications,
            last_serial: settings.last_serial.clone(),
            last_workspace: settings.last_workspace.clone(),
            error: None,
            connected_since: None,
            mirrors: Vec::new(),
        }
    }
}

/// Keeps the session clock coherent across phase transitions: it starts the
/// first time the bridge reaches `Ready` and is cleared when leaving an active
/// session (idle, error, initial state).
pub fn record_phase(status: &mut BridgeStatus, phase: Phase, now_ms: u64) {
    status.phase = phase;
    match phase {
        Phase::Ready => {
            if status.connected_since.is_none() {
                status.connected_since = Some(now_ms);
            }
        }
        Phase::Idle | Phase::Error => {
            status.connected_since = None;
        }
        Phase::Detecting | Phase::Preparing | Phase::Tunneling | Phase::Disconnecting => {}
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SessionState {
    Waiting,
    Ready,
    Gone(String),
    Failed(String),
}

struct Session {
    serial: String,
    workspace: String,
    pid: u32,
    cancel: Option<oneshot::Sender<()>>,
    join: Option<tokio::task::JoinHandle<()>>,
}

struct RawLine {
    source: &'static str,
    line: String,
}

pub struct BridgeManager {
    app: AppHandle,
    status: RwLock<BridgeStatus>,
    session: Mutex<Option<Session>>,
    settings: Mutex<Settings>,
    /// Serializes connect/disconnect so two pipelines never interleave.
    op: Mutex<()>,
    quitting: AtomicBool,
    tray: std::sync::Mutex<Option<TrayHandles>>,
    auto_attempt: std::sync::Mutex<Option<(String, String, Instant)>>,
    notifier: tokio::sync::Mutex<Notifier>,
    log_tx: mpsc::UnboundedSender<LogLine>,
}

impl BridgeManager {
    pub fn new(app: AppHandle) -> Self {
        let (log_tx, log_rx) = mpsc::unbounded_channel();
        spawn_log_flusher(app.clone(), log_rx);

        // Read persisted settings synchronously so the first paint is already correct.
        let settings = Settings::load(&app);

        Self {
            app,
            status: RwLock::new(BridgeStatus::initial(&settings)),
            session: Mutex::new(None),
            settings: Mutex::new(settings),
            op: Mutex::new(()),
            quitting: AtomicBool::new(false),
            tray: std::sync::Mutex::new(None),
            auto_attempt: std::sync::Mutex::new(None),
            notifier: tokio::sync::Mutex::new(Notifier::new()),
            log_tx,
        }
    }

    /// Emit a native notification for a meaningful phase transition, if the
    /// setting is enabled. Never fires twice for the same state (anti-spam).
    async fn notify_transition(
        &self,
        previous: Phase,
        next: Phase,
        workspace: Option<&str>,
        message: &str,
    ) {
        let enabled = self.settings.lock().await.notifications;
        let event = {
            let mut notifier = self.notifier.lock().await;
            if !enabled {
                notifier.reset();
                return;
            }
            notifier.on_transition(previous, next, workspace, message)
        };
        if let Some(event) = event {
            notifications::show(&self.app, event);
        }
    }

    pub async fn snapshot(&self) -> BridgeStatus {
        self.status.read().await.clone()
    }

    pub fn is_quitting(&self) -> bool {
        self.quitting.load(Ordering::SeqCst)
    }

    pub fn set_tray(&self, handles: TrayHandles) {
        *self.tray.lock().unwrap_or_else(|err| err.into_inner()) = Some(handles);
    }

    /// False when the environment has no tray host (no appindicator/DBus).
    pub fn has_tray(&self) -> bool {
        self.tray
            .lock()
            .map(|guard| guard.is_some())
            .unwrap_or(false)
    }

    /// Append a diagnostic line. Bursts are batched before being emitted.
    pub fn log(&self, level: LogLevel, source: &str, line: impl Into<String>) {
        let line = line.into();
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return;
        }
        // Constraint: CLI `version mismatch` noise must not pollute the UI.
        if trimmed.to_lowercase().contains("version mismatch") {
            return;
        }
        let _ = self.log_tx.send(LogLine {
            level,
            source: source.to_string(),
            line: trimmed.to_string(),
            ts: now_ms(),
        });
    }

    async fn mutate<F>(&self, apply: F)
    where
        F: FnOnce(&mut BridgeStatus),
    {
        let (previous, snapshot) = {
            let mut status = self.status.write().await;
            let previous = status.phase;
            apply(&mut status);
            (previous, status.clone())
        };
        let _ = self.app.emit(EVENT_STATE, &snapshot);
        if let Ok(guard) = self.tray.lock() {
            if let Some(handles) = guard.as_ref() {
                handles.update(&snapshot);
            }
        }
        self.notify_transition(
            previous,
            snapshot.phase,
            snapshot
                .workspace
                .as_deref()
                .or(snapshot.last_workspace.as_deref()),
            &snapshot.message,
        )
        .await;
    }

    pub async fn set_phase(&self, phase: Phase, message: impl Into<String>) {
        let message = message.into();
        self.mutate(|status| {
            let now = now_ms();
            record_phase(status, phase, now);
            status.message = message.clone();
            if phase != Phase::Error {
                status.error = None;
            }
        })
        .await;
    }

    async fn fail(&self, err: &BridgeError) {
        let payload = ErrorPayload::from(err);
        self.log(LogLevel::Error, "erreur", payload.message.clone());
        if let Some(hint) = payload.hint.clone() {
            self.log(LogLevel::Warn, "conseil", hint);
        }
        self.mutate(|status| {
            status.phase = Phase::Error;
            status.connected_since = None;
            status.message = payload.message.clone();
            status.error = Some(payload.clone());
        })
        .await;
    }

    async fn fail_message(&self, message: impl Into<String>) {
        let message = message.into();
        self.mutate(|status| {
            status.phase = Phase::Error;
            status.connected_since = None;
            status.message = message.clone();
            status.error = Some(ErrorPayload {
                code: "tunnel-lost".to_string(),
                message: message.clone(),
                hint: None,
            });
        })
        .await;
    }

    pub async fn set_auto_connect(&self, enabled: bool) -> Result<(), BridgeError> {
        let mut settings = self.settings.lock().await;
        settings.auto_connect = enabled;
        settings.save(&self.app);
        drop(settings);

        self.mutate(|status| status.auto_connect = enabled).await;
        Ok(())
    }

    pub async fn set_mirror_reverse(&self, enabled: bool) -> Result<(), BridgeError> {
        let mut settings = self.settings.lock().await;
        settings.mirror_reverse = enabled;
        settings.save(&self.app);
        drop(settings);

        self.mutate(|status| status.mirror_reverse = enabled).await;
        Ok(())
    }

    pub async fn set_notifications(&self, enabled: bool) -> Result<(), BridgeError> {
        let mut settings = self.settings.lock().await;
        settings.notifications = enabled;
        settings.save(&self.app);
        drop(settings);

        if !enabled {
            self.notifier.lock().await.reset();
        }
        self.mutate(|status| status.notifications = enabled).await;
        Ok(())
    }

    pub async fn mirror_reverse_enabled(&self) -> bool {
        self.settings.lock().await.mirror_reverse
    }

    pub async fn network_devices(&self) -> Vec<String> {
        self.settings.lock().await.network_devices.clone()
    }

    /// Remember a network device (`host:port`) in the persisted settings.
    pub async fn remember_network_device(&self, serial: &str) -> Result<(), BridgeError> {
        let mut settings = self.settings.lock().await;
        if !settings.network_devices.iter().any(|known| known == serial) {
            settings.network_devices.push(serial.to_string());
            settings.save(&self.app);
        }
        Ok(())
    }

    /// Disconnect and forget a network device.
    pub async fn forget_network_device(&self, serial: &str) -> Result<(), BridgeError> {
        let _ = adb_local::disconnect_network(serial).await;
        let mut settings = self.settings.lock().await;
        settings.network_devices.retain(|known| known != serial);
        settings.save(&self.app);
        drop(settings);
        self.log(
            LogLevel::Info,
            "adb",
            format!("appareil réseau {serial} oublié"),
        );
        Ok(())
    }

    async fn set_mirrors(&self, mirrors: Vec<PortMirrorInfo>) {
        self.mutate(|status| status.mirrors = mirrors).await;
    }

    /// Full pipeline: local device → workspace preflight → reverse SSH tunnel → readiness.
    pub async fn connect(
        self: &Arc<Self>,
        serial: String,
        workspace: String,
    ) -> Result<(), BridgeError> {
        let _op = match self.op.try_lock() {
            Ok(guard) => guard,
            Err(_) => {
                return Err(BridgeError::Busy);
            }
        };

        if self.session.lock().await.is_some() {
            return Err(BridgeError::AlreadyConnected(workspace));
        }

        self.mutate(|status| {
            status.phase = Phase::Detecting;
            status.connected_since = None;
            status.message = format!("Recherche de {serial}…");
            status.error = None;
        })
        .await;

        let result = self.run_pipeline(&serial, &workspace).await;
        if let Err(err) = &result {
            self.fail(err).await;
        }
        result
    }

    async fn run_pipeline(
        self: &Arc<Self>,
        serial: &str,
        workspace: &str,
    ) -> Result<(), BridgeError> {
        adb_local::ensure_server().await?;

        let known_networks = self.network_devices().await;
        if known_networks.iter().any(|known| known == serial) {
            // Network devices lose their TCP connection across adb restarts or
            // Wi-Fi hiccups: retry `adb connect` before declaring them offline.
            let needs_connect = match adb_local::find_device(serial, &known_networks).await {
                Ok(device) => !matches!(device.state.as_str(), "device" | "unauthorized"),
                Err(_) => true,
            };
            if needs_connect && matches!(adb_local::connect_network(serial).await, Ok(true)) {
                self.log(
                    LogLevel::Info,
                    "adb",
                    format!("reconnexion réseau de {serial} réussie"),
                );
            }
        }

        let device = adb_local::find_device(serial, &known_networks).await?;
        match device.state.as_str() {
            "device" => {}
            "unauthorized" => {
                return Err(BridgeError::Unauthorized {
                    serial: serial.to_string(),
                })
            }
            other => {
                return Err(BridgeError::DeviceNotReady {
                    serial: serial.to_string(),
                    state: other.to_string(),
                })
            }
        }
        self.log(
            LogLevel::Info,
            "adb",
            format!("{} prêt ({})", device.label(), device.transport_label()),
        );

        self.mutate(|status| {
            status.phase = Phase::Preparing;
            status.message = "Vérification du workspace…".to_string();
        })
        .await;

        let workspaces = coder_cli::list_workspaces().await?;
        let target = workspaces
            .iter()
            .find(|candidate| candidate.full_name() == workspace)
            .ok_or_else(|| BridgeError::UnknownWorkspace {
                workspace: workspace.to_string(),
            })?;
        if !target.is_running() {
            return Err(BridgeError::WorkspaceNotRunning {
                workspace: workspace.to_string(),
                status: target.status().to_string(),
            });
        }

        let local_adb = adb_local::protocol_version().await?;

        self.mutate(|status| {
            status.message = "Préflight du workspace (adb distant, port libre)…".to_string();
        })
        .await;

        let probe = coder_cli::preflight(workspace).await?;
        let Some(remote_adb) = probe.adb.clone() else {
            return Err(BridgeError::RemoteAdbMissing);
        };
        if remote_adb != local_adb {
            return Err(BridgeError::AdbVersionMismatch {
                local: local_adb,
                remote: remote_adb,
            });
        }

        let remote_port = probe.port.ok_or(BridgeError::NoRemotePort)?;
        if remote_port != 5037 {
            self.log(
                LogLevel::Warn,
                "bridge",
                format!(
                    "port 5037 occupé dans le workspace : repli sur {remote_port} — les outils distants devront utiliser `adb -P {remote_port}` ou `ANDROID_ADB_SERVER_PORT={remote_port}`"
                ),
            );
        }

        self.mutate(|status| {
            status.phase = Phase::Tunneling;
            status.message = format!("Tunnel -R {remote_port} → adb local…");
        })
        .await;

        let child = coder_cli::spawn_tunnel(&TunnelSpec {
            workspace: workspace.to_string(),
            remote_port,
        })?;
        let pid = child.id().unwrap_or_default();

        let (cancel_tx, cancel_rx) = oneshot::channel();
        let (state_tx, state_rx) = watch::channel(SessionState::Waiting);
        let join = tokio::spawn(supervise(
            self.clone(),
            child,
            cancel_rx,
            state_tx,
            serial.to_string(),
            workspace.to_string(),
        ));

        *self.session.lock().await = Some(Session {
            serial: serial.to_string(),
            workspace: workspace.to_string(),
            pid,
            cancel: Some(cancel_tx),
            join: Some(join),
        });

        self.mutate(|status| {
            status.serial = Some(serial.to_string());
            status.workspace = Some(workspace.to_string());
            status.remote_port = Some(remote_port);
        })
        .await;

        match tokio::time::timeout(READY_TIMEOUT, wait_state(state_rx)).await {
            Ok(Ok(SessionState::Ready)) => {
                self.persist_selection(serial, workspace).await;
                self.set_phase(Phase::Ready, "Appareil visible dans le workspace")
                    .await;
                Ok(())
            }
            Ok(Ok(SessionState::Gone(reason) | SessionState::Failed(reason))) => {
                self.teardown().await;
                Err(BridgeError::Command {
                    cmd: "coder ssh".to_string(),
                    detail: reason,
                })
            }
            Ok(Ok(SessionState::Waiting)) | Ok(Err(())) => {
                self.teardown().await;
                Err(BridgeError::Command {
                    cmd: "coder ssh".to_string(),
                    detail: "supervision interrompue".to_string(),
                })
            }
            Err(_) => {
                self.teardown().await;
                Err(BridgeError::ReadyTimeout {
                    secs: READY_TIMEOUT.as_secs(),
                })
            }
        }
    }

    async fn persist_selection(&self, serial: &str, workspace: &str) {
        let mut settings = self.settings.lock().await;
        settings.last_serial = Some(serial.to_string());
        settings.last_workspace = Some(workspace.to_string());
        settings.save(&self.app);
        drop(settings);

        self.mutate(|status| {
            status.last_serial = Some(serial.to_string());
            status.last_workspace = Some(workspace.to_string());
        })
        .await;
    }

    pub async fn disconnect(&self) -> Result<(), BridgeError> {
        let _op = match self.op.try_lock() {
            Ok(guard) => guard,
            Err(_) => return Err(BridgeError::Busy),
        };

        if self.session.lock().await.is_none() {
            return Err(BridgeError::NotConnected);
        }

        self.teardown().await;
        Ok(())
    }

    async fn teardown(&self) {
        self.mutate(|status| {
            status.phase = Phase::Disconnecting;
            status.message = "Fermeture du tunnel…".to_string();
        })
        .await;

        let session = self.session.lock().await.take();
        if let Some(mut session) = session {
            if let Some(cancel) = session.cancel.take() {
                let _ = cancel.send(());
            }
            if let Some(join) = session.join.take() {
                if tokio::time::timeout(Duration::from_secs(6), join)
                    .await
                    .is_err()
                {
                    kill_group(session.pid, SIGKILL);
                }
            }
            self.log(
                LogLevel::Info,
                "bridge",
                format!("pont fermé ({} → {})", session.serial, session.workspace),
            );
        }

        self.mutate(|status| {
            status.phase = Phase::Idle;
            status.message = "Déconnecté".to_string();
            status.serial = None;
            status.workspace = None;
            status.remote_port = None;
            status.error = None;
            status.connected_since = None;
            status.mirrors = Vec::new();
        })
        .await;
    }

    /// Called every 2s by the monitor.
    pub async fn tick(self: &Arc<Self>) {
        let status = self.snapshot().await;
        let active = self.session.lock().await.is_some();
        let known_networks = self.network_devices().await;

        if active {
            let Some(serial) = status.serial.clone() else {
                return;
            };
            match adb_local::find_device(&serial, &known_networks).await {
                Ok(device) if device.is_ready() => {}
                Ok(device) => self.log(
                    LogLevel::Warn,
                    "adb",
                    format!("{serial} en état `{}`", device.state),
                ),
                Err(_) => {
                    self.log(
                        LogLevel::Warn,
                        "adb",
                        format!("{serial} n'est plus détecté : fermeture du pont"),
                    );
                    self.teardown().await;
                    self.mutate(|status| {
                        status.message = format!("{serial} n'est plus détecté — pont fermé");
                    })
                    .await;
                }
            }
            return;
        }

        if !status.auto_connect || status.phase != Phase::Idle {
            return;
        }

        let (Some(serial), Some(workspace)) =
            (status.last_serial.clone(), status.last_workspace.clone())
        else {
            return;
        };

        if self.auto_cooldown(&serial, &workspace) {
            return;
        }

        match adb_local::find_device(&serial, &known_networks).await {
            Ok(device) if device.is_ready() => {
                self.mark_auto_attempt(&serial, &workspace);
                self.log(
                    LogLevel::Info,
                    "auto",
                    format!("{serial} détecté : connexion à {workspace}"),
                );
                let _ = self.connect(serial, workspace).await;
            }
            _ => {}
        }
    }

    fn auto_cooldown(&self, serial: &str, workspace: &str) -> bool {
        let guard = self
            .auto_attempt
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        match guard.as_ref() {
            Some((last_serial, last_workspace, at)) => {
                last_serial == serial
                    && last_workspace == workspace
                    && at.elapsed() < AUTO_RETRY_COOLDOWN
            }
            None => false,
        }
    }

    fn mark_auto_attempt(&self, serial: &str, workspace: &str) {
        if let Ok(mut guard) = self.auto_attempt.lock() {
            *guard = Some((serial.to_string(), workspace.to_string(), Instant::now()));
        }
    }

    /// Best-effort synchronous cleanup used when the user quits from the tray.
    pub fn shutdown(&self) {
        self.quitting.store(true, Ordering::SeqCst);
        if let Ok(mut guard) = self.session.try_lock() {
            if let Some(session) = guard.take() {
                if let Some(cancel) = session.cancel {
                    let _ = cancel.send(());
                }
                if session.pid > 0 {
                    kill_group(session.pid, SIGTERM);
                }
            }
        }
    }
}

fn spawn_log_flusher(app: AppHandle, mut rx: mpsc::UnboundedReceiver<LogLine>) {
    tauri::async_runtime::spawn(async move {
        let mut batch: Vec<LogLine> = Vec::with_capacity(64);
        while let Some(first) = rx.recv().await {
            batch.push(first);
            tokio::time::sleep(Duration::from_millis(120)).await;
            while let Ok(line) = rx.try_recv() {
                batch.push(line);
                if batch.len() >= 200 {
                    break;
                }
            }
            let payload = std::mem::take(&mut batch);
            let _ = app.emit(EVENT_LOG, &payload);
        }
    });
}

async fn wait_state(mut rx: watch::Receiver<SessionState>) -> Result<SessionState, ()> {
    loop {
        {
            let current = rx.borrow().clone();
            if current != SessionState::Waiting {
                return Ok(current);
            }
        }
        if rx.changed().await.is_err() {
            return Err(());
        }
    }
}

struct PortMirror {
    child: Child,
    pid: u32,
    device_port: Option<u16>,
}

async fn supervise(
    mgr: Arc<BridgeManager>,
    mut child: Child,
    mut cancel: oneshot::Receiver<()>,
    state_tx: watch::Sender<SessionState>,
    serial: String,
    workspace: String,
) {
    let pid = child.id().unwrap_or_default();

    let (line_tx, mut line_rx) = mpsc::unbounded_channel::<RawLine>();
    if let Some(stdout) = child.stdout.take() {
        tokio::spawn(read_lines(stdout, "coder", line_tx.clone()));
    }
    if let Some(stderr) = child.stderr.take() {
        tokio::spawn(read_lines(stderr, "ssh", line_tx.clone()));
    }
    drop(line_tx);

    let mut ready = false;
    let mut misses: u32 = 0;
    let mut lines_open = true;
    let mut ticker = tokio::time::interval(Duration::from_millis(250));
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut mirror_ticker = tokio::time::interval(MIRROR_POLL_INTERVAL);
    mirror_ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut mirrors: HashMap<u16, PortMirror> = HashMap::new();
    let mut mirror_retry_at: HashMap<u16, Instant> = HashMap::new();
    let mut reverse_mirrors: HashMap<u16, PortMirror> = HashMap::new();
    let mut reverse_retry_at: HashMap<u16, Instant> = HashMap::new();

    loop {
        tokio::select! {
            biased;

            _ = &mut cancel => {
                stop_all_mirrors(&mut mirrors).await;
                stop_all_mirrors(&mut reverse_mirrors).await;
                terminate(&mut child, pid).await;
                break;
            }

            _ = ticker.tick() => {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        stop_all_mirrors(&mut mirrors).await;
                        stop_all_mirrors(&mut reverse_mirrors).await;
                        mgr.set_mirrors(Vec::new()).await;
                        let code = status
                            .code()
                            .map(|value| value.to_string())
                            .unwrap_or_else(|| "signal".to_string());
                        let message = format!("coder ssh s'est arrêté (code {code})");
                        if !mgr.is_quitting() {
                            let _ = state_tx.send(SessionState::Failed(message.clone()));
                            if ready {
                                mgr.fail_message(message).await;
                            } else {
                                mgr.log(LogLevel::Error, "ssh", message);
                            }
                        }
                        break;
                    }
                    Ok(None) => {}
                    Err(err) => {
                        stop_all_mirrors(&mut mirrors).await;
                        stop_all_mirrors(&mut reverse_mirrors).await;
                        mgr.set_mirrors(Vec::new()).await;
                        mgr.log(LogLevel::Error, "ssh", format!("attente du processus : {err}"));
                        break;
                    }
                }
            }

            _ = mirror_ticker.tick() => {
                sync_mirrors(
                    &mgr,
                    &workspace,
                    &serial,
                    &mut mirrors,
                    &mut mirror_retry_at,
                    &mut reverse_mirrors,
                    &mut reverse_retry_at,
                )
                .await;
            }

            line = line_rx.recv(), if lines_open => {
                match line {
                    Some(raw) => {
                        if raw.source == "coder" && raw.line.starts_with(coder_cli::BRIDGE_PREFIX) {
                            let payload = raw
                                .line
                                .trim_start_matches(coder_cli::BRIDGE_PREFIX)
                                .trim()
                                .to_string();
                            handle_bridge_event(&mgr, &state_tx, &serial, &payload, &mut ready, &mut misses)
                                .await;
                            continue;
                        }
                        if is_noise(&raw.line) {
                            continue;
                        }
                        let level = level_for(&raw.line);
                        mgr.log(level, raw.source, raw.line);
                    }
                    None => {
                        lines_open = false;
                    }
                }
            }
        }
    }
}

async fn sync_mirrors(
    mgr: &Arc<BridgeManager>,
    workspace: &str,
    serial: &str,
    forward_mirrors: &mut HashMap<u16, PortMirror>,
    forward_retry: &mut HashMap<u16, Instant>,
    reverse_mirrors: &mut HashMap<u16, PortMirror>,
    reverse_retry: &mut HashMap<u16, Instant>,
) {
    if let Ok(ports) = adb_local::forwarded_ports(serial).await {
        let wanted: Vec<(u16, Option<u16>)> = ports.into_iter().map(|port| (port, None)).collect();
        sync_mirror_set(
            mgr,
            workspace,
            MirrorDirection::Forward,
            &wanted,
            forward_mirrors,
            forward_retry,
            coder_cli::spawn_port_mirror,
        )
        .await;
    }

    if mgr.mirror_reverse_enabled().await {
        if let Ok(rules) = adb_local::reversed_rules(serial).await {
            let mut wanted: Vec<(u16, Option<u16>)> = Vec::new();
            for rule in rules {
                // A forward mirror already exposes the workspace on this port;
                // a reverse mirror on the same port would create a loop.
                if forward_mirrors.contains_key(&rule.host_port) {
                    continue;
                }
                if wanted.iter().any(|(port, _)| *port == rule.host_port) {
                    continue;
                }
                wanted.push((rule.host_port, Some(rule.device_port)));
            }
            sync_mirror_set(
                mgr,
                workspace,
                MirrorDirection::Reverse,
                &wanted,
                reverse_mirrors,
                reverse_retry,
                coder_cli::spawn_reverse_mirror,
            )
            .await;
        }
    } else {
        sync_mirror_set(
            mgr,
            workspace,
            MirrorDirection::Reverse,
            &[],
            reverse_mirrors,
            reverse_retry,
            coder_cli::spawn_reverse_mirror,
        )
        .await;
    }

    let mut infos: Vec<PortMirrorInfo> = Vec::new();
    let mut forward_ports: Vec<u16> = forward_mirrors.keys().copied().collect();
    forward_ports.sort_unstable();
    for port in forward_ports {
        infos.push(PortMirrorInfo {
            direction: MirrorDirection::Forward,
            port,
            device_port: None,
        });
    }
    let mut reverse_ports: Vec<(u16, Option<u16>)> = reverse_mirrors
        .iter()
        .map(|(port, mirror)| (*port, mirror.device_port))
        .collect();
    reverse_ports.sort_unstable_by_key(|(port, _)| *port);
    for (port, device_port) in reverse_ports {
        infos.push(PortMirrorInfo {
            direction: MirrorDirection::Reverse,
            port,
            device_port,
        });
    }
    mgr.set_mirrors(infos).await;
}

async fn sync_mirror_set(
    mgr: &Arc<BridgeManager>,
    workspace: &str,
    direction: MirrorDirection,
    wanted: &[(u16, Option<u16>)],
    mirrors: &mut HashMap<u16, PortMirror>,
    retry_at: &mut HashMap<u16, Instant>,
    spawn: fn(&str, u16) -> Result<Child, BridgeError>,
) {
    let ports: Vec<u16> = wanted.iter().map(|(port, _)| *port).collect();

    let removed: Vec<u16> = mirrors
        .keys()
        .copied()
        .filter(|port| !ports.contains(port))
        .collect();
    for port in removed {
        if let Some(mut mirror) = mirrors.remove(&port) {
            stop_mirror(&mut mirror).await;
            mgr.log(
                LogLevel::Info,
                "miroir",
                mirror_removed_message(direction, port),
            );
        }
    }
    retry_at.retain(|port, _| ports.contains(port));

    let dead: Vec<u16> = mirrors
        .iter_mut()
        .filter_map(|(port, mirror)| match mirror.child.try_wait() {
            Ok(Some(_)) => Some(*port),
            _ => None,
        })
        .collect();
    for port in dead {
        mirrors.remove(&port);
        retry_at.insert(port, Instant::now());
        mgr.log(
            LogLevel::Warn,
            "miroir",
            format!(
                "miroir tcp:{port} arrêté, nouvelle tentative dans {}s",
                MIRROR_RETRY_COOLDOWN.as_secs()
            ),
        );
    }

    for &(port, device_port) in wanted {
        if mirrors.contains_key(&port) {
            continue;
        }
        if retry_at
            .get(&port)
            .is_some_and(|at| at.elapsed() < MIRROR_RETRY_COOLDOWN)
        {
            continue;
        }
        match spawn(workspace, port) {
            Ok(mut mirror) => {
                let pid = mirror.id().unwrap_or_default();
                if let Some(stdout) = mirror.stdout.take() {
                    tokio::spawn(forward_mirror_logs(stdout, mgr.clone()));
                }
                if let Some(stderr) = mirror.stderr.take() {
                    tokio::spawn(forward_mirror_logs(stderr, mgr.clone()));
                }
                mirrors.insert(
                    port,
                    PortMirror {
                        child: mirror,
                        pid,
                        device_port,
                    },
                );
                retry_at.remove(&port);
                mgr.log(
                    LogLevel::Info,
                    "miroir",
                    mirror_active_message(direction, port, device_port),
                );
            }
            Err(err) => {
                retry_at.insert(port, Instant::now());
                mgr.log(
                    LogLevel::Warn,
                    "miroir",
                    format!("impossible de miroiter tcp:{port} : {err}"),
                );
            }
        }
    }
}

fn mirror_active_message(
    direction: MirrorDirection,
    port: u16,
    device_port: Option<u16>,
) -> String {
    match direction {
        MirrorDirection::Forward => {
            format!("redirection adb tcp:{port} → accessible dans le workspace")
        }
        MirrorDirection::Reverse => format!(
            "redirection inverse (appareil tcp:{}) → service du workspace sur tcp:{port}",
            device_port.unwrap_or(port)
        ),
    }
}

fn mirror_removed_message(direction: MirrorDirection, port: u16) -> String {
    match direction {
        MirrorDirection::Forward => format!("redirection adb tcp:{port} retirée"),
        MirrorDirection::Reverse => format!("redirection inverse tcp:{port} retirée"),
    }
}

async fn forward_mirror_logs<R>(reader: R, mgr: Arc<BridgeManager>)
where
    R: AsyncRead + Unpin,
{
    let mut lines = BufReader::new(reader).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let line = line.replace('\r', "");
        if line.len() > 4000 || is_noise(&line) {
            continue;
        }
        let level = level_for(&line);
        mgr.log(level, "miroir", line);
    }
}

async fn stop_mirror(mirror: &mut PortMirror) {
    if mirror.pid > 0 {
        kill_group(mirror.pid, SIGTERM);
    }
    if tokio::time::timeout(Duration::from_millis(800), mirror.child.wait())
        .await
        .is_err()
    {
        if mirror.pid > 0 {
            kill_group(mirror.pid, SIGKILL);
        }
        let _ = mirror.child.kill().await;
        let _ = mirror.child.wait().await;
    }
}

async fn stop_all_mirrors(mirrors: &mut HashMap<u16, PortMirror>) {
    let mut entries: Vec<PortMirror> = mirrors.drain().map(|(_, mirror)| mirror).collect();
    for mirror in &entries {
        if mirror.pid > 0 {
            kill_group(mirror.pid, SIGTERM);
        }
    }
    for mirror in &mut entries {
        if tokio::time::timeout(Duration::from_millis(800), mirror.child.wait())
            .await
            .is_err()
        {
            if mirror.pid > 0 {
                kill_group(mirror.pid, SIGKILL);
            }
            let _ = mirror.child.kill().await;
            let _ = mirror.child.wait().await;
        }
    }
}

async fn handle_bridge_event(
    mgr: &Arc<BridgeManager>,
    state_tx: &watch::Sender<SessionState>,
    serial: &str,
    payload: &str,
    ready: &mut bool,
    misses: &mut u32,
) {
    if payload == "tunnel-up" {
        mgr.log(
            LogLevel::Info,
            "bridge",
            "tunnel SSH ouvert, attente de l'appareil…",
        );
        return;
    }

    let Some(list) = payload.strip_prefix("devices:") else {
        return;
    };

    let found = workspace_lists_device(list, serial);

    if found {
        *misses = 0;
        if !*ready {
            *ready = true;
            let _ = state_tx.send(SessionState::Ready);
            mgr.log(
                LogLevel::Success,
                "bridge",
                "appareil détecté dans le workspace",
            );
            mgr.set_phase(Phase::Ready, "Appareil visible dans le workspace")
                .await;
        }
    } else if *ready {
        *misses += 1;
        if *misses == 1 {
            mgr.log(
                LogLevel::Warn,
                "bridge",
                "l'appareil n'est plus listé côté workspace (nouvelle vérification…)",
            );
        }
        if *misses >= 3 {
            *ready = false;
            let _ = state_tx.send(SessionState::Gone(
                "l'appareil a disparu du workspace".to_string(),
            ));
            mgr.set_phase(Phase::Error, "l'appareil a disparu du workspace")
                .await;
        }
    }
}

fn is_noise(line: &str) -> bool {
    let lowered = line.to_lowercase();
    lowered.contains("version mismatch")
}

/// True when `serial` is listed as `device` in the workspace adb output.
///
/// The tunnel reports the remote `adb devices` output with newlines replaced by
/// `;`, so the serial must be matched per chunk, never by substring.
pub fn workspace_lists_device(list: &str, serial: &str) -> bool {
    list.split(';').any(|chunk| {
        let mut parts = chunk.split_whitespace();
        matches!((parts.next(), parts.next()), (Some(id), Some("device")) if id == serial)
    })
}

fn level_for(line: &str) -> LogLevel {
    let lowered = line.to_lowercase();
    if lowered.contains("error") || lowered.contains("failed") || lowered.contains("fatal") {
        LogLevel::Error
    } else if lowered.contains("warn") {
        LogLevel::Warn
    } else {
        LogLevel::Info
    }
}

async fn read_lines<R>(reader: R, source: &'static str, tx: mpsc::UnboundedSender<RawLine>)
where
    R: AsyncRead + Unpin,
{
    let mut lines = BufReader::new(reader).lines();
    loop {
        match lines.next_line().await {
            Ok(Some(line)) => {
                let line = line.replace('\r', "");
                if line.len() > 4000 {
                    continue;
                }
                if tx.send(RawLine { source, line }).is_err() {
                    break;
                }
            }
            Ok(None) => break,
            Err(_) => break,
        }
    }
}

async fn terminate(child: &mut Child, pid: u32) {
    kill_group(pid, SIGTERM);
    if tokio::time::timeout(Duration::from_secs(3), child.wait())
        .await
        .is_err()
    {
        kill_group(pid, SIGKILL);
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::{record_phase, workspace_lists_device};
    use crate::manager::{BridgeStatus, Phase};
    use crate::settings::Settings;

    #[test]
    fn matches_the_expected_serial_only() {
        let list = "List of devices attached;YDVCEE89RKA6NBQK\tdevice;R58M12345AB\tunauthorized;";
        assert!(workspace_lists_device(list, "YDVCEE89RKA6NBQK"));
        assert!(!workspace_lists_device(list, "R58M12345AB"));
        assert!(!workspace_lists_device(list, "YDVCEE89RKA6NB"));
        assert!(!workspace_lists_device("", "YDVCEE89RKA6NBQK"));
    }

    #[test]
    fn matches_waydroid_tcp_serials() {
        let list = "List of devices attached;192.168.240.112:5555\tdevice product:waydroid_arm64 model:WayDroid;";
        assert!(workspace_lists_device(list, "192.168.240.112:5555"));
        assert!(!workspace_lists_device(list, "192.168.240.112"));
    }

    #[test]
    fn ignores_offline_entries_and_adb_errors() {
        let list = "List of devices attached;R58M12345AB\toffline;error: device unauthorized;";
        assert!(!workspace_lists_device(list, "R58M12345AB"));
    }

    #[test]
    fn connected_since_tracks_ready_and_teardown() {
        let mut status = BridgeStatus::initial(&Settings::default());
        assert_eq!(status.connected_since, None);

        record_phase(&mut status, Phase::Detecting, 1_000);
        assert_eq!(status.connected_since, None);

        record_phase(&mut status, Phase::Ready, 2_500);
        assert_eq!(status.connected_since, Some(2_500));

        // A repeated Ready (supervisor + pipeline) must keep the original clock.
        record_phase(&mut status, Phase::Ready, 9_999);
        assert_eq!(status.connected_since, Some(2_500));

        record_phase(&mut status, Phase::Disconnecting, 10_000);
        assert_eq!(status.connected_since, Some(2_500));

        record_phase(&mut status, Phase::Idle, 11_000);
        assert_eq!(status.connected_since, None);

        record_phase(&mut status, Phase::Ready, 12_000);
        record_phase(&mut status, Phase::Error, 13_000);
        assert_eq!(status.connected_since, None);
    }

    #[test]
    fn status_serializes_connected_since_as_camel_case() {
        let status = BridgeStatus::initial(&Settings::default());
        let json = serde_json::to_value(&status).unwrap();
        assert!(json.get("connectedSince").is_some());
        assert!(json["connectedSince"].is_null());
    }
}
