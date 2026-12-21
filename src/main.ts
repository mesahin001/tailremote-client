import "./styles.css";
import { checkHostOnline, loadHosts, openRemoteSession, saveHosts, sendWol } from "./api";
import type { HostConfig, HostRuntimeState, Protocol } from "./types";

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
    shortcutPassthrough: "Passed directly to game / remote host",
    savedCount: (n: number) => `${n} saved ${n === 1 ? "host" : "hosts"}`,
    onlineMs: (ms: number) => `Online · ${ms} ms`,
    online: "Online",
    offline: "Offline",
    checking: "Checking...",
    waiting: "Idle",
    fullscreenBadge: "Fullscreen",
    cursorBadge: "Cursor",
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
    fieldNamePh: "e.g. Gaming PC Windows",
    fieldHost: "Host / IP or Full URL",
    fieldHostPh: "192.168.178.86 or http://192.168.178.86:7444/display/DISPLAY1",
    fieldHostHint:
      "Tip: You can paste a full TailRemote link (e.g. http://192.168.178.86:7444/t/TOKEN or /display/DISPLAY1) and fields will auto-fill.",
    fieldProtocol: "Protocol",
    fieldPort: "Port",
    fieldPath: "Path / Token (Optional)",
    fieldPathPh: "e.g. /display/DISPLAY1 or /t/NCRP5V",
    fieldMac: "MAC Address (Optional)",
    fieldMacPh: "AA:BB:CC:DD:EE:FF (for Wake-on-LAN)",
    fieldFullscreen: "Launch directly in fullscreen",
    fieldShowCursor: "Show local mouse cursor & movement indicator",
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
  },
  tr: {
    subtitle: "WebRTC / HEVC donanım hızlandırmalı native uzak masaüstü başlatıcısı",
    scanAll: "Tümünü Tara",
    addDevice: "Cihaz Ekle",
    shortcutFullscreen: "Tam ekranı aç/kapat",
    shortcutDisconnect: "Bağlantıyı kapat ve launcher'a dön",
    shortcutPassthrough: "Doğrudan oyuna / uzak masaüstüne iletilir",
    savedCount: (n: number) => `${n} kayıtlı cihaz`,
    onlineMs: (ms: number) => `Çevrimiçi · ${ms} ms`,
    online: "Çevrimiçi",
    offline: "Çevrimdışı",
    checking: "Kontrol ediliyor...",
    waiting: "Bekliyor",
    fullscreenBadge: "Tam Ekran",
    cursorBadge: "İmleç",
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
    fieldNamePh: "ör. Metin2 Windows",
    fieldHost: "Host / IP veya Tam URL",
    fieldHostPh: "192.168.178.86 veya http://192.168.178.86:7444/display/DISPLAY1",
    fieldHostHint:
      "İpucu: Token veya ekran içeren tam TailRemote bağlantısını (ör. http://192.168.178.86:7444/t/TOKEN) doğrudan yapıştırabilirsiniz.",
    fieldProtocol: "Protokol",
    fieldPort: "Port",
    fieldPath: "Yol / Token (Opsiyonel)",
    fieldPathPh: "ör. /display/DISPLAY1 veya /t/NCRP5V",
    fieldMac: "MAC Adresi (Opsiyonel)",
    fieldMacPh: "AA:BB:CC:DD:EE:FF (Wake-on-LAN için)",
    fieldFullscreen: "Bağlanıldığında doğrudan tam ekran başlat",
    fieldShowCursor: "Yerel fare imlecini ve hareket göstergesini göster",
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
  },
} as const;

let currentLang: Lang = (() => {
  const saved = localStorage.getItem("tailremote_lang");
  if (saved === "en" || saved === "tr") return saved;
  return "en";
})();

let hosts: HostConfig[] = [];
const runtimeMap = new Map<string, HostRuntimeState>();
let toasts: ToastItem[] = [];
let toastSeq = 0;

let editingHostId: string | null = null;
let deletingHostId: string | null = null;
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
  await Promise.all(hosts.map((h) => refreshHostStatus(h)));
}

async function handleConnect(host: HostConfig): Promise<void> {
  const state = getRuntime(host.id);
  if (state.connecting) return;
  state.connecting = true;
  render();

  try {
    await openRemoteSession(host);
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
  refreshBtn.disabled = hosts.length === 0;
  refreshBtn.append(createSvgIcon("M21 12a9 9 0 1 1-3-6.7L21 8 M21 3v5h-5", 15));
  const refreshText = document.createElement("span");
  refreshText.textContent = tr.scanAll;
  refreshBtn.appendChild(refreshText);
  refreshBtn.addEventListener("click", () => {
    void refreshAllHosts();
  });

  const addBtn = document.createElement("button");
  addBtn.className = "btn btn-primary";
  addBtn.type = "button";
  addBtn.append(createSvgIcon("M12 5v14 M5 12h14", 15));
  const addText = document.createElement("span");
  addText.textContent = tr.addDevice;
  addBtn.appendChild(addText);
  addBtn.addEventListener("click", openCreateModal);

  actions.append(langSwitch, refreshBtn, addBtn);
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
  form.className = "form-grid";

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

  form.append(
    makeField(tr.fieldName, true, nameInput),
    makeField(tr.fieldHost, true, hostInput, tr.fieldHostHint),
    makeField(tr.fieldProtocol, false, protocolSelect),
    makeField(tr.fieldPort, false, portInput),
    makeField(tr.fieldPath, true, pathInput),
    makeField(tr.fieldMac, true, macInput),
    fsLabel,
    cursorLabel
  );

  if (modalError) {
    const errBox = document.createElement("div");
    errBox.className = "form-error form-field full";
    errBox.textContent = modalError;
    form.appendChild(errBox);
  }

  const footer = document.createElement("div");
  footer.className = "modal-footer form-field full";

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
  form.appendChild(footer);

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
    });
  });

  modal.append(header, form);
  backdrop.appendChild(modal);

  queueMicrotask(() => nameInput.focus());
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

function render(): void {
  const shell = document.createElement("main");
  shell.className = "app-shell";

  shell.appendChild(buildTopbar());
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

  const formModal = buildFormModal();
  if (formModal) shell.appendChild(formModal);

  const deleteModal = buildDeleteModal();
  if (deleteModal) shell.appendChild(deleteModal);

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
      void refreshAllHosts();
    }
  } catch (err) {
    showToast(t().errLoad(String(err)), "error");
  }
}

void bootstrap();
