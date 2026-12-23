# TailRemote Desktop Client

> **Disclaimer:** This is an unofficial, independent open-source desktop launcher for [TailRemote](https://github.com/LewisOrton/tailremote) hosts. It is not affiliated with or endorsed by TailRemote or Lewis Orton, and does not bundle or redistribute TailRemote server code.

**TailRemote Desktop Client** is a lightweight, high-performance native desktop launcher and viewer built with **Tauri v2** (Rust backend + clean TypeScript/CSS frontend) for connecting to TailRemote hosts without browser tabs, address bars, or fullscreen limitations.

Video and audio streaming run through TailRemote's native WebRTC / HEVC web interface using **WebView2 (Windows)**, **WKWebView (macOS)**, and **WebKitGTK (Linux)** hardware acceleration.

---

## Features

- **Host Manager (Launcher):**
  - Clean, dark-mode UI with instant startup and small binary footprint.
  - Add, edit, and delete hosts stored locally in `hosts.json` inside the OS Tauri app data directory.
  - Full URL & token/path support — paste full TailRemote links like `http://192.168.1.50:7444/display/DISPLAY1` or `http://192.168.1.50:7444/t/<TOKEN>` directly into the Host field and protocol, host, port, and path are parsed automatically.
  - **Automatic Host Discovery:** Scans the local network via mDNS (`_tailremote._tcp`), LAN subnet probing (`7444`/`7443`), and active Tailscale peers (`tailscale status --json`) so running TailRemote hosts appear automatically on the launcher for one-click connect or save.
  - **Built-in Auto-Updater:** Checks GitHub Releases (`releases/latest`) automatically on startup (plus a manual **Check Updates** button) and downloads/applies the matching platform package (`.exe` / `-setup.exe` / `.msi` on Windows, self-replacing `.AppImage` or `.deb` on Linux, `.dmg` on macOS).
  - Async Rust TCP reachability & latency (`ms`) check (`check_host_online`), plus pre-flight check before launching fullscreen.
  - **Wake-on-LAN (WoL):** Send a UDP broadcast Magic Packet (`255.255.255.255:9`) when a MAC address is configured.
  - Built-in **EN / TR** language switcher.
- **Native Remote Viewer Window:**
  - Opens a dedicated, address-bar-free window titled `TailRemote - <Host Name>`.
  - **Windows WebView2:** Uses an isolated `viewer-profile` data directory with `--ignore-certificate-errors`, `--autoplay-policy=no-user-gesture-required`, `--enable-features=PlatformHEVCDecoderSupport`, and disabled browser accelerator keys (`F5`, `F12`, `Ctrl+F`, etc.) so keys aren't hijacked during gaming/remote sessions.
  - **Linux WebKitGTK:** Enables WebRTC (`enable-webrtc`), media streams, hardware acceleration, and self-signed TLS tolerance, and exits fullscreen cleanly with a recovery screen on load errors.
  - **Cross-Platform `http://` Loopback Bridge:** For plain `http://` LAN hosts (where WebKitGTK, WebView2, and WKWebView restrict `RTCPeerConnection` and `navigator.clipboard` to Secure Contexts), the client automatically exposes a local `127.0.0.1` loopback bridge so signaling and clipboard APIs work seamlessly while WebRTC media flows peer-to-peer over LAN UDP.
  - **Direct OS Clipboard & File Sharing:** Automatically bridges `navigator.clipboard` (both plain text and PNG images) directly to the host OS clipboard in Rust (no browser permission prompts or modal drawers), supports native drag-and-drop onto TailRemote's 3-zone drop overlay, includes a HUD **Share File** picker for fullscreen sessions, and saves remote downloads directly to your Downloads folder (`on_download`) with toast feedback.
  - **Optional Local Cursor Visibility:** Per-host **Always show local OS mouse cursor** setting (plus a live **Cursor: On/Off** HUD toggle) keeps the native OS pointer visible when the remote stream hides the local cursor.
  - **Permissions:** Automatically grants `Autoplay`, `PointerLock`, `ClipboardRead`, `AutomaticDownloads`, `FileSystemAccess`, `Camera`, `Microphone`, `DisplayCapture`, `MediaKeySystemAccess`, `WindowManagement`, and `Notifications`.
- **Game-Friendly Controls:**
  - `ESC` and `F11` pass straight through to the remote desktop / game.
  - `Ctrl+Shift+F`: Toggle fullscreen.
  - `Ctrl+Shift+D`: Disconnect and return to the launcher.
  - Moving the mouse to the **top-right corner** reveals a non-intrusive floating pill (`Share File`, `Cursor`, `Fullscreen`, `Disconnect`, positioned away from TailRemote's top-center grab handle).

---

## Prerequisites

### Common
- **Node.js** `>= 20` and **npm**
- **Rust** (`rustup` stable `>= 1.77`)

### Platform Dependencies

#### Windows
- **Microsoft Edge WebView2 Runtime** (pre-installed on Windows 10/11)
- **Visual Studio Build Tools** ("Desktop development with C++" workload)
- *(Optional for HEVC/H.265)* **HEVC Video Extensions** from the Microsoft Store

#### macOS
- **Xcode Command Line Tools**:
  ```bash
  xcode-select --install
  ```

#### Linux (Ubuntu / Debian)
Build dependencies and WebKitGTK GStreamer WebRTC/codec plugins:
```bash
sudo apt update
sudo apt install -y \
  libwebkit2gtk-4.1-dev \
  libgtk-3-dev \
  build-essential \
  curl \
  wget \
  file \
  libxdo-dev \
  libssl-dev \
  libayatana-appindicator3-dev \
  librsvg2-dev \
  patchelf \
  gstreamer1.0-plugins-bad \
  gstreamer1.0-nice \
  gstreamer1.0-libav
```

---

## Development

```bash
npm install
npm run tauri dev
```

---

## Building From Source

### Windows (`.exe` NSIS & `.msi`)
```bash
npm install
npm run tauri build
```
Outputs:
- `src-tauri/target/release/tailremote-client.exe`
- `src-tauri/target/release/bundle/nsis/TailRemote Desktop Client_0.2.2_x64-setup.exe`
- `src-tauri/target/release/bundle/msi/TailRemote Desktop Client_0.2.2_x64_en-US.msi`

### macOS (`.dmg` & `.app`)
```bash
npm install
rustup target add aarch64-apple-darwin x86_64-apple-darwin
npm run tauri build -- --target universal-apple-darwin
```
Outputs:
- `src-tauri/target/universal-apple-darwin/release/bundle/dmg/TailRemote Desktop Client_0.2.2_universal.dmg`

### Linux (`.AppImage` & `.deb`)
```bash
npm install
npm run tauri build
```
Outputs:
- `src-tauri/target/release/tailremote-client`
- `src-tauri/target/release/bundle/appimage/TailRemote Desktop Client_0.2.2_amd64.AppImage`
- `src-tauri/target/release/bundle/deb/TailRemote Desktop Client_0.2.2_amd64.deb`

---

## Automated Multi-Platform Builds (GitHub Actions)

The included [build.yml](.github/workflows/build.yml) workflow runs on pushes to `main` / `master`, manual `workflow_dispatch`, and `v*` tags to build all targets in parallel:
- **Windows (`windows-latest`):** `tailremote-client.exe`, NSIS `*-setup.exe`, `.msi`
- **macOS (`macos-latest`):** Universal `.dmg` (Apple Silicon + Intel)
- **Linux (`ubuntu-22.04`):** `tailremote-desktop-linux-deb` (`.deb`, ~1.6 MB) and `tailremote-desktop-linux-appimage` (`.AppImage`, ~79 MB because it bundles WebKitGTK/GTK for universal distro portability)

Build outputs are downloadable from the GitHub **Actions → Artifacts** tab (for signed-in GitHub users), and pushing a `v*` tag (e.g. `git tag v0.2.0 && git push origin v0.2.0`) automatically publishes a **public GitHub Release** with Windows, macOS, and Linux installers plus `SHA256SUMS.txt` attached for everyone.

### Optional Code Signing & Notarization Secrets
To eliminate OS Gatekeeper / SmartScreen warnings for all end users, configure these repository secrets in GitHub:
- **macOS (Apple Developer ID + Notarization):** `APPLE_CERTIFICATE` (base64 `.p12`), `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`, `APPLE_ID`, `APPLE_PASSWORD` (app-specific password), and `APPLE_TEAM_ID`.
- **Windows (Authenticode PFX):** `WINDOWS_CERT_PFX` (base64 `.pfx`) and `WINDOWS_CERT_PASSWORD`.

---

## Installing Unsigned Builds (macOS Gatekeeper & Windows SmartScreen)

### macOS
If a release was built without an Apple Developer ID certificate, macOS Gatekeeper blocks downloaded apps by default:
1. Drag `TailRemote Desktop Client.app` into **Applications**.
2. Try opening it once and click **Done** when blocked.
3. Open **System Settings → Privacy & Security → Security** and click **Open Anyway** — or remove the quarantine attribute in Terminal:
   ```bash
   xattr -cr "/Applications/TailRemote Desktop Client.app"
   ```

### Windows
If a release was built without a code signing certificate, Windows SmartScreen may show *"Windows protected your PC"*:
- Click **More info → Run anyway** (you can verify the installer hash against `SHA256SUMS.txt` from the Release page).

---

## Self-Signed TLS Notes (macOS & Linux)

On Windows, WebView2 automatically accepts self-signed certificates inside the isolated `viewer-profile` session (`--ignore-certificate-errors`).

On macOS (`WKWebView`), if you use self-signed HTTPS instead of Tailscale HTTPS (`tailscale cert`) or Direct Network HTTP:
- Import the host certificate into **Keychain Access → System** and set it to **Always Trust**.

---

## Project Structure

```text
tailremote-client/
├── .github/workflows/
│   └── build.yml       # Windows, macOS, Linux CI build workflow
├── index.html
├── package.json
├── tsconfig.json
├── vite.config.ts
├── src/
│   ├── api.ts          # Tauri invoke wrappers
│   ├── main.ts         # Launcher UI, EN/TR i18n, URL parser, state management
│   ├── styles.css      # Dark mode styles
│   └── types.ts        # TypeScript types
└── src-tauri/
    ├── Cargo.toml
    ├── tauri.conf.json
    ├── capabilities/
    │   └── default.json
    └── src/
        ├── clipboard.rs # Cross-platform native OS clipboard buffer (Linux/Windows/macOS)
        ├── discovery.rs # mDNS (_tailremote._tcp), LAN probe, and Tailscale host discovery
        ├── lib.rs       # Tauri builder, plugins, and command registration
        ├── main.rs      # Desktop entrypoint
        ├── models.rs    # HostConfig (with URL/path parsing) & HostStatus
        ├── network.rs   # Async TCP check and Wake-on-LAN Magic Packet
        ├── session.rs   # Viewer window, WebView2/WebKitGTK setup, clipboard RPC & shortcuts
        ├── storage.rs   # Persistent app_data_dir/hosts.json storage
        └── updater.rs   # GitHub Releases update checker and self-update installer
```
