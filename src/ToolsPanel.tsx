import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";

import { api } from "./api";
import type { LogcatEntry, ShellResult } from "./types";

const MAX_LOGCAT_LINES = 5000;
const MAX_RENDERED_LOGCAT_LINES = 1500;

const LEVEL_OPTIONS: Array<{ value: string; label: string }> = [
  { value: "all", label: "Tous niveaux" },
  { value: "V", label: "V — Verbose" },
  { value: "D", label: "D — Debug" },
  { value: "I", label: "I — Info" },
  { value: "W", label: "W — Warn" },
  { value: "E", label: "E — Error" },
  { value: "F", label: "F — Fatal" },
];

const QUICK_COMMANDS = [
  "getprop ro.product.model",
  "pm list packages -3",
  "dumpsys battery",
  "wm size",
  "settings get global http_proxy",
];

function logcatLevelClass(level: string): string {
  switch (level) {
    case "E":
    case "F":
    case "A":
      return "error";
    case "W":
      return "warn";
    case "I":
      return "info";
    case "D":
    case "V":
      return "debug";
    default:
      return "info";
  }
}

function ShellEntry({ command, result }: { command: string; result: ShellResult }) {
  return (
    <div className="shell-entry">
      <div className="shell-command">
        <span className="shell-prompt">$</span> {command}
      </div>
      <div className="shell-meta">
        <span>code {result.exitCode ?? "?"}</span>
        <span>{result.durationMs} ms</span>
      </div>
      {result.stdout && <pre className="shell-output">{result.stdout}</pre>}
      {result.stderr && <pre className="shell-output stderr">{result.stderr}</pre>}
      {!result.stdout && !result.stderr && (
        <pre className="shell-output muted">(aucune sortie)</pre>
      )}
    </div>
  );
}

