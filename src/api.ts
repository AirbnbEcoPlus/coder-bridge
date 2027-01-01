import { invoke } from "@tauri-apps/api/core";

import type {
  AndroidDevice,
  BridgeStatus,
  CoderWorkspace,
  EnvironmentInfo,
  LogcatEntry,
  MdnsService,
  ShellResult,
  ToolState,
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
  setMirrorReverse: (enabled: boolean) =>
    invoke<void>("set_mirror_reverse", { enabled }),
  setNotifications: (enabled: boolean) =>
    invoke<void>("set_notifications", { enabled }),
  showWindow: () => invoke<void>("show_window"),

  // Network devices (wireless debugging)
  pairNetworkDevice: (address: string, code: string) =>
    invoke<void>("pair_network_device", { address, code }),
  connectNetworkDevice: (address: string) =>
    invoke<string>("connect_network_device", { address }),
  forgetNetworkDevice: (serial: string) =>
    invoke<void>("forget_network_device", { serial }),
  discoverNetworkDevices: () =>
    invoke<MdnsService[]>("discover_network_devices"),

  // Tools
  startLogcat: (serial: string) => invoke<void>("start_logcat", { serial }),
  stopLogcat: () => invoke<void>("stop_logcat"),
  clearLogcat: () => invoke<void>("clear_logcat"),
  getLogcat: () => invoke<LogcatEntry[]>("get_logcat"),
  getToolState: () => invoke<ToolState>("get_tool_state"),
  takeScreenshot: (serial: string) =>
    invoke<string>("take_screenshot_command", { serial }),
  runShellCommand: (serial: string, command: string) =>
    invoke<ShellResult>("run_shell_command_command", { serial, command }),
  installApk: (serial: string, path: string) =>
    invoke<string>("install_apk_command", { serial, path }),
  startScrcpy: (serial: string) => invoke<void>("start_scrcpy", { serial }),
  stopScrcpy: () => invoke<void>("stop_scrcpy"),
};
