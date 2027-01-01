import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";

import { api } from "./api";
import ToolsPanel from "./ToolsPanel";
import type {
  AndroidDevice,
  BridgeStatus,
  CoderWorkspace,
  EnvironmentInfo,
  LogLevel,
  LogLine,
  MdnsService,
  Phase,
} from "./types";

const APP_VERSION = "v0.6.0";

const PHASE_LABEL: Record<Phase, string> = {
  idle: "Déconnecté",
  detecting: "Détection appareil",
  preparing: "Préparation",
  tunneling: "Tunnel actif",
  ready: "Connecté",
  disconnecting: "Déconnexion",
  error: "Erreur",
};

const PHASE_TITLE: Record<Phase, string> = {
  idle: "En veille",
  detecting: "Détection appareil",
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
  { num: "01", label: "APPAREIL" },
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

type IconName =
  | "refresh"
  | "content_copy"
  | "check"
  | "search"
  | "error"
  | "expand_more"
  | "expand_less"
  | "usb"
  | "terminal"
  | "info"
  | "hourglass_empty";

const ICON_PATHS: Record<IconName, string> = {
  refresh:
    "M17.65 6.35C16.2 4.9 14.21 4 12 4c-4.42 0-7.99 3.58-8 8s3.58 8 8 8c3.73 0 6.84-2.55 7.73-6h-2.08c-.82 2.33-3.04 4-5.65 4-3.31 0-6-2.69-6-6s2.69-6 6-6c1.66 0 3.14.69 4.22 1.78L13 11h7V4l-2.35 2.35z",
  content_copy:
    "M16 1H4c-1.1 0-2 .9-2 2v14h2V3h12V1zm3 4H8c-1.1 0-2 .9-2 2v14c0 1.1.9 2 2 2h11c1.1 0 2-.9 2-2V7c0-1.1-.9-2-2-2zm0 16H8V7h11v14z",
  check: "M9 16.17 4.83 12l-1.42 1.41L9 19 21 7l-1.41-1.41z",
  search:
    "M15.5 14h-.79l-.28-.27A6.47 6.47 0 0 0 16 9.5 6.5 6.5 0 1 0 9.5 16c1.61 0 3.09-.59 4.23-1.57l.27.28v.79l5 4.99L20.49 19l-4.99-5zm-6 0C7.01 14 5 11.99 5 9.5S7.01 5 9.5 5 14 7.01 14 9.5 11.99 14 9.5 14z",
  error:
    "M12 2C6.48 2 2 6.48 2 12s4.48 10 10 10 10-4.48 10-10S17.52 2 12 2zm1 15h-2v-2h2v2zm0-4h-2V7h2v6z",
  expand_more: "M16.59 8.59 12 13.17 7.41 8.59 6 10l6 6 6-6z",
  expand_less: "m12 8-6 6 1.41 1.41L12 10.83l4.59 4.58L18 14z",
  usb: "M15 7v4h1v2h-3V5h2l-3-4-3 4h2v8H8v-2.07c.7-.37 1.2-1.08 1.2-1.93 0-1.21-.99-2.2-2.2-2.2S4.8 7.79 4.8 9c0 .85.5 1.56 1.2 1.93V13c0 1.11.89 2 2 2h3v3.05c-.71.37-1.2 1.1-1.2 1.95 0 1.22.99 2.2 2.2 2.2s2.2-.98 2.2-2.2c0-.85-.49-1.58-1.2-1.95V15h3c1.11 0 2-.89 2-2v-2h1V7h-4z",
  terminal:
    "M20 4H4c-1.11 0-2 .9-2 2v12c0 1.1.89 2 2 2h16c1.1 0 2-.9 2-2V6c0-1.1-.89-2-2-2zm0 14H4V8h16v10zm-2-1h-6v-2h6v2zM7.5 17l-1.41-1.41L8.67 13l-2.59-2.59L7.5 9l4 4-4 4z",
  info: "M12 2C6.48 2 2 6.48 2 12s4.48 10 10 10 10-4.48 10-10S17.52 2 12 2zm1 15h-2v-6h2v6zm0-8h-2V7h2v2z",
  hourglass_empty:
    "M6 2v6h.01L6 8.01 10 12l-4 4 .01.01H6V22h12v-5.99h-.01L18 16l-4-4 4-3.99-.01-.01H18V2H6zm10 14.5V20H8v-3.5l4-4 4 4zm-4-5-4-4V4h8v3.5l-4 4z",
};

function Icon({
  name,
  size = 24,
  className,
}: {
  name: IconName;
  size?: number;
  className?: string;
}) {
  return (
    <svg
      className={className ? `icon ${className}` : "icon"}
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="currentColor"
      aria-hidden="true"
      focusable="false"
    >
      <path d={ICON_PATHS[name]} />
    </svg>
  );
}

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
      <rect className="logo-bg" x="2" y="2" width="44" height="44" rx="15" />
      <path
        className="logo-glyph"
        d="M11 34V24a13 13 0 0 1 26 0v10"
        fill="none"
        strokeWidth="3.2"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <path
        className="logo-glyph"
        d="M8 34h32"
        fill="none"
        strokeWidth="3.2"
        strokeLinecap="round"
      />
      <path
        className="logo-glyph"
        d="M16 34V22.5M32 34V22.5"
        fill="none"
        strokeWidth="2.4"
        strokeLinecap="round"
      />
      <circle className="logo-dot" cx="24" cy="24.5" r="3.4" />
    </svg>
  );
}