export default function ToolsPanel({
  serial,
  connected,
}: {
  serial: string | null;
  connected: boolean;
}) {
  const [entries, setEntries] = useState<LogcatEntry[]>([]);
  const [logcatRunning, setLogcatRunning] = useState(false);
  const [logcatBusy, setLogcatBusy] = useState(false);
  const [logcatError, setLogcatError] = useState<string | null>(null);
  const [levelFilter, setLevelFilter] = useState("all");
  const [logQuery, setLogQuery] = useState("");
  const [autoScroll, setAutoScroll] = useState(true);

  const [screenshot, setScreenshot] = useState<string | null>(null);
  const [screenshotBusy, setScreenshotBusy] = useState(false);
  const [screenshotError, setScreenshotError] = useState<string | null>(null);

  const [command, setCommand] = useState("");
  const [shellBusy, setShellBusy] = useState(false);
  const [shellError, setShellError] = useState<string | null>(null);
  const [shellHistory, setShellHistory] = useState<
    Array<{ command: string; result: ShellResult }>
  >([]);

  const [apkPath, setApkPath] = useState("");
  const [apkBusy, setApkBusy] = useState(false);
  const [apkResult, setApkResult] = useState<{ ok: boolean; text: string } | null>(
    null,
  );

  const [scrcpyRunning, setScrcpyRunning] = useState(false);
  const [scrcpyBusy, setScrcpyBusy] = useState(false);
  const [scrcpyError, setScrcpyError] = useState<string | null>(null);

  const logRef = useRef<HTMLDivElement | null>(null);
  const previousConnected = useRef(connected);

  useEffect(() => {
    let disposed = false;
    const unlisteners: Array<() => void> = [];

    void (async () => {
      const [logUnlisten, scrcpyUnlisten] = await Promise.all([
        listen<LogcatEntry[]>("logcat-lines", (event) =>
          setEntries((previous) =>
            [...previous, ...event.payload].slice(-MAX_LOGCAT_LINES),
          ),
        ),
        listen<boolean>("scrcpy-state", (event) => setScrcpyRunning(event.payload)),
      ]);
      if (disposed) {
        logUnlisten();
        scrcpyUnlisten();
        return;
      }
      unlisteners.push(logUnlisten, scrcpyUnlisten);
    })();

    void api
      .getLogcat()
      .then((list) => setEntries(list))
      .catch(() => undefined);
    void api
      .getToolState()
      .then((state) => {
        setLogcatRunning(state.logcatRunning);
        setScrcpyRunning(state.scrcpyRunning);
      })
      .catch(() => undefined);

    return () => {
      disposed = true;
      unlisteners.forEach((unlisten) => unlisten());
    };
  }, []);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void getCurrentWebview()
      .onDragDropEvent((event) => {
        if (event.payload.type === "drop") {
          const apk = event.payload.paths.find((path) =>
            path.toLowerCase().endsWith(".apk"),
          );
          if (apk) {
            setApkPath(apk);
          }
        }
      })
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => undefined);
    return () => unlisten?.();
  }, []);

  useEffect(() => {
    if (!connected && previousConnected.current) {
      void api.stopLogcat().catch(() => undefined);
      void api.stopScrcpy().catch(() => undefined);
      setLogcatRunning(false);
      setScrcpyRunning(false);
    }
    previousConnected.current = connected;
  }, [connected]);

  useEffect(() => {
    if (!serial) {
      return;
    }
    void api
      .getToolState()
      .then((state) => {
        setLogcatRunning(state.logcatRunning);
        setScrcpyRunning(state.scrcpyRunning);
      })
      .catch(() => undefined);
    setScreenshot(null);
    setScreenshotError(null);
    setShellError(null);
    setApkResult(null);
    setScrcpyError(null);
  }, [serial]);

  const filteredEntries = useMemo(() => {
    const query = logQuery.trim().toLowerCase();
    return entries.filter((entry) => {
      if (levelFilter !== "all" && entry.level !== levelFilter) {
        return false;
      }
      if (!query) {
        return true;
      }
      return (
        entry.message.toLowerCase().includes(query) ||
        entry.tag.toLowerCase().includes(query)
      );
    });
  }, [entries, levelFilter, logQuery]);

  const visibleEntries = useMemo(
    () => filteredEntries.slice(-MAX_RENDERED_LOGCAT_LINES),
    [filteredEntries],
  );

  useEffect(() => {
    if (autoScroll && logRef.current) {
      logRef.current.scrollTop = logRef.current.scrollHeight;
    }
  }, [visibleEntries, autoScroll]);

  const toggleLogcat = useCallback(async () => {
    if (!serial) {
      return;
    }
    setLogcatBusy(true);
    setLogcatError(null);
    try {
      if (logcatRunning) {
        await api.stopLogcat();
        setLogcatRunning(false);
      } else {
        setEntries([]);
        await api.startLogcat(serial);
        setLogcatRunning(true);
      }
    } catch (err) {
      setLogcatError(String(err));
    } finally {
      setLogcatBusy(false);
    }
  }, [serial, logcatRunning]);

  const clearLogcat = useCallback(async () => {
    try {
      await api.clearLogcat();
      setEntries([]);
    } catch (err) {
      setLogcatError(String(err));
    }
  }, []);

  const copyLogcat = useCallback(() => {
    const text = filteredEntries
      .map(
        (entry) =>
          `${entry.time ? `${entry.time} ` : ""}${entry.level} ${entry.tag ? `${entry.tag}: ` : ""}${entry.message}`,
      )
      .join("\n");
    void navigator.clipboard?.writeText(text).catch(() => undefined);
  }, [filteredEntries]);

  const capture = useCallback(async () => {
    if (!serial) {
      return;
    }
    setScreenshotBusy(true);
    setScreenshotError(null);
    try {
      const dataUrl = await api.takeScreenshot(serial);
      setScreenshot(dataUrl);
    } catch (err) {
      setScreenshotError(String(err));
    } finally {
      setScreenshotBusy(false);
    }
  }, [serial]);

  const runCommand = useCallback(
    async (raw: string) => {
      const trimmed = raw.trim();
      if (!serial || !trimmed) {
        return;
      }
      setShellBusy(true);
      setShellError(null);
      try {
        const result = await api.runShellCommand(serial, trimmed);
        setShellHistory((previous) =>
          [{ command: trimmed, result }, ...previous].slice(0, 10),
        );
        setCommand("");
      } catch (err) {
        setShellError(String(err));
      } finally {
        setShellBusy(false);
      }
    },
    [serial],
  );

  const installApk = useCallback(async () => {
    if (!serial || !apkPath.trim()) {
      return;
    }
    setApkBusy(true);
    setApkResult(null);
    try {
      const output = await api.installApk(serial, apkPath.trim());
      setApkResult({ ok: true, text: output });
    } catch (err) {
      setApkResult({ ok: false, text: String(err) });
    } finally {
      setApkBusy(false);
    }
  }, [serial, apkPath]);

  const toggleScrcpy = useCallback(async () => {
    if (!serial) {
      return;
    }
    setScrcpyBusy(true);
    setScrcpyError(null);
    try {
      if (scrcpyRunning) {
        await api.stopScrcpy();
        setScrcpyRunning(false);
      } else {
        await api.startScrcpy(serial);
        setScrcpyRunning(true);
      }
    } catch (err) {
      setScrcpyError(String(err));
    } finally {
      setScrcpyBusy(false);
    }
  }, [serial, scrcpyRunning]);

  const disabled = !connected || !serial;

  return (
    <div className="tools-panel">
      {!connected && (
        <p className="note">
          Connecte le pont à un appareil pour utiliser les outils (adb local uniquement).
        </p>
      )}

      <section className="panel tools-card" aria-labelledby="tool-logcat-heading">
        <div className="panel-head">
          <span className="section-num">
            <span>01</span>
          </span>
          <h2 id="tool-logcat-heading" className="panel-title">
            LOGCAT
          </h2>
          <span className={`tool-status-dot${logcatRunning ? " on" : ""}`} />
          <span className="tool-status-text">
            {logcatRunning ? "en direct" : "arrêté"}
          </span>
        </div>
        <div className="tool-actions">
          <button
            type="button"
            className={`tool-btn primary${logcatRunning ? " danger" : ""}`}
            onClick={() => void toggleLogcat()}
            disabled={disabled || logcatBusy}
          >
            {logcatBusy ? "…" : logcatRunning ? "Arrêter" : "Démarrer"}
          </button>
          <button
            type="button"
            className="tool-btn"
            onClick={() => void clearLogcat()}
            disabled={entries.length === 0}
          >
            Effacer
          </button>
          <button
            type="button"
            className="tool-btn"
            onClick={copyLogcat}
            disabled={filteredEntries.length === 0}
          >
            Copier
          </button>
        </div>
        <div className="tool-filters">
          <select
            className="tool-select"
            value={levelFilter}
            onChange={(event) => setLevelFilter(event.target.value)}
            aria-label="Filtrer par niveau logcat"
          >
            {LEVEL_OPTIONS.map((option) => (
              <option key={option.value} value={option.value}>
                {option.label}
              </option>
            ))}
          </select>
          <input
            type="search"
            className="tool-input"
            placeholder="Filtrer tag ou message…"
            value={logQuery}
            onChange={(event) => setLogQuery(event.target.value)}
            aria-label="Filtrer les lignes logcat"
          />
        </div>
        <div className="tool-logbar">
          <span className="muted">
            {filteredEntries.length} / {entries.length} lignes
            {filteredEntries.length > MAX_RENDERED_LOGCAT_LINES
              ? ` · ${MAX_RENDERED_LOGCAT_LINES} affichées`
              : ""}
          </span>
          <label className="chip-toggle">
            <input
              type="checkbox"
              className="chip-input"
              checked={autoScroll}
              onChange={(event) => setAutoScroll(event.target.checked)}
            />
            <span>Auto-scroll</span>
          </label>
        </div>
        {logcatError && <p className="note err">{logcatError}</p>}
        <div className="logcat-scroll" ref={logRef}>
          {visibleEntries.length === 0 ? (
            <p className="log-empty">
              {logcatRunning
                ? "En attente de lignes logcat…"
                : entries.length === 0
                  ? "Démarre le logcat pour voir les journaux de l'appareil."
                  : "Aucune ligne ne correspond aux filtres."}
            </p>
          ) : (
            visibleEntries.map((entry, index) => (
              <div className="logcat-line" key={`${entry.time}-${index}`}>
                <span className="logcat-time">{entry.time || "--:--"}</span>
                <span className={`logcat-level ${logcatLevelClass(entry.level)}`}>
                  {entry.level}
                </span>
                {entry.tag && <span className="logcat-tag">{entry.tag}</span>}
                <span className="logcat-message">{entry.message}</span>
              </div>
            ))
          )}
        </div>
      </section>

      <section className="panel tools-card" aria-labelledby="tool-screen-heading">
        <div className="panel-head">
          <span className="section-num">
            <span>02</span>
          </span>
          <h2 id="tool-screen-heading" className="panel-title">
            CAPTURE D'ÉCRAN
          </h2>
        </div>
        <div className="tool-actions">
          <button
            type="button"
            className="tool-btn primary"
            onClick={() => void capture()}
            disabled={disabled || screenshotBusy}
          >
            {screenshotBusy
              ? "Capture…"
              : screenshot
                ? "Recapturer"
                : "Capturer l'écran"}
          </button>
        </div>
        {screenshotError && <p className="note err">{screenshotError}</p>}
        {screenshot && (
          <div className="screenshot-frame">
            <img src={screenshot} alt="Capture d'écran de l'appareil Android" />
          </div>
        )}
      </section>

      <section className="panel tools-card" aria-labelledby="tool-shell-heading">
        <div className="panel-head">
          <span className="section-num">
            <span>03</span>
          </span>
          <h2 id="tool-shell-heading" className="panel-title">
            COMMANDES ADB SHELL
          </h2>
        </div>
        <div className="quick-commands">
          {QUICK_COMMANDS.map((preset) => (
            <button
              key={preset}
              type="button"
              className="quick-chip"
              disabled={disabled || shellBusy}
              onClick={() => {
                setCommand(preset);
                void runCommand(preset);
              }}
            >
              {preset}
            </button>
          ))}
        </div>
        <form
          className="shell-form"
          onSubmit={(event) => {
            event.preventDefault();
            void runCommand(command);
          }}
        >
          <span className="shell-prompt">$</span>
          <input
            type="text"
            className="tool-input shell-input"
            value={command}
            onChange={(event) => setCommand(event.target.value)}
            placeholder="getprop ro.build.version.release"
            aria-label="Commande shell Android"
            disabled={disabled || shellBusy}
          />
          <button
            type="submit"
            className="tool-btn primary"
            disabled={disabled || shellBusy || !command.trim()}
          >
            {shellBusy ? "…" : "Exécuter"}
          </button>
        </form>
        {shellError && <p className="note err">{shellError}</p>}
        {shellHistory.length > 0 && (
          <div className="shell-history">
            {shellHistory.map((item, index) => (
              <ShellEntry
                key={`${item.command}-${index}`}
                command={item.command}
                result={item.result}
              />
            ))}
          </div>
        )}
      </section>

      <section className="panel tools-card" aria-labelledby="tool-apk-heading">
        <div className="panel-head">
          <span className="section-num">
            <span>04</span>
          </span>
          <h2 id="tool-apk-heading" className="panel-title">
            INSTALLER UN APK
          </h2>
        </div>
        <form
          className="shell-form"
          onSubmit={(event) => {
            event.preventDefault();
            void installApk();
          }}
        >
          <input
            type="text"
            className="tool-input shell-input"
            value={apkPath}
            onChange={(event) => setApkPath(event.target.value)}
            placeholder="/chemin/absolu/vers/app.apk"
            aria-label="Chemin de l'APK"
            disabled={disabled || apkBusy}
          />
          <button
            type="submit"
            className="tool-btn primary"
            disabled={disabled || apkBusy || !apkPath.trim()}
          >
            {apkBusy ? "Installation…" : "Installer"}
          </button>
        </form>
        <p className="tool-hint">
          Saisis le chemin absolu d'un APK ou glisse-dépose le fichier sur la fenêtre ;
          l'installation utilise <code>adb install -r</code>.
        </p>
        {apkResult && (
          <pre className={`tool-result ${apkResult.ok ? "ok" : "err"}`}>
            {apkResult.text}
          </pre>
        )}
      </section>

      <section className="panel tools-card" aria-labelledby="tool-scrcpy-heading">
        <div className="panel-head">
          <span className="section-num">
            <span>05</span>
          </span>
          <h2 id="tool-scrcpy-heading" className="panel-title">
            SCRCPY
          </h2>
          <span className={`tool-status-dot${scrcpyRunning ? " on" : ""}`} />
          <span className="tool-status-text">
            {scrcpyRunning ? "lancé" : "arrêté"}
          </span>
        </div>
        <div className="tool-actions">
          <button
            type="button"
            className={`tool-btn primary${scrcpyRunning ? " danger" : ""}`}
            onClick={() => void toggleScrcpy()}
            disabled={disabled || scrcpyBusy}
          >
            {scrcpyBusy
              ? "…"
              : scrcpyRunning
                ? "Arrêter scrcpy"
                : "Lancer scrcpy"}
          </button>
        </div>
        {scrcpyError && <p className="note err">{scrcpyError}</p>}
        <p className="tool-hint">
          Lance <code>scrcpy -s {serial ?? "<serial>"}</code> sur ce poste ; la fenêtre
          mirroring s'ouvre côté local.
        </p>
      </section>
    </div>
  );
}
