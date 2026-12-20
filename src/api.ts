import { invoke } from "@tauri-apps/api/core";
import type { HostConfig, HostStatus } from "./types";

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

export async function openRemoteSession(host: HostConfig): Promise<void> {
  return invoke<void>("open_remote_session", { host });
}
