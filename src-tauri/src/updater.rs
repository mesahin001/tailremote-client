use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

const DEFAULT_UPDATE_REPO: &str = "mesahin001/tailremote-client";
const CHECKSUM_ASSET: &str = "SHA256SUMS.txt";

static INSTALLING: AtomicBool = AtomicBool::new(false);
static APPLYING: AtomicBool = AtomicBool::new(false);

/// True once files are being replaced. New sessions must not start then, because the app is
/// about to restart. Connecting stays possible while an update is only being downloaded.
pub fn is_applying() -> bool {
    APPLYING.load(Ordering::SeqCst)
}

struct InstallGuard;

impl InstallGuard {
    fn acquire() -> Option<Self> {
        (!INSTALLING.swap(true, Ordering::SeqCst)).then_some(InstallGuard)
    }
}

impl Drop for InstallGuard {
    fn drop(&mut self) {
        APPLYING.store(false, Ordering::SeqCst);
        INSTALLING.store(false, Ordering::SeqCst);
    }
}

/// How the running copy was installed. This decides which release asset replaces it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
enum InstallKind {
    WindowsSetup,
    WindowsMsi,
    WindowsPortable,
    MacApp,
    AppImage,
    Deb,
    LinuxBinary,
    Unsupported,
}

impl InstallKind {
    fn matches_asset(self, name: &str) -> bool {
        let n = name.to_ascii_lowercase();
        match self {
            Self::WindowsSetup => n.ends_with("-setup.exe"),
            Self::WindowsMsi => n.ends_with(".msi"),
            Self::WindowsPortable => n == "tailremote-client.exe",
            Self::MacApp => n.ends_with(".dmg"),
            Self::AppImage => n.ends_with(".appimage"),
            Self::Deb => n.ends_with(".deb"),
            Self::LinuxBinary => n == "tailremote-client",
            Self::Unsupported => false,
        }
    }

    /// MSI and .deb are system-wide packages, so the OS always asks for administrator approval.
    /// Those are only started by an explicit click, never automatically at startup.
    fn can_install_unattended(self) -> bool {
        !matches!(self, Self::WindowsMsi | Self::Deb | Self::Unsupported)
    }
}

#[cfg(target_os = "windows")]
fn detect_install_kind() -> InstallKind {
    let Ok(exe) = std::env::current_exe() else {
        return InstallKind::Unsupported;
    };
    // The NSIS installer always leaves its uninstaller next to the executable.
    if exe.with_file_name("uninstall.exe").exists() {
        return InstallKind::WindowsSetup;
    }
    if exe
        .to_string_lossy()
        .to_ascii_lowercase()
        .contains("\\program files")
    {
        return InstallKind::WindowsMsi;
    }
    InstallKind::WindowsPortable
}

#[cfg(target_os = "macos")]
fn detect_install_kind() -> InstallKind {
    match current_app_bundle() {
        Some(_) => InstallKind::MacApp,
        None => InstallKind::Unsupported,
    }
}

