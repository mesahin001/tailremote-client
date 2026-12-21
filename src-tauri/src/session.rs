use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::webview::{DownloadEvent, PermissionKind, PermissionResponse};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Window, WindowEvent};

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use tauri_plugin_global_shortcut::{Code, Modifiers, Shortcut, ShortcutEvent, ShortcutState};
#[cfg(not(any(target_os = "android", target_os = "ios", target_os = "linux")))]
use tauri_plugin_global_shortcut::GlobalShortcutExt;

#[cfg(target_os = "linux")]
use gtk::prelude::WidgetExt;
#[cfg(target_os = "linux")]
use webkit2gtk::{SettingsExt, WebViewExt, WebsiteDataManagerExt};

use crate::models::HostConfig;
use crate::network::check_tcp_reachable;

const VIEWER_LABEL_PREFIX: &str = "viewer-";
const ACTION_HOST: &str = "tailremote-action.invalid";
const PREFLIGHT_TIMEOUT_MS: u64 = 1800;

#[cfg(target_os = "windows")]
const VIEWER_WEBVIEW2_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --ignore-certificate-errors --autoplay-policy=no-user-gesture-required --enable-features=PlatformHEVCDecoderSupport";

/// Injected into every viewer window so `Ctrl+Shift+F`, `Ctrl+Shift+D`, a top-right
/// hover HUD (cursor visibility toggle, clipboard sync, file upload, fullscreen, disconnect),
/// and optional client cursor/movement rendering work reliably across all platforms.
const VIEWER_INIT_SCRIPT: &str = r###"
(() => {
  if (window.__tailremoteInit) return;
  window.__tailremoteInit = true;

  let showCursor = __TAILREMOTE_INITIAL_SHOW_CURSOR__;
  const isTr = (navigator.language || '').toLowerCase().startsWith('tr');

  function triggerAction(action) {
    const prev = document.title;
    document.title = '__TAILREMOTE_ACTION__:' + action + ':' + Date.now();
    setTimeout(() => {
      if (document.title.startsWith('__TAILREMOTE_ACTION__:')) {
        document.title = prev;
      }
    }, 30);
  }

  window.addEventListener('keydown', (e) => {
    if (e.ctrlKey && e.shiftKey && !e.altKey && !e.metaKey) {
      const k = (e.key || '').toLowerCase();
      if (k === 'f') {
        e.preventDefault();
        e.stopPropagation();
        triggerAction('toggle-fullscreen');
      } else if (k === 'd') {
        e.preventDefault();
        e.stopPropagation();
        triggerAction('disconnect');
      }
    }
  }, true);

  let hudToastFn = null;
  window.__tailremoteNotifyDownload = (fileName, success) => {
    if (!hudToastFn) return;
    if (success) {
      const label = fileName ? fileName : (isTr ? 'Dosya' : 'File');
      hudToastFn((isTr ? 'İndirildi: ' : 'Downloaded: ') + label, false);
    } else {
      hudToastFn(isTr ? 'İndirme başarısız' : 'Download failed', true);
    }
  };

  let cursorObserver = null;
  function applyCursorStyle(enabled) {
    const styleId = 'tailremote-cursor-style';
    let styleEl = document.getElementById(styleId);
    if (enabled) {
      if (!styleEl) {
        styleEl = document.createElement('style');
        styleEl.id = styleId;
        styleEl.textContent =
          'html, body, body *:not(button):not(a):not(input):not(textarea):not(select) { cursor: default !important; }';
        (document.head || document.documentElement).appendChild(styleEl);
      }
      if (!cursorObserver && document.documentElement) {
        cursorObserver = new MutationObserver((mutations) => {
          if (!showCursor) return;
          for (const m of mutations) {
            const el = m.target;
            if (
              el &&
              el.nodeType === 1 &&
              el.id !== 'tailremote-hud-host' &&
              el.id !== 'tailremote-cursor-overlay' &&
              el.style &&
              el.style.getPropertyValue('cursor') === 'none'
            ) {
              el.style.setProperty('cursor', 'default', 'important');
            }
          }
        });
        cursorObserver.observe(document.documentElement, {
          attributes: true,
          subtree: true,
          attributeFilter: ['style'],
        });
      }
    } else {
      if (styleEl) styleEl.remove();
      if (cursorObserver) {
        cursorObserver.disconnect();
        cursorObserver = null;
      }
    }
  }

  let cursorOverlayApi = null;
  function mountCursorOverlay() {
    if (cursorOverlayApi) return cursorOverlayApi;
    if (document.getElementById('tailremote-cursor-overlay')) return null;

    const host = document.createElement('div');
    host.id = 'tailremote-cursor-overlay';
    host.style.cssText =
      'position:fixed;inset:0;z-index:2147483646;pointer-events:none;display:none;overflow:hidden;';

    const shadow = host.attachShadow({ mode: 'closed' });
    const style = document.createElement('style');
    style.textContent = [
      '.tr-ptr{position:fixed;top:0;left:0;pointer-events:none;will-change:transform,opacity;transition:opacity 0.2s ease;}',
      '.tr-ring{width:18px;height:18px;margin:-9px 0 0 -9px;border-radius:50%;border:2px solid rgba(56,189,248,0.92);box-shadow:0 0 0 1px rgba(9,13,22,0.85),0 0 10px rgba(56,189,248,0.45);background:rgba(56,189,248,0.1);}',
      '.tr-arrow{width:22px;height:22px;margin:0;filter:drop-shadow(0 1px 2px rgba(0,0,0,0.85));}',
      '.tr-ripple{position:fixed;top:0;left:0;width:24px;height:24px;margin:-12px 0 0 -12px;border-radius:50%;border:2px solid rgba(56,189,248,0.95);pointer-events:none;animation:tr-pop 0.28s ease-out forwards;}',
      '@keyframes tr-pop{0%{transform:translate3d(var(--rx),var(--ry),0) scale(0.5);opacity:0.95;}100%{transform:translate3d(var(--rx),var(--ry),0) scale(1.6);opacity:0;}}',
    ].join('');

    const ptr = document.createElement('div');
    ptr.className = 'tr-ptr';
    ptr.style.opacity = '0';

    const ring = document.createElement('div');
    ring.className = 'tr-ring';

    const arrowSvg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    arrowSvg.setAttribute('viewBox', '0 0 24 24');
    arrowSvg.setAttribute('class', 'tr-arrow');
    arrowSvg.style.display = 'none';
    const arrowPath = document.createElementNS('http://www.w3.org/2000/svg', 'path');
    arrowPath.setAttribute('d', 'M4 2l14 10.5-6.2 1.3-3.2 6.2z');
    arrowPath.setAttribute('fill', '#ffffff');
    arrowPath.setAttribute('stroke', '#090d16');
    arrowPath.setAttribute('stroke-width', '1.8');
    arrowPath.setAttribute('stroke-linejoin', 'round');
    arrowSvg.appendChild(arrowPath);

    ptr.append(ring, arrowSvg);
    shadow.append(style, ptr);
    (document.documentElement || document.body).appendChild(host);

    let px = Math.round(window.innerWidth / 2);
    let py = Math.round(window.innerHeight / 2);
    let idleTimer = null;

    const renderPointer = (x, y) => {
      px = Math.max(0, Math.min(window.innerWidth, x));
      py = Math.max(0, Math.min(window.innerHeight, y));
      const locked = Boolean(document.pointerLockElement);
      ring.style.display = locked ? 'none' : 'block';
      arrowSvg.style.display = locked ? 'block' : 'none';
      ptr.style.transform = 'translate3d(' + px + 'px,' + py + 'px,0)';
      ptr.style.opacity = '0.92';
      if (idleTimer) clearTimeout(idleTimer);
      idleTimer = setTimeout(() => {
        if (showCursor) ptr.style.opacity = '0.45';
      }, 2200);
    };

    const onMove = (ev) => {
      if (!showCursor) return;
      if (document.pointerLockElement) {
        renderPointer(px + (ev.movementX || 0), py + (ev.movementY || 0));
      } else if (typeof ev.clientX === 'number' && typeof ev.clientY === 'number') {
        renderPointer(ev.clientX, ev.clientY);
      }
    };

    const onDown = (ev) => {
      if (!showCursor) return;
      const rx = document.pointerLockElement ? px : (typeof ev.clientX === 'number' ? ev.clientX : px);
      const ry = document.pointerLockElement ? py : (typeof ev.clientY === 'number' ? ev.clientY : py);
      renderPointer(rx, ry);
      const ripple = document.createElement('div');
      ripple.className = 'tr-ripple';
      ripple.style.setProperty('--rx', rx + 'px');
      ripple.style.setProperty('--ry', ry + 'px');
      shadow.appendChild(ripple);
      setTimeout(() => ripple.remove(), 300);
    };

    window.addEventListener('pointermove', onMove, { capture: true, passive: true });
    window.addEventListener('mousemove', onMove, { capture: true, passive: true });
    window.addEventListener('pointerdown', onDown, { capture: true, passive: true });

    cursorOverlayApi = {
      setEnabled(enabled) {
        host.style.display = enabled ? 'block' : 'none';
        if (enabled) {
          renderPointer(px, py);
        }
      },
    };
    return cursorOverlayApi;
  }

  function syncCursorMode() {
    applyCursorStyle(showCursor);
    const overlay = mountCursorOverlay();
    if (overlay) overlay.setEnabled(showCursor);
  }

  function getRemoteTarget() {
    return (
      document.querySelector('video, canvas, [data-stage], [tabindex]') ||
      document.body ||
      document.documentElement
    );
  }

  function dispatchFilesToRemote(fileList) {
    if (!fileList || fileList.length === 0) return 0;
    const dt = new DataTransfer();
    for (let i = 0; i < fileList.length; i++) {
      dt.items.add(fileList[i]);
    }
    const target = getRemoteTarget();
    const cx = Math.round(window.innerWidth / 2);
    const cy = Math.round(window.innerHeight / 2);
    const makeDragEvt = (type) => {
      try {
        return new DragEvent(type, {
          bubbles: true,
          cancelable: true,
          clientX: cx,
          clientY: cy,
          dataTransfer: dt,
        });
      } catch {
        const ev = new Event(type, { bubbles: true, cancelable: true });
        try {
          Object.defineProperty(ev, 'dataTransfer', { value: dt });
        } catch {}
        return ev;
      }
    };
    target.dispatchEvent(makeDragEvt('dragenter'));
    target.dispatchEvent(makeDragEvt('dragover'));
    target.dispatchEvent(makeDragEvt('drop'));
    return dt.files.length;
  }

  function dispatchPasteText(text) {
    const dt = new DataTransfer();
    dt.setData('text/plain', text);
    const target = getRemoteTarget();
    if (target && typeof target.focus === 'function') {
      try {
        target.focus({ preventScroll: true });
      } catch {
        target.focus();
      }
    }
    let evt;
    try {
      evt = new ClipboardEvent('paste', {
        bubbles: true,
        cancelable: true,
        clipboardData: dt,
      });
    } catch {
      evt = new Event('paste', { bubbles: true, cancelable: true });
    }
    if (!evt.clipboardData) {
      try {
        Object.defineProperty(evt, 'clipboardData', { value: dt });
      } catch {}
    }
    (document.activeElement || target || document).dispatchEvent(evt);
  }

  async function copyToLocalClipboard(text) {
    if (navigator.clipboard && navigator.clipboard.writeText) {
      try {
        await navigator.clipboard.writeText(text);
        return true;
      } catch {}
    }
    try {
      const tmp = document.createElement('textarea');
      tmp.value = text;
      tmp.style.cssText = 'position:fixed;top:-9999px;left:-9999px;opacity:0;';
      (document.body || document.documentElement).appendChild(tmp);
      tmp.select();
      const ok = document.execCommand('copy');
      tmp.remove();
      return ok;
    } catch {
      return false;
    }
  }

  async function fetchRemoteClipboard() {
    try {
      const ctrl = typeof AbortController !== 'undefined' ? new AbortController() : null;
      const timer = ctrl ? setTimeout(() => ctrl.abort(), 2500) : null;
      const res = await fetch('/api/clipboard', {
        method: 'GET',
        credentials: 'same-origin',
        signal: ctrl ? ctrl.signal : undefined,
      });
      if (timer) clearTimeout(timer);
      if (res.ok) {
        const ct = (res.headers.get('content-type') || '').toLowerCase();
        if (ct.includes('application/json')) {
          const data = await res.json();
          const val = data && (data.text ?? data.content ?? data.clipboard);
          if (typeof val === 'string' && val.length > 0) return val;
        } else {
          const txt = await res.text();
          if (txt && txt.length > 0) return txt;
        }
      }
    } catch {}
    if (navigator.clipboard && navigator.clipboard.readText) {
      try {
        const txt = await navigator.clipboard.readText();
        if (txt && txt.length > 0) return txt;
      } catch {}
    }
    return '';
  }

  function mountHud() {
    if (document.getElementById('tailremote-hud-host')) return;
    const host = document.createElement('div');
    host.id = 'tailremote-hud-host';
    // Keep pointer-events disabled on wrapper so TailRemote's top-center controls never get blocked.
    host.style.cssText =
      'position:fixed;top:0;right:16px;z-index:2147483647;pointer-events:none;display:flex;flex-direction:column;align-items:flex-end;gap:8px;';

    const shadow = host.attachShadow({ mode: 'closed' });
    const bar = document.createElement('div');
    bar.style.cssText = [
      'display:flex',
      'align-items:center',
      'gap:6px',
      'padding:6px 9px',
      'border-radius:0 0 10px 10px',
      'background:rgba(9,13,22,0.92)',
      'border:1px solid rgba(148,163,184,0.28)',
      'border-top:none',
      'backdrop-filter:blur(8px)',
      'font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,sans-serif',
      'font-size:12px',
      'color:#f1f5f9',
      'box-shadow:0 8px 24px rgba(0,0,0,0.45)',
      'transform:translateY(-110%)',
      'opacity:0',
      'visibility:hidden',
      'pointer-events:none',
      'transition:transform 0.16s ease,opacity 0.16s ease',
    ].join(';');

    function mkBtn(text, bg, titleText) {
      const b = document.createElement('button');
      b.type = 'button';
      b.textContent = text;
      if (titleText) b.title = titleText;
      b.style.cssText =
        'border:1px solid rgba(148,163,184,0.25);border-radius:6px;padding:4px 8px;font-size:12px;font-weight:600;cursor:pointer;color:#f8fafc;background:' +
        bg +
        ';white-space:nowrap;';
      return b;
    }

    const cursorBtn = mkBtn('', '#1e293b', isTr ? 'Yerel fare imleci' : 'Local mouse cursor');
    const syncCursorBtn = () => {
      cursorBtn.textContent = isTr
        ? showCursor
          ? 'İmleç: Açık'
          : 'İmleç: Kapalı'
        : showCursor
          ? 'Cursor: On'
          : 'Cursor: Off';
      cursorBtn.style.background = showCursor ? '#0369a1' : '#1e293b';
      cursorBtn.style.borderColor = showCursor
        ? 'rgba(56,189,248,0.65)'
        : 'rgba(148,163,184,0.25)';
    };
    syncCursorBtn();
    cursorBtn.addEventListener('click', (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      showCursor = !showCursor;
      syncCursorBtn();
      syncCursorMode();
    });

    const clipBtn = mkBtn(isTr ? 'Pano' : 'Clipboard', '#1e293b', isTr ? 'Kopyala / Yapıştır' : 'Copy / Paste');
    const fileBtn = mkBtn(isTr ? 'Dosya Gönder' : 'Send File', '#1e293b', isTr ? 'Sunucuya dosya kopyala' : 'Upload files to server');
    const fsBtn = mkBtn(isTr ? 'Tam Ekran' : 'Fullscreen', '#1e293b', 'Ctrl+Shift+F');
    const dcBtn = mkBtn(isTr ? 'Kapat' : 'Disconnect', '#dc2626', 'Ctrl+Shift+D');

    fsBtn.addEventListener('click', (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      triggerAction('toggle-fullscreen');
    });
    dcBtn.addEventListener('click', (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      triggerAction('disconnect');
    });

    const fileInput = document.createElement('input');
    fileInput.type = 'file';
    fileInput.multiple = true;
    fileInput.style.display = 'none';
    fileInput.addEventListener('change', () => {
      if (fileInput.files && fileInput.files.length > 0) {
        const count = dispatchFilesToRemote(fileInput.files);
        showToast(
          isTr ? count + ' dosya sunucuya aktarıldı' : 'Dispatched ' + count + ' file(s) to server',
          false
        );
        fileInput.value = '';
      }
    });
    fileBtn.addEventListener('click', (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      fileInput.click();
    });

    bar.append(cursorBtn, clipBtn, fileBtn, fsBtn, dcBtn);

    // Clipboard drawer
    let panelOpen = false;
    const panel = document.createElement('div');
    panel.style.cssText = [
      'display:none',
      'flex-direction:column',
      'gap:8px',
      'width:320px',
      'padding:10px',
      'border-radius:10px',
      'background:rgba(9,13,22,0.95)',
      'border:1px solid rgba(148,163,184,0.3)',
      'backdrop-filter:blur(10px)',
      'font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,sans-serif',
      'font-size:12px',
      'color:#f1f5f9',
      'box-shadow:0 12px 32px rgba(0,0,0,0.55)',
      'pointer-events:auto',
    ].join(';');

    const clipArea = document.createElement('textarea');
    clipArea.rows = 3;
    clipArea.placeholder = isTr
      ? 'Metin yapıştırın veya "Sunucudan Al"a basın...'
      : 'Paste text here or click "Get from Server"...';
    clipArea.style.cssText = [
      'width:100%',
      'box-sizing:border-box',
      'resize:vertical',
      'border-radius:6px',
      'border:1px solid rgba(148,163,184,0.25)',
      'background:#0c121e',
      'color:#f1f5f9',
      'padding:7px 8px',
      'font-family:inherit',
      'font-size:12px',
      'outline:none',
    ].join(';');
    for (const evtName of ['keydown', 'keyup', 'keypress', 'paste', 'copy', 'cut']) {
      clipArea.addEventListener(evtName, (ev) => ev.stopPropagation());
    }

    const panelActions = document.createElement('div');
    panelActions.style.cssText = 'display:flex;gap:6px;flex-wrap:wrap;justify-content:flex-end;';

    const sendClipBtn = mkBtn(isTr ? 'Sunucuya Gönder' : 'Send to Server', '#0284c7');
    const getClipBtn = mkBtn(isTr ? 'Sunucudan Al' : 'Get from Server', '#1e293b');
    const closePanelBtn = mkBtn(isTr ? 'Gizle' : 'Close', '#334155');

    const setPanelOpen = (open) => {
      panelOpen = open;
      panel.style.display = open ? 'flex' : 'none';
      if (open) {
        showBar();
        setTimeout(() => clipArea.focus(), 20);
      } else {
        scheduleHide();
      }
    };

    clipBtn.addEventListener('click', (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      setPanelOpen(!panelOpen);
    });
    closePanelBtn.addEventListener('click', (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      setPanelOpen(false);
    });

    sendClipBtn.addEventListener('click', async (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      let text = clipArea.value;
      if (!text && navigator.clipboard && navigator.clipboard.readText) {
        try {
          text = await navigator.clipboard.readText();
          if (text) clipArea.value = text;
        } catch {}
      }
      if (!text) {
        showToast(isTr ? 'Gönderilecek metin yok' : 'No text to send', true);
        return;
      }
      await copyToLocalClipboard(text);
      setPanelOpen(false);
      dispatchPasteText(text);
      showToast(isTr ? 'Uzak panoya gönderildi' : 'Sent to remote clipboard', false);
    });

    getClipBtn.addEventListener('click', async (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      const text = await fetchRemoteClipboard();
      if (!text) {
        showToast(isTr ? 'Uzak pano boş veya erişilemedi' : 'Remote clipboard empty or unavailable', true);
        return;
      }
      clipArea.value = text;
      const copied = await copyToLocalClipboard(text);
      showToast(
        copied
          ? (isTr ? 'Yerel panoya kopyalandı' : 'Copied to local clipboard')
          : (isTr ? 'Metin alındı (manuel kopyalayın)' : 'Fetched text (copy manually)'),
        false
      );
    });

    panelActions.append(getClipBtn, sendClipBtn, closePanelBtn);
    panel.append(clipArea, panelActions);

    const toastEl = document.createElement('div');
    toastEl.style.cssText = [
      'display:none',
      'padding:7px 11px',
      'border-radius:8px',
      'background:rgba(15,23,42,0.94)',
      'border:1px solid rgba(56,189,248,0.4)',
      'color:#f1f5f9',
      'font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,sans-serif',
      'font-size:12px',
      'font-weight:500',
      'box-shadow:0 8px 24px rgba(0,0,0,0.45)',
      'pointer-events:none',
    ].join(';');

    let toastTimer = null;
    function showToast(msg, isErr) {
      toastEl.textContent = msg;
      toastEl.style.borderColor = isErr ? 'rgba(239,68,68,0.65)' : 'rgba(56,189,248,0.45)';
      toastEl.style.display = 'block';
      if (toastTimer) clearTimeout(toastTimer);
      toastTimer = setTimeout(() => {
        toastEl.style.display = 'none';
      }, 3200);
    }
    hudToastFn = showToast;

    shadow.append(bar, panel, toastEl, fileInput);

    let hideTimer = null;
    let hoveringBar = false;
    function showBar() {
      if (hideTimer) clearTimeout(hideTimer);
      bar.style.visibility = 'visible';
      bar.style.pointerEvents = 'auto';
      bar.style.transform = 'translateY(0)';
      bar.style.opacity = '1';
    }
    function scheduleHide() {
      if (hoveringBar || panelOpen) return;
      if (hideTimer) clearTimeout(hideTimer);
      hideTimer = setTimeout(() => {
        if (hoveringBar || panelOpen) return;
        bar.style.transform = 'translateY(-110%)';
        bar.style.opacity = '0';
        bar.style.pointerEvents = 'none';
        setTimeout(() => {
          if (bar.style.opacity === '0') {
            bar.style.visibility = 'hidden';
          }
        }, 180);
      }, 450);
    }

    bar.addEventListener('mouseenter', () => {
      hoveringBar = true;
      showBar();
    });
    bar.addEventListener('mouseleave', () => {
      hoveringBar = false;
      scheduleHide();
    });
    panel.addEventListener('mouseenter', () => {
      hoveringBar = true;
    });
    panel.addEventListener('mouseleave', () => {
      hoveringBar = false;
      scheduleHide();
    });
    window.addEventListener('mousemove', (ev) => {
      if (document.pointerLockElement || panelOpen) return;
      if (ev.clientY <= 10 && ev.clientX >= window.innerWidth - 540) {
        showBar();
      } else if (!hoveringBar && bar.style.opacity === '1' && ev.clientY > 56) {
        scheduleHide();
      }
    }, { passive: true });

    (document.documentElement || document.body).appendChild(host);
    syncCursorMode();
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', mountHud, { once: true });
  } else {
    mountHud();
  }
})();
"###;

