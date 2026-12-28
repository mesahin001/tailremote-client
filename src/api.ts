import { invoke } from "@tauri-apps/api/core";
import type {
  DiscoveredHost,
  HostConfig,
  HostStatus,
  InstallOutcome,
  OpenOutcome,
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

export async function installUpdate(): Promise<InstallOutcome> {
  return invoke<InstallOutcome>("install_update");
}

export async function openRemoteSession(
  host: HostConfig,
  trustKey: string | null = null
): Promise<OpenOutcome> {
  return invoke<OpenOutcome>("open_remote_session", { host, trustKey });
}
