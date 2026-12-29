export type Protocol = "https" | "http";

export interface HostConfig {
  id: string;
  name: string;
  host: string;
  port: number;
  protocol: Protocol;
  path: string | null;
  mac_address: string | null;
  start_fullscreen: boolean;
  show_cursor: boolean;
  share_clipboard: boolean;
}

export interface HostStatus {
  online: boolean;
  latency_ms: number | null;
  error: string | null;
}

export interface DiscoveredHost {
  name: string;
  host: string;
  hostname: string | null;
  port: number;
  protocol: Protocol;
  path: string | null;
  source: string;
  latency_ms: number | null;
  aliases: string[];
}

export interface UpdateInfo {
  current_version: string;
  latest_version: string;
  update_available: boolean;
  release_url: string;
  release_notes: string | null;
  asset_name: string | null;
  asset_size: number | null;
  auto_install: boolean;
}

export interface InstallOutcome {
  action: "restarting" | "deferred";
}

export type OpenOutcome =
  | { status: "opened" }
  | { status: "certificate_changed"; key: string };

export type CheckState = "idle" | "checking" | "online" | "offline";

export interface HostRuntimeState {
  status: CheckState;
  latencyMs: number | null;
  error: string | null;
  waking: boolean;
  connecting: boolean;
}