#[cfg(target_os = "linux")]
fn detect_install_kind() -> InstallKind {
    if std::env::var_os("APPIMAGE").is_some() {
        return InstallKind::AppImage;
    }
    let Ok(exe) = std::env::current_exe() else {
        return InstallKind::Unsupported;
    };
    let owned_by_dpkg = std::process::Command::new("dpkg")
        .arg("-S")
        .arg(&exe)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if owned_by_dpkg {
        InstallKind::Deb
    } else {
        InstallKind::LinuxBinary
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
fn detect_install_kind() -> InstallKind {
    InstallKind::Unsupported
}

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
    /// True when this copy can be replaced without any prompt.
    pub auto_install: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallOutcome {
    /// `restarting` or `deferred`
    pub action: String,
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

/// Update files may only come from this project's own releases.
fn is_own_release_url(url: &str) -> bool {
    url.starts_with(&format!(
        "https://github.com/{}/releases/download/",
        update_repo()
    ))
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

/// GitHub stores asset names with spaces replaced by dots, while SHA256SUMS.txt lists the
/// original file names. Compare both in the same form.
fn normalize_asset_name(name: &str) -> String {
    name.trim().replace(' ', ".")
}

/// Finds the SHA-256 listed for `asset_name` in `sha256sum` output.
fn find_checksum(sums: &str, asset_name: &str) -> Option<String> {
    let wanted = normalize_asset_name(asset_name);
    sums.lines().find_map(|line| {
        let (hash, name) = line.trim().split_once(char::is_whitespace)?;
        let name = name.trim_start().trim_start_matches('*');
        let valid = hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit());
        (valid && normalize_asset_name(name) == wanted).then(|| hash.to_ascii_lowercase())
    })
}

fn sha256_file(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let mut file =
        std::fs::File::open(path).map_err(|e| format!("İndirilen dosya açılamadı: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("İndirilen dosya okunamadı: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

fn verify_checksum(path: &Path, sums: &str, asset_name: &str) -> Result<(), String> {
    let expected = find_checksum(sums, asset_name)
        .ok_or_else(|| format!("{CHECKSUM_ASSET} içinde {asset_name} bulunamadı."))?;
    if sha256_file(path)? != expected {
        return Err("SHA-256 doğrulaması başarısız; güncelleme uygulanmadı.".to_string());
    }
    Ok(())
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
            "$ProgressPreference='SilentlyContinue'; [Net.ServicePointManager]::SecurityProtocol=[Net.SecurityProtocolType]::Tls12; Invoke-WebRequest -Uri $env:TR_URL -OutFile $env:TR_DEST -Headers @{'User-Agent'='TailRemoteClient'} -TimeoutSec 900",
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
                "900",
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

struct LatestRelease {
    version: String,
    page_url: String,
    notes: Option<String>,
    assets: Vec<ReleaseAsset>,
}

impl LatestRelease {
    fn asset_for(&self, kind: InstallKind) -> Option<&ReleaseAsset> {
        self.assets.iter().find(|a| kind.matches_asset(&a.name))
    }
}

fn parse_release(raw_json: &str) -> Result<LatestRelease, String> {
    let val: serde_json::Value = serde_json::from_str(raw_json)
        .map_err(|e| format!("Sürüm yanıtı ayrıştırılamadı: {e}"))?;
    let text = |key: &str| val.get(key).and_then(|v| v.as_str()).map(str::trim);

    let tag = text("tag_name").ok_or_else(|| "GitHub sürüm etiketi bulunamadı.".to_string())?;
    let assets = val
        .get("assets")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let download_url = item.get("browser_download_url")?.as_str()?;
            is_own_release_url(download_url).then_some(())?;
            Some(ReleaseAsset {
                name: item.get("name")?.as_str()?.to_string(),
                download_url: download_url.to_string(),
                size: item.get("size").and_then(|v| v.as_u64()).unwrap_or(0),
            })
        })
        .collect();

    Ok(LatestRelease {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        page_url: text("html_url").unwrap_or("https://github.com").to_string(),
        notes: text("body").filter(|s| !s.is_empty()).map(str::to_string),
        assets,
    })
}

fn fetch_latest_release_sync() -> Result<LatestRelease, String> {
    let api_url = format!(
        "https://api.github.com/repos/{}/releases/latest",
        update_repo()
    );
    parse_release(&fetch_json_sync(&api_url)?)
}

/// Checks GitHub Releases (`releases/latest`) for a newer version of TailRemote Desktop Client.
#[tauri::command]
pub async fn check_for_update() -> Result<UpdateInfo, String> {
    let (release, kind) = tauri::async_runtime::spawn_blocking(|| {
        fetch_latest_release_sync().map(|r| (r, detect_install_kind()))
    })
    .await
    .map_err(|e| format!("Güncelleme görevi hatası: {e}"))??;

    let current_version = env!("CARGO_PKG_VERSION").to_string();
    let asset = release.asset_for(kind);

    Ok(UpdateInfo {
        update_available: is_newer_version(&release.version, &current_version),
        current_version,
        asset_name: asset.map(|a| a.name.clone()),
        asset_size: asset.map(|a| a.size),
        auto_install: asset.is_some() && kind.can_install_unattended() && !cfg!(debug_assertions),
        latest_version: release.version,
        release_url: release.page_url,
        release_notes: release.notes,
    })
}

/// Downloads the release asset for `kind` into a private directory and verifies its SHA-256.
fn download_verified_sync(dir: &Path, kind: InstallKind) -> Result<PathBuf, String> {
    let release = fetch_latest_release_sync()?;
    if !is_newer_version(&release.version, env!("CARGO_PKG_VERSION")) {
        return Err("Daha yeni bir sürüm bulunamadı.".to_string());
    }
    let asset = release
        .asset_for(kind)
        .ok_or_else(|| "Bu sistem için güncelleme paketi bulunamadı.".to_string())?;
    let sums_asset = release
        .assets
        .iter()
        .find(|a| a.name == CHECKSUM_ASSET)
        .ok_or_else(|| {
            format!("Sürümde {CHECKSUM_ASSET} yok; doğrulanamayan güncelleme uygulanmaz.")
        })?;

    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("Güncelleme klasörü oluşturulamadı: {e}"))?;

    let sums_path = dir.join(CHECKSUM_ASSET);
    download_file_sync(&sums_asset.download_url, &sums_path)?;
    let sums = std::fs::read_to_string(&sums_path)
        .map_err(|e| format!("{CHECKSUM_ASSET} okunamadı: {e}"))?;

    let path = dir.join(sanitize_asset_name(&asset.name)?);
    download_file_sync(&asset.download_url, &path)?;
    verify_downloaded_binary(&path, &asset.name)?;
    verify_checksum(&path, &sums, &asset.name)?;
    Ok(path)
}

/// Replaces `target` with `new_file` and runs `launch`. The old file is put back if either fails.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn replace_with_rollback(
    new_file: &Path,
    target: &Path,
    launch: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let mut backup = target.as_os_str().to_owned();
    backup.push(".bak");
    let backup = PathBuf::from(backup);
    if backup.is_dir() {
        let _ = std::fs::remove_dir_all(&backup);
    } else {
        let _ = std::fs::remove_file(&backup);
    }

    std::fs::rename(target, &backup).map_err(|e| format!("Eski sürüm yedeklenemedi: {e}"))?;
    let result = std::fs::rename(new_file, target)
        .map_err(|e| format!("Yeni sürüm yerine konamadı: {e}"))
        .and_then(|()| launch(target));

    let Err(err) = result else {
        return Ok(());
    };
    if target.is_dir() {
        let _ = std::fs::remove_dir_all(target);
    } else {
        let _ = std::fs::remove_file(target);
    }
    match std::fs::rename(&backup, target) {
        Ok(()) => Err(format!("{err} Eski sürüm geri yüklendi.")),
        Err(e) => Err(format!(
            "{err} Eski sürüm geri yüklenemedi ({e}); yedek: {}",
            backup.display()
        )),
    }
}

/// Starts the new version and reports an error if it dies right away.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn launch_and_watch(mut cmd: std::process::Command) -> Result<(), String> {
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Yeni sürüm başlatılamadı: {e}."))?;
    std::thread::sleep(std::time::Duration::from_millis(2500));
    match child.try_wait() {
        Ok(Some(status)) if !status.success() => {
            Err(format!("Yeni sürüm hemen kapandı ({status})."))
        }
        _ => Ok(()),
    }
}

/// Swaps a single-file executable (AppImage or plain binary) in place.
#[cfg(target_os = "linux")]
fn replace_linux_executable(package: &Path, target: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    // Stage next to the target so the final step is a rename on the same filesystem.
    let mut staged = target.as_os_str().to_owned();
    staged.push(".new");
    let staged = PathBuf::from(staged);
    let prepared = std::fs::copy(package, &staged)
        .and_then(|_| std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755)));
    if let Err(e) = prepared {
        let _ = std::fs::remove_file(&staged);
        return Err(format!("Yeni sürüm hazırlanamadı: {e}"));
    }

    let result = replace_with_rollback(&staged, target, |path| {
        let mut cmd = std::process::Command::new(path);
        for var in ["APPIMAGE", "APPDIR", "ARGV0", "OWD"] {
            cmd.env_remove(var);
        }
        launch_and_watch(cmd)
    });
    let _ = std::fs::remove_file(&staged);
    result
}

