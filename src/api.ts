import { invoke } from "@tauri-apps/api/core";
import type {
  DiscoveredHost,
  HostConfig,
  HostStatus,
  InstallOutcome,
  UpdateInfo,
} from "./types";

export async function loadHosts(): Promise<HostConfig[]> {
  return invoke<HostConfig[]>("load_hosts");
}

export async function saveHosts(hosts: HostConfig[]): Promise<HostConfig[]> {
  return invoke<HostConfig[]>("save_hosts", { hosts });
}

export async function checkHostOnline(host: string, port: number): Promise<HostStatus> {
  return invoke<HostStatus>("check_host_online", { host, port });
}

export async function sendWol(macAddress: string): Promise<void> {
  return invoke<void>("send_wol", { macAddress });
}

export async function discoverHosts(): Promise<DiscoveredHost[]> {
  return invoke<DiscoveredHost[]>("discover_hosts");
}

export async function checkForUpdate(): Promise<UpdateInfo> {
  return invoke<UpdateInfo>("check_for_update");
}

export async function installUpdate(
  downloadUrl: string,
  assetName: string
): Promise<InstallOutcome> {
  return invoke<InstallOutcome>("install_update", { downloadUrl, assetName });
}

export async function openRemoteSession(host: HostConfig): Promise<void> {
  return invoke<void>("open_remote_session", { host });
}
