import "./styles.css";
import {
  checkForUpdate,
  checkHostOnline,
  discoverHosts,
  installUpdate,
  loadHosts,
  openRemoteSession,
  saveHosts,
  sendWol,
} from "./api";
import type { DiscoveredHost, HostConfig, HostRuntimeState, Protocol, UpdateInfo } from "./types";

type Lang = "en" | "tr";

interface ToastItem {
  id: number;
  message: string;
  kind: "info" | "success" | "error";
}

const I18N = {
  en: {
    subtitle: "Native WebRTC / HEVC hardware-accelerated remote desktop launcher",
    scanAll: "Scan All",
    addDevice: "Add Host",
    shortcutFullscreen: "Toggle fullscreen",
    shortcutDisconnect: "Disconnect & return to launcher",
    shortcutMenu: "Show/hide session menu",
    shortcutPassthrough: "Passed directly to game / remote host",
    savedCount: (n: number) => `${n} saved ${n === 1 ? "host" : "hosts"}`,
    onlineMs: (ms: number) => `Online · ${ms} ms`,
    online: "Online",
    offline: "Offline",
    checking: "Checking...",
    waiting: "Idle",
    fullscreenBadge: "Fullscreen",
    cursorBadge: "Cursor",
    clipboardOffBadge: "Clipboard off",
    connect: "Connect",
    opening: "Opening...",
    checkStatusTitle: "Check status (TCP)",
    wakeTitle: (mac: string) => `Wake-on-LAN (${mac})`,
    wakeNoMacTitle: "No MAC address configured for Wake-on-LAN",
    editTitle: "Edit host",
    deleteTitle: "Delete host",
    emptyTitle: "No TailRemote hosts saved yet",
    emptyDesc:
      "Add your LAN, Tailscale, or WireGuard TailRemote hosts to launch fullscreen WebRTC/HEVC sessions without browser tabs or address bars.",
    emptyCta: "+ Add Your First Host",
    modalEdit: "Edit Host",
    modalAdd: "Add New Host",
    fieldName: "Display Name",
    fieldNamePh: "e.g. Home Windows PC",
    fieldHost: "Host / IP or Full URL",
    fieldHostPh: "192.168.1.50 or http://192.168.1.50:7444/display/DISPLAY1",
    fieldHostHint:
      "Tip: You can paste a full TailRemote link (e.g. http://192.168.1.50:7444/t/TOKEN or /display/DISPLAY1) and fields will auto-fill.",
    fieldProtocol: "Protocol",
    fieldPort: "Port",
    fieldPath: "Path / Token (Optional)",
    fieldPathPh: "e.g. /display/DISPLAY1 or /t/TOKEN",
    fieldMac: "MAC Address (Optional)",
    fieldMacPh: "AA:BB:CC:DD:EE:FF (for Wake-on-LAN)",
    fieldFullscreen: "Launch directly in fullscreen",
    fieldShowCursor: "Always show local OS mouse cursor",
    fieldShareClipboard: "Share clipboard (can be switched during a session)",
    cancel: "Cancel",
    update: "Update",
    save: "Save",
    errName: "Display name is required.",
    errHost: "Host or IP address is required.",
    errPort: "Port must be a valid integer between 1 and 65535.",
    errSave: (e: string) => `Failed to save: ${e}`,
    errConnect: (e: string) => `Could not open session: ${e}`,
    errWol: (e: string) => `Wake-on-LAN failed: ${e}`,
    errLoad: (e: string) => `Failed to load hosts: ${e}`,
    errDelete: (e: string) => `Failed to delete host: ${e}`,
    toastWol: (name: string, mac: string) => `Magic Packet sent to ${name} (${mac})`,
    toastUpdated: "Host updated.",
    toastAdded: "Host added.",
    toastDeleted: "Host deleted.",
    deleteModalTitle: "Delete Host",
    deleteModalMsg: (name: string, ep: string) =>
      `Are you sure you want to delete "${name}" (${ep})?`,
    deleteCancel: "Keep",
    deleteConfirm: "Delete",
    certModalTitle: "Host Certificate Changed",
    certModalMsg: (name: string, ep: string) =>
      `"${name}" (${ep}) no longer identifies itself with the certificate seen before. This is normal if you reinstalled the host or replaced its certificate. Otherwise someone may be intercepting the connection.`,
    certModalKey: "New key (SHA-256):",
    certCancel: "Don't Connect",
    certConfirm: "Trust & Connect",
    discoveredTitle: "New Hosts on Network",
    discoveredSubtitle: "Auto-discovered via mDNS (_tailremote._tcp), LAN & Tailscale",
    discoveredScanning: "Scanning network...",
    discoveredEmpty: "No active TailRemote hosts found on your LAN or Tailscale yet.",
    discoveredAllSaved: "No new hosts. Every host found on the network is already saved.",
    discoverAction: "Scan Network",
    discoveredSave: "Save Host",
    discoveredSourceMdns: "LAN · mDNS",
    discoveredSourceLan: "LAN",
    discoveredSourceTailscale: "Tailscale",
    toastSavedFromDiscovery: (name: string) => `${name} added to saved hosts.`,
    errDiscover: (e: string) => `Network discovery failed: ${e}`,
    checkUpdates: "Check Updates",
    checkingUpdates: "Checking...",
    updateAvailableTitle: (cur: string, next: string) => `Update available: v${cur} → v${next}`,
    updateReadyMeta: (name: string, mb: string) => `Package: ${name}${mb ? ` (${mb})` : ""}`,
    updateManualMeta: "Download the latest release from GitHub Releases.",
    updateNow: "Update Now",
    updatingNow: "Updating...",
    toastAutoUpdating: (v: string) => `Installing v${v}. The app will restart by itself.`,
    toastUpdateDeferred: "Update postponed: a remote session is open.",
    openReleasePage: "Release Page",
    toastUpToDate: (cur: string) => `You are on the latest version (v${cur}).`,
    errUpdateCheck: (e: string) => `Update check failed: ${e}`,
    errUpdateInstall: (e: string) => `Update failed: ${e}`,
  },
  tr: {
    subtitle: "WebRTC / HEVC donanım hızlandırmalı native uzak masaüstü başlatıcısı",
    scanAll: "Tümünü Tara",
    addDevice: "Cihaz Ekle",
    shortcutFullscreen: "Tam ekranı aç/kapat",
    shortcutDisconnect: "Bağlantıyı kapat ve launcher'a dön",
    shortcutMenu: "Oturum menüsünü aç/kapat",
    shortcutPassthrough: "Doğrudan oyuna / uzak masaüstüne iletilir",
    savedCount: (n: number) => `${n} kayıtlı cihaz`,
    onlineMs: (ms: number) => `Çevrimiçi · ${ms} ms`,
    online: "Çevrimiçi",
    offline: "Çevrimdışı",
    checking: "Kontrol ediliyor...",
    waiting: "Bekliyor",
    fullscreenBadge: "Tam Ekran",
    cursorBadge: "İmleç",
    clipboardOffBadge: "Pano kapalı",
    connect: "Bağlan",
    opening: "Açılıyor...",
    checkStatusTitle: "Durum kontrolü (TCP)",
    wakeTitle: (mac: string) => `Uyandır (Wake-on-LAN: ${mac})`,
    wakeNoMacTitle: "WoL için MAC adresi tanımlanmamış",
    editTitle: "Cihazı düzenle",
    deleteTitle: "Cihazı sil",
    emptyTitle: "Henüz kayıtlı TailRemote cihazı yok",
    emptyDesc:
      "LAN, Tailscale veya WireGuard ağınızdaki TailRemote host'larını ekleyerek tarayıcı sekmeleri olmadan tam ekran WebRTC/HEVC bağlantısı başlatabilirsiniz.",
    emptyCta: "+ İlk Cihazını Ekle",
    modalEdit: "Cihazı Düzenle",
    modalAdd: "Yeni Cihaz Ekle",
    fieldName: "Cihaz Adı",
    fieldNamePh: "ör. Ev Windows PC",
    fieldHost: "Host / IP veya Tam URL",
    fieldHostPh: "192.168.1.50 veya http://192.168.1.50:7444/display/DISPLAY1",
    fieldHostHint:
      "İpucu: Token veya ekran içeren tam TailRemote bağlantısını (ör. http://192.168.1.50:7444/t/TOKEN) doğrudan yapıştırabilirsiniz.",
    fieldProtocol: "Protokol",
    fieldPort: "Port",
    fieldPath: "Yol / Token (Opsiyonel)",
    fieldPathPh: "ör. /display/DISPLAY1 veya /t/TOKEN",
    fieldMac: "MAC Adresi (Opsiyonel)",
    fieldMacPh: "AA:BB:CC:DD:EE:FF (Wake-on-LAN için)",
    fieldFullscreen: "Bağlanıldığında doğrudan tam ekran başlat",
    fieldShowCursor: "Yerel fare imlecini her zaman görünür tut",
    fieldShareClipboard: "Panoyu paylaş (oturum sırasında da değiştirilebilir)",
    cancel: "İptal",
    update: "Güncelle",
    save: "Kaydet",
    errName: "Cihaz adı zorunludur.",
    errHost: "Host veya IP adresi zorunludur.",
    errPort: "Port 1 ile 65535 arasında geçerli bir sayı olmalıdır.",
    errSave: (e: string) => `Kaydedilemedi: ${e}`,
    errConnect: (e: string) => `Bağlantı açılamadı: ${e}`,
    errWol: (e: string) => `Wake-on-LAN hatası: ${e}`,
    errLoad: (e: string) => `Cihaz listesi yüklenemedi: ${e}`,
    errDelete: (e: string) => `Cihaz silinemedi: ${e}`,
    toastWol: (name: string, mac: string) => `${name} için Magic Packet gönderildi (${mac})`,
    toastUpdated: "Cihaz güncellendi.",
    toastAdded: "Yeni cihaz eklendi.",
    toastDeleted: "Cihaz silindi.",
    deleteModalTitle: "Cihazı Sil",
    deleteModalMsg: (name: string, ep: string) =>
      `"${name}" (${ep}) kaydını silmek istediğinize emin misiniz?`,
    deleteCancel: "Vazgeç",
    deleteConfirm: "Sil",
    certModalTitle: "Cihazın Sertifikası Değişti",
    certModalMsg: (name: string, ep: string) =>
      `"${name}" (${ep}) kendini daha önce görülen sertifikayla tanıtmıyor. Cihazı yeniden kurduysanız veya sertifikasını değiştirdiyseniz bu normaldir. Aksi halde biri bağlantının arasına girmiş olabilir.`,
    certModalKey: "Yeni anahtar (SHA-256):",
    certCancel: "Bağlanma",
    certConfirm: "Güven ve Bağlan",
    discoveredTitle: "Ağdaki Yeni Cihazlar",
    discoveredSubtitle: "mDNS (_tailremote._tcp), yerel ağ ve Tailscale üzerinden otomatik bulunur",
    discoveredScanning: "Ağ taranıyor...",
    discoveredEmpty: "Yerel ağda veya Tailscale üzerinde çalışan TailRemote cihazı bulunamadı.",
    discoveredAllSaved: "Yeni cihaz yok. Ağda bulunan cihazların hepsi zaten kayıtlı.",
    discoverAction: "Ağı Tara",
    discoveredSave: "Kaydet",
    discoveredSourceMdns: "LAN · mDNS",
    discoveredSourceLan: "LAN",
    discoveredSourceTailscale: "Tailscale",
    toastSavedFromDiscovery: (name: string) => `${name} kayıtlı cihazlara eklendi.`,
    errDiscover: (e: string) => `Ağ taraması başarısız: ${e}`,
    checkUpdates: "Güncelleme",
    checkingUpdates: "Kontrol...",
    updateAvailableTitle: (cur: string, next: string) => `Yeni sürüm mevcut: v${cur} → v${next}`,
    updateReadyMeta: (name: string, mb: string) => `Paket: ${name}${mb ? ` (${mb})` : ""}`,
    updateManualMeta: "En son sürümü GitHub Releases üzerinden indirebilirsiniz.",
    updateNow: "Şimdi Güncelle",
    updatingNow: "Güncelleniyor...",
    toastAutoUpdating: (v: string) => `v${v} kuruluyor. Uygulama kendiliğinden yeniden açılacak.`,
    toastUpdateDeferred: "Güncelleme ertelendi: açık bir uzak oturum var.",
    openReleasePage: "Sürüm Sayfası",
    toastUpToDate: (cur: string) => `Uygulama güncel (v${cur}).`,
    errUpdateCheck: (e: string) => `Güncelleme kontrolü başarısız: ${e}`,
    errUpdateInstall: (e: string) => `Güncelleme başarısız: ${e}`,
  },
} as const;