#[derive(Default)]
pub struct SessionState {
    pub active_viewer_label: Mutex<Option<String>>,
    pub last_fullscreen_toggle: Mutex<Option<Instant>>,
    pub loopback_proxies: Mutex<HashMap<String, tauri::async_runtime::JoinHandle<()>>>,
}

fn is_loopback_host(host: &str) -> bool {
    let trimmed = host.trim().trim_start_matches('[').trim_end_matches(']');
    trimmed.eq_ignore_ascii_case("localhost") || trimmed == "127.0.0.1" || trimmed == "::1"
}

fn stop_loopback_proxy(app: &AppHandle, label: &str) {
    if let Some(state) = app.try_state::<SessionState>() {
        if let Ok(mut map) = state.loopback_proxies.lock() {
            if let Some(handle) = map.remove(label) {
                handle.abort();
            }
        }
    }
}

/// Browsers and native WebViews (WebKitGTK, WebView2, WKWebView) restrict `RTCPeerConnection`
/// and `navigator.clipboard` to Secure Contexts (`https://` or `127.0.0.1`/`localhost`).
/// For plain `http://` LAN hosts, this local TCP bridge serves signaling/page over `127.0.0.1`
/// while WebRTC media UDP continues directly peer-to-peer over LAN.
async fn start_loopback_proxy(
    app: &AppHandle,
    label: &str,
    remote_target: String,
) -> Result<u16, String> {
    stop_loopback_proxy(app, label);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("Yerel loopback proxy başlatılamadı: {e}"))?;
    let local_port = listener
        .local_addr()
        .map_err(|e| format!("Yerel port alınamadı: {e}"))?
        .port();

    let handle = tauri::async_runtime::spawn(async move {
        while let Ok((mut inbound, _)) = listener.accept().await {
            let target = remote_target.clone();
            tauri::async_runtime::spawn(async move {
                if let Ok(mut outbound) = tokio::net::TcpStream::connect(&target).await {
                    let _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound).await;
                }
            });
        }
    });

    if let Some(state) = app.try_state::<SessionState>() {
        if let Ok(mut map) = state.loopback_proxies.lock() {
            map.insert(label.to_string(), handle);
        }
    }

    Ok(local_port)
}

