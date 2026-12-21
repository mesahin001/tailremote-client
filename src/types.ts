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
}

export interface HostStatus {
  online: boolean;
  latency_ms: number | null;
  error: string | null;
}

export type CheckState = "idle" | "checking" | "online" | "offline";

export interface HostRuntimeState {
  status: CheckState;
  latencyMs: number | null;
  error: string | null;
  waking: boolean;
  connecting: boolean;
}