export default function App() {
  const [tab, setTab] = useState<"bridge" | "tools">("bridge");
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

  const [networkOpen, setNetworkOpen] = useState(false);
  const [netHost, setNetHost] = useState("");
  const [netPort, setNetPort] = useState("5555");
  const [netPairPort, setNetPairPort] = useState("");
  const [netCode, setNetCode] = useState("");
  const [netBusy, setNetBusy] = useState<"pair" | "connect" | null>(null);
  const [netMessage, setNetMessage] = useState<{
    ok: boolean;
    text: string;
  } | null>(null);
  const [mdnsServices, setMdnsServices] = useState<MdnsService[]>([]);
  const [mdnsLoading, setMdnsLoading] = useState(false);
  const [mdnsError, setMdnsError] = useState<string | null>(null);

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
  const adbWorkspaceCommand =
    remotePort !== null
      ? `export ANDROID_ADB_SERVER_PORT=${remotePort} && adb -P ${remotePort} devices`
      : "";
  const scrcpyCommand = `scrcpy -s ${readySerial || "<serial>"}`;
  const adbIcon: IconName = environment
    ? environment.adbVersion
      ? "check"
      : "error"
    : "hourglass_empty";
  const adbState = environment?.adbVersion ? "ok" : environment ? "absent" : "unknown";
  const coderIcon: IconName = environment?.coderVersion
    ? environment.coderLoggedIn === true
      ? "check"
      : environment.coderLoggedIn === false
        ? "error"
        : "hourglass_empty"
    : environment
      ? "error"
      : "hourglass_empty";
  const coderState = environment?.coderVersion
    ? environment.coderLoggedIn === true
      ? "ok"
      : "warn"
    : environment
      ? "absent"
      : "unknown";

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

  async function toggleMirrorReverse(next: boolean) {
    setStatus((previous) =>
      previous ? { ...previous, mirrorReverse: next } : previous,
    );
    try {
      await api.setMirrorReverse(next);
    } catch (err) {
      setActionError(String(err));
    }
  }

  async function toggleNotifications(next: boolean) {
    setStatus((previous) =>
      previous ? { ...previous, notifications: next } : previous,
    );
    try {
      await api.setNotifications(next);
    } catch (err) {
      setActionError(String(err));
    }
  }

  const discoverMdns = useCallback(async () => {
    setMdnsLoading(true);
    setMdnsError(null);
    try {
      const list = await api.discoverNetworkDevices();
      setMdnsServices(list);
    } catch (err) {
      setMdnsServices([]);
      setMdnsError(String(err));
    } finally {
      setMdnsLoading(false);
    }
  }, []);

  const connectNetworkDevice = useCallback(
    async (address?: string) => {
      const target = (address ?? `${netHost.trim()}:${netPort.trim()}`).trim();
      if (!target || target.endsWith(":")) {
        setNetMessage({ ok: false, text: "Renseigne une adresse IP et un port." });
        return;
      }
      setNetBusy("connect");
      setNetMessage(null);
      try {
        const serial = await api.connectNetworkDevice(target);
        setNetMessage({ ok: true, text: `Connecté : ${serial}` });
        if (!active) {
          setSerial(serial);
        }
        await refreshDevices();
      } catch (err) {
        setNetMessage({ ok: false, text: String(err) });
      } finally {
        setNetBusy(null);
      }
    },
    [netHost, netPort, active, refreshDevices],
  );

  const pairNetworkDevice = useCallback(async () => {
    const host = netHost.trim();
    const port = netPairPort.trim();
    if (!host || !port) {
      setNetMessage({
        ok: false,
        text: "Renseigne l'IP et le port d'appairage affichés sur le téléphone.",
      });
      return;
    }
    setNetBusy("pair");
    setNetMessage(null);
    try {
      await api.pairNetworkDevice(`${host}:${port}`, netCode.trim());
      setNetMessage({
        ok: true,
        text: "Appairage réussi. Utilise maintenant le port de connexion affiché dans « Débogage sans fil ».",
      });
      setNetCode("");
    } catch (err) {
      setNetMessage({ ok: false, text: String(err) });
    } finally {
      setNetBusy(null);
    }
  }, [netHost, netPairPort, netCode]);

  const forgetNetworkDevice = useCallback(
    async (deviceSerial: string) => {
      setNetMessage(null);
      try {
        await api.forgetNetworkDevice(deviceSerial);
        await refreshDevices();
      } catch (err) {
        setNetMessage({ ok: false, text: String(err) });
      }
    },
    [refreshDevices],
  );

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
            <h1>Coder Bridge</h1>
            <span className="version-chip">{APP_VERSION}</span>
          </div>
        </div>
        <span className={`state-stamp stamp-${phase}`}>{PHASE_STAMP[phase]}</span>
      </header>

      <nav className="tabs" role="tablist" aria-label="Sections de l'application">
        <button
          type="button"
          role="tab"
          id="tab-bridge"
          aria-selected={tab === "bridge"}
          aria-controls="panel-bridge"
          className={`tab-btn${tab === "bridge" ? " active" : ""}`}
          onClick={() => setTab("bridge")}
        >
          Pont ADB
        </button>
        <button
          type="button"
          role="tab"
          id="tab-tools"
          aria-selected={tab === "tools"}
          aria-controls="panel-tools"
          className={`tab-btn${tab === "tools" ? " active" : ""}`}
          onClick={() => setTab("tools")}
        >
          Outils
          {connected && <span className="tab-dot" aria-hidden="true" />}
        </button>
      </nav>

      <div
        className="tab-panel"
        id="panel-bridge"
        role="tabpanel"
        aria-labelledby="tab-bridge"
        hidden={tab !== "bridge"}
      >
      <section className={`hero phase-${phase}`} aria-live="polite">
        <div className="hero-top">
          <span className={`led led-${phase}`} aria-hidden="true" />
          <span className="hero-kicker">STATUT / {PHASE_LABEL[phase]}</span>
          {connected && (
            <span className="session-timer" aria-label="Durée de session">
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
          <p className="hero-meta">
            {status.workspace}
            {remotePort !== null ? ` · port distant ${remotePort}` : ""}
            {status.serial ? ` · ${status.serial}` : ""}
          </p>
        )}

        {connected && remotePort !== null && (
          <div className="ready-tools">
            <div className="port-readout">
              <span className="readout-label">PORT DISTANT</span>
              <strong className="readout-value">{remotePort}</strong>
            </div>
            {remotePort !== 5037 && (
              <p className="note warn">
                Port 5037 occupé dans le workspace : repli sur {remotePort}. Côté workspace,
                utilise <code>{adbWorkspaceCommand}</code>.
              </p>
            )}
            <div className="copy-grid">
              <button
                type="button"
                className="copy-btn"
                onClick={() => void copyFeedback("adb-cmd", adbWorkspaceCommand)}
              >
                <Icon name={copiedKey === "adb-cmd" ? "check" : "content_copy"} size={18} />
                {copiedKey === "adb-cmd" ? (
                  <span>Copié ✓</span>
                ) : (
                  <span>
                    Copier <code>{adbWorkspaceCommand}</code>
                  </span>
                )}
              </button>
              {readySerial && (
                <button
                  type="button"
                  className="copy-btn"
                  onClick={() => void copyFeedback("ready-serial", readySerial)}
                >
                  <Icon
                    name={copiedKey === "ready-serial" ? "check" : "content_copy"}
                    size={18}
                  />
                  <span>
                    {copiedKey === "ready-serial"
                      ? "Copié ✓"
                      : `Copier le serial ${readySerial}`}
                  </span>
                </button>
              )}
              <button
                type="button"
                className="copy-btn"
                onClick={() => void copyFeedback("ready-port", String(remotePort))}
              >
                <Icon
                  name={copiedKey === "ready-port" ? "check" : "content_copy"}
                  size={18}
                />
                <span>
                  {copiedKey === "ready-port" ? "Copié ✓" : `Copier le port ${remotePort}`}
                </span>
              </button>
              <button
                type="button"
                className="copy-btn"
                onClick={() => void copyFeedback("scrcpy", scrcpyCommand)}
              >
                <Icon name={copiedKey === "scrcpy" ? "check" : "content_copy"} size={18} />
                <span>
                  {copiedKey === "scrcpy" ? "Copié ✓" : `Copier « ${scrcpyCommand} »`}
                </span>
              </button>
            </div>
            <p className="tool-note">
              scrcpy se lance sur ce poste (l'appareil est connecté localement, en USB, via
              Waydroid ou en réseau) avec <code>{scrcpyCommand}</code>.
            </p>
            {(status?.mirrors?.length ?? 0) > 0 && (
              <div className="mirrors-box">
                <span className="mirrors-title">REDIRECTIONS MIROITÉES</span>
                <ul className="mirrors-list">
                  {status?.mirrors.map((mirror) => (
                    <li
                      key={`${mirror.direction}-${mirror.port}-${mirror.devicePort ?? ""}`}
                      className="mirror-row"
                    >
                      <span className="mirror-kind">
                        {mirror.direction === "forward" ? "forward" : "reverse"}
                      </span>
                      <span className="mirror-ports">
                        {mirror.direction === "forward"
                          ? `tcp:${mirror.port} → workspace`
                          : `appareil tcp:${mirror.devicePort ?? mirror.port} → workspace tcp:${mirror.port}`}
                      </span>
                    </li>
                  ))}
                </ul>
              </div>
            )}
          </div>
        )}

        {showError && (
          <div className="error-panel" role="alert">
            <Icon name="error" size={24} />
            <div className="error-content">
              <div className="error-head">
                <span className="error-tag">ERREUR</span>
                <code className="error-code">{errorCode}</code>
              </div>
              <p className="error-message">{errorMessage}</p>
              {errorHint && (
                <p className="error-hint">
                  <strong>Piste :</strong> {errorHint}
                </p>
              )}
            </div>
          </div>
        )}
      </section>

      <ol className="stepper" aria-label="Phases de connexion">
        {STEPS.map((step, index) => {
          const state = states[index];
          return (
            <li
              key={step.num}
              className={`step step-${state}`}
              aria-current={state === "active" ? "step" : undefined}
            >
              <span className={`step-dot step-dot-${state}`} aria-hidden="true">
                {state === "done" && <Icon name="check" size={16} />}
                {state === "error" && <Icon name="error" size={16} />}
                {state === "active" && <span className="step-dot-core" />}
              </span>
              <span className="step-num">{step.num}</span>
              <span className="step-label">{step.label}</span>
              {index < STEPS.length - 1 && (
                <span
                  className={`step-connector connector-${state}`}
                  aria-hidden="true"
                />
              )}
            </li>
          );
        })}
      </ol>

      <section className="panel" aria-labelledby="device-heading">
        <div className="panel-head">
          <span className="section-num">
            <Icon name="usb" size={16} />
            <span>01</span>
          </span>
          <h2 id="device-heading" className="panel-title">
            APPAREILS
          </h2>
          <button
            type="button"
            className="refresh-btn"
            onClick={() => void refreshDevices()}
            disabled={busy}
            title="Rafraîchir les appareils"
          >
            <Icon name="refresh" size={18} />
            <span>Rafraîchir</span>
          </button>
        </div>

        {devices.length === 0 ? (
          <div className="empty-state">
            <strong>Aucun appareil détecté.</strong>
            <span>
              Branche un téléphone en USB ou ajoute un appareil réseau (Waydroid est détecté
              automatiquement sous Linux).
            </span>
          </div>
        ) : (
          <div className="device-list" role="group" aria-label="Appareils disponibles">
            {devices.map((device) => {
              const selected = device.serial === serial;
              const copyKey = `serial:${device.serial}`;
              const indicator =
                device.state === "device"
                  ? "device"
                  : device.state === "unauthorized"
                    ? "unauthorized"
                    : "offline";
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
                    <span
                      className={`device-indicator ind-${indicator}`}
                      aria-hidden="true"
                    />
                    <span className="device-info">
                      <span className="device-model">
                        {device.model ?? "Appareil Android"}
                      </span>
                      <span className="device-serial">{device.serial}</span>
                      <span className="device-meta">
                        <span className={`state-badge badge-${device.state}`}>
                          {device.state}
                        </span>
                        <span className="device-port">
                          {device.kind === "waydroid"
                            ? "Waydroid"
                            : device.kind === "network"
                              ? "Wi-Fi"
                              : device.usb_port
                                ? `USB ${device.usb_port}`
                                : "USB"}
                        </span>
                      </span>
                    </span>
                  </button>
                  <div className="device-actions">
                    <button
                      type="button"
                      className="mini-btn"
                      onClick={() => void copyFeedback(copyKey, device.serial)}
                      aria-label={`Copier le serial ${device.serial}`}
                    >
                      <Icon
                        name={copiedKey === copyKey ? "check" : "content_copy"}
                        size={16}
                      />
                      <span>{copiedKey === copyKey ? "Copié ✓" : "Copier"}</span>
                    </button>
                    {device.kind === "network" && (
                      <button
                        type="button"
                        className="mini-btn"
                        disabled={active}
                        onClick={() => void forgetNetworkDevice(device.serial)}
                        aria-label={`Oublier l'appareil réseau ${device.serial}`}
                      >
                        <span>Oublier</span>
                      </button>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        )}
        {selectedDevice && selectedDevice.state === "unauthorized" && (
          <p className="note warn">
            {selectedDevice.kind === "waydroid"
              ? "Waydroid non autorisé : accepte la demande de débogage ADB dans l'émulateur."
              : "Téléphone non autorisé : accepte « Autoriser le débogage USB » sur son écran."}
          </p>
        )}
        {selectedDevice &&
          selectedDevice.state !== "device" &&
          selectedDevice.state !== "unauthorized" && (
            <p className="note warn">
              {selectedDevice.kind === "network" ? (
                <>
                  Appareil réseau hors ligne : <code>adb connect</code> sera retenté au
                  démarrage du pont ou via « Ajouter ».
                </>
              ) : (
                <>
                  Appareil en état <code>{selectedDevice.state}</code> : impossible de démarrer
                  le pont.
                </>
              )}
            </p>
          )}
        {deviceError && <p className="note err">{deviceError}</p>}

        <div className="network-box">
          <div className="network-head">
            <div>
              <strong>Appareil réseau</strong>
              <span className="muted"> · débogage sans fil (adb connect / adb pair)</span>
            </div>
            <button
              type="button"
              className="text-btn"
              onClick={() => {
                const next = !networkOpen;
                setNetworkOpen(next);
                setNetMessage(null);
                if (next) {
                  void discoverMdns();
                }
              }}
            >
              {networkOpen ? "Fermer" : "Ajouter"}
            </button>
          </div>

          {networkOpen && (
            <div className="network-form">
              <div className="network-row">
                <label className="field">
                  <span>Adresse IP / hôte</span>
                  <input
                    type="text"
                    className="tool-input"
                    value={netHost}
                    onChange={(event) => setNetHost(event.target.value)}
                    placeholder="192.168.1.42"
                    autoComplete="off"
                  />
                </label>
                <label className="field port-field">
                  <span>Port de connexion</span>
                  <input
                    type="text"
                    inputMode="numeric"
                    className="tool-input"
                    value={netPort}
                    onChange={(event) => setNetPort(event.target.value)}
                    placeholder="5555"
                  />
                </label>
              </div>
              <button
                type="button"
                className="tool-btn primary"
                disabled={netBusy !== null}
                onClick={() => void connectNetworkDevice()}
              >
                {netBusy === "connect" ? "Connexion…" : "Connecter l'appareil"}
              </button>

              <div className="pair-block">
                <span className="pair-title">Appairage (Android 11+)</span>
                <p className="tool-hint">
                  Sur le téléphone : Débogage sans fil → Associer l'appareil avec un code.
                  Saisis le port d'appairage et le code à 6 chiffres, puis connecte-toi avec
                  le port affiché par « Débogage sans fil ».
                </p>
                <div className="network-row">
                  <label className="field port-field">
                    <span>Port d'appairage</span>
                    <input
                      type="text"
                      inputMode="numeric"
                      className="tool-input"
                      value={netPairPort}
                      onChange={(event) => setNetPairPort(event.target.value)}
                      placeholder="37099"
                    />
                  </label>
                  <label className="field">
                    <span>Code (6 chiffres)</span>
                    <input
                      type="text"
                      inputMode="numeric"
                      maxLength={6}
                      className="tool-input"
                      value={netCode}
                      onChange={(event) => setNetCode(event.target.value)}
                      placeholder="123456"
                    />
                  </label>
                </div>
                <button
                  type="button"
                  className="tool-btn"
                  disabled={netBusy !== null}
                  onClick={() => void pairNetworkDevice()}
                >
                  {netBusy === "pair" ? "Appairage…" : "Appairer"}
                </button>
              </div>

              <div className="mdns-block">
                <div className="mdns-head">
                  <span className="pair-title">Services détectés (mDNS)</span>
                  <button
                    type="button"
                    className="text-btn"
                    disabled={mdnsLoading}
                    onClick={() => void discoverMdns()}
                  >
                    {mdnsLoading ? "Recherche…" : "Actualiser"}
                  </button>
                </div>
                {mdnsError && <p className="note err">{mdnsError}</p>}
                {mdnsServices.filter(
                  (service) => service.service === "_adb-tls-connect._tcp",
                ).length === 0 ? (
                  <p className="muted mdns-empty">
                    Aucun service de débogage sans fil détecté.
                  </p>
                ) : (
                  <ul className="mdns-list">
                    {mdnsServices
                      .filter((service) => service.service === "_adb-tls-connect._tcp")
                      .map((service) => (
                        <li key={`${service.name}-${service.address}`} className="mdns-row">
                          <span className="mdns-address">{service.address}</span>
                          <button
                            type="button"
                            className="mini-btn"
                            disabled={netBusy !== null}
                            onClick={() => void connectNetworkDevice(service.address)}
                          >
                            Connecter
                          </button>
                        </li>
                      ))}
                  </ul>
                )}
              </div>

              {netMessage && (
                <p className={`note ${netMessage.ok ? "ok" : "err"}`}>
                  {netMessage.text}
                </p>
              )}
            </div>
          )}
          {!networkOpen && netMessage && (
            <p className={`note ${netMessage.ok ? "ok" : "err"}`}>{netMessage.text}</p>
          )}
        </div>
      </section>

      <section className="panel" aria-labelledby="workspace-heading">
        <div className="panel-head">
          <span className="section-num">
            <span>02</span>
          </span>
          <h2 id="workspace-heading" className="panel-title">
            WORKSPACE CODER
          </h2>
          <span className="running-count">{runningWorkspaces.length} running</span>
          <button
            type="button"
            className="refresh-btn"
            onClick={() => void refreshWorkspaces()}
            disabled={busy}
            title="Rafraîchir les workspaces"
          >
            <Icon name="refresh" size={18} />
            <span>Rafraîchir</span>
          </button>
        </div>

        <div className="search-wrap">
          <Icon name="search" size={20} />
          <input
            type="search"
            className="search-input"
            value={workspaceQuery}
            onChange={(event) => setWorkspaceQuery(event.target.value)}
            placeholder="Filtrer owner/name…"
            aria-label="Filtrer les workspaces"
            disabled={active}
          />
        </div>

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
                  <span className="workspace-name">{name}</span>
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
        <span className="switch-track" aria-hidden="true">
          <span className="switch-thumb" />
        </span>
        <span className="switch-label">Connexion automatique dès qu'un appareil est détecté</span>
      </label>

      <label className="switch">
        <input
          type="checkbox"
          checked={status?.mirrorReverse ?? true}
          disabled={!status}
          onChange={(event) => void toggleMirrorReverse(event.target.checked)}
        />
        <span className="switch-track" aria-hidden="true">
          <span className="switch-thumb" />
        </span>
        <span className="switch-label">
          Miroiter les redirections adb reverse vers le workspace
        </span>
      </label>

      <label className="switch">
        <input
          type="checkbox"
          checked={status?.notifications ?? true}
          disabled={!status}
          onChange={(event) => void toggleNotifications(event.target.checked)}
        />
        <span className="switch-track" aria-hidden="true">
          <span className="switch-thumb" />
        </span>
        <span className="switch-label">
          Notifications système (perte et rétablissement du pont)
        </span>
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
          <span className="panel-glyph" aria-hidden="true">
            <Icon name="info" size={20} />
          </span>
          <h2 id="env-heading" className="panel-title">
            ENVIRONNEMENT
          </h2>
          <button
            type="button"
            className="refresh-btn"
            onClick={() => void refreshEnvironment()}
            disabled={envLoading}
          >
            <Icon name="refresh" size={18} />
            <span>{envLoading ? "Vérification…" : "Réessayer"}</span>
          </button>
        </div>

        <div className="env-row">
          <span className={`env-icon env-icon-${adbState}`} aria-hidden="true">
            <Icon name={adbIcon} size={20} />
          </span>
          <span className="env-copy">
            <span className="env-name">ADB local</span>
            <span className="env-detail">
              {environment?.adbVersion
                ? environment.adbVersion
                : environment?.adbError
                  ? "introuvable"
                  : "…"}
            </span>
          </span>
          <span className={`env-state env-state-${adbState}`}>
            {environment?.adbVersion ? "OK" : environment ? "absent" : "…"}
          </span>
        </div>
        {environment?.adbError && (
          <p className="env-error" title={environment.adbError}>
            {environment.adbError}
          </p>
        )}

        <div className="env-row">
          <span className={`env-icon env-icon-${coderState}`} aria-hidden="true">
            <Icon name={coderIcon} size={20} />
          </span>
          <span className="env-copy">
            <span className="env-name">CLI coder</span>
            <span className="env-detail">
              {environment?.coderVersion
                ? environment.coderVersion
                : environment?.coderError
                  ? "introuvable"
                  : "…"}
            </span>
          </span>
          <span className={`env-state env-state-${coderState}`}>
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
            <Icon
              name={copiedKey === "diagnostic" ? "check" : "content_copy"}
              size={18}
            />
            <span>{copiedKey === "diagnostic" ? "Copié ✓" : "Copier le diagnostic"}</span>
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
          <span className="console-heading">
            <Icon name="terminal" size={22} />
            <span className="console-title">CONSOLE</span>
          </span>
          <span className="muted">
            {filteredLogs.length === logs.length
              ? `${logs.length} lignes`
              : `${filteredLogs.length} / ${logs.length} lignes`}
          </span>
          <Icon name={consoleOpen ? "expand_less" : "expand_more"} size={24} />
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
                    {levelFilter === filter.value && <Icon name="check" size={16} />}
                    <span>{filter.label}</span>
                  </button>
                ))}
              </div>
              <div className="search-wrap compact">
                <Icon name="search" size={18} />
                <input
                  type="search"
                  className="log-search"
                  value={logQuery}
                  onChange={(event) => setLogQuery(event.target.value)}
                  placeholder="Rechercher dans les logs…"
                  aria-label="Rechercher dans les logs"
                />
              </div>
              <div className="console-actions">
                <button
                  type="button"
                  className="text-btn"
                  onClick={copyLogs}
                  disabled={filteredLogs.length === 0}
                >
                  <Icon
                    name={copiedKey === "logs" ? "check" : "content_copy"}
                    size={16}
                  />
                  <span>{copiedKey === "logs" ? "Copié ✓" : "Copier les logs"}</span>
                </button>
                <button
                  type="button"
                  className="text-btn"
                  onClick={() => setLogs([])}
                  disabled={logs.length === 0}
                >
                  <span>Effacer</span>
                </button>
                <label
                  className={`chip-toggle autoscroll-toggle${autoScroll ? " active" : ""}`}
                >
                  <input
                    type="checkbox"
                    className="chip-input"
                    checked={autoScroll}
                    onChange={(event) => setAutoScroll(event.target.checked)}
                  />
                  {autoScroll && <Icon name="check" size={16} />}
                  <span>Auto-scroll</span>
                </label>
              </div>
            </div>

            <div className="log-scroll" ref={logRef}>
              {filteredLogs.length === 0 ? (
                <p className="log-empty">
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
            <p className="console-peek">{logs[logs.length - 1].line}</p>
          )
        )}
      </section>
      </div>

      <div
        className="tab-panel"
        id="panel-tools"
        role="tabpanel"
        aria-labelledby="tab-tools"
        hidden={tab !== "tools"}
      >
        <ToolsPanel serial={status?.serial ?? null} connected={connected} />
      </div>

      <footer className="foot">
        <span>Pont ADB local → workspace Coder</span>
        <span>Ctrl+Entrée · Ctrl+L</span>
      </footer>

      {copiedKey !== null && (
        <div className="snackbar" role="status" aria-live="polite">
          <Icon name="check" size={18} />
          <span>Copié dans le presse-papiers</span>
        </div>
      )}
    </main>
  );
}
