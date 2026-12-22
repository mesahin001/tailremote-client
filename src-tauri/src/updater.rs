use std::path::{Path, PathBuf};

use serde::Serialize;
use tauri::{AppHandle, Manager};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

const DEFAULT_UPDATE_REPO: &str = "mesahin001/tailremote-client";

fn update_repo() -> &'static str {
    option_env!("TAILREMOTE_UPDATE_REPO")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(DEFAULT_UPDATE_REPO)
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_url: String,
    pub release_notes: Option<String>,
    pub asset_name: Option<String>,
    pub asset_size: Option<u64>,
    pub download_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallOutcome {
    pub action: String,
    pub message: String,
    pub file_path: Option<String>,
}

#[derive(Debug, Clone)]
struct ReleaseAsset {
    name: String,
    download_url: String,
    size: u64,
}

fn parse_semver(raw: &str) -> Option<(u64, u64, u64, bool)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let (core, is_prerelease) = match trimmed.split_once('-') {
        Some((c, _pre)) => (c, true),
        None => (trimmed, false),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch, is_prerelease))
}

pub fn is_newer_version(latest: &str, current: &str) -> bool {
    let (Some(l), Some(c)) = (parse_semver(latest), parse_semver(current)) else {
        return false;
    };
    if (l.0, l.1, l.2) != (c.0, c.1, c.2) {
        return (l.0, l.1, l.2) > (c.0, c.1, c.2);
    }
    // Same numeric version: stable release > prerelease
    !l.3 && c.3
}

fn is_allowed_github_url(url: &str) -> bool {
    url.starts_with("https://github.com/")
        || url.starts_with("https://api.github.com/")
        || url.starts_with("https://objects.githubusercontent.com/")
        || url.starts_with("https://release-assets.githubusercontent.com/")
}

fn sanitize_asset_name(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return Err("Geçersiz güncelleme dosya adı.".to_string());
    }
    Ok(trimmed.to_string())
}

fn pick_asset_for_platform(assets: &[ReleaseAsset]) -> Option<&ReleaseAsset> {
    #[cfg(target_os = "windows")]
    {
        let exe_lower = std::env::current_exe()
            .ok()
            .and_then(|p| p.to_str().map(|s| s.to_ascii_lowercase()))
            .unwrap_or_default();
        let is_installed = exe_lower.contains("\\program files")
            || exe_lower.contains("\\appdata\\local\\");

        let find_setup = || {
            assets.iter().find(|a| {
                let n = a.name.to_ascii_lowercase();
                n.ends_with("-setup.exe") || (n.ends_with(".exe") && n.contains("setup"))
            })
        };
        let find_portable = || {
            assets.iter().find(|a| {
                let n = a.name.to_ascii_lowercase();
                n == "tailremote-client.exe"
                    || (n.ends_with(".exe") && !n.contains("setup"))
            })
        };
        let find_msi = || {
            assets
                .iter()
                .find(|a| a.name.to_ascii_lowercase().ends_with(".msi"))
        };

        if is_installed {
            find_setup().or_else(find_msi).or_else(find_portable)
        } else {
            find_portable().or_else(find_setup).or_else(find_msi)
        }
    }

    #[cfg(target_os = "macos")]
    {
        assets
            .iter()
            .find(|a| a.name.to_ascii_lowercase().ends_with(".dmg"))
    }

    #[cfg(target_os = "linux")]
    {
        let is_appimage = std::env::var_os("APPIMAGE").is_some();
        let find_appimage = || {
            assets
                .iter()
                .find(|a| a.name.to_ascii_lowercase().ends_with(".appimage"))
        };
        let find_deb = || {
            assets
                .iter()
                .find(|a| a.name.to_ascii_lowercase().ends_with(".deb"))
        };
        if is_appimage {
            find_appimage().or_else(find_deb)
        } else {
            find_deb().or_else(find_appimage)
        }
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = assets;
        None
    }
}

