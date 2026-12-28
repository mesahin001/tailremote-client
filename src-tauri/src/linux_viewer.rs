//! Linux viewer: a dedicated Chrome/Chromium app window.
//!
//! The WebKitGTK packages of Ubuntu and Debian are built without WebRTC, so a TailRemote page can
//! never show video inside a Tauri window there. The browser is driven through
//! `--remote-debugging-pipe`: a private pipe, not a network port, so nothing else can connect to
//! it. When this app exits, the pipe closes and the browser window closes with it.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

use crate::{session, storage};

const BINDING: &str = "__tailremoteHost";
/// Shown until the remote page loads. It must not be `about:blank`: Chrome opens that as a normal
/// window, where Ctrl+W, Ctrl+T and Ctrl+N act on the browser instead of the remote screen.
const START_PAGE: &str = "data:text/html,<title>TailRemote</title><body bgcolor=black>";
const CALL_TIMEOUT: Duration = Duration::from_secs(15);

const BROWSERS: [&str; 8] = [
    "google-chrome-stable",
    "google-chrome",
    "chromium",
    "brave-browser",
    "microsoft-edge-stable",
    "vivaldi-stable",
    "google-chrome-beta",
    "chromium-browser",
];

enum Msg {
    Browser(Value),
    Focus,
    Closed,
}

/// Open viewer windows by label.
#[derive(Default)]
pub struct LinuxViewers(Mutex<HashMap<String, Sender<Msg>>>);

impl LinuxViewers {
    pub fn any_open(&self) -> bool {
        self.0.lock().is_ok_and(|map| !map.is_empty())
    }

    /// Brings an already open viewer to the front. Returns false when there is none.
    fn focus(&self, label: &str) -> bool {
        self.0
            .lock()
            .is_ok_and(|map| map.get(label).is_some_and(|tx| tx.send(Msg::Focus).is_ok()))
    }
}

fn find_browser() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    dirs.extend(["/usr/bin", "/usr/local/bin", "/snap/bin"].map(PathBuf::from));
    BROWSERS
        .iter()
        .find_map(|name| dirs.iter().map(|d| d.join(name)).find(|p| p.is_file()))
}

/// Each host gets its own profile, so its login is remembered and never mixed with another
/// host's: through the loopback bridge all of them share the address 127.0.0.1.
fn profile_dir(app: &AppHandle, browser: &Path, label: &str) -> Result<PathBuf, String> {
    // Ubuntu's chromium is a snap, which may not write to hidden folders in the home directory.
    let is_snap = browser.starts_with("/snap")
        || browser.ends_with("chromium-browser") && Path::new("/snap/bin/chromium").exists();
    let base = if is_snap {
        app.path()
            .home_dir()
            .map(|home| home.join("snap/chromium/common/tailremote"))
    } else {
        app.path().app_local_data_dir()
    }
    .map_err(|e| format!("Yerel veri klasörü alınamadı: {e}"))?;

    let dir = base.join("chrome-viewer").join(label);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Profil klasörü oluşturulamadı: {e}"))?;
    Ok(dir)
}

/// Removes entries that point into the mounted AppImage. Its bundled libraries would otherwise
/// be loaded by the system browser. `None` means the variable has nothing else in it.
fn without_appdir(value: &str, appdir: &str) -> Option<String> {
    let kept: Vec<&str> = value.split(':').filter(|p| !p.starts_with(appdir)).collect();
    (kept.iter().any(|p| !p.is_empty())).then(|| kept.join(":"))
}