#[cfg(target_os = "linux")]
fn apply_update_sync(kind: InstallKind, package: &Path) -> Result<(), String> {
    // Read this first: after the swap Linux reports the running file as "(deleted)".
    let exe = std::env::current_exe().map_err(|e| format!("Uygulama yolu alınamadı: {e}"))?;
    match kind {
        InstallKind::AppImage => {
            let target = std::env::var_os("APPIMAGE")
                .map(PathBuf::from)
                .ok_or_else(|| "AppImage yolu bulunamadı.".to_string())?;
            replace_linux_executable(package, &target)
        }
        InstallKind::LinuxBinary => replace_linux_executable(package, &exe),
        InstallKind::Deb => {
            let mut cmd = std::process::Command::new("pkexec");
            if Path::new("/usr/bin/apt-get").exists() {
                cmd.args([
                    "/usr/bin/apt-get",
                    "-y",
                    "-o",
                    "DPkg::Lock::Timeout=60",
                    "install",
                ]);
            } else {
                cmd.args(["/usr/bin/dpkg", "-i"]);
            }
            let output = cmd
                .arg(package)
                .output()
                .map_err(|e| format!("pkexec çalıştırılamadı: {e}"))?;
            match output.status.code() {
                Some(0) => {}
                Some(126 | 127) => return Err("Yönetici onayı verilmedi.".to_string()),
                _ => {
                    return Err(format!(
                        "Paket kurulamadı: {}",
                        String::from_utf8_lossy(&output.stderr).trim()
                    ))
                }
            }
            launch_and_watch(std::process::Command::new(&exe))
        }
        _ => Err("Bu kurulum türü otomatik güncellenemiyor.".to_string()),
    }
}

