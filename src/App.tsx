import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";

import { api } from "./api";
import type {
  AndroidDevice,
  BridgeStatus,
  CoderWorkspace,
  EnvironmentInfo,
  LogLevel,
  LogLine,
  Phase,
} from "./types";

const APP_VERSION = "v0.2.0";

const PHASE_LABEL: Record<Phase, string> = {
  idle: "Déconnecté",
  detecting: "Détection USB",
  preparing: "Préparation",
  tunneling: "Tunnel actif",
  ready: "Connecté",
  disconnecting: "Déconnexion",
  error: "Erreur",
};

const PHASE_TITLE: Record<Phase, string> = {
  idle: "En veille",
  detecting: "Détection USB",
  preparing: "Préflight",
  tunneling: "Tunnel en cours",
  ready: "Pont prêt",
  disconnecting: "Fermeture",
  error: "Incident",
};

const PHASE_STAMP: Record<Phase, string> = {
  idle: "HORS LIGNE",
  detecting: "DÉTECTION",
  preparing: "PRÉFLIGHT",
  tunneling: "TUNNEL",
  ready: "PRÊT",
  disconnecting: "FERMETURE",
  error: "ERREUR",
};

type StepState = "done" | "active" | "pending" | "error";

const STEPS: Array<{ num: string; label: string }> = [
  { num: "01", label: "USB" },
  { num: "02", label: "PRÉFLIGHT" },
  { num: "03", label: "TUNNEL" },
  { num: "04", label: "PRÊT" },
];

function stepStates(phase: Phase): StepState[] {
  switch (phase) {
    case "detecting":
      return ["active", "pending", "pending", "pending"];
    case "preparing":
      return ["done", "active", "pending", "pending"];
    case "tunneling":
      return ["done", "done", "active", "pending"];
    case "ready":
      return ["done", "done", "done", "done"];
    case "disconnecting":
      return ["done", "done", "done", "active"];
    case "error":
      return ["error", "error", "error", "error"];
    case "idle":
    default:
      return ["pending", "pending", "pending", "pending"];
  }
}

const LEVEL_FILTERS: Array<{ value: LogLevel | "all"; label: string }> = [
  { value: "all", label: "Tous" },
  { value: "info", label: "Info" },
  { value: "warn", label: "Warn" },
  { value: "error", label: "Erreur" },
  { value: "success", label: "Succès" },
];

function formatTime(ts: number): string {
  return new Date(ts).toLocaleTimeString("fr-FR", { hour12: false });
}

function formatElapsed(totalSeconds: number): string {
  const safe = Math.max(0, totalSeconds);
  const minutes = Math.floor(safe / 60);
  const seconds = safe % 60;
  return `${String(minutes).padStart(2, "0")}:${String(seconds).padStart(2, "0")}`;
}

function fullName(workspace: CoderWorkspace): string {
  return workspace.owner_name
    ? `${workspace.owner_name}/${workspace.name}`
    : workspace.name;
}

function isRunning(workspace: CoderWorkspace): boolean {
  // `latest_build.transition` is "start"/"stop", not a liveness flag.
  return workspace.latest_build?.status === "running";
}

async function copyText(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    // Fall back to the legacy path below when the webview refuses clipboard access.
  }
  try {
    const area = document.createElement("textarea");
    area.value = text;
    area.setAttribute("readonly", "");
    area.style.position = "fixed";
    area.style.opacity = "0";
    document.body.appendChild(area);
    area.select();
    const ok = document.execCommand("copy");
    document.body.removeChild(area);
    return ok;
  } catch {
    return false;
  }
}

function Logo() {
  return (
    <svg
      className="logo"
      viewBox="0 0 48 48"
      role="img"
      aria-label="Logo Coder Bridge"
    >
      <rect x="2" y="2" width="44" height="44" rx="5" fill="#FF5A1F" stroke="#F2ECDD" strokeWidth="2.5" />
      <path
        d="M10 35V25.5a14 14 0 0 1 28 0V35"
        fill="none"
        stroke="#141414"
        strokeWidth="3.2"
        strokeLinejoin="round"
      />
      <path d="M6 35h36" fill="none" stroke="#141414" strokeWidth="3.2" strokeLinecap="round" />
      <path d="M15 35V21.5M33 35V21.5" fill="none" stroke="#141414" strokeWidth="2.4" />
      <circle cx="24" cy="24.5" r="3.4" fill="#1E40FF" stroke="#141414" strokeWidth="1.6" />
    </svg>
  );
}