let currentLang: Lang = (() => {
  const saved = localStorage.getItem("tailremote_lang");
  if (saved === "en" || saved === "tr") return saved;
  return "en";
})();

let hosts: HostConfig[] = [];
let discoveredHosts: DiscoveredHost[] = [];
let discovering = false;
let discoveryDone = false;
let discoveredConnectingKey: string | null = null;
let updateInfo: UpdateInfo | null = null;
let checkingUpdate = false;
let installingUpdate = false;
const AUTO_UPDATE_KEY = "tailremote_auto_update_tried";
const RESCAN_INTERVAL_MS = 2 * 60 * 1000;
const UPDATE_INTERVAL_MS = 6 * 60 * 60 * 1000;
let updateBannerDismissed = false;
const runtimeMap = new Map<string, HostRuntimeState>();
let toasts: ToastItem[] = [];
let toastSeq = 0;

let editingHostId: string | null = null;
let deletingHostId: string | null = null;
let certWarning: { host: HostConfig; key: string } | null = null;
let modalError: string | null = null;
let formModalOpen = false;

const appRoot = document.querySelector<HTMLDivElement>("#app")!;

function t() {
  return I18N[currentLang];
}

function setLang(lang: Lang): void {
  currentLang = lang;
  localStorage.setItem("tailremote_lang", lang);
  render();
}

