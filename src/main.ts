import "./styles.css";
import { checkHostOnline, loadHosts, openRemoteSession, saveHosts, sendWol } from "./api";
import type { HostConfig, HostRuntimeState, Protocol } from "./types";

interface ToastItem {
  id: number;
  message: string;
  kind: "info" | "success" | "error";
}

let hosts: HostConfig[] = [];
const runtimeMap = new Map<string, HostRuntimeState>();
let toasts: ToastItem[] = [];
let toastSeq = 0;

let editingHostId: string | null = null;
let deletingHostId: string | null = null;
let modalError: string | null = null;
let formModalOpen = false;

const appRoot = document.querySelector<HTMLDivElement>("#app")!;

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
    toasts = toasts.filter((t) => t.id !== id);
    renderToasts();
  }, 3600);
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
    showToast(`Bağlantı açılamadı: ${String(err)}`, "error");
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
    showToast(`${host.name} için Magic Packet gönderildi (${host.mac_address})`, "success");
  } catch (err) {
    showToast(`Wake-on-LAN hatası: ${String(err)}`, "error");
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
}): Promise<void> {
  const name = formData.name.trim();
  const hostAddr = formData.host.trim();
  const mac = formData.mac_address.trim();
  let rawPath = formData.path.trim();
  if (rawPath && !rawPath.startsWith("/")) {
    rawPath = `/${rawPath}`;
  }

  if (!name) {
    modalError = "Cihaz adı zorunludur.";
    render();
    return;
  }
  if (!hostAddr) {
    modalError = "Host veya IP adresi zorunludur.";
    render();
    return;
  }
  if (!Number.isInteger(formData.port) || formData.port < 1 || formData.port > 65535) {
    modalError = "Port 1 ile 65535 arasında geçerli bir sayı olmalıdır.";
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
  };

  const nextHosts = editingHostId
    ? hosts.map((h) => (h.id === editingHostId ? record : h))
    : [...hosts, record];

  try {
    hosts = await saveHosts(nextHosts);
    closeFormModal();
    showToast(editingHostId ? "Cihaz güncellendi." : "Yeni cihaz eklendi.", "success");
    const saved = hosts.find((h) => h.id === record.id) ?? record;
    void refreshHostStatus(saved);
  } catch (err) {
    modalError = `Kaydedilemedi: ${String(err)}`;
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
    showToast("Cihaz silindi.", "info");
    render();
  } catch (err) {
    deletingHostId = null;
    showToast(`Cihaz silinemedi: ${String(err)}`, "error");
    render();
  }
}

function buildTopbar(): HTMLElement {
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
  subtitle.textContent = "WebRTC / HEVC donanım hızlandırmalı native uzak masaüstü başlatıcısı";
  titleWrap.append(title, subtitle);
  brand.append(iconWrap, titleWrap);

  const actions = document.createElement("div");
  actions.className = "topbar-actions";

  const refreshBtn = document.createElement("button");
  refreshBtn.className = "btn btn-secondary";
  refreshBtn.type = "button";
  refreshBtn.disabled = hosts.length === 0;
  refreshBtn.append(createSvgIcon("M21 12a9 9 0 1 1-3-6.7L21 8 M21 3v5h-5", 15));
  const refreshText = document.createElement("span");
  refreshText.textContent = "Tümünü Tara";
  refreshBtn.appendChild(refreshText);
  refreshBtn.addEventListener("click", () => {
    void refreshAllHosts();
  });

  const addBtn = document.createElement("button");
  addBtn.className = "btn btn-primary";
  addBtn.type = "button";
  addBtn.append(createSvgIcon("M12 5v14 M5 12h14", 15));
  const addText = document.createElement("span");
  addText.textContent = "Cihaz Ekle";
  addBtn.appendChild(addText);
  addBtn.addEventListener("click", openCreateModal);

  actions.append(refreshBtn, addBtn);
  header.append(brand, actions);
  return header;
}

