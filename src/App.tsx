import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";

import { api } from "./api";
import type { BridgeStatus, CoderWorkspace, LogLine, Phase } from "./types";

const PHASE_LABEL: Record<Phase, string> = {
  idle: "Déconnecté",
  detecting: "Détection USB",
  preparing: "Préparation",
  tunneling: "Tunnel actif",
  ready: "Connecté",
  disconnecting: "Déconnexion",
  error: "Erreur",
};

function formatTime(ts: number): string {
  return new Date(ts).toLocaleTimeString("fr-FR", { hour12: false });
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

export default function App() {
  const [status, setStatus] = useState<BridgeStatus | null>(null);
  const [workspaces, setWorkspaces] = useState<CoderWorkspace[]>([]);
  const [devices, setDevices] = useState<Awaited<ReturnType<typeof api.getDevices>>>([]);
  const [logs, setLogs] = useState<LogLine[]>([]);
  const [serial, setSerial] = useState("");
  const [workspace, setWorkspace] = useState("");
  const [consoleOpen, setConsoleOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [deviceError, setDeviceError] = useState<string | null>(null);
  const [workspaceError, setWorkspaceError] = useState<string | null>(null);

  const logRef = useRef<HTMLDivElement | null>(null);
  const hydrated = useRef(false);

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

    return () => {
      disposed = true;
      unlisteners.forEach((unlisten) => unlisten());
    };
  }, [refreshDevices, refreshWorkspaces]);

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

  useEffect(() => {
    if (consoleOpen && logRef.current) {
      logRef.current.scrollTop = logRef.current.scrollHeight;
    }
  }, [logs, consoleOpen]);

  const runningWorkspaces = useMemo(() => workspaces.filter(isRunning), [workspaces]);

  const phase: Phase = status?.phase ?? "idle";
  const active = status !== null && phase !== "idle" && phase !== "error";
  const selectedDevice = devices.find((device) => device.serial === serial);
  const message = actionError ?? status?.error?.message ?? status?.message ?? "";
  const hint = status?.error?.hint ?? null;
  const remotePort = status?.remotePort ?? null;
  const busyLabel = phase === "disconnecting" ? "Déconnexion…" : "Connexion…";

  async function connect() {
    setBusy(true);
    setActionError(null);
    try {
      await api.connect(serial, workspace);
    } catch (err) {
      setActionError(String(err));
    } finally {
      setBusy(false);
    }
  }

  async function disconnect() {
    setBusy(true);
    setActionError(null);
    try {
      await api.disconnect();
    } catch (err) {
      setActionError(String(err));
    } finally {
      setBusy(false);
    }
  }

  async function toggleAuto(next: boolean) {
    setStatus((previous) => (previous ? { ...previous, autoConnect: next } : previous));
    try {
      await api.setAutoConnect(next);
    } catch (err) {
      setActionError(String(err));
    }
  }

  async function copyRemoteCommand() {
    if (!remotePort) {
      return;
    }
    try {
      await navigator.clipboard.writeText(`adb -P ${remotePort} devices`);
    } catch {
      // Clipboard may be unavailable in the webview; the command stays visible.
    }
  }

  return (
    <main className="app">
      <header className="head">
        <div>
          <h1>Coder Bridge</h1>
          <p className="sub">Pont ADB USB → workspace distant</p>
        </div>
        <span className={`badge ${phase}`}>{PHASE_LABEL[phase]}</span>
      </header>

      <section className="field">
        <label htmlFor="device">Appareil USB</label>
        <div className="row">
          <select
            id="device"
            value={serial}
            onChange={(event) => setSerial(event.target.value)}
            disabled={active || devices.length === 0}
          >
            {devices.length === 0 && <option value="">Aucun appareil détecté</option>}
            {devices.map((device) => (
              <option key={device.serial} value={device.serial}>
                {device.model ?? device.serial} · {device.serial}
                {device.state !== "device" ? ` (${device.state})` : ""}
              </option>
            ))}
          </select>
          <button
            type="button"
            className="icon"
            title="Rafraîchir les appareils"
            onClick={() => void refreshDevices()}
            disabled={busy}
          >
            ↻
          </button>
        </div>
        {deviceError && <p className="note">{deviceError}</p>}
        {selectedDevice && selectedDevice.state === "unauthorized" && (
          <p className="note">
            Téléphone non autorisé : accepte « Autoriser le débogage USB » sur son écran.
          </p>
        )}
      </section>

      <section className="field">
        <label htmlFor="workspace">Workspace Coder</label>
        <div className="row">
          <select
            id="workspace"
            value={workspace}
            onChange={(event) => setWorkspace(event.target.value)}
            disabled={active || runningWorkspaces.length === 0}
          >
            {runningWorkspaces.length === 0 && (
              <option value="">Aucun workspace démarré</option>
            )}
            {runningWorkspaces.map((entry) => (
              <option key={entry.id || fullName(entry)} value={fullName(entry)}>
                {fullName(entry)}
              </option>
            ))}
          </select>
          <button
            type="button"
            className="icon"
            title="Rafraîchir les workspaces"
            onClick={() => void refreshWorkspaces()}
            disabled={busy}
          >
            ↻
          </button>
        </div>
        {workspaceError && <p className="note">{workspaceError}</p>}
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
        className={`action ${active ? "danger" : ""}`}
        onClick={() => void (active ? disconnect() : connect())}
        disabled={busy || (!active && (!serial || !workspace))}
      >
        {busy ? busyLabel : active ? "Déconnecter" : "Connecter le tunnel ADB"}
      </button>

      <section className={`status ${phase}`}>
        <p className="status-message">{message}</p>
        {active && status?.workspace && (
          <p className="status-meta">
            {status.workspace}
            {remotePort ? ` · port distant ${remotePort}` : ""}
          </p>
        )}
        {hint && <p className="note">{hint}</p>}
        {remotePort !== null && remotePort !== 5037 && (
          <button type="button" className="link" onClick={() => void copyRemoteCommand()}>
            Copier <code>adb -P {remotePort} devices</code>
          </button>
        )}
      </section>

      <section className="console">
        <button
          type="button"
          className="console-toggle"
          onClick={() => setConsoleOpen((value) => !value)}
        >
          <span>Console</span>
          <span className="muted">{logs.length} lignes</span>
          <span className="chevron">{consoleOpen ? "▾" : "▸"}</span>
        </button>

        {consoleOpen ? (
          <div className="console-body" ref={logRef}>
            {logs.length === 0 && <p className="muted">Aucun log pour l'instant.</p>}
            {logs.map((entry, index) => (
              <div className="log" key={`${entry.ts}-${index}`}>
                <span className="log-time">{formatTime(entry.ts)}</span>
                <span className={`log-level ${entry.level}`}>{entry.source}</span>
                <span className="log-text">{entry.line}</span>
              </div>
            ))}
          </div>
        ) : (
          logs.length > 0 && (
            <p className="console-peek">{logs[logs.length - 1].line}</p>
          )
        )}
      </section>
    </main>
  );
}
