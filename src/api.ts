import { invoke } from "@tauri-apps/api/core";

import type {
  AndroidDevice,
  BridgeStatus,
  CoderWorkspace,
  EnvironmentInfo,
} from "./types";

export const api = {
  getDevices: () => invoke<AndroidDevice[]>("get_devices"),
  getWorkspaces: () => invoke<CoderWorkspace[]>("get_workspaces"),
  getStatus: () => invoke<BridgeStatus>("get_bridge_status"),
  getEnvironment: () => invoke<EnvironmentInfo>("get_environment"),
  connect: (serial: string, workspace: string) =>
    invoke<void>("connect_bridge", { serial, workspace }),
  disconnect: () => invoke<void>("disconnect_bridge"),
  setAutoConnect: (enabled: boolean) =>
    invoke<void>("set_auto_connect", { enabled }),
  showWindow: () => invoke<void>("show_window"),
};