function getRuntime(id: string): HostRuntimeState {
  let state = runtimeMap.get(id);
  if (!state) {
    state = {
      status: "idle",
      latencyMs: null,
      error: null,
      waking: false,
      connecting: false,
    };
    runtimeMap.set(id, state);
  }
  return state;
}

function showToast(message: string, kind: ToastItem["kind"] = "info"): void {
  const id = ++toastSeq;
  toasts = [...toasts, { id, message, kind }];
  renderToasts();
  window.setTimeout(() => {
    toasts = toasts.filter((item) => item.id !== id);
    renderToasts();
  }, 3800);
}

function createSvgIcon(pathD: string, size = 16): SVGSVGElement {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("width", String(size));
  svg.setAttribute("height", String(size));
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("fill", "none");
  svg.setAttribute("stroke", "currentColor");
  svg.setAttribute("stroke-width", "2");
  svg.setAttribute("stroke-linecap", "round");
  svg.setAttribute("stroke-linejoin", "round");
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  path.setAttribute("d", pathD);
  svg.appendChild(path);
  return svg;
}

async function refreshHostStatus(host: HostConfig): Promise<void> {
  const state = getRuntime(host.id);
  state.status = "checking";
  state.error = null;
  render();

  try {
    const res = await checkHostOnline(host.host, host.port);
    state.status = res.online ? "online" : "offline";
    state.latencyMs = res.latency_ms;
    state.error = res.error;
  } catch (err) {
    state.status = "offline";
    state.latencyMs = null;
    state.error = String(err);
  }
  render();
}

async function refreshAllHosts(): Promise<void> {
  await Promise.all([
    Promise.all(hosts.map((h) => refreshHostStatus(h))),
    runDiscovery(),
  ]);
}

function discoveredKey(d: DiscoveredHost): string {
  return `${d.host.toLowerCase()}:${d.port}`;
}

function isDiscoveredSaved(d: DiscoveredHost): boolean {
  // The port is ignored on purpose: one machine can answer on both 7443 and 7444.
  return hosts.some((h) => {
    const saved = h.host.trim().toLowerCase().replace(/^\[|\]$/g, "").replace(/\.$/, "");
    return d.aliases.includes(saved);
  });
}

function discoveredToHostConfig(d: DiscoveredHost): HostConfig {
  return {
    id: `discovered-${d.host.replace(/[^a-zA-Z0-9_-]/g, "-")}-${d.port}`,
    name: d.name,
    host: d.host,
    port: d.port,
    protocol: d.protocol,
    path: d.path,
    mac_address: null,
    start_fullscreen: true,
    show_cursor: false,
    share_clipboard: true,
  };
}

async function runDiscovery(background = false): Promise<void> {
  if (discovering) return;
  discovering = true;
  if (!background) render();

  try {
    discoveredHosts = await discoverHosts();
    discoveryDone = true;
  } catch (err) {
    discoveryDone = true;
    if (!background) showToast(t().errDiscover(String(err)), "error");
  } finally {
    discovering = false;
    // Re-rendering would wipe a half-filled host form; closing the form renders anyway.
    if (!background || !formModalOpen) render();
  }
}

async function handleConnectDiscovered(d: DiscoveredHost): Promise<void> {
  const key = discoveredKey(d);
  if (discoveredConnectingKey === key) return;
  discoveredConnectingKey = key;
  render();

  try {
    await openSession(discoveredToHostConfig(d));
  } catch (err) {
    showToast(t().errConnect(String(err)), "error");
  } finally {
    discoveredConnectingKey = null;
    render();
  }
}

async function handleSaveDiscovered(d: DiscoveredHost): Promise<void> {
  if (isDiscoveredSaved(d)) return;
  const record: HostConfig = {
    id: crypto.randomUUID(),
    name: d.name,
    host: d.host,
    port: d.port,
    protocol: d.protocol,
    path: d.path,
    mac_address: null,
    start_fullscreen: true,
    show_cursor: false,
    share_clipboard: true,
  };
  try {
    hosts = await saveHosts([...hosts, record]);
    showToast(t().toastSavedFromDiscovery(record.name), "success");
    render();
    const saved = hosts.find((h) => h.id === record.id) ?? record;
    void refreshHostStatus(saved);
  } catch (err) {
    showToast(t().errSave(String(err)), "error");
  }
}

async function runUpdateCheck(silent: boolean): Promise<void> {
  if (checkingUpdate) return;
  checkingUpdate = true;
  if (!silent) render();

  try {
    const info = await checkForUpdate();
    updateInfo = info;
    if (info.update_available) {
      updateBannerDismissed = false;
    } else if (!silent) {
      showToast(t().toastUpToDate(info.current_version), "success");
    }
  } catch (err) {
    if (!silent) {
      showToast(t().errUpdateCheck(String(err)), "error");
    }
  } finally {
    checkingUpdate = false;
    if (!silent || !formModalOpen) render();
  }
}

async function handleInstallUpdate(): Promise<void> {
  if (!updateInfo?.asset_name || installingUpdate) return;
  installingUpdate = true;
  render();

  try {
    const outcome = await installUpdate();
    if (outcome.action === "deferred") {
      localStorage.removeItem(AUTO_UPDATE_KEY);
      showToast(t().toastUpdateDeferred, "info");
    }
  } catch (err) {
    showToast(t().errUpdateInstall(String(err)), "error");
  } finally {
    installingUpdate = false;
    render();
  }
}

/** Installs a found update without a click. Each version is tried only once, so a failing
 * update cannot restart the app in a loop; the banner button stays for a manual retry. */