fn fetch_json_sync(url: &str) -> Result<String, String> {
    if !is_allowed_github_url(url) {
        return Err("İzin verilmeyen güncelleme URL'si.".to_string());
    }

    #[cfg(target_os = "windows")]
    {
        let mut cmd = std::process::Command::new("powershell");
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "$ProgressPreference='SilentlyContinue'; [Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12; $resp = Invoke-RestMethod -Uri $env:TR_URL -Headers @{'User-Agent'='TailRemoteClient';'Accept'='application/vnd.github+json'} -TimeoutSec 12; $resp | ConvertTo-Json -Depth 8 -Compress",
        ])
        .env("TR_URL", url)
        .creation_flags(0x08000000);

        let output = cmd
            .output()
            .map_err(|e| format!("Güncelleme kontrolü başlatılamadı: {e}"))?;
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            return Err(format!("GitHub sürüm bilgisi alınamadı: {}", err.trim()));
        }
        return Ok(String::from_utf8_lossy(&output.stdout).to_string());
    }

    #[cfg(not(target_os = "windows"))]
    {
        let output = std::process::Command::new("curl")
            .args([
                "-fsSL",
                "--max-time",
                "12",
                "-H",
                "User-Agent: TailRemoteClient",
                "-H",
                "Accept: application/vnd.github+json",
                url,
            ])
            .output()
            .map_err(|e| format!("curl çalıştırılamadı: {e}"))?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            return Err(format!("GitHub sürüm bilgisi alınamadı: {}", err.trim()));
        }
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }
}

fn download_file_sync(url: &str, dest: &Path) -> Result<(), String> {
    if !is_allowed_github_url(url) {
        return Err("İzin verilmeyen indirme URL'si.".to_string());
    }

    #[cfg(target_os = "windows")]
    {
        let mut cmd = std::process::Command::new("powershell");
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "$ProgressPreference='SilentlyContinue'; [Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12; Invoke-WebRequest -Uri $env:TR_URL -OutFile $env:TR_DEST -Headers @{'User-Agent'='TailRemoteClient'} -TimeoutSec 180",
        ])
        .env("TR_URL", url)
        .env("TR_DEST", dest)
        .creation_flags(0x08000000);

        let output = cmd
            .output()
            .map_err(|e| format!("İndirme başlatılamadı: {e}"))?;
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            return Err(format!("Güncelleme indirilemedi: {}", err.trim()));
        }
        return Ok(());
    }

    #[cfg(not(target_os = "windows"))]
    {
        let output = std::process::Command::new("curl")
            .args([
                "-fsSL",
                "--max-time",
                "180",
                "-H",
                "User-Agent: TailRemoteClient",
                "-o",
            ])
            .arg(dest)
            .arg(url)
            .output()
            .map_err(|e| format!("curl çalıştırılamadı: {e}"))?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            return Err(format!("Güncelleme indirilemedi: {}", err.trim()));
        }
        Ok(())
    }
}

fn verify_downloaded_binary(path: &Path, asset_name: &str) -> Result<(), String> {
    let meta = std::fs::metadata(path)
        .map_err(|e| format!("İndirilen dosya okunamadı: {e}"))?;
    if meta.len() < 1024 {
        return Err("İndirilen güncelleme dosyası geçersiz görünüyor.".to_string());
    }
    let mut file = std::fs::File::open(path)
        .map_err(|e| format!("İndirilen dosya açılamadı: {e}"))?;
    let mut magic = [0u8; 8];
    use std::io::Read;
    let n = file.read(&mut magic).unwrap_or(0);
    let lower = asset_name.to_ascii_lowercase();

    if lower.ends_with(".exe") && !(n >= 2 && &magic[..2] == b"MZ") {
        return Err("İndirilen .exe dosyası geçerli bir Windows çalıştırılabilir dosyası değil.".to_string());
    }
    if lower.ends_with(".appimage") && !(n >= 4 && &magic[..4] == b"\x7FELF") {
        return Err("İndirilen .AppImage dosyası geçerli bir ELF ikili dosyası değil.".to_string());
    }
    if lower.ends_with(".deb") && !(n >= 7 && &magic[..7] == b"!<arch>") {
        return Err("İndirilen .deb paketi geçersiz görünüyor.".to_string());
    }
    Ok(())
}

