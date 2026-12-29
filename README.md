# TailRemote Desktop Client

> **Disclaimer:** This is an unofficial, independent open-source desktop launcher for [TailRemote](https://github.com/LewisOrton/tailremote) hosts. It is not affiliated with or endorsed by TailRemote or Lewis Orton, and does not bundle or redistribute TailRemote server code.

**TailRemote Desktop Client** is a lightweight, high-performance native desktop launcher and viewer built with **Tauri v2** (Rust backend + clean TypeScript/CSS frontend) for connecting to TailRemote hosts without browser tabs, address bars, or fullscreen limitations.

Video and audio streaming run through TailRemote's native WebRTC / HEVC web interface using **WebView2 (Windows)**, **WKWebView (macOS)**, and a dedicated **Chrome/Chromium window (Linux)**.

## Screenshots

![Launcher with saved hosts and a new host found on the network](docs/screenshots/launcher.png)

![Remote session with the session menu open](docs/screenshots/session-menu.png)

<img src="docs/screenshots/host-settings.png" alt="Host settings form" width="720">

*Names and addresses are examples, and the remote desktop shown in the session is an illustration.*

---

## Features

- **Host Manager (Launcher):**
  - Clean, dark-mode UI with instant startup and small binary footprint.
  - Add, edit, and delete hosts stored locally in `hosts.json` inside the OS Tauri app data directory.
  - Full URL & token/path support — paste full TailRemote links like `http://192.168.1.50:7444/display/DISPLAY1` or `http://192.168.1.50:7444/t/<TOKEN>` directly into the Host field and protocol, host, port, and path are parsed automatically.
  - **Automatic Host Discovery:** Scans the local network via mDNS (`_tailremote._tcp`), LAN subnet probing (`7444`/`7443`), and active Tailscale peers (`tailscale status --json`) at startup and every two minutes while the launcher is visible. Each machine is listed once, even if it answers on several addresses or ports, and hosts you already saved are left out.
  - **Silent Auto-Updater:** Checks GitHub Releases on startup and every six hours, then installs a new version in place and restarts, without an uninstall step. An open remote session is never interrupted.
    - Windows setup and portable `.exe`, AppImage, plain Linux binary, and macOS `.app` update without any prompt. `.msi` and `.deb` are system-wide packages, so they update from the **Update Now** button and the OS asks for administrator approval.
    - Every download must match `SHA256SUMS.txt` from the same release, otherwise it is not installed.
    - On AppImage, plain Linux binary, and macOS, the previous version is restored if the new one cannot be put in place or fails right after starting.
  - Async Rust TCP reachability & latency (`ms`) check (`check_host_online`), plus pre-flight check before launching fullscreen.
  - **Wake-on-LAN (WoL):** Send a UDP broadcast Magic Packet (`255.255.255.255:9`) when a MAC address is configured.
  - Built-in **EN / TR** language switcher.
- **Native Remote Viewer Window:**
  - Opens a dedicated, address-bar-free window titled `TailRemote - <Host Name>`.
  - **Windows WebView2:** Uses an isolated `viewer-profile` data directory with `--autoplay-policy=no-user-gesture-required`, `--enable-features=PlatformHEVCDecoderSupport`, and disabled browser accelerator keys (`F5`, `F12`, `Ctrl+F`, etc.) so keys aren't hijacked during gaming/remote sessions.
  - **Linux Chrome/Chromium:** The WebKitGTK packages of Ubuntu and Debian are built without WebRTC, so the remote screen opens in an address-bar-free window of the installed Chrome, Chromium, Brave, Edge, or Vivaldi. Each host has its own browser profile, separate from your normal one, so its login is remembered. Closing the launcher during a session only hides it.
  - **Cross-Platform `http://` Loopback Bridge:** For plain `http://` LAN hosts (where browsers restrict APIs such as `navigator.clipboard` to Secure Contexts), the client automatically exposes a local `127.0.0.1` loopback bridge so signaling and clipboard APIs work seamlessly while WebRTC media flows peer-to-peer over LAN UDP.
  - **Direct OS Clipboard & File Sharing:** Automatically bridges `navigator.clipboard` (both plain text and PNG images) directly to the host OS clipboard in Rust (no browser permission prompts or modal drawers), supports native drag-and-drop onto TailRemote's 3-zone drop overlay, includes a HUD **Share File** picker for fullscreen sessions, and saves remote downloads directly to your Downloads folder (`on_download`) with toast feedback.
  - **Pasting into the remote computer:** Text copied here is sent when you press the paste shortcut or right-click on the remote screen, so **Paste** in a right-click menu works too. On a Mac host, `Ctrl+V` from Windows or Linux is sent as `Cmd+V`. For all other shortcuts, use TailRemote's own **Swap Ctrl / Cmd** setting.
  - **Optional Local Cursor Visibility:** Per-host **Always show local OS mouse cursor** setting (plus a live **Cursor: On/Off** HUD toggle) keeps the native OS pointer visible when the remote stream hides the local cursor.
  - **Clipboard On/Off:** Turn clipboard sharing off from the session menu (**Clipboard: On/Off**), for example before copying a password, or per host with the **Share clipboard** setting. While it is off, `Ctrl+V` pastes what the remote computer itself has copied, and text copied there does not reach your clipboard. It does not take back anything that was already shared.
  - **Permissions (Windows & macOS):** Automatically grants `Autoplay`, `PointerLock`, `ClipboardRead`, `AutomaticDownloads`, `FileSystemAccess`, `DisplayCapture`, `MediaKeySystemAccess`, `WindowManagement`, and `Notifications`. `Camera` and `Microphone` are always denied. On Linux only clipboard access is granted and everything else is denied.
- **Game-Friendly Controls:**
  - `ESC` and `F11` pass straight through to the remote desktop / game.
  - `Ctrl+Shift+F`: Toggle fullscreen.
  - `Ctrl+Shift+D`: Disconnect and return to the launcher.
  - **Movable session menu** (`Share File`, `Clipboard`, `Cursor`, `Fullscreen`, `Disconnect`): a small grip on the window edge appears when the mouse comes near. Click it to open the menu, or drag it to any edge; the position is remembered. It stays clear of TailRemote's own top-center toolbar.
  - `Ctrl+Shift+M`: Show or hide the session menu.
  - **Never stuck on a black screen:** The window goes fullscreen only once the picture arrives. Until then it keeps its normal close button, and a card with **Close connection** is shown; after 20 seconds without a picture it also offers **Try again**.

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
To run: **Google Chrome** or **Chromium** (or Brave, Edge, Vivaldi) for the remote screen.

To build:
```bash
sudo apt update
sudo apt install -y \
  libwebkit2gtk-4.1-dev \
  libgtk-3-dev \
  libssl-dev \
  build-essential \
  curl \
  wget \
  file \
  libxdo-dev \
  libssl-dev \
  libayatana-appindicator3-dev \
  librsvg2-dev \
  patchelf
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
- `src-tauri/target/release/bundle/nsis/TailRemote Desktop Client_0.3.5_x64-setup.exe`
- `src-tauri/target/release/bundle/msi/TailRemote Desktop Client_0.3.5_x64_en-US.msi`

### macOS (`.dmg` & `.app`)
```bash
npm install
rustup target add aarch64-apple-darwin x86_64-apple-darwin
npm run tauri build -- --target universal-apple-darwin
```
Outputs:
- `src-tauri/target/universal-apple-darwin/release/bundle/dmg/TailRemote Desktop Client_0.3.5_universal.dmg`

### Linux (`.AppImage` & `.deb`)
```bash
npm install
npm run tauri build
```
Outputs:
- `src-tauri/target/release/tailremote-client`
- `src-tauri/target/release/bundle/appimage/TailRemote Desktop Client_0.3.5_amd64.AppImage`
- `src-tauri/target/release/bundle/deb/TailRemote Desktop Client_0.3.5_amd64.deb`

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

## HTTPS Certificates

Tailscale HTTPS (`tailscale serve`) uses a publicly trusted certificate and needs no setup.

On Windows and Linux, a certificate the system does not trust (self-signed, or from your own proxy) is remembered on the first connection. If the host later presents a different one, the app warns you and connects only after you approve it. A host that once had a trusted certificate triggers the same warning if it switches to an untrusted one. The remembered keys are in `host-keys.json` in the app data directory.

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
        ├── certs.rs    # Remembers and checks certificates of https hosts (Windows/Linux)
        ├── clipboard.rs # Cross-platform native OS clipboard buffer (Windows/macOS)
        ├── discovery.rs # mDNS (_tailremote._tcp), LAN probe, and Tailscale host discovery
        ├── lib.rs       # Tauri builder, plugins, and command registration
        ├── linux_viewer.rs # Linux viewer: Chrome/Chromium window driven over a private pipe
        ├── main.rs      # Desktop entrypoint
        ├── models.rs    # HostConfig (with URL/path parsing) & HostStatus
        ├── network.rs   # Async TCP check and Wake-on-LAN Magic Packet
        ├── session.rs   # Viewer window, WebView2/WKWebView setup, clipboard RPC & shortcuts
        ├── storage.rs   # Persistent app_data_dir/hosts.json storage
        └── updater.rs   # GitHub Releases update checker and self-update installer
```