async function autoInstallUpdate(): Promise<void> {
  if (!updateInfo?.update_available || !updateInfo.auto_install || formModalOpen) return;
  if (localStorage.getItem(AUTO_UPDATE_KEY) === updateInfo.latest_version) return;
  localStorage.setItem(AUTO_UPDATE_KEY, updateInfo.latest_version);
  showToast(t().toastAutoUpdating(updateInfo.latest_version), "info");
  await handleInstallUpdate();
}

async function checkAndAutoUpdate(): Promise<void> {
  await runUpdateCheck(true);
  await autoInstallUpdate();
}

async function openSession(host: HostConfig, trustKey: string | null = null): Promise<void> {
  const outcome = await openRemoteSession(host, trustKey);
  if (outcome.status === "certificate_changed") {
    certWarning = { host, key: outcome.key };
  }
}

async function handleConnect(host: HostConfig, trustKey: string | null = null): Promise<void> {
  const state = getRuntime(host.id);
  if (state.connecting) return;
  state.connecting = true;
  render();

  try {
    await openSession(host, trustKey);
  } catch (err) {
    showToast(t().errConnect(String(err)), "error");
  } finally {
    state.connecting = false;
    render();
  }
}

async function handleWake(host: HostConfig): Promise<void> {
  if (!host.mac_address) return;
  const state = getRuntime(host.id);
  if (state.waking) return;
  state.waking = true;
  render();

  try {
    await sendWol(host.mac_address);
    showToast(t().toastWol(host.name, host.mac_address), "success");
  } catch (err) {
    showToast(t().errWol(String(err)), "error");
  } finally {
    state.waking = false;
    render();
  }
}

function openCreateModal(): void {
  editingHostId = null;
  modalError = null;
  formModalOpen = true;
  render();
}

function openEditModal(host: HostConfig): void {
  editingHostId = host.id;
  modalError = null;
  formModalOpen = true;
  render();
}

function closeFormModal(): void {
  formModalOpen = false;
  editingHostId = null;
  modalError = null;
  render();
}

async function handleSaveForm(formData: {
  name: string;
  host: string;
  port: number;
  protocol: Protocol;
  path: string;
  mac_address: string;
  start_fullscreen: boolean;
  show_cursor: boolean;
  share_clipboard: boolean;
}): Promise<void> {
  const tr = t();
  const name = formData.name.trim();
  const hostAddr = formData.host.trim();
  const mac = formData.mac_address.trim();
  let rawPath = formData.path.trim();
  if (rawPath && !rawPath.startsWith("/")) {
    rawPath = `/${rawPath}`;
  }

  if (!name) {
    modalError = tr.errName;
    render();
    return;
  }
  if (!hostAddr) {
    modalError = tr.errHost;
    render();
    return;
  }
  if (!Number.isInteger(formData.port) || formData.port < 1 || formData.port > 65535) {
    modalError = tr.errPort;
    render();
    return;
  }

  const record: HostConfig = {
    id: editingHostId ?? crypto.randomUUID(),
    name,
    host: hostAddr,
    port: formData.port,
    protocol: formData.protocol,
    path: rawPath && rawPath !== "/" ? rawPath : null,
    mac_address: mac ? mac : null,
    start_fullscreen: formData.start_fullscreen,
    show_cursor: formData.show_cursor,
    share_clipboard: formData.share_clipboard,
  };

  const nextHosts = editingHostId
    ? hosts.map((h) => (h.id === editingHostId ? record : h))
    : [...hosts, record];

  try {
    hosts = await saveHosts(nextHosts);
    const wasEdit = Boolean(editingHostId);
    closeFormModal();
    showToast(wasEdit ? tr.toastUpdated : tr.toastAdded, "success");
    const saved = hosts.find((h) => h.id === record.id) ?? record;
    void refreshHostStatus(saved);
  } catch (err) {
    modalError = tr.errSave(String(err));
    render();
  }
}

async function confirmDelete(): Promise<void> {
  if (!deletingHostId) return;
  const targetId = deletingHostId;
  const nextHosts = hosts.filter((h) => h.id !== targetId);

  try {
    hosts = await saveHosts(nextHosts);
    runtimeMap.delete(targetId);
    deletingHostId = null;
    showToast(t().toastDeleted, "info");
    render();
  } catch (err) {
    deletingHostId = null;
    showToast(t().errDelete(String(err)), "error");
    render();
  }
}

function buildTopbar(): HTMLElement {
  const tr = t();
  const header = document.createElement("header");
  header.className = "topbar";

  const brand = document.createElement("div");
  brand.className = "brand";

  const iconWrap = document.createElement("div");
  iconWrap.className = "brand-icon";
  iconWrap.appendChild(createSvgIcon("M3 5h18v12H3z M8 21h8 M12 17v4", 22));

  const titleWrap = document.createElement("div");
  const title = document.createElement("h1");
  title.className = "brand-title";
  title.textContent = "TailRemote Desktop Client";
  const subtitle = document.createElement("p");
  subtitle.className = "brand-subtitle";
  subtitle.textContent = tr.subtitle;
  titleWrap.append(title, subtitle);
  brand.append(iconWrap, titleWrap);

  const actions = document.createElement("div");
  actions.className = "topbar-actions";

  const langSwitch = document.createElement("div");
  langSwitch.className = "lang-switch";
  for (const lang of ["en", "tr"] as const) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = `lang-btn${currentLang === lang ? " active" : ""}`;
    btn.textContent = lang.toUpperCase();
    btn.addEventListener("click", () => setLang(lang));
    langSwitch.appendChild(btn);
  }

  const refreshBtn = document.createElement("button");
  refreshBtn.className = "btn btn-secondary";
  refreshBtn.type = "button";
  refreshBtn.disabled = discovering;
  refreshBtn.append(createSvgIcon("M21 12a9 9 0 1 1-3-6.7L21 8 M21 3v5h-5", 15));
  const refreshText = document.createElement("span");
  refreshText.textContent = tr.scanAll;
  refreshBtn.appendChild(refreshText);
  refreshBtn.addEventListener("click", () => {
    void refreshAllHosts();
  });

  const updateBtn = document.createElement("button");
  updateBtn.className = "btn btn-secondary";
  updateBtn.type = "button";
  updateBtn.disabled = checkingUpdate || installingUpdate;
  updateBtn.append(createSvgIcon("M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4 M7 10l5 5 5-5 M12 15V3", 15));
  const updateText = document.createElement("span");
  updateText.textContent = checkingUpdate ? tr.checkingUpdates : tr.checkUpdates;
  updateBtn.appendChild(updateText);
  updateBtn.addEventListener("click", () => {
    void runUpdateCheck(false);
  });

  const addBtn = document.createElement("button");
  addBtn.className = "btn btn-primary";
  addBtn.type = "button";
  addBtn.append(createSvgIcon("M12 5v14 M5 12h14", 15));
  const addText = document.createElement("span");
  addText.textContent = tr.addDevice;
  addBtn.appendChild(addText);
  addBtn.addEventListener("click", openCreateModal);

  actions.append(langSwitch, updateBtn, refreshBtn, addBtn);
  header.append(brand, actions);
  return header;
}