/// Checks GitHub Releases (`releases/latest`) for a newer version of TailRemote Desktop Client.
#[tauri::command]
pub async fn check_for_update() -> Result<UpdateInfo, String> {
    let api_url = format!(
        "https://api.github.com/repos/{}/releases/latest",
        update_repo()
    );
    let raw_json = tauri::async_runtime::spawn_blocking(move || fetch_json_sync(&api_url))
        .await
        .map_err(|e| format!("Güncelleme görevi hatası: {e}"))??;

    let val: serde_json::Value = serde_json::from_str(&raw_json)
        .map_err(|e| format!("Sürüm yanıtı ayrıştırılamadı: {e}"))?;

    let tag = val
        .get("tag_name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "GitHub sürüm etiketi bulunamadı.".to_string())?;
    let latest_version = tag.trim().trim_start_matches(['v', 'V']).to_string();
    let current_version = env!("CARGO_PKG_VERSION").to_string();
    let update_available = is_newer_version(&latest_version, &current_version);

    let release_url = val
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or("https://github.com")
        .to_string();

    let release_notes = val
        .get("body")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let mut assets = Vec::new();
    if let Some(arr) = val.get("assets").and_then(|v| v.as_array()) {
        for item in arr {
            let Some(name) = item.get("name").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(dl) = item.get("browser_download_url").and_then(|v| v.as_str()) else {
                continue;
            };
            let size = item.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
            if is_allowed_github_url(dl) {
                assets.push(ReleaseAsset {
                    name: name.to_string(),
                    download_url: dl.to_string(),
                    size,
                });
            }
        }
    }

    let picked = pick_asset_for_platform(&assets);

    Ok(UpdateInfo {
        current_version,
        latest_version,
        update_available,
        release_url,
        release_notes,
        asset_name: picked.map(|a| a.name.clone()),
        asset_size: picked.map(|a| a.size),
        download_url: picked.map(|a| a.download_url.clone()),
    })
}

fn update_download_dir(app: &AppHandle) -> PathBuf {
    app.path()
        .download_dir()
        .or_else(|_| app.path().temp_dir())
        .unwrap_or_else(|_| std::env::temp_dir())
}

/// Downloads and applies/launches the selected GitHub Release asset for the current OS.
#[tauri::command]
pub async fn install_update(
    app: AppHandle,
    download_url: String,
    asset_name: String,
) -> Result<InstallOutcome, String> {
    let safe_name = sanitize_asset_name(&asset_name)?;
    if !is_allowed_github_url(&download_url) {
        return Err("Yalnızca GitHub Releases HTTPS bağlantıları desteklenir.".to_string());
    }

    let dest_dir = update_download_dir(&app);
    let _ = std::fs::create_dir_all(&dest_dir);
    let dest_path = dest_dir.join(&safe_name);

    let dl_url_c = download_url.clone();
    let dest_c = dest_path.clone();
    let name_c = safe_name.clone();
    tauri::async_runtime::spawn_blocking(move || {
        download_file_sync(&dl_url_c, &dest_c)?;
        verify_downloaded_binary(&dest_c, &name_c)
    })
    .await
    .map_err(|e| format!("İndirme görevi hatası: {e}"))??;

    #[cfg(target_os = "windows")]
    {
        let lower = safe_name.to_ascii_lowercase();
        let current_exe = std::env::current_exe().ok();
        let is_portable_exe = !lower.contains("setup")
            && lower.ends_with(".exe")
            && current_exe.is_some();

        if is_portable_exe {
            let target_exe = current_exe.unwrap();
            let bat_path = std::env::temp_dir().join("tailremote-update.cmd");
            let bat_content = "@echo off\r\nping 127.0.0.1 -n 2 >NUL\r\nmove /Y \"%TR_SRC%\" \"%TR_DST%\"\r\nstart \"\" \"%TR_DST%\"\r\ndel \"%~f0\"\r\n";
            std::fs::write(&bat_path, bat_content)
                .map_err(|e| format!("Güncelleme betiği yazılamadı: {e}"))?;

            let mut cmd = std::process::Command::new("cmd");
            cmd.arg("/C")
                .arg(&bat_path)
                .env("TR_SRC", &dest_path)
                .env("TR_DST", &target_exe)
                .creation_flags(0x08000000);

            cmd.spawn()
                .map_err(|e| format!("Otomatik güncelleme betiği başlatılamadı: {e}"))?;
            app.exit(0);
            return Ok(InstallOutcome {
                action: "restarting".to_string(),
                message: "Güncelleme uygulanıyor, uygulama yeniden başlatılacak.".to_string(),
                file_path: Some(target_exe.display().to_string()),
            });
        }

        if lower.ends_with(".msi") {
            std::process::Command::new("msiexec")
                .arg("/i")
                .arg(&dest_path)
                .spawn()
                .map_err(|e| format!("MSI kurulumu başlatılamadı: {e}"))?;
        } else {
            std::process::Command::new(&dest_path)
                .spawn()
                .map_err(|e| format!("Kurulum dosyası başlatılamadı: {e}"))?;
        }
        app.exit(0);
        return Ok(InstallOutcome {
            action: "installer_launched".to_string(),
            message: "Güncelleme kurulumu başlatıldı.".to_string(),
            file_path: Some(dest_path.display().to_string()),
        });
    }

    #[cfg(target_os = "linux")]
    {
        if let Some(appimage_path) = std::env::var_os("APPIMAGE").map(PathBuf::from) {
            if safe_name.to_ascii_lowercase().ends_with(".appimage") {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&dest_path, std::fs::Permissions::from_mode(0o755))
                    .map_err(|e| format!("AppImage çalıştırma izni verilemedi: {e}"))?;
                let backup = appimage_path.with_extension("AppImage.bak");
                let _ = std::fs::remove_file(&backup);
                let _ = std::fs::rename(&appimage_path, &backup);
                if let Err(err) = std::fs::rename(&dest_path, &appimage_path) {
                    let _ = std::fs::copy(&dest_path, &appimage_path)
                        .map_err(|e2| format!("AppImage güncellenemedi ({err}; {e2})"))?;
                    let _ = std::fs::remove_file(&dest_path);
                }
                let _ = std::fs::set_permissions(
                    &appimage_path,
                    std::fs::Permissions::from_mode(0o755),
                );
                std::process::Command::new(&appimage_path)
                    .spawn()
                    .map_err(|e| format!("Yeni AppImage başlatılamadı: {e}"))?;
                app.exit(0);
                return Ok(InstallOutcome {
                    action: "restarting".to_string(),
                    message: "AppImage güncellendi, yeniden başlatılıyor.".to_string(),
                    file_path: Some(appimage_path.display().to_string()),
                });
            }
        }

        let _ = std::process::Command::new("xdg-open")
            .arg(&dest_path)
            .spawn();
        return Ok(InstallOutcome {
            action: "downloaded".to_string(),
            message: format!("Güncelleme indirildi: {}", dest_path.display()),
            file_path: Some(dest_path.display().to_string()),
        });
    }

    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(&dest_path).spawn();
        return Ok(InstallOutcome {
            action: "downloaded".to_string(),
            message: format!("Güncelleme indirildi: {}", dest_path.display()),
            file_path: Some(dest_path.display().to_string()),
        });
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    Ok(InstallOutcome {
        action: "downloaded".to_string(),
        message: format!("İndirildi: {}", dest_path.display()),
        file_path: Some(dest_path.display().to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_tags_correctly() {
        assert!(is_newer_version("v0.2.0", "0.1.0"));
        assert!(is_newer_version("0.1.1", "v0.1.0"));
        assert!(is_newer_version("1.0.0", "0.9.9"));
        assert!(!is_newer_version("v0.1.0", "0.1.0"));
        assert!(!is_newer_version("0.0.9", "0.1.0"));
        assert!(is_newer_version("0.2.0", "0.2.0-beta.1"));
        assert!(!is_newer_version("0.2.0-beta.1", "0.2.0"));
    }

    #[test]
    fn validates_github_urls_and_asset_names() {
        assert!(is_allowed_github_url(
            "https://github.com/mesahin001/tailremote-client/releases/download/v0.2.0/app.exe"
        ));
        assert!(!is_allowed_github_url("http://evil.example/app.exe"));
        assert!(sanitize_asset_name("TailRemote-setup.exe").is_ok());
        assert!(sanitize_asset_name("../bad.exe").is_err());
    }
}
