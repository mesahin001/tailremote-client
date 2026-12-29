use serde::{Deserialize, Serialize};
use uuid::Uuid;

fn default_port() -> u16 {
    7443
}

fn default_protocol() -> String {
    "https".to_string()
}

fn default_start_fullscreen() -> bool {
    true
}

fn default_share_clipboard() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostConfig {
    pub id: String,
    pub name: String,
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default = "default_protocol")]
    pub protocol: String,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub mac_address: Option<String>,
    #[serde(default = "default_start_fullscreen")]
    pub start_fullscreen: bool,
    #[serde(default)]
    pub show_cursor: bool,
    /// Whether a session starts with clipboard sharing on.
    #[serde(default = "default_share_clipboard")]
    pub share_clipboard: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct HostStatus {
    pub online: bool,
    pub latency_ms: Option<u64>,
    pub error: Option<String>,
}

fn normalize_path(raw: Option<String>) -> Option<String> {
    let trimmed = raw?.trim().to_string();
    if trimmed.is_empty() || trimmed == "/" {
        return None;
    }
    if trimmed.starts_with('/') {
        Some(trimmed)
    } else {
        Some(format!("/{trimmed}"))
    }
}

impl HostConfig {
    /// Normalizes fields (including extracting protocol/host/port/path if a full URL was pasted)
    /// and validates required properties before saving or connecting.
    pub fn normalized(mut self) -> Result<Self, String> {
        self.id = self.id.trim().to_string();
        if self.id.is_empty() {
            self.id = Uuid::new_v4().to_string();
        }

        self.name = self.name.trim().to_string();
        if self.name.is_empty() {
            return Err("Cihaz adı boş olamaz.".to_string());
        }

        let mut raw_host = self.host.trim().to_string();
        if raw_host.is_empty() {
            return Err("Host / IP adresi boş olamaz.".to_string());
        }

        // If the user pasted a full URL (e.g. http://192.168.1.50:7444/display/DISPLAY1)
        // or host:port/path into the host field, extract its components cleanly.
        let maybe_url = if raw_host.contains("://") {
            Some(raw_host.clone())
        } else if raw_host.contains('/') {
            Some(format!("{}://{}", self.protocol.trim().to_ascii_lowercase(), raw_host))
        } else {
            None
        };

        if let Some(candidate) = maybe_url {
            if let Ok(parsed) = url::Url::parse(&candidate) {
                if let Some(parsed_host) = parsed.host_str() {
                    if raw_host.contains("://") {
                        self.protocol = parsed.scheme().to_ascii_lowercase();
                    }
                    raw_host = parsed_host.to_string();
                    if let Some(parsed_port) = parsed.port() {
                        self.port = parsed_port;
                    }
                    if self
                        .path
                        .as_deref()
                        .map(str::trim)
                        .unwrap_or("")
                        .is_empty()
                    {
                        let mut extracted = parsed.path().to_string();
                        if let Some(q) = parsed.query() {
                            extracted.push('?');
                            extracted.push_str(q);
                        }
                        if let Some(f) = parsed.fragment() {
                            extracted.push('#');
                            extracted.push_str(f);
                        }
                        self.path = Some(extracted);
                    }
                }
            }
        }

        self.host = raw_host;

        if self.port == 0 {
            return Err("Port 1 ile 65535 arasında olmalıdır.".to_string());
        }

        let proto = self.protocol.trim().to_ascii_lowercase();
        if proto != "https" && proto != "http" {
            return Err("Protokol yalnızca 'https' veya 'http' olabilir.".to_string());
        }
        self.protocol = proto;

        self.path = normalize_path(self.path);

        self.mac_address = self
            .mac_address
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty());

        Ok(self)
    }

    /// Formats host:port safely for both IPv4/hostnames and raw IPv6 literals.
    pub fn socket_addr_string(&self) -> String {
        let host = self.host.trim();
        if host.contains(':') && !host.starts_with('[') && !host.ends_with(']') {
            format!("[{}]:{}", host, self.port)
        } else {
            format!("{}:{}", host, self.port)
        }
    }

    /// Builds and parses the target TailRemote web UI URL, including optional path.
    pub fn build_url(&self) -> Result<url::Url, String> {
        let path_suffix = self.path.as_deref().unwrap_or("");
        let raw = format!("{}://{}{}", self.protocol, self.socket_addr_string(), path_suffix);
        url::Url::parse(&raw).map_err(|e| format!("Geçersiz hedef URL ({raw}): {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::HostConfig;

    #[test]
    fn clipboard_sharing_stays_on_for_hosts_saved_by_older_versions() {
        let old: HostConfig =
            serde_json::from_str(r#"{"id":"a","name":"PC","host":"10.0.0.2"}"#).unwrap();
        assert!(old.share_clipboard);
    }

    #[test]
    fn clipboard_sharing_choice_survives_saving() {
        let mut host: HostConfig =
            serde_json::from_str(r#"{"id":"a","name":"PC","host":"10.0.0.2"}"#).unwrap();
        host.share_clipboard = false;
        let json = serde_json::to_string(&host.normalized().unwrap()).unwrap();
        let loaded: HostConfig = serde_json::from_str(&json).unwrap();
        assert!(!loaded.share_clipboard);
    }
}