function buildShortcutBar(): HTMLElement {
  const tr = t();
  const bar = document.createElement("div");
  bar.className = "shortcut-bar";

  const items = document.createElement("div");
  items.className = "shortcut-items";

  const shortcuts: Array<[string, string]> = [
    ["Ctrl+Shift+F", tr.shortcutFullscreen],
    ["Ctrl+Shift+D", tr.shortcutDisconnect],
    ["Ctrl+Shift+M", tr.shortcutMenu],
    ["ESC / F11", tr.shortcutPassthrough],
  ];

  for (const [keys, label] of shortcuts) {
    const item = document.createElement("span");
    item.className = "shortcut-item";
    const kbd = document.createElement("kbd");
    kbd.textContent = keys;
    const desc = document.createElement("span");
    desc.textContent = label;
    item.append(kbd, desc);
    items.appendChild(item);
  }

  const count = document.createElement("span");
  count.textContent = tr.savedCount(hosts.length);

  bar.append(items, count);
  return bar;
}

function buildHostCard(host: HostConfig): HTMLElement {
  const tr = t();
  const state = getRuntime(host.id);
  const card = document.createElement("article");
  card.className = "host-card";

  const header = document.createElement("div");
  header.className = "card-header";

  const pill = document.createElement("span");
  pill.className = `status-pill status-${state.status}`;
  const dot = document.createElement("span");
  dot.className = "status-dot";
  const statusLabel = document.createElement("span");
  if (state.status === "online") {
    statusLabel.textContent = state.latencyMs !== null ? tr.onlineMs(state.latencyMs) : tr.online;
  } else if (state.status === "offline") {
    statusLabel.textContent = tr.offline;
  } else if (state.status === "checking") {
    statusLabel.textContent = tr.checking;
  } else {
    statusLabel.textContent = tr.waiting;
  }
  if (state.error) {
    pill.title = state.error;
  }
  pill.append(dot, statusLabel);

  const badges = document.createElement("div");
  badges.className = "card-badges";
  const protoBadge = document.createElement("span");
  protoBadge.className = "meta-badge";
  protoBadge.textContent = `${host.protocol}:${host.port}`;
  badges.appendChild(protoBadge);

  if (host.start_fullscreen) {
    const fsBadge = document.createElement("span");
    fsBadge.className = "meta-badge";
    fsBadge.textContent = tr.fullscreenBadge;
    badges.appendChild(fsBadge);
  }

  if (host.show_cursor) {
    const cursorBadge = document.createElement("span");
    cursorBadge.className = "meta-badge";
    cursorBadge.textContent = tr.cursorBadge;
    badges.appendChild(cursorBadge);
  }

  if (!host.share_clipboard) {
    const clipboardBadge = document.createElement("span");
    clipboardBadge.className = "meta-badge";
    clipboardBadge.textContent = tr.clipboardOffBadge;
    badges.appendChild(clipboardBadge);
  }

  header.append(pill, badges);

  const body = document.createElement("div");
  body.className = "card-body";

  const nameEl = document.createElement("h2");
  nameEl.className = "host-name";
  nameEl.textContent = host.name;

  const endpointEl = document.createElement("div");
  endpointEl.className = "host-endpoint";
  endpointEl.textContent = `${host.protocol}://${host.host}:${host.port}${host.path ?? ""}`;

  body.append(nameEl, endpointEl);

  if (host.mac_address) {
    const macEl = document.createElement("div");
    macEl.className = "host-mac";
    macEl.textContent = `MAC: ${host.mac_address}`;
    body.appendChild(macEl);
  }

  const actions = document.createElement("div");
  actions.className = "card-actions";

  const connectBtn = document.createElement("button");
  connectBtn.className = "btn btn-primary btn-connect";
  connectBtn.type = "button";
  connectBtn.disabled = state.connecting;
  connectBtn.append(createSvgIcon("M5 3l14 9-14 9V3z", 14));
  const connectText = document.createElement("span");
  connectText.textContent = state.connecting ? tr.opening : tr.connect;
  connectBtn.appendChild(connectText);
  connectBtn.addEventListener("click", () => {
    void handleConnect(host);
  });

  const pingBtn = document.createElement("button");
  pingBtn.className = "btn btn-ghost";
  pingBtn.type = "button";
  pingBtn.title = tr.checkStatusTitle;
  pingBtn.disabled = state.status === "checking";
  pingBtn.append(createSvgIcon("M22 12h-4l-3 9L9 3l-3 9H2", 15));
  pingBtn.addEventListener("click", () => {
    void refreshHostStatus(host);
  });

  const wolBtn = document.createElement("button");
  wolBtn.className = "btn btn-ghost";
  wolBtn.type = "button";
  wolBtn.title = host.mac_address ? tr.wakeTitle(host.mac_address) : tr.wakeNoMacTitle;
  wolBtn.disabled = !host.mac_address || state.waking;
  wolBtn.append(createSvgIcon("M18.36 6.64a9 9 0 1 1-12.73 0 M12 2v10", 15));
  wolBtn.addEventListener("click", () => {
    void handleWake(host);
  });

  const editBtn = document.createElement("button");
  editBtn.className = "btn btn-ghost";
  editBtn.type = "button";
  editBtn.title = tr.editTitle;
  editBtn.append(createSvgIcon("M12 20h9 M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4 12.5-12.5z", 15));
  editBtn.addEventListener("click", () => openEditModal(host));

  const deleteBtn = document.createElement("button");
  deleteBtn.className = "btn btn-ghost btn-ghost-danger";
  deleteBtn.type = "button";
  deleteBtn.title = tr.deleteTitle;
  deleteBtn.append(createSvgIcon("M3 6h18 M8 6V4h8v2 M19 6l-1 14H6L5 6", 15));
  deleteBtn.addEventListener("click", () => {
    deletingHostId = host.id;
    render();
  });

  actions.append(connectBtn, pingBtn, wolBtn, editBtn, deleteBtn);
  card.append(header, body, actions);
  return card;
}

function buildEmptyState(): HTMLElement {
  const tr = t();
  const empty = document.createElement("section");
  empty.className = "empty-state";

  const icon = createSvgIcon("M3 5h18v12H3z M8 21h8 M12 17v4", 40);
  icon.style.color = "#38bdf8";

  const heading = document.createElement("h2");
  heading.textContent = tr.emptyTitle;

  const desc = document.createElement("p");
  desc.textContent = tr.emptyDesc;

  const cta = document.createElement("button");
  cta.className = "btn btn-primary";
  cta.type = "button";
  cta.textContent = tr.emptyCta;
  cta.addEventListener("click", openCreateModal);

  empty.append(icon, heading, desc, cta);
  return empty;
}

