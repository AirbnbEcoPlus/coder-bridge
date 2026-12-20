export type Phase =
  | "idle"
  | "detecting"
  | "preparing"
  | "tunneling"
  | "ready"
  | "disconnecting"
  | "error";

export interface ErrorPayload {
  code: string;
  message: string;
  hint: string | null;
}

export interface BridgeStatus {
  phase: Phase;
  message: string;
  serial: string | null;
  workspace: string | null;
  remotePort: number | null;
  autoConnect: boolean;
  lastSerial: string | null;
  lastWorkspace: string | null;
  error: ErrorPayload | null;
  /** Milliseconds since the Unix epoch when the bridge reached `ready`. */
  connectedSince: number | null;
}

export type DeviceKind = "usb" | "waydroid" | "other";

export interface AndroidDevice {
  serial: string;
  state: string;
  model: string | null;
  product: string | null;
  usb_port: string | null;
  kind: DeviceKind;
}

export interface LatestBuild {
  status: string;
  transition: string;
}

export interface CoderWorkspace {
  id: string;
  name: string;
  owner_name: string;
  latest_build: LatestBuild | null;
}

export interface EnvironmentInfo {
  adbVersion: string | null;
  adbError: string | null;
  coderVersion: string | null;
  coderError: string | null;
  coderLoggedIn: boolean | null;
}

export type LogLevel = "info" | "warn" | "error" | "success";

export interface LogLine {
  level: LogLevel;
  source: string;
  line: string;
  ts: number;
}