function buildShortcutBar(): HTMLElement {
  const bar = document.createElement("div");
  bar.className = "shortcut-bar";

  const items = document.createElement("div");
  items.className = "shortcut-items";

  const shortcuts: Array<[string, string]> = [
    ["Ctrl+Shift+F", "Tam ekranı aç/kapat"],
    ["Ctrl+Shift+D", "Bağlantıyı kapat ve launcher'a dön"],
    ["ESC / F11", "Doğrudan oyuna / uzak masaüstüne iletilir"],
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
  count.textContent = `${hosts.length} kayıtlı cihaz`;

  bar.append(items, count);
  return bar;
}

function buildHostCard(host: HostConfig): HTMLElement {
  const state = getRuntime(host.id);
  const card = document.createElement("article");
  card.className = "host-card";

  // Header: status + protocol badges
  const header = document.createElement("div");
  header.className = "card-header";

  const pill = document.createElement("span");
  pill.className = `status-pill status-${state.status}`;
  const dot = document.createElement("span");
  dot.className = "status-dot";
  const statusLabel = document.createElement("span");
  if (state.status === "online") {
    statusLabel.textContent = state.latencyMs !== null ? `Çevrimiçi · ${state.latencyMs} ms` : "Çevrimiçi";
  } else if (state.status === "offline") {
    statusLabel.textContent = "Çevrimdışı";
  } else if (state.status === "checking") {
    statusLabel.textContent = "Kontrol ediliyor...";
  } else {
    statusLabel.textContent = "Bekliyor";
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
    fsBadge.textContent = "Tam Ekran";
    badges.appendChild(fsBadge);
  }

  header.append(pill, badges);

  // Body: name, endpoint, optional MAC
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

  // Actions
  const actions = document.createElement("div");
  actions.className = "card-actions";

  const connectBtn = document.createElement("button");
  connectBtn.className = "btn btn-primary btn-connect";
  connectBtn.type = "button";
  connectBtn.disabled = state.connecting;
  connectBtn.append(createSvgIcon("M5 3l14 9-14 9V3z", 14));
  const connectText = document.createElement("span");
  connectText.textContent = state.connecting ? "Açılıyor..." : "Bağlan";
  connectBtn.appendChild(connectText);
  connectBtn.addEventListener("click", () => {
    void handleConnect(host);
  });

  const pingBtn = document.createElement("button");
  pingBtn.className = "btn btn-ghost";
  pingBtn.type = "button";
  pingBtn.title = "Durum kontrolü (TCP)";
  pingBtn.disabled = state.status === "checking";
  pingBtn.append(createSvgIcon("M22 12h-4l-3 9L9 3l-3 9H2", 15));
  pingBtn.addEventListener("click", () => {
    void refreshHostStatus(host);
  });

  const wolBtn = document.createElement("button");
  wolBtn.className = "btn btn-ghost";
  wolBtn.type = "button";
  wolBtn.title = host.mac_address
    ? `Uyandır (Wake-on-LAN: ${host.mac_address})`
    : "WoL için MAC adresi tanımlanmamış";
  wolBtn.disabled = !host.mac_address || state.waking;
  wolBtn.append(createSvgIcon("M18.36 6.64a9 9 0 1 1-12.73 0 M12 2v10", 15));
  wolBtn.addEventListener("click", () => {
    void handleWake(host);
  });

  const editBtn = document.createElement("button");
  editBtn.className = "btn btn-ghost";
  editBtn.type = "button";
  editBtn.title = "Cihazı düzenle";
  editBtn.append(createSvgIcon("M12 20h9 M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4 12.5-12.5z", 15));
  editBtn.addEventListener("click", () => openEditModal(host));

  const deleteBtn = document.createElement("button");
  deleteBtn.className = "btn btn-ghost btn-ghost-danger";
  deleteBtn.type = "button";
  deleteBtn.title = "Cihazı sil";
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
  const empty = document.createElement("section");
  empty.className = "empty-state";

  const icon = createSvgIcon("M3 5h18v12H3z M8 21h8 M12 17v4", 40);
  icon.style.color = "#38bdf8";

  const heading = document.createElement("h2");
  heading.textContent = "Henüz kayıtlı TailRemote cihazı yok";

  const desc = document.createElement("p");
  desc.textContent =
    "LAN, Tailscale veya WireGuard ağınızdaki TailRemote host'larını ekleyerek tarayıcı sekmeleri olmadan tam ekran WebRTC/HEVC bağlantısı başlatabilirsiniz.";

  const cta = document.createElement("button");
  cta.className = "btn btn-primary";
  cta.type = "button";
  cta.textContent = "+ İlk Cihazını Ekle";
  cta.addEventListener("click", openCreateModal);

  empty.append(icon, heading, desc, cta);
  return empty;
}

function buildFormModal(): HTMLElement | null {
  if (!formModalOpen) return null;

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
  title.textContent = existing ? "Cihazı Düzenle" : "Yeni Cihaz Ekle";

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
    inputEl: HTMLInputElement | HTMLSelectElement
  ): HTMLElement => {
    const wrap = document.createElement("div");
    wrap.className = full ? "form-field full" : "form-field";
    const label = document.createElement("label");
    label.className = "form-label";
    label.textContent = labelText;
    wrap.append(label, inputEl);
    return wrap;
  };

  const nameInput = document.createElement("input");
  nameInput.className = "form-input";
  nameInput.type = "text";
  nameInput.required = true;
  nameInput.placeholder = "ör. Metin2 Windows";
  nameInput.value = existing?.name ?? "";

  const hostInput = document.createElement("input");
  hostInput.className = "form-input";
  hostInput.type = "text";
  hostInput.required = true;
  hostInput.placeholder = "192.168.178.86 veya http://192.168.178.86:7444/display/DISPLAY1";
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
  pathInput.placeholder = "ör. /display/DISPLAY1 veya /t/NCRP5V (opsiyonel)";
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
  macInput.placeholder = "AA:BB:CC:DD:EE:FF (Wake-on-LAN için opsiyonel)";
  macInput.value = existing?.mac_address ?? "";

  const fsLabel = document.createElement("label");
  fsLabel.className = "checkbox-row form-field full";
  const fsCheckbox = document.createElement("input");
  fsCheckbox.type = "checkbox";
  fsCheckbox.checked = existing?.start_fullscreen ?? true;
  const fsText = document.createElement("span");
  fsText.textContent = "Bağlanıldığında doğrudan tam ekran başlat";
  fsLabel.append(fsCheckbox, fsText);

  form.append(
    makeField("Cihaz Adı", true, nameInput),
    makeField("Host / IP veya Tam URL", true, hostInput),
    makeField("Protokol", false, protocolSelect),
    makeField("Port", false, portInput),
    makeField("Yol / Token (Path)", true, pathInput),
    makeField("MAC Adresi (Opsiyonel)", true, macInput),
    fsLabel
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
  cancelBtn.textContent = "İptal";
  cancelBtn.addEventListener("click", closeFormModal);

  const submitBtn = document.createElement("button");
  submitBtn.className = "btn btn-primary";
  submitBtn.type = "submit";
  submitBtn.textContent = existing ? "Güncelle" : "Kaydet";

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
  title.textContent = "Cihazı Sil";

  const msg = document.createElement("p");
  msg.style.margin = "0";
  msg.style.color = "var(--text-secondary)";
  msg.style.fontSize = "0.9rem";
  msg.textContent = `"${target.name}" (${target.host}:${target.port}) kaydını silmek istediğinize emin misiniz?`;

  const footer = document.createElement("div");
  footer.className = "modal-footer";

  const cancelBtn = document.createElement("button");
  cancelBtn.className = "btn btn-secondary";
  cancelBtn.type = "button";
  cancelBtn.textContent = "Vazgeç";
  cancelBtn.addEventListener("click", () => {
    deletingHostId = null;
    render();
  });

  const confirmBtn = document.createElement("button");
  confirmBtn.className = "btn btn-danger";
  confirmBtn.type = "button";
  confirmBtn.textContent = "Sil";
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
  for (const t of toasts) {
    const el = document.createElement("div");
    el.className = `toast toast-${t.kind}`;
    el.textContent = t.message;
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
    showToast(`Cihaz listesi yüklenemedi: ${String(err)}`, "error");
  }
}

void bootstrap();