function buildFormModal(): HTMLElement | null {
  if (!formModalOpen) return null;
  const tr = t();
  const existing = editingHostId ? hosts.find((h) => h.id === editingHostId) : undefined;

  const backdrop = document.createElement("div");
  backdrop.className = "modal-backdrop";
  backdrop.addEventListener("click", (e) => {
    if (e.target === backdrop) closeFormModal();
  });

  const modal = document.createElement("div");
  modal.className = "modal";

  const header = document.createElement("div");
  header.className = "modal-header";
  const title = document.createElement("h2");
  title.className = "modal-title";
  title.textContent = existing ? tr.modalEdit : tr.modalAdd;

  const closeBtn = document.createElement("button");
  closeBtn.className = "btn btn-ghost";
  closeBtn.type = "button";
  closeBtn.textContent = "✕";
  closeBtn.addEventListener("click", closeFormModal);
  header.append(title, closeBtn);

  const form = document.createElement("form");
  form.className = "modal-form";

  const modalBody = document.createElement("div");
  modalBody.className = "modal-body";

  const grid = document.createElement("div");
  grid.className = "form-grid";

  const makeField = (
    labelText: string,
    full: boolean,
    inputEl: HTMLInputElement | HTMLSelectElement,
    hintText?: string
  ): HTMLElement => {
    const wrap = document.createElement("div");
    wrap.className = full ? "form-field full" : "form-field";
    const label = document.createElement("label");
    label.className = "form-label";
    label.textContent = labelText;
    wrap.append(label, inputEl);
    if (hintText) {
      const hint = document.createElement("div");
      hint.className = "form-hint";
      hint.textContent = hintText;
      wrap.appendChild(hint);
    }
    return wrap;
  };

  const nameInput = document.createElement("input");
  nameInput.className = "form-input";
  nameInput.type = "text";
  nameInput.required = true;
  nameInput.placeholder = tr.fieldNamePh;
  nameInput.value = existing?.name ?? "";

  const hostInput = document.createElement("input");
  hostInput.className = "form-input";
  hostInput.type = "text";
  hostInput.required = true;
  hostInput.placeholder = tr.fieldHostPh;
  hostInput.value = existing?.host ?? "";

  const protocolSelect = document.createElement("select");
  protocolSelect.className = "form-select";
  for (const proto of ["https", "http"] as const) {
    const opt = document.createElement("option");
    opt.value = proto;
    opt.textContent = proto.toUpperCase();
    if ((existing?.protocol ?? "https") === proto) {
      opt.selected = true;
    }
    protocolSelect.appendChild(opt);
  }

  const portInput = document.createElement("input");
  portInput.className = "form-input";
  portInput.type = "number";
  portInput.min = "1";
  portInput.max = "65535";
  portInput.required = true;
  portInput.value = String(existing?.port ?? 7443);

  const pathInput = document.createElement("input");
  pathInput.className = "form-input";
  pathInput.type = "text";
  pathInput.placeholder = tr.fieldPathPh;
  pathInput.value = existing?.path ?? "";

  const tryParsePastedUrl = () => {
    const raw = hostInput.value.trim();
    if (!raw.includes("://") && !raw.includes("/")) return;
    const candidate = raw.includes("://") ? raw : `${protocolSelect.value}://${raw}`;
    try {
      const u = new URL(candidate);
      if (raw.includes("://") && (u.protocol === "http:" || u.protocol === "https:")) {
        protocolSelect.value = u.protocol.slice(0, -1);
      }
      if (u.hostname) {
        hostInput.value = u.hostname;
      }
      if (u.port) {
        portInput.value = u.port;
      }
      const parsedPath = `${u.pathname}${u.search}${u.hash}`;
      if (parsedPath && parsedPath !== "/") {
        pathInput.value = parsedPath;
      }
    } catch {
      // Ignore partial input while typing
    }
  };
  hostInput.addEventListener("blur", tryParsePastedUrl);
  hostInput.addEventListener("paste", () => queueMicrotask(tryParsePastedUrl));

  const macInput = document.createElement("input");
  macInput.className = "form-input";
  macInput.type = "text";
  macInput.placeholder = tr.fieldMacPh;
  macInput.value = existing?.mac_address ?? "";

  const fsLabel = document.createElement("label");
  fsLabel.className = "checkbox-row form-field full";
  const fsCheckbox = document.createElement("input");
  fsCheckbox.type = "checkbox";
  fsCheckbox.checked = existing?.start_fullscreen ?? true;
  const fsText = document.createElement("span");
  fsText.textContent = tr.fieldFullscreen;
  fsLabel.append(fsCheckbox, fsText);

  const cursorLabel = document.createElement("label");
  cursorLabel.className = "checkbox-row form-field full";
  const cursorCheckbox = document.createElement("input");
  cursorCheckbox.type = "checkbox";
  cursorCheckbox.checked = existing?.show_cursor ?? false;
  const cursorText = document.createElement("span");
  cursorText.textContent = tr.fieldShowCursor;
  cursorLabel.append(cursorCheckbox, cursorText);

  const clipboardLabel = document.createElement("label");
  clipboardLabel.className = "checkbox-row form-field full";
  const clipboardCheckbox = document.createElement("input");
  clipboardCheckbox.type = "checkbox";
  clipboardCheckbox.checked = existing?.share_clipboard ?? true;
  const clipboardText = document.createElement("span");
  clipboardText.textContent = tr.fieldShareClipboard;
  clipboardLabel.append(clipboardCheckbox, clipboardText);

  grid.append(
    makeField(tr.fieldName, true, nameInput),
    makeField(tr.fieldHost, true, hostInput, tr.fieldHostHint),
    makeField(tr.fieldProtocol, false, protocolSelect),
    makeField(tr.fieldPort, false, portInput),
    makeField(tr.fieldPath, true, pathInput),
    makeField(tr.fieldMac, true, macInput),
    fsLabel,
    cursorLabel,
    clipboardLabel
  );

  if (modalError) {
    const errBox = document.createElement("div");
    errBox.className = "form-error form-field full";
    errBox.textContent = modalError;
    grid.appendChild(errBox);
  }

  modalBody.appendChild(grid);

  const footer = document.createElement("div");
  footer.className = "modal-footer";

  const cancelBtn = document.createElement("button");
  cancelBtn.className = "btn btn-secondary";
  cancelBtn.type = "button";
  cancelBtn.textContent = tr.cancel;
  cancelBtn.addEventListener("click", closeFormModal);

  const submitBtn = document.createElement("button");
  submitBtn.className = "btn btn-primary";
  submitBtn.type = "submit";
  submitBtn.textContent = existing ? tr.update : tr.save;

  footer.append(cancelBtn, submitBtn);
  form.append(modalBody, footer);

  form.addEventListener("submit", (e) => {
    e.preventDefault();
    tryParsePastedUrl();
    void handleSaveForm({
      name: nameInput.value,
      host: hostInput.value,
      port: Number(portInput.value),
      protocol: (protocolSelect.value === "http" ? "http" : "https") as Protocol,
      path: pathInput.value,
      mac_address: macInput.value,
      start_fullscreen: fsCheckbox.checked,
      show_cursor: cursorCheckbox.checked,
      share_clipboard: clipboardCheckbox.checked,
    });
  });

  modal.append(header, form);
  backdrop.appendChild(modal);

  queueMicrotask(() => nameInput.focus());
  return backdrop;
}