#[cfg(target_os = "macos")]
fn current_app_bundle() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()?
        .ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app"))
        .map(Path::to_path_buf)
}

#[cfg(target_os = "macos")]
fn run_checked(cmd: &mut std::process::Command, what: &str) -> Result<(), String> {
    let output = cmd.output().map_err(|e| format!("{what}: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "{what}: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    ))
}

#[cfg(target_os = "macos")]
fn apply_update_sync(_kind: InstallKind, package: &Path) -> Result<(), String> {
    let bundle =
        current_app_bundle().ok_or_else(|| "Uygulama paketi bulunamadı.".to_string())?;
    let mount = package.with_file_name("mount");
    std::fs::create_dir_all(&mount).map_err(|e| format!("Bağlama klasörü açılamadı: {e}"))?;
    run_checked(
        std::process::Command::new("hdiutil")
            .args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"])
            .arg(&mount)
            .arg(package),
        "Disk görüntüsü açılamadı",
    )?;

    // Stage next to the current bundle so the final step is a rename on the same volume.
    let staged = bundle.with_extension("app.new");
    let _ = std::fs::remove_dir_all(&staged);
    let copied = std::fs::read_dir(&mount)
        .ok()
        .and_then(|entries| {
            entries
                .flatten()
                .map(|e| e.path())
                .find(|p| p.extension().is_some_and(|e| e == "app"))
        })
        .ok_or_else(|| "Disk görüntüsünde uygulama bulunamadı.".to_string())
        .and_then(|app| {
            run_checked(
                std::process::Command::new("ditto").arg(app).arg(&staged),
                "Yeni sürüm kopyalanamadı",
            )
        });
    let _ = std::process::Command::new("hdiutil")
        .args(["detach", "-force"])
        .arg(&mount)
        .output();

    let result = copied.and_then(|()| {
        replace_with_rollback(&staged, &bundle, |path| {
            let mut cmd = std::process::Command::new("open");
            cmd.arg("-n").arg(path);
            launch_and_watch(cmd)
        })
    });
    let _ = std::fs::remove_dir_all(&staged);
    result
}

