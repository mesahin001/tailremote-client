# TailRemote Desktop Client

**TailRemote Desktop Client**, [TailRemote](https://github.com/LewisOrton/tailremote) host'larına tarayıcı sekmeleri, adres çubuğu ve tam ekran kısıtları olmadan native bir uzak masaüstü uygulaması (Moonlight / NoMachine benzeri) olarak bağlanmak için **Tauri v2** (Rust + sade TypeScript/CSS) ile geliştirilmiş hafif ve yüksek performanslı bir masaüstü istemcisidir.

Görüntü ve ses aktarımı, TailRemote'un kendi WebRTC / HEVC web arayüzü üzerinden **WebView2 (Windows)**, **WKWebView (macOS)** ve **WebKitGTK (Linux)** donanım hızlandırmasıyla çalışır.

---

## Özellikler

- **Cihaz Yöneticisi (Launcher):**
  - Modern, düşük gecikmeli ve karanlık tema (Dark Mode) arayüz.
  - Cihaz ekleme, düzenleme ve silme (`hosts.json` dosyası Tauri `app_data_dir` dizininde kalıcı olarak saklanır).
  - Asenkron Rust TCP bağlantısı ile anlık **Çevrimiçi / Çevrimdışı** ve gecikme (`ms`) kontrolü.
  - Opsiyonel MAC adresi ile **Wake-on-LAN (WoL)** Magic Packet gönderimi (UDP broadcast port `9`).
- **Native Viewer Penceresi:**
  - Adres çubuğu ve sekme olmadan doğrudan `https://<host>:<port>` adresini açar; pencere başlığında `TailRemote - <Cihaz Adı>` yazar.
  - **Self-Signed TLS (Windows WebView2):** İzole `viewer-profile` veri dizini ve `--ignore-certificate-errors` ile LAN/Tailscale/WireGuard self-signed HTTPS ve `wss://` bağlantılarını ek onay ekranı olmadan açar.
  - **Medya & Kontrol İzinleri:** `Autoplay`, `PointerLock`, `ClipboardRead`, `Camera`, `Microphone`, `DisplayCapture`, `MediaKeySystemAccess` izinleri otomatik onaylanır; `browser_accelerator_keys(false)` ile `F5`/`F12`/`Ctrl+F` gibi tarayıcı kısayollarının oyunu bölmesi engellenir.
- **Oyun Dostu Kısayollar:**
  - `ESC` ve `F11` tuşları yakalanmaz, doğrudan uzak masaüstüne / oyuna iletilir.
  - `Ctrl+Shift+F`: Viewer penceresinde tam ekranı aç/kapat (yalnızca viewer penceresi odaktayken aktiftir).
  - `Ctrl+Shift+D`: Aktif bağlantıyı kapat ve Cihaz Yöneticisi'ne dön.

---

## Gereksinimler

### Ortak
- **Node.js** `>= 20` ve **npm**
- **Rust** (`rustup` ile stable `>= 1.77`)

### Platforma Özel Bağımlılıklar

#### Windows
- **Microsoft Edge WebView2 Runtime** (Windows 10/11 üzerinde genellikle yüklüdür)
- **Visual Studio Build Tools** ("Desktop development with C++" iş yükü)
- *(Opsiyonel - HEVC/H.265 için)* Microsoft Store üzerinden **HEVC Video Extensions**

#### macOS
- **Xcode Command Line Tools**:
  ```bash
  xcode-select --install
  ```

#### Linux (Ubuntu / Debian)
Derleme bağımlılıkları ve WebKitGTK WebRTC/GStreamer medya eklentileri:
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

## Kurulum ve Geliştirme

```bash
# 1. Frontend bağımlılıklarını yükleyin
npm install

# 2. Geliştirme modunda çalıştırın
npm run tauri dev
```

---

## Platformlara Göre Build (Derleme) Komutları

> Not: Tauri v2, hedef işletim sisteminin native paketleyicilerini kullandığı için her platformun build'i ilgili işletim sisteminde (veya CI ortamında) alınmalıdır.

### Windows (`.exe` NSIS & `.msi`)
```bash
npm install
npm run tauri build
```
Çıktılar:
- `src-tauri/target/release/tailremote-client.exe` (taşınabilir tek çalıştırılabilir dosya)
- `src-tauri/target/release/bundle/nsis/TailRemote Desktop Client_0.1.0_x64-setup.exe`
- `src-tauri/target/release/bundle/msi/TailRemote Desktop Client_0.1.0_x64_en-US.msi`

Yalnızca belirli bir hedefi üretmek için:
```bash
npm run tauri build -- --bundles nsis
npm run tauri build -- --bundles msi
```

### macOS (`.dmg` & `.app`)
```bash
npm install
npm run tauri build
```
Universal Binary (Apple Silicon + Intel) için:
```bash
rustup target add aarch64-apple-darwin x86_64-apple-darwin
npm run tauri build -- --target universal-apple-darwin
```
Çıktılar:
- `src-tauri/target/release/bundle/dmg/TailRemote Desktop Client_0.1.0_aarch64.dmg` (veya `universal`)
- `src-tauri/target/release/bundle/macos/TailRemote Desktop Client.app`

### Linux (`.AppImage` & `.deb`)
```bash
npm install
npm run tauri build
```
Yalnızca `.AppImage` veya `.deb` üretmek için:
```bash
npm run tauri build -- --bundles appimage
npm run tauri build -- --bundles deb
```
Çıktılar:
- `src-tauri/target/release/bundle/appimage/TailRemote Desktop Client_0.1.0_amd64.AppImage`
- `src-tauri/target/release/bundle/deb/TailRemote Desktop Client_0.1.0_amd64.deb`

---

## GitHub Actions ile Otomatik Çoklu Platform Build

Depoda hazır bulunan [.github/workflows/build.yml](.github/workflows/build.yml) workflow'u; `main` / `master` dalına her push işleminde, manuel tetiklemede (`workflow_dispatch`) veya `v*` etiketi (`git tag v0.1.0 && git push --tags`) gönderildiğinde otomatik olarak şu çıktıları üretir:
- **Windows (`windows-latest`):** `tailremote-client.exe`, NSIS `*-setup.exe`, `.msi`
- **macOS (`macos-latest`):** Evrensel (Apple Silicon + Intel) `.dmg`
- **Linux (`ubuntu-22.04`):** `tailremote-client`, `.deb`, `.AppImage`

Çıktıları GitHub deposunun **Actions** sekmesindeki ilgili çalışmanın **Artifacts** bölümünden (ve `v*` tag push'larında doğrudan **Releases** sayfasından) indirebilirsiniz.

---

## Self-Signed Sertifika Notu (macOS & Linux)

Windows'ta WebView2, `viewer-profile` üzerinde `--ignore-certificate-errors` argümanı ile self-signed TailRemote sertifikalarını otomatik olarak kabul eder.

macOS (`WKWebView`) ve Linux (`WebKitGTK`) üzerinde self-signed TLS sertifikası kullanıyorsanız:
- **macOS:** Sertifikayı **Keychain Access** → **System** altına ekleyip *Always Trust* olarak işaretleyin.
- **Linux (Debian/Ubuntu):** `.crt` sertifikasını `/usr/local/share/ca-certificates/` içine kopyalayıp `sudo update-ca-certificates` çalıştırın.
- Alternatif olarak TailRemote sunucunuzda Tailscale HTTPS (`tailscale cert`) veya HTTP (Tailscale/WireGuard tüneli içinde) kullanabilirsiniz.

---

## Proje Yapısı

```text
tailremote-client/
├── index.html
├── package.json
├── tsconfig.json
├── vite.config.ts
├── src/
│   ├── api.ts          # Tauri invoke sarmalayıcıları
│   ├── main.ts         # Launcher arayüzü ve durum yönetimi
│   ├── styles.css      # Karanlık tema stilleri
│   └── types.ts        # TypeScript tip tanımları
└── src-tauri/
    ├── Cargo.toml
    ├── tauri.conf.json
    ├── capabilities/
    │   └── default.json
    └── src/
        ├── lib.rs      # Tauri Builder, eklentiler ve komut kaydı
        ├── main.rs     # Masaüstü giriş noktası
        ├── models.rs   # HostConfig & HostStatus veri modelleri
        ├── network.rs  # Asenkron TCP durum kontrolü ve Wake-on-LAN
        ├── session.rs  # Viewer penceresi, WebView2/izinler ve kısayollar
        └── storage.rs  # app_data_dir/hosts.json okuma ve yazma
```