function buildCertModal(): HTMLElement | null {
  if (!certWarning) return null;
  const { host, key } = certWarning;
  const tr = t();
  const close = () => {
    certWarning = null;
    render();
  };

  const backdrop = document.createElement("div");
  backdrop.className = "modal-backdrop";

  const modal = document.createElement("div");
  modal.className = "modal modal-message";

  const title = document.createElement("h2");
  title.className = "modal-title";
  title.textContent = tr.certModalTitle;

  const msg = document.createElement("p");
  msg.textContent = tr.certModalMsg(host.name, `${host.host}:${host.port}`);

  const keyLine = document.createElement("p");
  const code = document.createElement("code");
  code.textContent = key;
  keyLine.append(tr.certModalKey, document.createElement("br"), code);

  const footer = document.createElement("div");
  footer.className = "modal-footer";

  const cancelBtn = document.createElement("button");
  cancelBtn.className = "btn btn-primary";
  cancelBtn.type = "button";
  cancelBtn.textContent = tr.certCancel;
  cancelBtn.addEventListener("click", close);

  const confirmBtn = document.createElement("button");
  confirmBtn.className = "btn btn-danger";
  confirmBtn.type = "button";
  confirmBtn.textContent = tr.certConfirm;
  confirmBtn.addEventListener("click", () => {
    close();
    void handleConnect(host, key);
  });

  footer.append(cancelBtn, confirmBtn);
  modal.append(title, msg, keyLine, footer);
  backdrop.appendChild(modal);
  return backdrop;
}

function buildDeleteModal(): HTMLElement | null {
  if (!deletingHostId) return null;
  const target = hosts.find((h) => h.id === deletingHostId);
  if (!target) return null;
  const tr = t();

  const backdrop = document.createElement("div");
  backdrop.className = "modal-backdrop";
  backdrop.addEventListener("click", (e) => {
    if (e.target === backdrop) {
      deletingHostId = null;
      render();
    }
  });

  const modal = document.createElement("div");
  modal.className = "modal";

  const title = document.createElement("h2");
  title.className = "modal-title";
  title.textContent = tr.deleteModalTitle;

  const msg = document.createElement("p");
  msg.style.margin = "0";
  msg.style.color = "var(--text-secondary)";
  msg.style.fontSize = "0.9rem";
  msg.textContent = tr.deleteModalMsg(
    target.name,
    `${target.protocol}://${target.host}:${target.port}${target.path ?? ""}`
  );

  const footer = document.createElement("div");
  footer.className = "modal-footer";

  const cancelBtn = document.createElement("button");
  cancelBtn.className = "btn btn-secondary";
  cancelBtn.type = "button";
  cancelBtn.textContent = tr.deleteCancel;
  cancelBtn.addEventListener("click", () => {
    deletingHostId = null;
    render();
  });

  const confirmBtn = document.createElement("button");
  confirmBtn.className = "btn btn-danger";
  confirmBtn.type = "button";
  confirmBtn.textContent = tr.deleteConfirm;
  confirmBtn.addEventListener("click", () => {
    void confirmDelete();
  });

  footer.append(cancelBtn, confirmBtn);
  modal.append(title, msg, footer);
  backdrop.appendChild(modal);
  return backdrop;
}

function renderToasts(): void {
  let stack = document.querySelector<HTMLDivElement>(".toast-stack");
  if (!stack) {
    stack = document.createElement("div");
    stack.className = "toast-stack";
    document.body.appendChild(stack);
  }
  stack.replaceChildren();
  for (const item of toasts) {
    const el = document.createElement("div");
    el.className = `toast toast-${item.kind}`;
    el.textContent = item.message;
    stack.appendChild(el);
  }
}