export default function App() {
  const [status, setStatus] = useState<BridgeStatus | null>(null);
  const [workspaces, setWorkspaces] = useState<CoderWorkspace[]>([]);
  const [devices, setDevices] = useState<AndroidDevice[]>([]);
  const [environment, setEnvironment] = useState<EnvironmentInfo | null>(null);
  const [envLoading, setEnvLoading] = useState(false);
  const [logs, setLogs] = useState<LogLine[]>([]);
  const [serial, setSerial] = useState("");
  const [workspace, setWorkspace] = useState("");
  const [workspaceQuery, setWorkspaceQuery] = useState("");
  const [consoleOpen, setConsoleOpen] = useState(false);
  const [levelFilter, setLevelFilter] = useState<LogLevel | "all">("all");
  const [logQuery, setLogQuery] = useState("");
  const [autoScroll, setAutoScroll] = useState(true);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [deviceError, setDeviceError] = useState<string | null>(null);
  const [workspaceError, setWorkspaceError] = useState<string | null>(null);
  const [now, setNow] = useState(() => Date.now());

  const logRef = useRef<HTMLDivElement | null>(null);
  const hydrated = useRef(false);
  const copyTimer = useRef<number | null>(null);

  const copyFeedback = useCallback(async (key: string, text: string) => {
    const ok = await copyText(text);
    if (!ok) {
      return;
    }
    setCopiedKey(key);
    if (copyTimer.current !== null) {
      window.clearTimeout(copyTimer.current);
    }
    copyTimer.current = window.setTimeout(() => {
      setCopiedKey((current) => (current === key ? null : current));
      copyTimer.current = null;
    }, 1600);
  }, []);

  useEffect(
    () => () => {
      if (copyTimer.current !== null) {
        window.clearTimeout(copyTimer.current);
      }
    },
    [],
  );

  const refreshDevices = useCallback(async () => {
    try {
      const list = await api.getDevices();
      setDevices(list);
      setSerial((current) =>
        current && list.some((device) => device.serial === current)
          ? current
          : (list[0]?.serial ?? ""),
      );
      setDeviceError(null);
    } catch (err) {
      setDeviceError(String(err));
    }
  }, []);

  const refreshWorkspaces = useCallback(async () => {
    try {
      const list = await api.getWorkspaces();
      setWorkspaces(list);
      setWorkspace((current) => {
        const running = list.filter(isRunning);
        if (current && running.some((entry) => fullName(entry) === current)) {
          return current;
        }
        return running[0] ? fullName(running[0]) : "";
      });
      setWorkspaceError(null);
    } catch (err) {
      setWorkspaceError(String(err));
    }
  }, []);

  const refreshEnvironment = useCallback(async () => {
    setEnvLoading(true);
    try {
      const info = await api.getEnvironment();
      setEnvironment(info);
    } catch (err) {
      setEnvironment({
        adbVersion: null,
        adbError: String(err),
        coderVersion: null,
        coderError: String(err),
        coderLoggedIn: null,
      });
    } finally {
      setEnvLoading(false);
    }
  }, []);

  useEffect(() => {
    let disposed = false;
    const unlisteners: Array<() => void> = [];

    void (async () => {
      const [stateUnlisten, logUnlisten] = await Promise.all([
        listen<BridgeStatus>("state-changed", (event) => setStatus(event.payload)),
        listen<LogLine[]>("tunnel-log", (event) =>
          setLogs((previous) => [...previous, ...event.payload].slice(-400)),
        ),
      ]);

      if (disposed) {
        stateUnlisten();
        logUnlisten();
        return;
      }
      unlisteners.push(stateUnlisten, logUnlisten);
    })();

    void api.getStatus().then(setStatus).catch((err) => setActionError(String(err)));
    void refreshDevices();
    void refreshWorkspaces();
    void refreshEnvironment();

    return () => {
      disposed = true;
      unlisteners.forEach((unlisten) => unlisten());
    };
  }, [refreshDevices, refreshWorkspaces, refreshEnvironment]);

  useEffect(() => {
    const timer = window.setInterval(() => void refreshDevices(), 4000);
    return () => window.clearInterval(timer);
  }, [refreshDevices]);

  useEffect(() => {
    if (!status || hydrated.current) {
      return;
    }
    hydrated.current = true;
    if (status.lastSerial) {
      setSerial(status.lastSerial);
    }
    if (status.lastWorkspace) {
      setWorkspace(status.lastWorkspace);
    }
  }, [status]);

  const phase: Phase = status?.phase ?? "idle";
  const connected = phase === "ready";
  const connectedSince = status?.connectedSince ?? null;

  useEffect(() => {
    if (!connected) {
      return;
    }
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [connected]);

  const elapsed = connected && connectedSince !== null
    ? Math.floor((now - connectedSince) / 1000)
    : 0;

  useEffect(() => {
    if (consoleOpen && autoScroll && logRef.current) {
      logRef.current.scrollTop = logRef.current.scrollHeight;
    }
  }, [logs, consoleOpen, autoScroll]);

  const runningWorkspaces = useMemo(() => workspaces.filter(isRunning), [workspaces]);

  const filteredWorkspaces = useMemo(() => {
    const query = workspaceQuery.trim().toLowerCase();
    if (!query) {
      return runningWorkspaces;
    }
    return runningWorkspaces.filter((entry) =>
      fullName(entry).toLowerCase().includes(query),
    );
  }, [runningWorkspaces, workspaceQuery]);

  const filteredLogs = useMemo(() => {
    const query = logQuery.trim().toLowerCase();
    return logs.filter((entry) => {
      if (levelFilter !== "all" && entry.level !== levelFilter) {
        return false;
      }
      if (!query) {
        return true;
      }
      return (
        entry.line.toLowerCase().includes(query) ||
        entry.source.toLowerCase().includes(query) ||
        entry.level.toLowerCase().includes(query)
      );
    });
  }, [logs, levelFilter, logQuery]);

  const active = status !== null && phase !== "idle" && phase !== "error";
  const selectedDevice = devices.find((device) => device.serial === serial);
  const message = actionError ?? status?.error?.message ?? status?.message ?? "";
  const remotePort = status?.remotePort ?? null;
  const busyLabel = phase === "disconnecting" ? "Déconnexion…" : "Connexion…";
  const states = stepStates(phase);
  const canConnect = Boolean(serial && workspace && status);
  const actionDisabled = busy || (active ? phase === "disconnecting" : !canConnect);
  const showError = actionError !== null || (phase === "error" && status?.error !== null);
  const errorCode = actionError !== null ? "action" : (status?.error?.code ?? "erreur");
  const errorMessage = actionError ?? status?.error?.message ?? message;
  const errorHint = actionError !== null ? null : (status?.error?.hint ?? null);
  const readySerial = status?.serial ?? serial;
  const scrcpyCommand = `scrcpy -s ${readySerial || "<serial>"}`;

  const connect = useCallback(async () => {
    if (!serial || !workspace) {
      return;
    }
    setBusy(true);
    setActionError(null);
    try {
      await api.connect(serial, workspace);
    } catch (err) {
      setActionError(String(err));
    } finally {
      setBusy(false);
    }
  }, [serial, workspace]);

  const disconnect = useCallback(async () => {
    setBusy(true);
    setActionError(null);
    try {
      await api.disconnect();
    } catch (err) {
      setActionError(String(err));
    } finally {
      setBusy(false);
    }
  }, []);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!(event.ctrlKey || event.metaKey)) {
        return;
      }
      if (event.key === "Enter") {
        event.preventDefault();
        if (busy || !status) {
          return;
        }
        if (active) {
          if (phase !== "disconnecting") {
            void disconnect();
          }
        } else if (serial && workspace) {
          void connect();
        }
      } else if (event.key.toLowerCase() === "l") {
        event.preventDefault();
        setConsoleOpen((value) => !value);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [busy, status, active, phase, serial, workspace, connect, disconnect]);

  async function toggleAuto(next: boolean) {
    setStatus((previous) => (previous ? { ...previous, autoConnect: next } : previous));
    try {
      await api.setAutoConnect(next);
    } catch (err) {
      setActionError(String(err));
    }
  }

  function buildDiagnostic(): string {
    const deviceLabel = selectedDevice
      ? `${selectedDevice.model ?? "Android"} (${selectedDevice.serial})`
      : readySerial || "aucun";
    const envAdb = environment?.adbVersion ?? environment?.adbError ?? "inconnu";
    const envCoder = environment?.coderVersion ?? environment?.coderError ?? "inconnu";
    const login =
      environment?.coderLoggedIn === true
        ? "oui"
        : environment?.coderLoggedIn === false
          ? "non"
          : "inconnu";
    const lastLogs = logs.slice(-50).map((entry) => {
      const time = new Date(entry.ts).toLocaleTimeString("fr-FR", { hour12: false });
      return `${time} [${entry.level.toUpperCase()}] ${entry.source}: ${entry.line}`;
    });
    return [
      "CODER BRIDGE — RAPPORT DE DIAGNOSTIC",
      `Date : ${new Date().toISOString()}`,
      `Phase : ${phase}`,
      `Message : ${message || "—"}`,
      `Appareil : ${deviceLabel}`,
      `Workspace : ${workspace || status?.workspace || "aucun"}`,
      `Port distant : ${remotePort ?? "aucun"}`,
      `ADB local : ${envAdb}`,
      `CLI coder : ${envCoder}`,
      `Session coder : ${login}`,
      "",
      `DERNIERS LOGS (${lastLogs.length}) :`,
      ...(lastLogs.length > 0 ? lastLogs : ["(aucun log)"]),
    ].join("\n");
  }

  function copyLogs() {
    const text = filteredLogs
      .map((entry) => {
        return `${formatTime(entry.ts)} [${entry.level.toUpperCase()}] ${entry.source}: ${entry.line}`;
      })
      .join("\n");
    void copyFeedback("logs", text);
  }

  return (
    <main className="app">
      <header className="masthead">
        <div className="brand">
          <Logo />
          <div className="brand-text">
            <h1>CODER BRIDGE</h1>
            <span className="brand-version mono">{APP_VERSION}</span>
          </div>
        </div>
        <span className={`state-stamp stamp-${phase}`}>{PHASE_STAMP[phase]}</span>
      </header>

      <section className={`hero phase-${phase}`} aria-live="polite">
        <div className="hero-top">
          <span className={`led led-${phase}`} aria-hidden="true" />
          <span className="hero-kicker mono">STATUT / {PHASE_LABEL[phase]}</span>
          {connected && (
            <span className="session-timer mono" aria-label="Durée de session">
              {formatElapsed(elapsed)}
            </span>
          )}
        </div>
        <h2 className="hero-title">{PHASE_TITLE[phase]}</h2>
        {showError ? (
          <p className="hero-message">Opération interrompue — détail ci-dessous.</p>
        ) : (
          <p className="hero-message">{message || "Initialisation…"}</p>
        )}
        {active && status?.workspace && (
          <p className="hero-meta mono">
            {status.workspace}
            {remotePort !== null ? ` · port distant ${remotePort}` : ""}
            {status.serial ? ` · ${status.serial}` : ""}
          </p>
        )}

        {connected && remotePort !== null && (
          <div className="ready-tools">
            <div className="port-readout">
              <span className="readout-label mono">PORT DISTANT</span>
              <strong className="readout-value mono">{remotePort}</strong>
            </div>
            {remotePort !== 5037 && (
              <p className="note warn">
                Port 5037 occupé dans le workspace : repli sur {remotePort}. Côté workspace,
                utilise <code>adb -P {remotePort} devices</code>.
              </p>
            )}
            <div className="copy-grid">
              <button
                type="button"
                className="copy-btn"
                onClick={() =>
                  void copyFeedback("adb-cmd", `adb -P ${remotePort} devices`)
                }
              >
                {copiedKey === "adb-cmd" ? (
                  "Copié ✓"
                ) : (
                  <>
                    Copier <code>adb -P {remotePort} devices</code>
                  </>
                )}
              </button>
              {readySerial && (
                <button
                  type="button"
                  className="copy-btn"
                  onClick={() => void copyFeedback("ready-serial", readySerial)}
                >
                  {copiedKey === "ready-serial" ? "Copié ✓" : `Copier le serial ${readySerial}`}
                </button>
              )}
              <button
                type="button"
                className="copy-btn"
                onClick={() => void copyFeedback("ready-port", String(remotePort))}
              >
                {copiedKey === "ready-port" ? "Copié ✓" : `Copier le port ${remotePort}`}
              </button>
              <button
                type="button"
                className="copy-btn"
                onClick={() => void copyFeedback("scrcpy", scrcpyCommand)}
              >
                {copiedKey === "scrcpy" ? "Copié ✓" : `Copier « ${scrcpyCommand} »`}
              </button>
            </div>
            <p className="tool-note">
              scrcpy se lance sur ce poste (le téléphone est en USB local) avec{" "}
              <code>{scrcpyCommand}</code>.
            </p>
          </div>
        )}

        {showError && (
          <div className="error-panel" role="alert">
            <div className="error-head">
              <span className="error-tag mono">ERREUR</span>
              <code className="error-code">{errorCode}</code>
            </div>
            <p className="error-message">{errorMessage}</p>
            {errorHint && (
              <p className="error-hint">
                <strong>Piste :</strong> {errorHint}
              </p>
            )}
          </div>
        )}
      </section>

      <ol className="stepper" aria-label="Phases de connexion">
        {STEPS.map((step, index) => {
          const state = states[index];
          return (
            <li key={step.num} className={`step step-${state}`} aria-current={state === "active" ? "step" : undefined}>
              <span className="step-dot" aria-hidden="true" />
              <span className="step-num mono">{step.num}</span>
              <span className="step-label">{step.label}</span>
              {index < STEPS.length - 1 && (
                <span className={`step-connector connector-${state}`} aria-hidden="true" />
              )}
            </li>
          );
        })}
      </ol>

      <section className="panel" aria-labelledby="device-heading">
        <div className="panel-head">
          <span className="section-num mono">01</span>
          <h2 id="device-heading" className="panel-title">
            TÉLÉPHONE USB
          </h2>
          <button
            type="button"
            className="refresh-btn"
            onClick={() => void refreshDevices()}
            disabled={busy}
            title="Rafraîchir les appareils"
          >
            ↻ Rafraîchir
          </button>
        </div>

        {devices.length === 0 ? (
          <div className="empty-state">
            <strong>Aucun appareil USB détecté.</strong>
            <span>Branche un téléphone et active le débogage USB.</span>
          </div>
        ) : (
          <div className="device-list" role="group" aria-label="Appareils USB">
            {devices.map((device) => {
              const selected = device.serial === serial;
              const copyKey = `serial:${device.serial}`;
              return (
                <div
                  key={device.serial}
                  className={`device-card${selected ? " selected" : ""} state-${device.state}`}
                >
                  <button
                    type="button"
                    className="device-select"
                    aria-pressed={selected}
                    disabled={active}
                    onClick={() => setSerial(device.serial)}
                  >
                    <span className="device-model">{device.model ?? "Appareil Android"}</span>
                    <span className="device-serial mono">{device.serial}</span>
                    <span className="device-meta">
                      <span className={`state-badge badge-${device.state}`}>{device.state}</span>
                      <span className="device-port mono">
                        {device.usb_port ? `USB ${device.usb_port}` : "port USB ?"}
                      </span>
                    </span>
                  </button>
                  <button
                    type="button"
                    className="mini-btn"
                    onClick={() => void copyFeedback(copyKey, device.serial)}
                    aria-label={`Copier le serial ${device.serial}`}
                  >
                    {copiedKey === copyKey ? "Copié ✓" : "Copier"}
                  </button>
                </div>
              );
            })}
          </div>
        )}
        {selectedDevice && selectedDevice.state === "unauthorized" && (
          <p className="note warn">
            Téléphone non autorisé : accepte « Autoriser le débogage USB » sur son écran.
          </p>
        )}
        {selectedDevice && selectedDevice.state !== "device" && selectedDevice.state !== "unauthorized" && (
          <p className="note warn">
            Appareil en état <code>{selectedDevice.state}</code> : impossible de démarrer le pont.
          </p>
        )}
        {deviceError && <p className="note err">{deviceError}</p>}
      </section>

      <section className="panel" aria-labelledby="workspace-heading">
        <div className="panel-head">
          <span className="section-num mono">02</span>
          <h2 id="workspace-heading" className="panel-title">
            WORKSPACE CODER
          </h2>
          <span className="running-count mono">{runningWorkspaces.length} running</span>
          <button
            type="button"
            className="refresh-btn"
            onClick={() => void refreshWorkspaces()}
            disabled={busy}
            title="Rafraîchir les workspaces"
          >
            ↻ Rafraîchir
          </button>
        </div>

        <input
          type="search"
          className="search-input"
          value={workspaceQuery}
          onChange={(event) => setWorkspaceQuery(event.target.value)}
          placeholder="Filtrer owner/name…"
          aria-label="Filtrer les workspaces"
          disabled={active}
        />

        {runningWorkspaces.length === 0 ? (
          <div className="empty-state">
            <strong>Aucun workspace démarré.</strong>
            <span>Démarre un workspace dans Coder puis rafraîchis la liste.</span>
          </div>
        ) : filteredWorkspaces.length === 0 ? (
          <div className="empty-state">
            <strong>Aucun workspace ne correspond.</strong>
            <span>Essaie un autre filtre (owner ou nom).</span>
          </div>
        ) : (
          <div className="workspace-list" role="group" aria-label="Workspaces démarrés">
            {filteredWorkspaces.map((entry) => {
              const name = fullName(entry);
              const selected = workspace === name;
              const isLast = status?.lastWorkspace === name;
              return (
                <button
                  key={entry.id || name}
                  type="button"
                  className={`workspace-item${selected ? " selected" : ""}`}
                  aria-pressed={selected}
                  disabled={active}
                  onClick={() => setWorkspace(name)}
                >
                  <span className="running-dot" aria-hidden="true" />
                  <span className="workspace-name mono">{name}</span>
                  {isLast && <span className="last-badge">dernier utilisé</span>}
                </button>
              );
            })}
          </div>
        )}
        {workspaceError && <p className="note err">{workspaceError}</p>}
      </section>

      <label className="switch">
        <input
          type="checkbox"
          checked={status?.autoConnect ?? false}
          disabled={!status}
          onChange={(event) => void toggleAuto(event.target.checked)}
        />
        <span>Connexion automatique au branchement USB</span>
      </label>

      <button
        type="button"
        className={`action${active ? " danger" : ""}`}
        onClick={() => void (active ? disconnect() : connect())}
        disabled={actionDisabled}
      >
        <span>{busy ? busyLabel : active ? "Déconnecter le pont" : "Connecter le tunnel ADB"}</span>
        <kbd className="shortcut-hint">Ctrl ↵</kbd>
      </button>

      <section className="panel env-panel" aria-labelledby="env-heading">
        <div className="panel-head">
          <h2 id="env-heading" className="panel-title">
            ENVIRONNEMENT
          </h2>
          <button
            type="button"
            className="refresh-btn"
            onClick={() => void refreshEnvironment()}
            disabled={envLoading}
          >
            {envLoading ? "Vérification…" : "Réessayer"}
          </button>
        </div>

        <div className="env-row">
          <span
            className={`env-dot ${environment?.adbVersion ? "ok" : environment ? "absent" : "unknown"}`}
            aria-hidden="true"
          />
          <span className="env-name">ADB local</span>
          <span className="env-detail mono">
            {environment?.adbVersion
              ? environment.adbVersion
              : environment?.adbError
                ? "introuvable"
                : "…"}
          </span>
          <span className={`env-state ${environment?.adbVersion ? "ok" : environment ? "absent" : "unknown"}`}>
            {environment?.adbVersion ? "OK" : environment ? "absent" : "…"}
          </span>
        </div>
        {environment?.adbError && (
          <p className="env-error" title={environment.adbError}>
            {environment.adbError}
          </p>
        )}

        <div className="env-row">
          <span
            className={`env-dot ${
              environment?.coderVersion
                ? environment.coderLoggedIn === true
                  ? "ok"
                  : "warn"
                : environment
                  ? "absent"
                  : "unknown"
            }`}
            aria-hidden="true"
          />
          <span className="env-name">CLI coder</span>
          <span className="env-detail mono">
            {environment?.coderVersion
              ? environment.coderVersion
              : environment?.coderError
                ? "introuvable"
                : "…"}
          </span>
          <span
            className={`env-state ${
              environment?.coderVersion
                ? environment.coderLoggedIn === true
                  ? "ok"
                  : "warn"
                : environment
                  ? "absent"
                  : "unknown"
            }`}
          >
            {environment?.coderVersion
              ? environment.coderLoggedIn === true
                ? "OK"
                : environment.coderLoggedIn === false
                  ? "non connecté"
                  : "session ?"
              : environment
                ? "absent"
                : "…"}
          </span>
        </div>
        {environment?.coderError && (
          <p className="env-error" title={environment.coderError}>
            {environment.coderError}
          </p>
        )}

        <div className="env-foot">
          <button
            type="button"
            className="diag-btn"
            onClick={() => void copyFeedback("diagnostic", buildDiagnostic())}
          >
            {copiedKey === "diagnostic" ? "Copié ✓" : "Copier le diagnostic"}
          </button>
        </div>
      </section>

      <section className="console" aria-label="Console des journaux">
        <button
          type="button"
          className="console-toggle"
          onClick={() => setConsoleOpen((value) => !value)}
          aria-expanded={consoleOpen}
        >
          <span className="console-title">CONSOLE</span>
          <span className="muted mono">
            {filteredLogs.length === logs.length
              ? `${logs.length} lignes`
              : `${filteredLogs.length} / ${logs.length} lignes`}
          </span>
          <span className="chevron" aria-hidden="true">
            {consoleOpen ? "▾" : "▸"}
          </span>
        </button>

        {consoleOpen ? (
          <div className="console-body">
            <div className="console-tools">
              <div className="level-filters" role="group" aria-label="Filtrer par niveau">
                {LEVEL_FILTERS.map((filter) => (
                  <button
                    key={filter.value}
                    type="button"
                    className={`filter-btn${levelFilter === filter.value ? " active" : ""}`}
                    aria-pressed={levelFilter === filter.value}
                    onClick={() => setLevelFilter(filter.value)}
                  >
                    {filter.label}
                  </button>
                ))}
              </div>
              <input
                type="search"
                className="log-search"
                value={logQuery}
                onChange={(event) => setLogQuery(event.target.value)}
                placeholder="Rechercher dans les logs…"
                aria-label="Rechercher dans les logs"
              />
              <div className="console-actions">
                <button
                  type="button"
                  className="mini-btn"
                  onClick={copyLogs}
                  disabled={filteredLogs.length === 0}
                >
                  {copiedKey === "logs" ? "Copié ✓" : "Copier les logs"}
                </button>
                <button
                  type="button"
                  className="mini-btn"
                  onClick={() => setLogs([])}
                  disabled={logs.length === 0}
                >
                  Effacer
                </button>
                <label className="autoscroll-toggle">
                  <input
                    type="checkbox"
                    checked={autoScroll}
                    onChange={(event) => setAutoScroll(event.target.checked)}
                  />
                  <span>Auto-scroll</span>
                </label>
              </div>
            </div>

            <div className="log-scroll" ref={logRef}>
              {filteredLogs.length === 0 ? (
                <p className="muted log-empty">
                  {logs.length === 0
                    ? "Aucun log pour l'instant."
                    : "Aucune ligne ne correspond aux filtres."}
                </p>
              ) : (
                filteredLogs.map((entry, index) => (
                  <div className="log" key={`${entry.ts}-${index}`}>
                    <span className="log-time">{formatTime(entry.ts)}</span>
                    <span className={`log-level ${entry.level}`}>{entry.source}</span>
                    <span className="log-text">{entry.line}</span>
                  </div>
                ))
              )}
            </div>
          </div>
        ) : (
          logs.length > 0 && (
            <p className="console-peek mono">{logs[logs.length - 1].line}</p>
          )
        )}
      </section>

      <footer className="foot">
        <span>Pont ADB USB → workspace Coder</span>
        <span className="mono">Ctrl+Entrée · Ctrl+L</span>
      </footer>
    </main>
  );
}