fn sanitize_viewer_label(host_id: &str) -> String {
    let suffix: String = host_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    format!("{VIEWER_LABEL_PREFIX}{suffix}")
}

fn is_viewer_label(label: &str) -> bool {
    label.starts_with(VIEWER_LABEL_PREFIX)
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn shortcut_fullscreen() -> Shortcut {
    Shortcut::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyF)
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn shortcut_disconnect() -> Shortcut {
    Shortcut::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyD)
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn register_viewer_shortcuts(app: &AppHandle) {
    // On Linux Wayland, global-hotkey X11 grabbing is unsupported and native GTK
    // key-press-event + JS keydown handle shortcuts directly without X11 errors.
    #[cfg(not(target_os = "linux"))]
    {
        let gs = app.global_shortcut();
        for shortcut in [shortcut_fullscreen(), shortcut_disconnect()] {
            if !gs.is_registered(shortcut) {
                if let Err(err) = gs.register(shortcut) {
                    eprintln!("Kısayol kaydedilemedi ({shortcut:?}): {err}");
                }
            }
        }
    }
    #[cfg(target_os = "linux")]
    let _ = app;
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn unregister_viewer_shortcuts(app: &AppHandle) {
    #[cfg(not(target_os = "linux"))]
    {
        let gs = app.global_shortcut();
        for shortcut in [shortcut_fullscreen(), shortcut_disconnect()] {
            if gs.is_registered(shortcut) {
                if let Err(err) = gs.unregister(shortcut) {
                    eprintln!("Kısayol kaldırılamadı ({shortcut:?}): {err}");
                }
            }
        }
    }
    #[cfg(target_os = "linux")]
    let _ = app;
}

fn focus_launcher_window(app: &AppHandle) {
    if let Some(main_win) = app.get_webview_window("main") {
        let _ = main_win.unminimize();
        let _ = main_win.show();
        let _ = main_win.set_focus();
    }
}

fn resolve_target_viewer(app: &AppHandle, preferred_label: Option<&str>) -> Option<WebviewWindow> {
    if let Some(label) = preferred_label {
        if let Some(win) = app.get_webview_window(label) {
            return Some(win);
        }
    }

    if let Some(state) = app.try_state::<SessionState>() {
        if let Ok(guard) = state.active_viewer_label.lock() {
            if let Some(label) = guard.as_ref() {
                if let Some(win) = app.get_webview_window(label) {
                    return Some(win);
                }
            }
        }
    }

    app.webview_windows()
        .into_iter()
        .find(|(label, win)| is_viewer_label(label) && win.is_focused().unwrap_or(false))
        .map(|(_, win)| win)
}

fn toggle_viewer_fullscreen(app: &AppHandle, preferred_label: Option<&str>) {
    if let Some(state) = app.try_state::<SessionState>() {
        if let Ok(mut guard) = state.last_fullscreen_toggle.lock() {
            let now = Instant::now();
            if let Some(prev) = *guard {
                if now.duration_since(prev) < Duration::from_millis(250) {
                    return;
                }
            }
            *guard = Some(now);
        }
    }

    if let Some(viewer) = resolve_target_viewer(app, preferred_label) {
        let is_fs = viewer.is_fullscreen().unwrap_or(false);
        let _ = viewer.set_fullscreen(!is_fs);
    }
}

fn disconnect_viewer(app: &AppHandle, preferred_label: Option<&str>) {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    unregister_viewer_shortcuts(app);

    if let Some(viewer) = resolve_target_viewer(app, preferred_label) {
        let _ = viewer.close();
    }
    focus_launcher_window(app);
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn handle_shortcut_event(app: &AppHandle, shortcut: &Shortcut, event: ShortcutEvent) {
    if event.state != ShortcutState::Pressed {
        return;
    }

    if *shortcut == shortcut_fullscreen() {
        toggle_viewer_fullscreen(app, None);
    } else if *shortcut == shortcut_disconnect() {
        disconnect_viewer(app, None);
    }
}

pub fn handle_window_event(window: &Window, event: &WindowEvent) {
    let label = window.label();
    if !is_viewer_label(label) {
        return;
    }

    let app = window.app_handle();

    match event {
        WindowEvent::Focused(true) => {
            if let Some(state) = app.try_state::<SessionState>() {
                if let Ok(mut guard) = state.active_viewer_label.lock() {
                    *guard = Some(label.to_string());
                }
            }
            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            register_viewer_shortcuts(app);
        }
        WindowEvent::Focused(false) => {
            let mut cleared = false;
            if let Some(state) = app.try_state::<SessionState>() {
                if let Ok(mut guard) = state.active_viewer_label.lock() {
                    if guard.as_deref() == Some(label) {
                        *guard = None;
                        cleared = true;
                    }
                }
            }
            if cleared {
                #[cfg(not(any(target_os = "android", target_os = "ios")))]
                unregister_viewer_shortcuts(app);
            }
        }
        WindowEvent::Destroyed => {
            stop_loopback_proxy(app, label);

            let mut cleared = false;
            if let Some(state) = app.try_state::<SessionState>() {
                if let Ok(mut guard) = state.active_viewer_label.lock() {
                    if guard.as_deref() == Some(label) {
                        *guard = None;
                        cleared = true;
                    }
                }
            }
            if cleared {
                #[cfg(not(any(target_os = "android", target_os = "ios")))]
                unregister_viewer_shortcuts(app);
            }

            let has_other_viewer = app
                .webview_windows()
                .keys()
                .any(|other| is_viewer_label(other) && other != label);

            if !has_other_viewer {
                focus_launcher_window(app);
            }
        }
        _ => {}
    }
}

#[cfg(target_os = "linux")]
fn escape_html(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

#[cfg(target_os = "linux")]
fn build_error_page_html(failing_uri: &str, err_msg: &str) -> String {
    let safe_uri = escape_html(failing_uri);
    let safe_err = escape_html(err_msg);
    format!(
        r#"<!doctype html>
<html lang="tr">
<head>
  <meta charset="utf-8" />
  <title>Bağlantı Hatası</title>
  <style>
    body {{ margin:0; min-height:100vh; display:grid; place-items:center; background:#090d16; color:#f1f5f9; font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,sans-serif; padding:24px; }}
    .card {{ max-width:520px; width:100%; background:#111827; border:1px solid rgba(148,163,184,0.24); border-radius:14px; padding:24px; box-shadow:0 20px 50px rgba(0,0,0,0.5); }}
    h1 {{ margin:0 0 10px; font-size:1.2rem; color:#fca5a5; }}
    p {{ margin:0 0 12px; color:#94a3b8; font-size:0.92rem; line-height:1.5; word-break:break-word; }}
    code {{ display:block; padding:10px 12px; border-radius:8px; background:#0c121e; color:#e2e8f0; font-size:0.84rem; margin-bottom:18px; word-break:break-all; }}
    .actions {{ display:flex; gap:10px; flex-wrap:wrap; }}
    a {{ text-decoration:none; padding:9px 14px; border-radius:8px; font-weight:600; font-size:0.88rem; }}
    .retry {{ background:#0ea5e9; color:#03131e; }}
    .close {{ background:#dc2626; color:#ffffff; }}
  </style>
</head>
<body>
  <div class="card">
    <h1>TailRemote Sayfası Yüklenemedi</h1>
    <p>{safe_err}</p>
    <code>{safe_uri}</code>
    <div class="actions">
      <a class="retry" href="{safe_uri}">Tekrar Dene</a>
      <a class="close" href="https://tailremote-action.invalid/disconnect">Bağlantıyı Kapat ve Geri Dön (Ctrl+Shift+D)</a>
    </div>
  </div>
</body>
</html>"#
    )
}

/// Opens a native remote desktop WebView window for the selected TailRemote host.
#[tauri::command]
pub async fn open_remote_session(app: AppHandle, host: HostConfig) -> Result<(), String> {
    let host = host.normalized()?;
    let target_url = host.build_url()?;

    // Pre-flight TCP check prevents opening a broken fullscreen window when the host is unreachable.
    let reachability = check_tcp_reachable(&host.host, host.port, PREFLIGHT_TIMEOUT_MS).await;
    if !reachability.online {
        let reason = reachability
            .error
            .unwrap_or_else(|| "Sunucuya ulaşılamıyor".to_string());
        return Err(format!(
            "Sunucuya bağlanılamadı ({}): {reason}",
            host.socket_addr_string()
        ));
    }

    let label = sanitize_viewer_label(&host.id);

    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.unminimize();
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(());
    }

    let target_url = if host.protocol == "http" && !is_loopback_host(&host.host) {
        let local_port = start_loopback_proxy(&app, &label, host.socket_addr_string()).await?;
        let path_suffix = host.path.as_deref().unwrap_or("");
        let raw = format!("http://127.0.0.1:{local_port}{path_suffix}");
        url::Url::parse(&raw).map_err(|e| {
            stop_loopback_proxy(&app, &label);
            format!("Geçersiz loopback URL ({raw}): {e}")
        })?
    } else {
        target_url
    };

    let window_title = format!("TailRemote - {}", host.name);
    let nav_app = app.clone();
    let nav_label = label.clone();
    let init_script = VIEWER_INIT_SCRIPT.replace(
        "__TAILREMOTE_INITIAL_SHOW_CURSOR__",
        if host.show_cursor { "true" } else { "false" },
    );

    #[allow(unused_mut)]
    let mut builder = WebviewWindowBuilder::new(&app, &label, WebviewUrl::External(target_url))
        .title(&window_title)
        .inner_size(1280.0, 800.0)
        .min_inner_size(640.0, 400.0)
        .center()
        .fullscreen(host.start_fullscreen)
        .decorations(true)
        .browser_accelerator_keys(false)
        .disable_drag_drop_handler()
        .initialization_script(init_script)
        .on_document_title_changed(|win, title| {
            if let Some(rest) = title.strip_prefix("__TAILREMOTE_ACTION__:") {
                let action = rest.split(':').next().unwrap_or("");
                match action {
                    "toggle-fullscreen" => {
                        toggle_viewer_fullscreen(win.app_handle(), Some(win.label()));
                    }
                    "disconnect" => {
                        disconnect_viewer(win.app_handle(), Some(win.label()));
                    }
                    _ => {}
                }
            }
        })
        .on_navigation(move |url| {
            if url.host_str() == Some(ACTION_HOST) {
                match url.path() {
                    "/toggle-fullscreen" => toggle_viewer_fullscreen(&nav_app, Some(&nav_label)),
                    "/disconnect" => disconnect_viewer(&nav_app, Some(&nav_label)),
                    _ => {}
                }
                return false;
            }
            true
        })
        .on_permission_request(|_webview, kind| match kind {
            PermissionKind::Autoplay
            | PermissionKind::PointerLock
            | PermissionKind::ClipboardRead
            | PermissionKind::AutomaticDownloads
            | PermissionKind::FileSystemAccess
            | PermissionKind::Camera
            | PermissionKind::Microphone
            | PermissionKind::DisplayCapture
            | PermissionKind::MediaKeySystemAccess
            | PermissionKind::WindowManagement
            | PermissionKind::Notifications => PermissionResponse::Allow,
            _ => PermissionResponse::Default,
        })
        .on_download(|webview, event| match event {
            DownloadEvent::Requested { url: _, destination } => {
                if let Some(parent) = destination.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                true
            }
            DownloadEvent::Finished {
                url: _,
                path,
                success,
            } => {
                let file_name = path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .unwrap_or("");
                if let Ok(name_json) = serde_json::to_string(file_name) {
                    let js = format!(
                        "window.__tailremoteNotifyDownload && window.__tailremoteNotifyDownload({name_json}, {success});"
                    );
                    let _ = webview.eval(js);
                }
                true
            }
            _ => true,
        });

    // Separate WebView2 profile directory is required on Windows whenever
    // `additional_browser_args` differs from the launcher window's WebView2 profile.
    #[cfg(target_os = "windows")]
    {
        let viewer_profile_dir = app
            .path()
            .app_local_data_dir()
            .map_err(|e| format!("Yerel veri klasörü alınamadı: {e}"))?
            .join("viewer-profile");

        std::fs::create_dir_all(&viewer_profile_dir)
            .map_err(|e| format!("WebView2 profil klasörü oluşturulamadı: {e}"))?;

        builder = builder
            .data_directory(viewer_profile_dir)
            .additional_browser_args(VIEWER_WEBVIEW2_ARGS);
    }

    let viewer = builder.build().map_err(|e| {
        stop_loopback_proxy(&app, &label);
        format!("Uzak masaüstü penceresi açılamadı: {e}")
    })?;

    // Native Linux GTK + WebKitGTK hooks:
    // 1. Intercept Ctrl+Shift+F / Ctrl+Shift+D at the GTK window level (works on Wayland, X11, and error pages).
    // 2. Allow self-signed TLS certs on WebKitGTK and exit fullscreen with a recovery page if load fails.
    #[cfg(target_os = "linux")]
    {
        if let Ok(gtk_win) = viewer.gtk_window() {
            let key_app = app.clone();
            let key_label = label.clone();
            gtk_win.connect_key_press_event(move |_, event| {
                let required = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK;
                if (event.state() & required) == required {
                    let kv = event.keyval();
                    if kv == gdk::keys::constants::F || kv == gdk::keys::constants::f {
                        toggle_viewer_fullscreen(&key_app, Some(&key_label));
                        return glib::Propagation::Stop;
                    }
                    if kv == gdk::keys::constants::D || kv == gdk::keys::constants::d {
                        disconnect_viewer(&key_app, Some(&key_label));
                        return glib::Propagation::Stop;
                    }
                }
                glib::Propagation::Proceed
            });
        }

        let err_win = viewer.clone();
        let _ = viewer.with_webview(move |webview| {
            let wv = webview.inner();
            if let Some(settings) = WebViewExt::settings(&wv) {
                settings.set_enable_webrtc(true);
                settings.set_enable_media_stream(true);
                settings.set_enable_mediasource(true);
                settings.set_enable_media_capabilities(true);
                settings.set_media_playback_requires_user_gesture(false);
                settings.set_javascript_can_access_clipboard(true);
                settings.set_hardware_acceleration_policy(
                    webkit2gtk::HardwareAccelerationPolicy::Always,
                );
            }
            if let Some(wdm) = wv.website_data_manager() {
                wdm.set_tls_errors_policy(webkit2gtk::TLSErrorsPolicy::Ignore);
            }

            wv.connect_load_failed(move |web_view, _load_event, failing_uri, err| {
                if failing_uri.contains(ACTION_HOST) {
                    return true;
                }
                let _ = err_win.set_fullscreen(false);
                let html = build_error_page_html(failing_uri, err.message());
                web_view.load_alternate_html(&html, failing_uri, None);
                true
            });
        });
    }

    if let Some(state) = app.try_state::<SessionState>() {
        if let Ok(mut guard) = state.active_viewer_label.lock() {
            *guard = Some(label);
        }
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    register_viewer_shortcuts(&app);

    let _ = viewer.set_focus();

    Ok(())
}