fn spawn_browser(browser: &Path, profile: &Path, accepted_key: Option<&str>) -> std::io::Result<Child> {
    // The browser expects its pipe on descriptors 3 and 4.
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c")
        .arg("exec 3<&0 4>&1 </dev/null >/dev/null; exec \"$0\" \"$@\"")
        .arg(browser)
        .arg("--remote-debugging-pipe")
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg(format!("--app={START_PAGE}"))
        .args([
            "--no-first-run",
            "--no-default-browser-check",
            "--autoplay-policy=no-user-gesture-required",
            "--window-size=1280,800",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // Chrome shows a closable notice about this flag, so it is only used when needed.
    if let Some(key) = accepted_key {
        cmd.arg(format!("--ignore-certificate-errors-spki-list={key}"));
    }

    if let Some(appdir) = std::env::var("APPDIR").ok().filter(|d| !d.is_empty()) {
        for (key, value) in std::env::vars().filter(|(_, v)| v.contains(&appdir)) {
            match without_appdir(&value, &appdir) {
                Some(rest) => cmd.env(key, rest),
                None => cmd.env_remove(key),
            };
        }
        // Forced to X11 by the AppImage launcher.
        cmd.env_remove("GDK_BACKEND");
    }
    cmd.spawn()
}

/// Minimal DevTools protocol client.
struct Browser {
    stdin: ChildStdin,
    rx: Receiver<Msg>,
    /// Messages that arrived while waiting for a reply.
    pending: Vec<Msg>,
    next_id: u64,
    session_id: Option<String>,
}

impl Browser {
    fn send(&mut self, method: &str, params: Value) -> Result<u64, String> {
        self.next_id += 1;
        let mut msg = json!({ "id": self.next_id, "method": method, "params": params });
        // Browser.* and Target.* address the browser itself, everything else the page.
        if !method.starts_with("Browser.") && !method.starts_with("Target.") {
            if let Some(id) = &self.session_id {
                msg["sessionId"] = json!(id);
            }
        }
        let mut bytes = msg.to_string().into_bytes();
        bytes.push(0);
        self.stdin
            .write_all(&bytes)
            .and_then(|()| self.stdin.flush())
            .map_err(|e| format!("Tarayıcıya ulaşılamadı: {e}"))?;
        Ok(self.next_id)
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.send(method, params)?;
        let deadline = Instant::now() + CALL_TIMEOUT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left) {
                Ok(Msg::Browser(mut val)) if val["id"] == id => {
                    if let Some(err) = val.get("error") {
                        return Err(format!("{method}: {}", err["message"]));
                    }
                    return Ok(val["result"].take());
                }
                Ok(Msg::Closed) | Err(RecvTimeoutError::Disconnected) => {
                    return Err("Tarayıcı penceresi beklenmedik şekilde kapandı.".to_string())
                }
                Ok(other) => self.pending.push(other),
                Err(RecvTimeoutError::Timeout) => {
                    return Err(format!("Tarayıcı yanıt vermedi ({method})."))
                }
            }
        }
    }

    fn page_target(&mut self) -> Result<String, String> {
        let deadline = Instant::now() + CALL_TIMEOUT;
        loop {
            let targets = self.call("Target.getTargets", json!({}))?;
            let page = targets["targetInfos"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|t| t["type"] == "page")
                .and_then(|t| t["targetId"].as_str());
            if let Some(id) = page {
                return Ok(id.to_string());
            }
            if Instant::now() >= deadline {
                return Err("Tarayıcı penceresi açılmadı.".to_string());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn window(&mut self, target: &str) -> Result<(Value, bool), String> {
        let win = self.call("Browser.getWindowForTarget", json!({ "targetId": target }))?;
        let fullscreen = win["bounds"]["windowState"] == "fullscreen";
        Ok((win["windowId"].clone(), fullscreen))
    }

    fn set_fullscreen(&mut self, target: &str, on: bool) -> Result<(), String> {
        let (window_id, current) = self.window(target)?;
        if current != on {
            let state = if on { "fullscreen" } else { "normal" };
            self.call(
                "Browser.setWindowBounds",
                json!({ "windowId": window_id, "bounds": { "windowState": state } }),
            )?;
        }
        Ok(())
    }

    /// Prepares the blank window and loads the remote page. Returns the page's target id.
    fn open_page(&mut self, req: &ViewerRequest) -> Result<String, String> {
        let target = self.page_target()?;
        let attached = self.call(
            "Target.attachToTarget",
            json!({ "targetId": target, "flatten": true }),
        )?;
        self.session_id = attached["sessionId"].as_str().map(str::to_string);

        self.call("Page.enable", json!({}))?;
        self.call("Runtime.enable", json!({}))?;
        // Grants clipboard access and rejects everything else, including camera and microphone.
        self.call(
            "Browser.grantPermissions",
            json!({
                "origin": req.url.origin().ascii_serialization(),
                "permissions": ["clipboardReadWrite", "clipboardSanitizedWrite"],
            }),
        )?;
        self.call("Runtime.addBinding", json!({ "name": BINDING }))?;
        self.call(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({ "source": req.init_script }),
        )?;
        // Also on the start page, which stays visible when the host accepts the connection but
        // never answers. Its "close" button is the obvious way out then.
        self.call("Runtime.evaluate", json!({ "expression": req.init_script }))?;
        self.send("Page.navigate", json!({ "url": req.url.as_str() }))?;
        Ok(target)
    }

    /// Handles menu actions until the window is closed.
    fn run(&mut self, app: &AppHandle, target: &str, url: &str) {
        loop {
            let msg = if self.pending.is_empty() {
                match self.rx.recv() {
                    Ok(msg) => msg,
                    Err(_) => return,
                }
            } else {
                self.pending.remove(0)
            };
            let result = match msg {
                Msg::Closed => return,
                Msg::Focus => self.send("Page.bringToFront", json!({})).map(|_| ()),
                Msg::Browser(val) if val["method"] == "Target.detachedFromTarget" => {
                    let _ = self.send("Browser.close", json!({}));
                    return;
                }
                Msg::Browser(val) if val["method"] == "Runtime.bindingCalled" => {
                    self.handle_menu(app, target, url, &val["params"])
                }
                Msg::Browser(_) => Ok(()),
            };
            if let Err(err) = result {
                eprintln!("Linux izleme penceresi: {err}");
            }
        }
    }

    fn handle_menu(
        &mut self,
        app: &AppHandle,
        target: &str,
        url: &str,
        params: &Value,
    ) -> Result<(), String> {
        if params["name"] != BINDING {
            return Ok(());
        }
        let raw = params["payload"].as_str().unwrap_or_default();
        let msg: Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
        match (msg["op"].as_str(), msg["payload"]["action"].as_str()) {
            (Some("act"), Some("toggle-fullscreen")) => {
                let (_, current) = self.window(target)?;
                self.set_fullscreen(target, !current)
            }
            (Some("act"), Some("enter-fullscreen")) => self.set_fullscreen(target, true),
            (Some("act"), Some("retry")) => {
                self.send("Page.navigate", json!({ "url": url })).map(|_| ())
            }
            (Some("act"), Some("disconnect")) => {
                self.send("Browser.close", json!({})).map(|_| ())
            }
            (Some("menu-pos"), _) => {
                let position = serde_json::from_value(msg["payload"].clone())
                    .map_err(|e| format!("Geçersiz menü konumu: {e}"))?;
                storage::save_menu_position(app, position)
            }
            _ => Ok(()),
        }
    }
}

/// Forwards NUL-separated DevTools messages until the browser closes the pipe.
fn read_messages(out: impl std::io::Read, tx: &Sender<Msg>) {
    let mut reader = BufReader::new(out);
    let mut buf = Vec::new();
    while reader.read_until(0, &mut buf).is_ok_and(|n| n > 0) {
        if buf.last() == Some(&0) {
            buf.pop();
        }
        if let Ok(val) = serde_json::from_slice(&buf) {
            if tx.send(Msg::Browser(val)).is_err() {
                break;
            }
        }
        buf.clear();
    }
    let _ = tx.send(Msg::Closed);
}

/// Lets the browser save its profile, then makes sure it is gone.
fn wait_for_exit(child: &mut Child) {
    for _ in 0..50 {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
}

pub struct ViewerRequest {
    pub label: String,
    pub url: url::Url,
    pub init_script: String,
    /// Key of the host's certificate, already checked by `certs`.
    pub accepted_key: Option<String>,
}

/// Focuses the viewer for `label` if it is already open.
pub fn focus_existing(app: &AppHandle, label: &str) -> bool {
    app.state::<LinuxViewers>().focus(label)
}

/// Opens the viewer and returns once the remote page is loading.
pub async fn open(app: AppHandle, req: ViewerRequest) -> Result<(), String> {
    let browser = find_browser().ok_or_else(|| {
        "Linux'ta uzak ekran için Google Chrome veya Chromium gerekli. Kurup yeniden deneyin."
            .to_string()
    })?;
    let profile = profile_dir(&app, &browser, &req.label)?;
    let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();

    std::thread::spawn(move || {
        let label = req.label.clone();
        let result = run_viewer(&app, &browser, &profile, req, ready_tx);
        if let Err(err) = result {
            eprintln!("Linux izleme penceresi: {err}");
        }
        let viewers = app.state::<LinuxViewers>();
        if let Ok(mut map) = viewers.0.lock() {
            map.remove(&label);
        }
        session::stop_loopback_proxy(&app, &label);
        if !viewers.any_open() {
            session::focus_launcher_window(&app);
        }
    });

    ready_rx
        .await
        .unwrap_or_else(|_| Err("Uzak masaüstü penceresi açılamadı.".to_string()))
}

fn run_viewer(
    app: &AppHandle,
    browser: &Path,
    profile: &Path,
    req: ViewerRequest,
    ready: tokio::sync::oneshot::Sender<Result<(), String>>,
) -> Result<(), String> {
    let (tx, rx) = channel();
    let started = spawn_browser(browser, profile, req.accepted_key.as_deref())
        .map_err(|e| format!("Tarayıcı başlatılamadı ({}): {e}", browser.display()))
        .and_then(|mut child| match (child.stdin.take(), child.stdout.take()) {
            (Some(stdin), Some(stdout)) => Ok((child, stdin, stdout)),
            _ => Err("Tarayıcı bağlantısı kurulamadı.".to_string()),
        });
    let (mut child, stdin, stdout) = match started {
        Ok(parts) => parts,
        Err(err) => {
            let _ = ready.send(Err(err.clone()));
            return Err(err);
        }
    };

    if let Ok(mut map) = app.state::<LinuxViewers>().0.lock() {
        map.insert(req.label.clone(), tx.clone());
    }
    std::thread::spawn(move || read_messages(stdout, &tx));

    let mut client = Browser {
        stdin,
        rx,
        pending: Vec::new(),
        next_id: 0,
        session_id: None,
    };
    let opened = client.open_page(&req);
    let _ = ready.send(opened.as_ref().map(|_| ()).map_err(Clone::clone));
    match &opened {
        Ok(target) => client.run(app, target, req.url.as_str()),
        Err(_) => {
            let _ = client.send("Browser.close", json!({}));
        }
    }
    wait_for_exit(&mut child);
    opened.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_only_appimage_paths_from_the_environment() {
        let dir = "/tmp/.mount_Tail";
        assert_eq!(
            without_appdir("/tmp/.mount_Tail/usr/share:/usr/share", dir).as_deref(),
            Some("/usr/share")
        );
        assert_eq!(without_appdir("/tmp/.mount_Tail/usr/lib:", dir), None);
    }

    #[test]
    fn splits_messages_at_nul_and_reports_the_end() {
        let (tx, rx) = channel();
        read_messages(&b"{\"id\":1}\0{\"id\":2}\0"[..], &tx);
        for id in [1, 2] {
            assert!(matches!(rx.recv().unwrap(), Msg::Browser(v) if v["id"] == id));
        }
        assert!(matches!(rx.recv().unwrap(), Msg::Closed));
    }
}