function buildDiscoveredSection(): HTMLElement {
  const tr = t();
  const newHosts = discoveredHosts.filter((d) => !isDiscoveredSaved(d));
  const section = document.createElement("section");
  section.className = "discovered-section";

  const header = document.createElement("div");
  header.className = "section-header";

  const titleWrap = document.createElement("div");
  titleWrap.className = "section-title-wrap";
  const heading = document.createElement("h2");
  heading.className = "section-title";
  heading.textContent = tr.discoveredTitle;
  const sub = document.createElement("span");
  sub.className = "section-subtitle";
  sub.textContent = tr.discoveredSubtitle;
  titleWrap.append(heading, sub);

  const scanBtn = document.createElement("button");
  scanBtn.className = "btn btn-secondary";
  scanBtn.type = "button";
  scanBtn.disabled = discovering;
  scanBtn.append(createSvgIcon("M12 2a10 10 0 1 0 10 10 M12 6v6l4 2", 14));
  const scanLabel = document.createElement("span");
  scanLabel.textContent = discovering ? tr.discoveredScanning : tr.discoverAction;
  scanBtn.appendChild(scanLabel);
  scanBtn.addEventListener("click", () => {
    void runDiscovery();
  });

  header.append(titleWrap, scanBtn);
  section.appendChild(header);

  if (discovering && newHosts.length === 0) {
    const info = document.createElement("div");
    info.className = "discovered-empty";
    info.textContent = tr.discoveredScanning;
    section.appendChild(info);
    return section;
  }

  if (newHosts.length === 0 && discoveryDone) {
    const empty = document.createElement("div");
    empty.className = "discovered-empty";
    empty.textContent =
      discoveredHosts.length > 0 ? tr.discoveredAllSaved : tr.discoveredEmpty;
    section.appendChild(empty);
    return section;
  }

  if (newHosts.length > 0) {
    const grid = document.createElement("div");
    grid.className = "discovered-grid";

    for (const item of newHosts) {
      const card = document.createElement("article");
      card.className = "discovered-card";

      const top = document.createElement("div");
      top.className = "card-header";

      const pill = document.createElement("span");
      pill.className = "status-pill status-online";
      const dot = document.createElement("span");
      dot.className = "status-dot";
      const statusText = document.createElement("span");
      statusText.textContent =
        item.latency_ms !== null ? tr.onlineMs(item.latency_ms) : tr.online;
      pill.append(dot, statusText);

      const badges = document.createElement("div");
      badges.className = "card-badges";
      const srcBadge = document.createElement("span");
      srcBadge.className = "source-badge";
      srcBadge.textContent =
        item.source === "mdns"
          ? tr.discoveredSourceMdns
          : item.source === "tailscale"
            ? tr.discoveredSourceTailscale
            : tr.discoveredSourceLan;
      const protoBadge = document.createElement("span");
      protoBadge.className = "meta-badge";
      protoBadge.textContent = `${item.protocol}:${item.port}`;
      badges.append(srcBadge, protoBadge);

      top.append(pill, badges);

      const body = document.createElement("div");
      body.className = "card-body";
      const nameEl = document.createElement("h3");
      nameEl.className = "host-name";
      nameEl.textContent = item.name;
      const epEl = document.createElement("div");
      epEl.className = "host-endpoint";
      epEl.textContent = `${item.protocol}://${item.host}:${item.port}${item.path ?? ""}`;
      body.append(nameEl, epEl);

      const acts = document.createElement("div");
      acts.className = "card-actions";

      const key = discoveredKey(item);
      const connectBtn = document.createElement("button");
      connectBtn.className = "btn btn-primary btn-connect";
      connectBtn.type = "button";
      connectBtn.disabled = discoveredConnectingKey === key;
      connectBtn.append(createSvgIcon("M5 3l14 9-14 9V3z", 14));
      const connLabel = document.createElement("span");
      connLabel.textContent = discoveredConnectingKey === key ? tr.opening : tr.connect;
      connectBtn.appendChild(connLabel);
      connectBtn.addEventListener("click", () => {
        void handleConnectDiscovered(item);
      });

      const saveBtn = document.createElement("button");
      saveBtn.className = "btn btn-secondary";
      saveBtn.type = "button";
      saveBtn.textContent = tr.discoveredSave;
      saveBtn.addEventListener("click", () => {
        void handleSaveDiscovered(item);
      });

      acts.append(connectBtn, saveBtn);
      card.append(top, body, acts);
      grid.appendChild(card);
    }

    section.appendChild(grid);
  }

  return section;
}

function buildUpdateBanner(): HTMLElement | null {
  if (!updateInfo || !updateInfo.update_available || updateBannerDismissed) {
    return null;
  }
  const tr = t();
  const banner = document.createElement("section");
  banner.className = "update-banner";

  const info = document.createElement("div");
  info.className = "update-info";
  const title = document.createElement("div");
  title.className = "update-title";
  title.textContent = tr.updateAvailableTitle(
    updateInfo.current_version,
    updateInfo.latest_version
  );

  const meta = document.createElement("div");
  meta.className = "update-meta";
  if (updateInfo.asset_name) {
    const mb =
      updateInfo.asset_size && updateInfo.asset_size > 0
        ? `${(updateInfo.asset_size / (1024 * 1024)).toFixed(1)} MB`
        : "";
    meta.textContent = tr.updateReadyMeta(updateInfo.asset_name, mb);
  } else {
    meta.textContent = tr.updateManualMeta;
  }
  info.append(title, meta);

  const actions = document.createElement("div");
  actions.className = "update-actions";

  if (updateInfo.asset_name) {
    const installBtn = document.createElement("button");
    installBtn.className = "btn btn-primary";
    installBtn.type = "button";
    installBtn.disabled = installingUpdate;
    installBtn.textContent = installingUpdate ? tr.updatingNow : tr.updateNow;
    installBtn.addEventListener("click", () => {
      void handleInstallUpdate();
    });
    actions.appendChild(installBtn);
  }

  const releaseLink = document.createElement("a");
  releaseLink.className = "btn btn-secondary";
  releaseLink.href = updateInfo.release_url;
  releaseLink.target = "_blank";
  releaseLink.rel = "noopener noreferrer";
  releaseLink.textContent = tr.openReleasePage;
  releaseLink.style.textDecoration = "none";
  actions.appendChild(releaseLink);

  const closeBtn = document.createElement("button");
  closeBtn.className = "btn btn-ghost";
  closeBtn.type = "button";
  closeBtn.textContent = "✕";
  closeBtn.addEventListener("click", () => {
    updateBannerDismissed = true;
    render();
  });
  actions.appendChild(closeBtn);

  banner.append(info, actions);
  return banner;
}

function render(): void {
  // CSS uppercase follows the page language (Turkish turns i into İ).
  document.documentElement.lang = currentLang;
  const shell = document.createElement("main");
  shell.className = "app-shell";

  shell.appendChild(buildTopbar());
  const updateBanner = buildUpdateBanner();
  if (updateBanner) shell.appendChild(updateBanner);
  shell.appendChild(buildShortcutBar());

  if (hosts.length === 0) {
    shell.appendChild(buildEmptyState());
  } else {
    const grid = document.createElement("section");
    grid.className = "host-grid";
    for (const host of hosts) {
      grid.appendChild(buildHostCard(host));
    }
    shell.appendChild(grid);
  }

  shell.appendChild(buildDiscoveredSection());

  const formModal = buildFormModal();
  if (formModal) shell.appendChild(formModal);

  const deleteModal = buildDeleteModal();
  if (deleteModal) shell.appendChild(deleteModal);

  const certModal = buildCertModal();
  if (certModal) shell.appendChild(certModal);

  appRoot.replaceChildren(shell);
  renderToasts();
}

window.addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    if (formModalOpen) closeFormModal();
    if (deletingHostId) {
      deletingHostId = null;
      render();
    }
  }
});

async function bootstrap(): Promise<void> {
  render();
  try {
    hosts = await loadHosts();
    render();
    if (hosts.length > 0) {
      void Promise.all(hosts.map((h) => refreshHostStatus(h)));
    }
    void runDiscovery();
    void checkAndAutoUpdate();
    window.setInterval(() => {
      if (document.visibilityState === "visible") void runDiscovery(true);
    }, RESCAN_INTERVAL_MS);
    window.setInterval(() => void checkAndAutoUpdate(), UPDATE_INTERVAL_MS);
  } catch (err) {
    showToast(t().errLoad(String(err)), "error");
  }
}

void bootstrap();