#[cfg(target_os = "windows")]
fn apply_update_sync(kind: InstallKind, package: &Path) -> Result<(), String> {
    match kind {
        // /S: no window, /UPDATE: overwrite in place without uninstalling, /R: start again after.
        InstallKind::WindowsSetup => std::process::Command::new(package)
            .args(["/S", "/UPDATE", "/R"])
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Güncelleme başlatılamadı: {e}")),
        // Per-machine package: Windows shows its approval prompt and then only a progress bar.
        InstallKind::WindowsMsi => std::process::Command::new("msiexec")
            .arg("/i")
            .arg(package)
            .args(["/passive", "/norestart", "AUTOLAUNCHAPP=True"])
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("MSI güncellemesi başlatılamadı: {e}")),
        InstallKind::WindowsPortable => {
            let target =
                std::env::current_exe().map_err(|e| format!("Uygulama yolu alınamadı: {e}"))?;
            // The running .exe is locked until this process exits, so retry for a while.
            // `move` leaves the old file untouched when it fails; it is then started again.
            let script = package.with_file_name("apply-update.cmd");
            std::fs::write(
                &script,
                "@echo off\r\nset /a N=0\r\n:retry\r\nping 127.0.0.1 -n 2 >NUL\r\nmove /Y \"%TR_SRC%\" \"%TR_DST%\" >NUL 2>&1 && goto start\r\nset /a N+=1\r\nif %N% LSS 20 goto retry\r\n:start\r\nstart \"\" \"%TR_DST%\"\r\n",
            )
            .map_err(|e| format!("Güncelleme betiği yazılamadı: {e}"))?;
            std::process::Command::new("cmd")
                .arg("/C")
                .arg(&script)
                .env("TR_SRC", package)
                .env("TR_DST", &target)
                .creation_flags(0x08000000)
                .spawn()
                .map(|_| ())
                .map_err(|e| format!("Güncelleme betiği başlatılamadı: {e}"))
        }
        _ => Err("Bu kurulum türü otomatik güncellenemiyor.".to_string()),
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
fn apply_update_sync(_kind: InstallKind, _package: &Path) -> Result<(), String> {
    Err("Bu sistemde otomatik güncelleme desteklenmiyor.".to_string())
}

/// Downloads, verifies and applies the latest release, then restarts the app.
///
/// The frontend passes no URL or file name: both are resolved here from this project's release.
/// An open remote session is never interrupted; the update is reported as `deferred` instead.
#[tauri::command]
pub async fn install_update(app: AppHandle) -> Result<InstallOutcome, String> {
    let deferred = || InstallOutcome {
        action: "deferred".to_string(),
    };
    let Some(_guard) = InstallGuard::acquire() else {
        return Ok(deferred());
    };
    if crate::session::has_open_viewer(&app) {
        return Ok(deferred());
    }

    let dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| format!("Önbellek klasörü alınamadı: {e}"))?
        .join("update");

    let (kind, package) = tauri::async_runtime::spawn_blocking(move || {
        let kind = detect_install_kind();
        download_verified_sync(&dir, kind).map(|path| (kind, path))
    })
    .await
    .map_err(|e| format!("İndirme görevi hatası: {e}"))??;

    // A session may have been opened while the download was running.
    APPLYING.store(true, Ordering::SeqCst);
    if crate::session::has_open_viewer(&app) {
        return Ok(deferred());
    }

    tauri::async_runtime::spawn_blocking(move || apply_update_sync(kind, &package))
        .await
        .map_err(|e| format!("Güncelleme görevi hatası: {e}"))??;

    app.exit(0);
    Ok(InstallOutcome {
        action: "restarting".to_string(),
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

    #[test]
    fn only_accepts_this_projects_release_files() {
        assert!(is_own_release_url(
            "https://github.com/mesahin001/tailremote-client/releases/download/v0.3.0/a.exe"
        ));
        assert!(!is_own_release_url(
            "https://github.com/someone/else/releases/download/v9.0.0/a.exe"
        ));
    }

    #[test]
    fn picks_the_asset_matching_the_install_kind() {
        let base = "https://github.com/mesahin001/tailremote-client/releases/download/v0.3.0/";
        let names = [
            "SHA256SUMS.txt",
            "tailremote-client",
            "tailremote-client.exe",
            "TailRemote.Desktop.Client_0.3.0_amd64.AppImage",
            "TailRemote.Desktop.Client_0.3.0_amd64.deb",
            "TailRemote.Desktop.Client_0.3.0_universal.dmg",
            "TailRemote.Desktop.Client_0.3.0_x64-setup.exe",
            "TailRemote.Desktop.Client_0.3.0_x64_en-US.msi",
        ];
        let assets: Vec<_> = names
            .iter()
            .map(|n| serde_json::json!({"name": n, "size": 1, "browser_download_url": format!("{base}{n}")}))
            .collect();
        let json = serde_json::json!({"tag_name": "v0.3.0", "assets": assets}).to_string();
        let release = parse_release(&json).unwrap();
        assert_eq!(release.version, "0.3.0");
        for (kind, idx) in [
            (InstallKind::LinuxBinary, 1),
            (InstallKind::WindowsPortable, 2),
            (InstallKind::AppImage, 3),
            (InstallKind::Deb, 4),
            (InstallKind::MacApp, 5),
            (InstallKind::WindowsSetup, 6),
            (InstallKind::WindowsMsi, 7),
        ] {
            assert_eq!(release.asset_for(kind).unwrap().name, names[idx]);
        }
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tr-test-{tag}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn verifies_checksum_despite_github_renaming_spaces() {
        let dir = temp_dir("sum");
        let file = dir.join("pkg");
        std::fs::write(&file, b"abc").unwrap();
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let sums = format!("{}  other.deb\n{abc}  TailRemote Desktop Client_1_amd64.deb\n", "0".repeat(64));

        let name = "TailRemote.Desktop.Client_1_amd64.deb";
        assert!(verify_checksum(&file, &sums, name).is_ok());
        assert!(verify_checksum(&file, &sums, "missing.deb").is_err());
        std::fs::write(&file, b"tampered").unwrap();
        assert!(verify_checksum(&file, &sums, name).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn replaces_executable_and_rolls_back_when_new_version_fails() {
        let dir = temp_dir("swap");
        let target = dir.join("App.AppImage");
        let package = dir.join("download");
        let old = "#!/bin/sh\n# old\n";

        std::fs::write(&target, old).unwrap();
        std::fs::write(&package, "#!/bin/sh\nexit 3\n").unwrap();
        let err = replace_linux_executable(&package, &target).unwrap_err();
        assert!(err.contains("geri yüklendi"), "{err}");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), old);

        let new = "#!/bin/sh\nexit 0\n";
        std::fs::write(&package, new).unwrap();
        replace_linux_executable(&package, &target).unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), new);
        assert!(!dir.join("App.AppImage.new").exists());

        // The new file never reaches the target: the old one must still be back in place.
        assert!(replace_with_rollback(&dir.join("nope"), &target, |_| Ok(())).is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), new);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
