use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::models::HostConfig;

const HOSTS_FILE_NAME: &str = "hosts.json";
const MENU_POSITION_FILE_NAME: &str = "viewer-menu.json";

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MenuEdge {
    Left,
    Right,
    Top,
    Bottom,
}

/// Where the movable viewer menu is docked: a window edge and a 0..1 position along it.
/// Stored here because the loopback port, and with it the page's localStorage, changes
/// on every connection.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct MenuPosition {
    pub edge: MenuEdge,
    pub pos: f64,
}

impl Default for MenuPosition {
    fn default() -> Self {
        Self {
            edge: MenuEdge::Left,
            pos: 0.5,
        }
    }
}

fn menu_position_path(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|dir| dir.join(MENU_POSITION_FILE_NAME))
        .map_err(|e| format!("Uygulama veri klasörü alınamadı: {e}"))
}

/// Falls back to the default position when nothing valid has been saved yet.
pub fn load_menu_position(app: &AppHandle) -> MenuPosition {
    menu_position_path(app)
        .ok()
        .and_then(|path| fs::read_to_string(path).ok())
        .and_then(|raw| serde_json::from_str::<MenuPosition>(&raw).ok())
        .filter(|p| (0.0..=1.0).contains(&p.pos))
        .unwrap_or_default()
}

pub fn save_menu_position(app: &AppHandle, position: MenuPosition) -> Result<(), String> {
    if !(0.0..=1.0).contains(&position.pos) {
        return Err("Geçersiz menü konumu.".to_string());
    }
    let path = menu_position_path(app)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let raw = serde_json::to_string(&position).map_err(|e| e.to_string())?;
    fs::write(path, raw).map_err(|e| e.to_string())
}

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
