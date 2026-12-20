use std::fs;
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

use crate::models::HostConfig;

const HOSTS_FILE_NAME: &str = "hosts.json";

fn hosts_file_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("Uygulama veri klasörü alınamadı: {e}"))?;
    Ok(dir.join(HOSTS_FILE_NAME))
}

/// Loads all saved TailRemote hosts from `app_data_dir/hosts.json`.
#[tauri::command]
pub fn load_hosts(app: AppHandle) -> Result<Vec<HostConfig>, String> {
    let path = hosts_file_path(&app)?;
    if !path.exists() {
        return Ok(Vec::new());
    }

    let content = fs::read_to_string(&path)
        .map_err(|e| format!("hosts.json okunamadı ({}): {e}", path.display()))?;

    if content.trim().is_empty() {
        return Ok(Vec::new());
    }

    let hosts: Vec<HostConfig> = serde_json::from_str(&content)
        .map_err(|e| format!("hosts.json ayrıştırılamadı: {e}"))?;

    Ok(hosts)
}

/// Validates and atomically persists the host list to `app_data_dir/hosts.json`.
#[tauri::command]
pub fn save_hosts(app: AppHandle, hosts: Vec<HostConfig>) -> Result<Vec<HostConfig>, String> {
    let mut normalized = Vec::with_capacity(hosts.len());
    for host in hosts {
        normalized.push(host.normalized()?);
    }

    let path = hosts_file_path(&app)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Veri klasörü oluşturulamadı ({}): {e}", parent.display()))?;
    }

    let serialized = serde_json::to_string_pretty(&normalized)
        .map_err(|e| format!("JSON serileştirme hatası: {e}"))?;

    let tmp_path = path.with_extension("json.tmp");
    fs::write(&tmp_path, serialized)
        .map_err(|e| format!("Geçici dosya yazılamadı: {e}"))?;

    if let Err(err) = fs::rename(&tmp_path, &path) {
        // Fallback for Windows if target exists and rename fails across handles
        if path.exists() {
            let _ = fs::remove_file(&path);
            fs::rename(&tmp_path, &path)
                .map_err(|e| format!("hosts.json güncellenemedi: {e}"))?;
        } else {
            return Err(format!("hosts.json kaydedilemedi: {err}"));
        }
    }

    Ok(normalized)
}
