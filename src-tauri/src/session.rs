use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
#[cfg(not(target_os = "linux"))]
use tauri::webview::{DownloadEvent, PermissionKind, PermissionResponse};
#[cfg(not(target_os = "linux"))]
use tauri::{WebviewUrl, WebviewWindowBuilder};
use tauri::{AppHandle, Manager, WebviewWindow, Window, WindowEvent};

#[cfg(not(any(target_os = "android", target_os = "ios")))]
use tauri_plugin_global_shortcut::{Code, Modifiers, Shortcut, ShortcutEvent, ShortcutState};
#[cfg(not(any(target_os = "android", target_os = "ios", target_os = "linux")))]
use tauri_plugin_global_shortcut::GlobalShortcutExt;

#[cfg(not(target_os = "linux"))]
use crate::clipboard::{self, ClipboardData};
use crate::models::HostConfig;
use crate::network::check_tcp_reachable;
use crate::storage;

const VIEWER_LABEL_PREFIX: &str = "viewer-";
#[cfg(not(target_os = "linux"))]
const ACTION_HOST: &str = "tailremote-action.invalid";
const PREFLIGHT_TIMEOUT_MS: u64 = 1800;

#[cfg(target_os = "windows")]
const VIEWER_WEBVIEW2_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required --enable-features=PlatformHEVCDecoderSupport";

/// Injected into every viewer window so `Ctrl+Shift+F`, `Ctrl+Shift+D`, `Ctrl+Shift+M`, a movable
/// edge menu (share file, clipboard switch, cursor visibility, fullscreen, disconnect), and a direct
/// native OS clipboard buffer bridge (text + PNG image sync via `navigator.clipboard`)
/// work seamlessly across all platforms without permission prompts or modal drawers.
const VIEWER_INIT_SCRIPT: &str = r###"
(() => {
  if (window.__tailremoteInit) return;
  window.__tailremoteInit = true;

  let showCursor = __TAILREMOTE_INITIAL_SHOW_CURSOR__;
  const START_FULLSCREEN = __TAILREMOTE_START_FULLSCREEN__;
  const MENU_POSITION = __TAILREMOTE_MENU_POSITION__;
  // Set only on Linux, where the page runs in a Chrome window and talks to the app through a
  // DevTools binding. Chrome's own clipboard works there and only gets the on/off switch.
  const NATIVE_HOST = typeof window.__tailremoteHost === 'function' ? window.__tailremoteHost : null;
  const RPC_SECRET = __TAILREMOTE_RPC_SECRET__;
  const RPC_CB_NAME = __TAILREMOTE_RPC_CB__;
  const isTr = (navigator.language || '').toLowerCase().startsWith('tr');

  const isRpcTitle = (t) =>
    typeof t === 'string' && (t.startsWith('__TR_RPC__:') || t.startsWith('__TR_CHUNK__:'));

  let realTitle = document.title && !isRpcTitle(document.title) ? document.title : '';
  const pendingRequests = new Map();
  const frameQueue = [];
  let activeFrame = null;
  let seqCounter = 0;

  function toBase64Utf8(str) {
    const bytes = new TextEncoder().encode(str);
    return bytesToBase64(bytes);
  }

  function bytesToBase64(bytes) {
    let bin = '';
    for (let i = 0; i < bytes.length; i += 0x8000) {
      bin += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
    }
    return btoa(bin);
  }

  function base64ToUint8Array(b64) {
    const bin = atob(b64);
    const out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) {
      out[i] = bin.charCodeAt(i);
    }
    return out;
  }

  function restoreTitleIfRpc() {
    if (isRpcTitle(document.title)) {
      document.title = realTitle;
    }
  }

  function pumpFrameQueue() {
    if (activeFrame || frameQueue.length === 0) return;
    activeFrame = frameQueue.shift();
    if (!isRpcTitle(document.title)) {
      realTitle = document.title;
    }
    activeFrame.timer = setTimeout(() => {
      if (!activeFrame) return;
      activeFrame = null;
      restoreTitleIfRpc();
      pumpFrameQueue();
    }, 150);
    document.title = activeFrame.title;
  }

  Object.defineProperty(window, RPC_CB_NAME, {
    value: (msg) => {
      if (!msg || typeof msg !== 'object') return;
      if (typeof msg.ack === 'number' && activeFrame && activeFrame.frameId === msg.ack) {
        clearTimeout(activeFrame.timer);
        activeFrame = null;
        restoreTitleIfRpc();
        pumpFrameQueue();
      }
      if (typeof msg.id === 'number' && pendingRequests.has(msg.id)) {
        const entry = pendingRequests.get(msg.id);
        pendingRequests.delete(msg.id);
        clearTimeout(entry.timeout);
        if (msg.error) {
          entry.reject(new Error(String(msg.error)));
        } else {
          entry.resolve(msg.data ?? null);
        }
      }
    },
    configurable: false,
    enumerable: false,
    writable: false,
  });

  function rpcCall(op, payloadObj, expectResult) {
    if (NATIVE_HOST) {
      NATIVE_HOST(JSON.stringify({ op, payload: payloadObj ?? null }));
      return Promise.resolve(null);
    }
    const reqId = ++seqCounter;
    const rawJson = payloadObj === null || payloadObj === undefined ? '' : JSON.stringify(payloadObj);
    const b64 = rawJson ? toBase64Utf8(rawJson) : '';
    const CHUNK_SIZE = 12000;

    if (b64.length <= CHUNK_SIZE) {
      const frameId = ++seqCounter;
      frameQueue.push({
        frameId,
        title: '__TR_RPC__:' + RPC_SECRET + ':' + frameId + ':' + reqId + ':' + op + ':' + b64,
        timer: null,
      });
    } else {
      const total = Math.ceil(b64.length / CHUNK_SIZE);
      for (let i = 0; i < total; i++) {
        const frameId = ++seqCounter;
        const chunk = b64.slice(i * CHUNK_SIZE, (i + 1) * CHUNK_SIZE);
        frameQueue.push({
          frameId,
          title:
            '__TR_CHUNK__:' +
            RPC_SECRET +
            ':' +
            frameId +
            ':' +
            reqId +
            ':' +
            i +
            '/' +
            total +
            ':' +
            op +
            ':' +
            chunk,
          timer: null,
        });
      }
    }

    let promise = Promise.resolve(null);
    if (expectResult) {
      promise = new Promise((resolve, reject) => {
        const timeout = setTimeout(() => {
          pendingRequests.delete(reqId);
          reject(new Error('Clipboard RPC timeout'));
        }, 3000);
        pendingRequests.set(reqId, { resolve, reject, timeout });
      });
    }

    pumpFrameQueue();
    return promise;
  }

  function triggerAction(action) {
    void rpcCall('act', { action }, false);
  }

  // Upgrade navigator.clipboard so TailRemote's native sync reads/writes directly
  // against the OS clipboard buffer without browser permission or focus failures.
  class FallbackClipboardItem {
    constructor(items) {
      this._items = items || {};
      this.types = Object.keys(this._items);
    }
    async getType(type) {
      const v = this._items[type];
      const resolved = typeof v === 'function' ? await v() : await v;
      if (resolved instanceof Blob) return resolved;
      return new Blob([String(resolved ?? '')], { type });
    }
  }
  const ClipboardItemCtor = window.ClipboardItem || FallbackClipboardItem;
  if (!window.ClipboardItem) {
    try {
      window.ClipboardItem = FallbackClipboardItem;
    } catch {}
  }

  const nativeClipboard = navigator.clipboard;
  const origReadText =
    nativeClipboard && typeof nativeClipboard.readText === 'function'
      ? nativeClipboard.readText.bind(nativeClipboard)
      : null;
  const origRead =
    nativeClipboard && typeof nativeClipboard.read === 'function'
      ? nativeClipboard.read.bind(nativeClipboard)
      : null;

  const bridgedClipboard = {
    async readText() {
      try {
        const res = await rpcCall('cb-read', null, true);
        if (res && typeof res.text === 'string' && res.text.length > 0) {
          return res.text;
        }
      } catch {}
      if (origReadText) {
        try {
          return await origReadText();
        } catch {}
      }
      return '';
    },
    async read() {
      try {
        const res = await rpcCall('cb-read', null, true);
        const record = {};
        if (res && typeof res.text === 'string' && res.text.length > 0) {
          record['text/plain'] = new Blob([res.text], { type: 'text/plain' });
        }
        if (res && typeof res.png_base64 === 'string' && res.png_base64.length > 0) {
          const bytes = base64ToUint8Array(res.png_base64);
          record['image/png'] = new Blob([bytes], { type: 'image/png' });
        }
        if (Object.keys(record).length > 0) {
          return [new ClipboardItemCtor(record)];
        }
      } catch {}
      if (origRead) {
        try {
          return await origRead();
        } catch {}
      }
      return [];
    },
    async writeText(val) {
      const text = String(val ?? '');
      try {
        await rpcCall('cb-write', { text, png_base64: null }, true);
      } catch {}
    },
    async write(items) {
      try {
        const arr = Array.from(items || []);
        let text = null;
        let pngBase64 = null;
        for (const item of arr) {
          if (!item || !Array.isArray(item.types)) continue;
          if (item.types.includes('image/png') && !pngBase64) {
            const blob = await item.getType('image/png');
            const buf = await blob.arrayBuffer();
            pngBase64 = bytesToBase64(new Uint8Array(buf));
          }
          if (item.types.includes('text/plain') && text === null) {
            const blob = await item.getType('text/plain');
            text = await blob.text();
          }
        }
        if (text !== null || pngBase64 !== null) {
          await rpcCall('cb-write', { text, png_base64: pngBase64 }, true);
        }
      } catch {}
    },
    addEventListener() {},
    removeEventListener() {},
    dispatchEvent() {
      return false;
    },
  };

  // Clipboard switch. While it is off the page finds an empty clipboard, so Ctrl+V pastes what the
  // remote computer itself has copied, and text copied there does not reach this computer.
  // Reporting "empty" and "written" instead of failing keeps TailRemote from showing its own
  // paste and copy prompts.
  const SHARE_CLIPBOARD_KEY = '__tailremoteShareClipboard';
  let shareClipboard = __TAILREMOTE_INITIAL_SHARE_CLIPBOARD__;
  try {
    // "Try again" reloads the page. That must not turn sharing back on.
    const saved = sessionStorage.getItem(SHARE_CLIPBOARD_KEY);
    if (saved !== null) shareClipboard = saved === '1';
  } catch {}

  function setShareClipboard(on) {
    shareClipboard = on;
    try {
      sessionStorage.setItem(SHARE_CLIPBOARD_KEY, on ? '1' : '0');
    } catch {}
  }

  // A copy button pressed on the page itself is a deliberate copy and always works.
  const isCopyButtonClick = () => {
    const ev = window.event;
    return Boolean(ev && ev.type === 'click' && ev.isTrusted);
  };

  // Text last seen in the local clipboard, and text last sent by a right-click.
  let lastKnownText = '';
  let lastSentText = null;
  let lastSentAt = 0;
  // The local clipboard can only change while this window is not in use.
  let localMayHaveChanged = true;

  function gateClipboard(target) {
    const gated = {};
    for (const [name, emptyValue] of [['readText', () => ''], ['read', () => []]]) {
      if (typeof target[name] !== 'function') continue;
      const original = target[name].bind(target);
      gated[name] = async () => {
        if (!shareClipboard) return emptyValue();
        const result = await original();
        // It may have been switched off while the clipboard was being read.
        return shareClipboard ? result : emptyValue();
      };
    }
    for (const name of ['writeText', 'write']) {
      if (typeof target[name] !== 'function') continue;
      const original = target[name].bind(target);
      gated[name] = async (data) => {
        if (!shareClipboard && !isCopyButtonClick()) return;
        if (name === 'writeText') {
          // The host reports text we just sent back to us. Writing it again would strip the
          // formatting from what was copied here.
          if (data === lastSentText && Date.now() - lastSentAt < 3000) return;
          lastKnownText = String(data ?? '');
        }
        await original(data);
      };
    }
    return gated;
  }

  // TailRemote also takes the clipboard from the browser's paste event. Text boxes on the page,
  // such as the sign-in code, belong to this computer and keep working.
  window.addEventListener('paste', (ev) => {
    if (shareClipboard) return;
    if (ev.target instanceof HTMLInputElement) return;
    ev.preventDefault();
    ev.stopImmediatePropagation();
  }, true);

  const gatedClipboard = gateClipboard(NATIVE_HOST ? nativeClipboard || {} : bridgedClipboard);
  let patched = false;
  if (nativeClipboard) {
    try {
      Object.defineProperties(nativeClipboard, {
        readText: { value: gatedClipboard.readText, configurable: true },
        read: { value: gatedClipboard.read, configurable: true },
        writeText: { value: gatedClipboard.writeText, configurable: true },
        write: { value: gatedClipboard.write, configurable: true },
      });
      patched = true;
    } catch {}
  }
  if (!patched && !NATIVE_HOST) {
    try {
      Object.defineProperty(navigator, 'clipboard', {
        value: { ...bridgedClipboard, ...gatedClipboard },
        configurable: true,
      });
    } catch {}
  }

  // TailRemote sends the local clipboard only on a paste shortcut, so "Paste" in a right-click menu
  // of the remote computer would not know about it. Send new text when the right button goes down.
  // Text that is already known is not sent again: the remote computer may hold a newer copy.
  const markLocalMayHaveChanged = () => {
    localMayHaveChanged = true;
  };
  window.addEventListener('blur', markLocalMayHaveChanged);
  document.addEventListener('visibilitychange', markLocalMayHaveChanged);

  async function sendTextForRightClick() {
    if (!shareClipboard || !localMayHaveChanged) return;
    localMayHaveChanged = false;
    try {
      const text = await navigator.clipboard.readText();
      if (!text || text === lastKnownText || !shareClipboard) return;
      lastKnownText = text;
      lastSentText = text;
      lastSentAt = Date.now();
      const res = await fetch('/api/clipboard', {
        method: 'POST',
        cache: 'no-store',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ text }),
      });
      if (!res.ok) throw new Error('HTTP ' + res.status);
    } catch {
      // Try again on the next right-click.
      lastKnownText = '';
      lastSentText = null;
      localMayHaveChanged = true;
    }
  }

  const isOnRemoteScreen = (target) => {
    const stage = document.getElementById('stage');
    return Boolean(stage && target instanceof Node && stage.contains(target));
  };

  window.addEventListener('mousedown', (ev) => {
    if (ev.button === 2 && ev.isTrusted && isOnRemoteScreen(ev.target)) void sendTextForRightClick();
  }, true);

  // A Mac pastes with Cmd+V and ignores Ctrl+V. Press Cmd+V there when Ctrl+V is pressed here,
  // unless TailRemote's own "Swap Ctrl / Cmd" setting already does it.
  const LOCAL_IS_MAC = /Mac/i.test(navigator.platform || navigator.userAgent || '');
  let remoteIsMac = false;

  async function detectRemotePlatform() {
    try {
      const res = await fetch('/api/status', { cache: 'no-store' });
      if (res.ok) remoteIsMac = (await res.json()).platform === 'macos';
    } catch {}
  }
  // Media events do not bubble, but they can be captured. This fires for every new connection.
  document.addEventListener('loadeddata', () => void detectRemotePlatform(), true);

  function swapsCtrlAndCmd() {
    try {
      return localStorage.getItem('tailremote.swapCtrlCmd') === '1';
    } catch {
      return false;
    }
  }

  window.addEventListener('keydown', (ev) => {
    if (!ev.isTrusted || !ev.ctrlKey || ev.altKey || ev.metaKey || ev.shiftKey) return;
    if (ev.code === 'KeyC' || ev.code === 'KeyX') localMayHaveChanged = false;
    if (ev.code !== 'KeyV' || LOCAL_IS_MAC || !remoteIsMac || swapsCtrlAndCmd()) return;
    if (!isOnRemoteScreen(ev.target)) return;
    ev.preventDefault();
    ev.stopImmediatePropagation();
    if (ev.repeat) return;
    const send = (type, code, key, mods) =>
      ev.target.dispatchEvent(
        new KeyboardEvent(type, { code, key, ...mods, bubbles: true, cancelable: true })
      );
    send('keyup', 'ControlLeft', 'Control', {});
    send('keyup', 'ControlRight', 'Control', {});
    send('keydown', 'MetaLeft', 'Meta', { metaKey: true });
    send('keydown', 'KeyV', 'v', { metaKey: true });
    send('keyup', 'KeyV', 'v', { metaKey: true });
    send('keyup', 'MetaLeft', 'Meta', {});
  }, true);

  if (!NATIVE_HOST && navigator.permissions && typeof navigator.permissions.query === 'function') {
    const origPermQuery = navigator.permissions.query.bind(navigator.permissions);
    try {
      navigator.permissions.query = (desc) => {
        const name = desc && typeof desc.name === 'string' ? desc.name : '';
        if (name === 'clipboard-read' || name === 'clipboard-write') {
          return Promise.resolve({ state: 'granted', onchange: null });
        }
        return origPermQuery(desc);
      };
    } catch {}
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
      } else if (k === 'm') {
        e.preventDefault();
        e.stopPropagation();
        if (!e.repeat && toggleMenuFn) toggleMenuFn();
      }
    }
  }, true);

  let toggleMenuFn = null;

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
  let cursorOverlayApi = null;
  let hudHovered = false;
  let hudHostEl = null;

  function getOverlayMountRoot() {
    const fsEl = document.fullscreenElement;
    if (fsEl && fsEl.tagName !== 'VIDEO' && fsEl.tagName !== 'CANVAS') {
      return fsEl;
    }
    return document.documentElement || document.body;
  }

  function isMediaElementFullscreen() {
    const fsEl = document.fullscreenElement;
    return Boolean(fsEl && (fsEl.tagName === 'VIDEO' || fsEl.tagName === 'CANVAS'));
  }

  function setCursorOverlayHoveringHud(hovered) {
    hudHovered = hovered;
    if (cursorOverlayApi) {
      cursorOverlayApi.syncVisibility();
    }
  }

  function clearForcedInlineCursors() {
    const forced = document.querySelectorAll('[data-tr-cursor-forced]');
    for (const el of forced) {
      el.removeAttribute('data-tr-cursor-forced');
      if (el.style && el.style.getPropertyValue('cursor') === 'none') {
        el.style.removeProperty('cursor');
      }
    }
  }

  function forceStreamCursorNone(el) {
    if (
      !el ||
      el.nodeType !== 1 ||
      el.id === 'tailremote-hud-host' ||
      el.id === 'tailremote-cursor-overlay' ||
      !el.style
    ) {
      return;
    }
    const curVal = el.style.getPropertyValue('cursor');
    const curPrio = el.style.getPropertyPriority('cursor');
    if (curVal && (curVal !== 'none' || curPrio !== 'important')) {
      el.setAttribute('data-tr-cursor-forced', '1');
      el.style.setProperty('cursor', 'none', 'important');
    }
  }

  function mountCursorOverlay() {
    if (cursorOverlayApi) return cursorOverlayApi;
    const existing = document.getElementById('tailremote-cursor-overlay');
    if (existing) existing.remove();

    const host = document.createElement('div');
    host.id = 'tailremote-cursor-overlay';
    host.style.cssText =
      'position:fixed;inset:0;z-index:2147483646;pointer-events:none;display:none;overflow:hidden;';

    const shadow = host.attachShadow({ mode: 'closed' });
    const style = document.createElement('style');
    style.textContent = [
      '.tr-ptr{position:fixed;top:0;left:0;pointer-events:none;will-change:transform,opacity;margin:-1px 0 0 -1px;}',
      '.tr-arrow{display:block;width:22px;height:22px;filter:drop-shadow(0 1px 2px rgba(0,0,0,0.8));}',
    ].join('');

    const ptr = document.createElement('div');
    ptr.className = 'tr-ptr';

    const arrowSvg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    arrowSvg.setAttribute('viewBox', '0 0 24 24');
    arrowSvg.setAttribute('class', 'tr-arrow');
    const arrowPath = document.createElementNS('http://www.w3.org/2000/svg', 'path');
    arrowPath.setAttribute(
      'd',
      'M1.5 1.5 L1.5 19.5 L6.2 15.2 L9.6 22 L12.2 20.7 L8.8 13.9 L15.2 13.9 Z'
    );
    arrowPath.setAttribute('fill', '#ffffff');
    arrowPath.setAttribute('stroke', '#090d16');
    arrowPath.setAttribute('stroke-width', '1.6');
    arrowPath.setAttribute('stroke-linejoin', 'round');
    arrowSvg.appendChild(arrowPath);

    ptr.appendChild(arrowSvg);
    shadow.append(style, ptr);
    getOverlayMountRoot().appendChild(host);

    let px = Math.round(window.innerWidth / 2);
    let py = Math.round(window.innerHeight / 2);
    let insideWindow = true;
    let lastDrawnX = NaN;
    let lastDrawnY = NaN;
    let lastLockDeltaTs = 0;

    const syncVisibility = () => {
      const visible =
        showCursor &&
        !hudHovered &&
        !isMediaElementFullscreen() &&
        (insideWindow || Boolean(document.pointerLockElement));
      host.style.display = visible ? 'block' : 'none';
      if (visible && (px !== lastDrawnX || py !== lastDrawnY)) {
        lastDrawnX = px;
        lastDrawnY = py;
        ptr.style.transform = 'translate3d(' + px + 'px,' + py + 'px,0)';
      }
    };

    const updatePos = (x, y) => {
      const w = window.innerWidth || 1;
      const h = window.innerHeight || 1;
      px = Math.max(0, Math.min(w, x));
      py = Math.max(0, Math.min(h, y));
      insideWindow = true;
      if (!showCursor) return;
      if (host.style.display !== 'block' && !hudHovered && !isMediaElementFullscreen()) {
        host.style.display = 'block';
      }
      if (px !== lastDrawnX || py !== lastDrawnY) {
        lastDrawnX = px;
        lastDrawnY = py;
        ptr.style.transform = 'translate3d(' + px + 'px,' + py + 'px,0)';
      }
    };

    const onPointerMove = (ev) => {
      if (!showCursor) return;
      if (document.pointerLockElement) {
        const dx = ev.movementX || 0;
        const dy = ev.movementY || 0;
        if (dx !== 0 || dy !== 0) {
          lastLockDeltaTs = performance.now();
          updatePos(px + dx, py + dy);
        }
      } else if (typeof ev.clientX === 'number' && typeof ev.clientY === 'number') {
        updatePos(ev.clientX, ev.clientY);
      }
    };

    const onMouseMoveFallback = (ev) => {
      if (!showCursor) return;
      if (document.pointerLockElement) {
        const dx = ev.movementX || 0;
        const dy = ev.movementY || 0;
        if ((dx !== 0 || dy !== 0) && performance.now() - lastLockDeltaTs > 12) {
          updatePos(px + dx, py + dy);
        }
      } else if (typeof ev.clientX === 'number' && typeof ev.clientY === 'number') {
        updatePos(ev.clientX, ev.clientY);
      }
    };

    window.addEventListener('pointermove', onPointerMove, { capture: true, passive: true });
    window.addEventListener('mousemove', onMouseMoveFallback, { capture: true, passive: true });
    window.addEventListener(
      'pointerdown',
      (ev) => {
        if (!showCursor) return;
        if (!document.pointerLockElement && typeof ev.clientX === 'number' && typeof ev.clientY === 'number') {
          updatePos(ev.clientX, ev.clientY);
        }
      },
      { capture: true, passive: true }
    );
    document.addEventListener('pointerlockchange', syncVisibility);
    document.addEventListener('fullscreenchange', () => {
      const root = getOverlayMountRoot();
      if (root && hudHostEl && hudHostEl.parentNode !== root) {
        root.appendChild(hudHostEl);
      }
      if (cursorOverlayApi) {
        cursorOverlayApi.ensureMounted();
      }
      if (showCursor) {
        applyCursorStyle(true);
      }
    });
    document.addEventListener('mouseleave', () => {
      if (!document.pointerLockElement) {
        insideWindow = false;
        syncVisibility();
      }
    });
    document.addEventListener('mouseenter', (ev) => {
      insideWindow = true;
      if (typeof ev.clientX === 'number' && typeof ev.clientY === 'number') {
        updatePos(ev.clientX, ev.clientY);
      } else {
        syncVisibility();
      }
    });
    window.addEventListener('blur', () => {
      if (!document.pointerLockElement) {
        insideWindow = false;
        syncVisibility();
      }
    });

    cursorOverlayApi = {
      host,
      syncVisibility,
      ensureMounted() {
        const root = getOverlayMountRoot();
        if (root && host.parentNode !== root) {
          root.appendChild(host);
        }
        syncVisibility();
      },
    };
    return cursorOverlayApi;
  }

  function applyCursorStyle(enabled) {
    const styleId = 'tailremote-cursor-style';
    let styleEl = document.getElementById(styleId);
    const parent = document.head || document.documentElement;
    if (enabled) {
      const cssText = isMediaElementFullscreen()
        ? 'video:fullscreen, canvas:fullscreen { cursor: default !important; }'
        : 'html:root, html:root body, html:root body *:not(#tailremote-hud-host):not(#tailremote-cursor-overlay), ' +
          'html:root :fullscreen, html:root :fullscreen *:not(#tailremote-hud-host):not(#tailremote-cursor-overlay) ' +
          '{ cursor: none !important; }';

      if (!styleEl) {
        styleEl = document.createElement('style');
        styleEl.id = styleId;
        styleEl.textContent = cssText;
        if (parent) parent.appendChild(styleEl);
      } else {
        if (styleEl.textContent !== cssText) {
          styleEl.textContent = cssText;
        }
        if (parent && parent.lastElementChild !== styleEl) {
          parent.appendChild(styleEl);
        }
      }

      for (const el of document.querySelectorAll('video, canvas, [data-stage], [tabindex]')) {
        forceStreamCursorNone(el);
      }

      const overlay = mountCursorOverlay();
      if (overlay) overlay.ensureMounted();

      if (!cursorObserver && document.documentElement) {
        cursorObserver = new MutationObserver((mutations) => {
          if (!showCursor) return;
          const p = document.head || document.documentElement;
          const s = document.getElementById(styleId);
          if (s && p && p.lastElementChild !== s) {
            p.appendChild(s);
          }
          if (cursorOverlayApi) {
            cursorOverlayApi.ensureMounted();
          }
          for (const m of mutations) {
            if (m.type === 'attributes') {
              forceStreamCursorNone(m.target);
            } else if (m.type === 'childList') {
              for (const node of m.addedNodes) {
                if (node && node.nodeType === 1) {
                  forceStreamCursorNone(node);
                }
              }
            }
          }
        });
        cursorObserver.observe(document.documentElement, {
          attributes: true,
          childList: true,
          subtree: true,
          attributeFilter: ['style', 'class'],
        });
      }
    } else {
      if (styleEl) styleEl.remove();
      if (cursorObserver) {
        cursorObserver.disconnect();
        cursorObserver = null;
      }
      clearForcedInlineCursors();
      if (cursorOverlayApi) {
        cursorOverlayApi.syncVisibility();
      }
    }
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
    setTimeout(() => {
      const dropTarget = document.elementFromPoint(cx, cy) || target;
      dropTarget.dispatchEvent(makeDragEvt('dragover'));
      dropTarget.dispatchEvent(makeDragEvt('drop'));
    }, 40);
    return dt.files.length;
  }

  function mountHud() {
    if (document.getElementById('tailremote-hud-host')) return;
    const host = document.createElement('div');
    host.id = 'tailremote-hud-host';
    // The wrapper covers the window but ignores the pointer, so only the visible grip and the
    // open menu can ever take a click away from the remote screen.
    host.style.cssText =
      'position:fixed;inset:0;z-index:2147483647;pointer-events:none;cursor:auto !important;';

    const shadow = host.attachShadow({ mode: 'closed' });

    const grip = document.createElement('div');
    grip.title = isTr
      ? 'Tıkla: menü · Sürükle: taşı (Ctrl+Shift+M)'
      : 'Click: menu · Drag: move (Ctrl+Shift+M)';
    grip.style.cssText = [
      'position:absolute',
      'box-sizing:border-box',
      'background:rgba(9,13,22,0.85)',
      'border:1px solid rgba(148,163,184,0.55)',
      'box-shadow:0 2px 10px rgba(0,0,0,0.45)',
      'opacity:0',
      'pointer-events:none',
      'touch-action:none',
      'cursor:grab',
      'transition:opacity 0.16s ease',
    ].join(';');

    const bar = document.createElement('div');
    bar.style.cssText = [
      'position:absolute',
      'display:none',
      'align-items:stretch',
      'gap:6px',
      'padding:7px',
      'border-radius:10px',
      'background:rgba(9,13,22,0.92)',
      'border:1px solid rgba(148,163,184,0.28)',
      'font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,sans-serif',
      'font-size:12px',
      'color:#f1f5f9',
      'box-shadow:0 8px 24px rgba(0,0,0,0.45)',
      'pointer-events:auto',
      'cursor:default',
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

    const cursorBtn = mkBtn('', '#1e293b', isTr ? 'Yerel fare imlecini zorla' : 'Force local mouse cursor');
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
      applyCursorStyle(showCursor);
    });

    const clipBtn = mkBtn(
      '',
      '#1e293b',
      isTr
        ? 'Kopyala-yapıştırı iki bilgisayar arasında paylaş. Şifre kopyalarken kapatabilirsin.'
        : 'Share copy and paste between both computers. Turn it off while copying a password.'
    );
    const syncClipBtn = () => {
      clipBtn.textContent = isTr
        ? shareClipboard
          ? 'Pano: Açık'
          : 'Pano: Kapalı'
        : shareClipboard
          ? 'Clipboard: On'
          : 'Clipboard: Off';
      clipBtn.setAttribute('aria-pressed', String(shareClipboard));
      clipBtn.style.background = shareClipboard ? '#0369a1' : '#1e293b';
      clipBtn.style.borderColor = shareClipboard
        ? 'rgba(56,189,248,0.65)'
        : 'rgba(148,163,184,0.25)';
    };
    syncClipBtn();
    clipBtn.addEventListener('click', (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      setShareClipboard(!shareClipboard);
      syncClipBtn();
    });

    const fileBtn = mkBtn(
      isTr ? 'Dosya Paylaş' : 'Share File',
      '#1e293b',
      isTr ? 'Dosya sürükle-bırak veya seçerek sunucuya aktar' : 'Drag & drop or pick files to send to host'
    );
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
          isTr ? count + ' dosya sunucuya aktarıldı' : 'Dispatched ' + count + ' file(s) to host',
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

    bar.append(fileBtn, clipBtn, cursorBtn, fsBtn, dcBtn);

    // Shown while there is no picture, so a stuck connection always has a visible way out. It sits
    // at the bottom to leave TailRemote's own sign-in and error card in the centre free.
    const card = document.createElement('div');
    card.setAttribute('role', 'status');
    card.style.cssText = [
      'position:absolute',
      'left:50%',
      'bottom:32px',
      'transform:translateX(-50%)',
      'box-sizing:border-box',
      'max-width:calc(100% - 24px)',
      'display:none',
      'flex-direction:column',
      'align-items:center',
      'gap:12px',
      'padding:16px 20px',
      'border-radius:12px',
      'background:rgba(9,13,22,0.96)',
      'border:1px solid rgba(148,163,184,0.45)',
      'font-family:-apple-system,BlinkMacSystemFont,"Segoe UI",Roboto,sans-serif',
      'font-size:15px',
      'line-height:1.4',
      'text-align:center',
      'color:#f1f5f9',
      'box-shadow:0 8px 24px rgba(0,0,0,0.45)',
      'pointer-events:auto',
      'cursor:default',
    ].join(';');
    const cardText = document.createElement('div');
    const cardButtons = document.createElement('div');
    cardButtons.style.cssText = 'display:flex;flex-wrap:wrap;justify-content:center;gap:10px;';
    const retryBtn = mkBtn(isTr ? 'Yeniden dene' : 'Try again', '#1e293b');
    const closeBtn = mkBtn(isTr ? '✕ Bağlantıyı kapat' : '✕ Close connection', '#dc2626', 'Ctrl+Shift+D');
    for (const b of [retryBtn, closeBtn]) {
      b.style.fontSize = '15px';
      b.style.padding = '9px 18px';
    }
    retryBtn.addEventListener('click', () => {
      // On Linux the page may still be the local start page, so the app loads the host again.
      if (NATIVE_HOST) triggerAction('retry');
      else location.reload();
    });
    closeBtn.addEventListener('click', () => triggerAction('disconnect'));
    cardButtons.append(retryBtn, closeBtn);
    card.append(cardText, cardButtons);

    const CARD_DELAY_MS = 1500;
    const NO_PICTURE_MS = 20000;
    let waitingSince = Date.now();
    let hadPicture = false;

    const isShown = (el) => el.getClientRects().length > 0;
    function hasPicture() {
      const connection = document.getElementById('connection');
      if (connection && isShown(connection)) return false;
      return Array.from(document.querySelectorAll('video')).some(
        (v) => v.videoWidth > 0 && v.readyState >= 2
      );
    }

    function checkPicture() {
      if (hasPicture()) {
        card.style.display = 'none';
        waitingSince = null;
        if (!hadPicture) {
          hadPicture = true;
          // Not earlier: until then the window keeps its normal title bar and close button.
          if (START_FULLSCREEN) triggerAction('enter-fullscreen');
        }
        return;
      }
      // The host is asking for a code or password: that takes as long as the user needs.
      const asking = Array.from(document.querySelectorAll('form input')).some(isShown);
      if (waitingSince === null || asking) waitingSince = Date.now();
      const waited = Date.now() - waitingSince;
      const failed = waited >= NO_PICTURE_MS;
      if (asking) {
        cardText.textContent = isTr ? 'Uzak bilgisayar giriş bekliyor' : 'The remote computer is waiting for sign-in';
      } else if (failed) {
        cardText.textContent = isTr
          ? 'Uzak bilgisayardan görüntü gelmiyor. Ekranı takılmış olabilir.'
          : 'No picture from the remote computer. Its screen may be stuck.';
      } else {
        const seconds = Math.floor(waited / 1000);
        cardText.textContent = isTr ? `Bağlanıyor… ${seconds} sn` : `Connecting… ${seconds} s`;
      }
      retryBtn.style.display = failed ? '' : 'none';
      card.style.borderColor = failed ? 'rgba(239,68,68,0.75)' : 'rgba(148,163,184,0.45)';
      if (asking || waited >= CARD_DELAY_MS) card.style.display = 'flex';
    }
    checkPicture();
    setInterval(checkPicture, 500);

    const toastEl = document.createElement('div');
    toastEl.style.cssText = [
      'position:absolute',
      'left:50%',
      'bottom:28px',
      'transform:translateX(-50%)',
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

    shadow.append(grip, bar, card, toastEl, fileInput);

    const GRIP_LONG = 52;
    const GRIP_THICK = 12;
    const NEAR_PX = 110;
    let edge = MENU_POSITION.edge;
    let pos = MENU_POSITION.pos;
    let menuOpen = false;
    let nearGrip = false;
    let drag = null;
    let introVisible = true;
    let closeTimer = null;

    const clamp = (v, lo, hi) => Math.max(lo, Math.min(Math.max(lo, hi), v));
    const isSide = () => edge === 'left' || edge === 'right';

    // TailRemote's own toolbar lives at the top centre; keep our grip out of that area.
    function avoidTopCentre(x, w) {
      const keepOut = Math.min(440, w / 2 - GRIP_LONG);
      if (edge !== 'top' || Math.abs(x - w / 2) >= keepOut) return x;
      return x < w / 2 ? w / 2 - keepOut : w / 2 + keepOut;
    }

    function gripCentre() {
      const w = window.innerWidth;
      const h = window.innerHeight;
      const half = GRIP_LONG / 2;
      if (isSide()) {
        return {
          x: edge === 'left' ? GRIP_THICK / 2 : w - GRIP_THICK / 2,
          y: clamp(pos * h, half, h - half),
        };
      }
      return {
        x: clamp(avoidTopCentre(pos * w, w), half, w - half),
        y: edge === 'top' ? GRIP_THICK / 2 : h - GRIP_THICK / 2,
      };
    }

    function syncGrip() {
      const visible = introVisible || nearGrip || menuOpen || drag !== null;
      grip.style.opacity = visible ? '0.9' : '0';
      grip.style.pointerEvents = visible ? 'auto' : 'none';
    }

    function layout() {
      const w = window.innerWidth;
      const h = window.innerHeight;
      const c = gripCentre();
      const gw = isSide() ? GRIP_THICK : GRIP_LONG;
      const gh = isSide() ? GRIP_LONG : GRIP_THICK;
      grip.style.width = gw + 'px';
      grip.style.height = gh + 'px';
      grip.style.left = c.x - gw / 2 + 'px';
      grip.style.top = c.y - gh / 2 + 'px';
      grip.style.borderRadius = {
        left: '0 8px 8px 0',
        right: '8px 0 0 8px',
        top: '0 0 8px 8px',
        bottom: '8px 8px 0 0',
      }[edge];

      bar.style.flexDirection = isSide() ? 'column' : 'row';
      if (!menuOpen) return;
      const bw = bar.offsetWidth;
      const bh = bar.offsetHeight;
      const gap = GRIP_THICK + 6;
      const x = isSide() ? (edge === 'left' ? gap : w - gap - bw) : c.x - bw / 2;
      const y = isSide() ? c.y - bh / 2 : edge === 'top' ? gap : h - gap - bh;
      bar.style.left = clamp(x, 6, w - bw - 6) + 'px';
      bar.style.top = clamp(y, 6, h - bh - 6) + 'px';
    }

    function setMenuOpen(open) {
      clearTimeout(closeTimer);
      menuOpen = open;
      bar.style.display = open ? 'flex' : 'none';
      if (!open) setCursorOverlayHoveringHud(false);
      layout();
      syncGrip();
    }

    toggleMenuFn = () => {
      // A captured pointer (games) could never reach the menu.
      if (!menuOpen && document.pointerLockElement) document.exitPointerLock();
      setMenuOpen(!menuOpen);
    };

    // Keep keyboard focus on the remote screen and clicks out of TailRemote's own handlers.
    for (const el of [grip, bar, card]) {
      el.addEventListener('mousedown', (ev) => {
        ev.preventDefault();
        ev.stopPropagation();
      });
      for (const type of ['pointerdown', 'click', 'dblclick', 'contextmenu', 'wheel']) {
        el.addEventListener(type, (ev) => ev.stopPropagation());
      }
      el.addEventListener('mouseenter', () => {
        clearTimeout(closeTimer);
        setCursorOverlayHoveringHud(true);
      });
      el.addEventListener('mouseleave', () => {
        setCursorOverlayHoveringHud(false);
        clearTimeout(closeTimer);
        if (menuOpen && !drag) closeTimer = setTimeout(() => setMenuOpen(false), 1500);
      });
    }

    grip.addEventListener('pointerdown', (ev) => {
      if (ev.button !== 0) return;
      grip.setPointerCapture(ev.pointerId);
      drag = { x: ev.clientX, y: ev.clientY, moved: false };
    });
    grip.addEventListener('pointermove', (ev) => {
      if (!drag) return;
      if (!drag.moved && Math.hypot(ev.clientX - drag.x, ev.clientY - drag.y) < 5) return;
      if (!drag.moved) {
        drag.moved = true;
        grip.style.cursor = 'grabbing';
        setMenuOpen(false);
      }
      const w = window.innerWidth || 1;
      const h = window.innerHeight || 1;
      const x = clamp(ev.clientX, 0, w);
      const y = clamp(ev.clientY, 0, h);
      const distance = { left: x, right: w - x, top: y, bottom: h - y };
      edge = Object.keys(distance).reduce((a, b) => (distance[b] < distance[a] ? b : a));
      pos = isSide() ? y / h : x / w;
      layout();
    });
    const endDrag = (ev) => {
      if (!drag) return;
      const moved = drag.moved;
      drag = null;
      grip.style.cursor = 'grab';
      if (moved) {
        void rpcCall('menu-pos', { edge, pos }, false);
      } else if (ev.type === 'pointerup') {
        setMenuOpen(!menuOpen);
      }
      syncGrip();
    };
    grip.addEventListener('pointerup', endDrag);
    grip.addEventListener('pointercancel', endDrag);

    window.addEventListener('pointerdown', (ev) => {
      if (menuOpen && !ev.composedPath().includes(host)) setMenuOpen(false);
    }, { capture: true, passive: true });
    window.addEventListener('mousemove', (ev) => {
      if (document.pointerLockElement) return;
      const c = gripCentre();
      const near = Math.hypot(ev.clientX - c.x, ev.clientY - c.y) <= NEAR_PX;
      if (near !== nearGrip) {
        nearGrip = near;
        syncGrip();
      }
    }, { capture: true, passive: true });
    window.addEventListener('resize', layout);
    document.addEventListener('pointerlockchange', () => {
      nearGrip = false;
      syncGrip();
    });

    layout();
    syncGrip();
    // Show the grip briefly after connecting so it can be found.
    setTimeout(() => {
      introVisible = false;
      syncGrip();
    }, 6000);

    hudHostEl = host;
    getOverlayMountRoot().appendChild(host);
    applyCursorStyle(showCursor);
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', mountHud, { once: true });
  } else {
    mountHud();
  }
})();
"###;

#[cfg(not(target_os = "linux"))]
#[derive(Default)]
struct RpcChunkBuffer {
    op: String,
    total: usize,
    parts: Vec<Option<String>>,
}

#[cfg(not(target_os = "linux"))]
struct RpcSession {
    secret: String,
    cb_name: String,
    chunks: HashMap<u64, RpcChunkBuffer>,
}

#[derive(Default)]
pub struct SessionState {
    pub active_viewer_label: Mutex<Option<String>>,
    pub last_fullscreen_toggle: Mutex<Option<Instant>>,
    pub loopback_proxies: Mutex<HashMap<String, tauri::async_runtime::JoinHandle<()>>>,
    #[cfg(not(target_os = "linux"))]
    rpc_sessions: Mutex<HashMap<String, RpcSession>>,
}

fn is_loopback_host(host: &str) -> bool {
    let trimmed = host.trim().trim_start_matches('[').trim_end_matches(']');
    trimmed.eq_ignore_ascii_case("localhost") || trimmed == "127.0.0.1" || trimmed == "::1"
}

pub(crate) fn stop_loopback_proxy(app: &AppHandle, label: &str) {
    if let Some(state) = app.try_state::<SessionState>() {
        if let Ok(mut map) = state.loopback_proxies.lock() {
            if let Some(handle) = map.remove(label) {
                handle.abort();
            }
        }
    }
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|idx| idx + 4)
}

/// Rewrites `Host`, `Origin`, and `Referer` headers from `127.0.0.1:<local_port>`
/// to `<remote_target>` so TailRemote's same-origin / CSRF / host checks accept
/// requests arriving via the local Secure-Context proxy.
fn rewrite_proxy_request_headers(
    header_bytes: &[u8],
    local_port: u16,
    remote_target: &str,
) -> (Vec<u8>, Option<usize>, bool) {
    let raw = String::from_utf8_lossy(header_bytes);
    let mut lines = raw.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let local_authority = format!("127.0.0.1:{local_port}");
    let localhost_authority = format!("localhost:{local_port}");
    let local_origin = format!("http://{local_authority}");
    let localhost_origin = format!("http://{localhost_authority}");
    let remote_origin = format!("http://{remote_target}");

    let mut out = String::with_capacity(header_bytes.len() + 64);
    out.push_str(request_line);
    out.push_str("\r\n");

    let mut content_length: Option<usize> = None;
    let mut passthrough_stream = false;

    for line in lines {
        if line.is_empty() {
            continue;
        }
        if let Some((name, val)) = line.split_once(':') {
            let lower = name.trim().to_ascii_lowercase();
            let val_trimmed = val.trim();
            match lower.as_str() {
                "host" => {
                    out.push_str("Host: ");
                    out.push_str(remote_target);
                    out.push_str("\r\n");
                }
                "origin" => {
                    out.push_str("Origin: ");
                    if val_trimmed.eq_ignore_ascii_case(&local_origin)
                        || val_trimmed.eq_ignore_ascii_case(&localhost_origin)
                    {
                        out.push_str(&remote_origin);
                    } else {
                        out.push_str(val_trimmed);
                    }
                    out.push_str("\r\n");
                }
                "referer" => {
                    out.push_str("Referer: ");
                    if let Some(rest) = val_trimmed.strip_prefix(&local_origin) {
                        out.push_str(&remote_origin);
                        out.push_str(rest);
                    } else if let Some(rest) = val_trimmed.strip_prefix(&localhost_origin) {
                        out.push_str(&remote_origin);
                        out.push_str(rest);
                    } else {
                        out.push_str(val_trimmed);
                    }
                    out.push_str("\r\n");
                }
                "content-length" => {
                    if let Ok(len) = val_trimmed.parse::<usize>() {
                        content_length = Some(len);
                    }
                    out.push_str(line);
                    out.push_str("\r\n");
                }
                "upgrade" => {
                    passthrough_stream = true;
                    out.push_str(line);
                    out.push_str("\r\n");
                }
                "transfer-encoding" => {
                    if val_trimmed.to_ascii_lowercase().contains("chunked") {
                        passthrough_stream = true;
                    }
                    out.push_str(line);
                    out.push_str("\r\n");
                }
                _ => {
                    out.push_str(line);
                    out.push_str("\r\n");
                }
            }
        } else {
            out.push_str(line);
            out.push_str("\r\n");
        }
    }
    out.push_str("\r\n");

    (out.into_bytes(), content_length, passthrough_stream)
}

async fn forward_proxy_connection(
    inbound: tokio::net::TcpStream,
    outbound: tokio::net::TcpStream,
    local_port: u16,
    remote_target: String,
) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let (mut in_r, mut in_w) = inbound.into_split();
    let (mut out_r, mut out_w) = outbound.into_split();

    let resp_task = tauri::async_runtime::spawn(async move {
        let _ = tokio::io::copy(&mut out_r, &mut in_w).await;
    });

    let mut pending = Vec::<u8>::with_capacity(8192);
    let mut tmp = [0u8; 8192];

    loop {
        let header_end = loop {
            if let Some(end) = find_header_end(&pending) {
                break Some(end);
            }
            if pending.len() > 32 * 1024 {
                break None;
            }
            match in_r.read(&mut tmp).await {
                Ok(0) | Err(_) => break None,
                Ok(n) => pending.extend_from_slice(&tmp[..n]),
            }
        };

        let Some(end) = header_end else {
            if !pending.is_empty() {
                let _ = out_w.write_all(&pending).await;
            }
            let _ = tokio::io::copy(&mut in_r, &mut out_w).await;
            break;
        };

        let header_bytes = &pending[..end];
        let (rewritten, content_length, passthrough) =
            rewrite_proxy_request_headers(header_bytes, local_port, &remote_target);

        if out_w.write_all(&rewritten).await.is_err() {
            break;
        }

        let mut leftover = pending.split_off(end);
        pending.clear();

        if passthrough {
            if !leftover.is_empty() && out_w.write_all(&leftover).await.is_err() {
                break;
            }
            let _ = tokio::io::copy(&mut in_r, &mut out_w).await;
            break;
        }

        let body_len = content_length.unwrap_or(0);
        if body_len > 0 {
            if leftover.len() >= body_len {
                if out_w.write_all(&leftover[..body_len]).await.is_err() {
                    break;
                }
                pending = leftover.split_off(body_len);
            } else {
                if !leftover.is_empty() && out_w.write_all(&leftover).await.is_err() {
                    break;
                }
                let remaining = (body_len - leftover.len()) as u64;
                let mut take = (&mut in_r).take(remaining);
                if tokio::io::copy(&mut take, &mut out_w).await.is_err() {
                    break;
                }
            }
        } else {
            pending = leftover;
        }
    }

    let _ = out_w.shutdown().await;
    let _ = resp_task.await;
}

/// Browsers and native WebViews (WebKitGTK, WebView2, WKWebView) restrict `RTCPeerConnection`
/// and `navigator.clipboard` to Secure Contexts (`https://` or `127.0.0.1`/`localhost`).
/// For plain `http://` LAN hosts, this local proxy serves signaling/page over `127.0.0.1`
/// and rewrites `Host`/`Origin`/`Referer` to the remote host while WebRTC media UDP flows P2P.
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
        while let Ok((inbound, _)) = listener.accept().await {
            let target = remote_target.clone();
            tauri::async_runtime::spawn(async move {
                if let Ok(outbound) = tokio::net::TcpStream::connect(&target).await {
                    forward_proxy_connection(inbound, outbound, local_port, target).await;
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

pub fn has_open_viewer(app: &AppHandle) -> bool {
    #[cfg(target_os = "linux")]
    if app.state::<crate::linux_viewer::LinuxViewers>().any_open() {
        return true;
    }
    app.webview_windows().keys().any(|label| is_viewer_label(label))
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

pub(crate) fn focus_launcher_window(app: &AppHandle) {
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
    // The Chrome viewer lives only as long as this process, so closing the launcher during a
    // session hides it. It comes back when the session ends.
    #[cfg(target_os = "linux")]
    if let WindowEvent::CloseRequested { api, .. } = event {
        if label == "main" && has_open_viewer(window.app_handle()) {
            api.prevent_close();
            let _ = window.hide();
        }
    }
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
            #[cfg(not(target_os = "linux"))]
            if let Some(state) = app.try_state::<SessionState>() {
                if let Ok(mut map) = state.rpc_sessions.lock() {
                    map.remove(label);
                }
            }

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

#[cfg(not(target_os = "linux"))]
fn send_rpc_reply(
    win: &WebviewWindow,
    cb_name: &str,
    ack: u64,
    req_id: Option<u64>,
    data: Option<serde_json::Value>,
    error: Option<String>,
) {
    let mut payload = serde_json::Map::new();
    payload.insert("ack".to_string(), serde_json::json!(ack));
    if let Some(id) = req_id {
        payload.insert("id".to_string(), serde_json::json!(id));
    }
    if let Some(d) = data {
        payload.insert("data".to_string(), d);
    }
    if let Some(err) = error {
        payload.insert("error".to_string(), serde_json::json!(err));
    }

    if let (Ok(cb_json), Ok(msg_json)) = (
        serde_json::to_string(cb_name),
        serde_json::to_string(&serde_json::Value::Object(payload)),
    ) {
        let js = format!("window[{cb_json}] && window[{cb_json}]({msg_json});");
        let _ = win.eval(js);
    }
}

#[cfg(not(target_os = "linux"))]
fn dispatch_rpc_command(
    win: WebviewWindow,
    cb_name: String,
    frame_id: u64,
    req_id: u64,
    op: &str,
    b64_payload: &str,
) {
    let decoded = if b64_payload.is_empty() {
        Ok(Vec::new())
    } else {
        clipboard::base64_decode(b64_payload)
    };

    match op {
        "act" => {
            send_rpc_reply(&win, &cb_name, frame_id, None, None, None);
            if let Ok(bytes) = decoded {
                if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                    let action = val.get("action").and_then(|v| v.as_str()).unwrap_or("");
                    match action {
                        "toggle-fullscreen" => {
                            toggle_viewer_fullscreen(win.app_handle(), Some(win.label()));
                        }
                        // Sent by the page when the first picture arrives.
                        "enter-fullscreen" => {
                            let _ = win.set_fullscreen(true);
                        }
                        "disconnect" => {
                            disconnect_viewer(win.app_handle(), Some(win.label()));
                        }
                        _ => {}
                    }
                }
            }
        }
        "menu-pos" => {
            send_rpc_reply(&win, &cb_name, frame_id, None, None, None);
            let parsed = decoded.and_then(|bytes| {
                serde_json::from_slice::<storage::MenuPosition>(&bytes).map_err(|e| e.to_string())
            });
            if let Err(err) =
                parsed.and_then(|pos| storage::save_menu_position(win.app_handle(), pos))
            {
                eprintln!("Menü konumu kaydedilemedi: {err}");
            }
        }
        "cb-read" => {
            let app = win.app_handle().clone();
            tauri::async_runtime::spawn(async move {
                match clipboard::read_clipboard(&app).await {
                    Ok(data) => {
                        let json_data = serde_json::to_value(data).ok();
                        send_rpc_reply(&win, &cb_name, frame_id, Some(req_id), json_data, None);
                    }
                    Err(err) => {
                        send_rpc_reply(&win, &cb_name, frame_id, Some(req_id), None, Some(err));
                    }
                }
            });
        }
        "cb-write" => {
            let bytes = match decoded {
                Ok(b) => b,
                Err(err) => {
                    send_rpc_reply(&win, &cb_name, frame_id, Some(req_id), None, Some(err));
                    return;
                }
            };
            let payload: ClipboardData = match serde_json::from_slice(&bytes) {
                Ok(p) => p,
                Err(err) => {
                    send_rpc_reply(
                        &win,
                        &cb_name,
                        frame_id,
                        Some(req_id),
                        None,
                        Some(format!("Geçersiz pano yükü: {err}")),
                    );
                    return;
                }
            };
            let app = win.app_handle().clone();
            tauri::async_runtime::spawn(async move {
                match clipboard::write_clipboard(&app, payload.text, payload.png_base64).await {
                    Ok(()) => {
                        send_rpc_reply(
                            &win,
                            &cb_name,
                            frame_id,
                            Some(req_id),
                            Some(serde_json::json!(true)),
                            None,
                        );
                    }
                    Err(err) => {
                        send_rpc_reply(&win, &cb_name, frame_id, Some(req_id), None, Some(err));
                    }
                }
            });
        }
        _ => {
            send_rpc_reply(&win, &cb_name, frame_id, None, None, None);
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn handle_viewer_title_rpc(win: WebviewWindow, title: &str) {
    let app = win.app_handle();
    let label = win.label().to_string();

    if let Some(rest) = title.strip_prefix("__TR_RPC__:") {
        let mut parts = rest.splitn(5, ':');
        let (Some(secret), Some(frame_s), Some(req_s), Some(op), Some(b64)) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            return;
        };
        let (Ok(frame_id), Ok(req_id)) = (frame_s.parse::<u64>(), req_s.parse::<u64>()) else {
            return;
        };

        let cb_name = {
            let Some(state) = app.try_state::<SessionState>() else {
                return;
            };
            let Ok(guard) = state.rpc_sessions.lock() else {
                return;
            };
            let Some(session) = guard.get(&label) else {
                return;
            };
            if session.secret != secret {
                return;
            }
            session.cb_name.clone()
        };

        dispatch_rpc_command(win, cb_name, frame_id, req_id, op, b64);
        return;
    }

    if let Some(rest) = title.strip_prefix("__TR_CHUNK__:") {
        let mut parts = rest.splitn(6, ':');
        let (Some(secret), Some(frame_s), Some(req_s), Some(idx_total), Some(op), Some(chunk)) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            return;
        };
        let (Ok(frame_id), Ok(req_id)) = (frame_s.parse::<u64>(), req_s.parse::<u64>()) else {
            return;
        };
        let mut it = idx_total.splitn(2, '/');
        let (Some(idx_s), Some(total_s)) = (it.next(), it.next()) else {
            return;
        };
        let (Ok(idx), Ok(total)) = (idx_s.parse::<usize>(), total_s.parse::<usize>()) else {
            return;
        };
        if total == 0 || total > 1024 || idx >= total {
            return;
        }

        let completed: Option<(String, String, String)> = {
            let Some(state) = app.try_state::<SessionState>() else {
                return;
            };
            let Ok(mut guard) = state.rpc_sessions.lock() else {
                return;
            };
            let Some(session) = guard.get_mut(&label) else {
                return;
            };
            if session.secret != secret {
                return;
            }
            let cb_name = session.cb_name.clone();
            let buf = session.chunks.entry(req_id).or_insert_with(|| RpcChunkBuffer {
                op: op.to_string(),
                total,
                parts: vec![None; total],
            });
            if buf.total != total || idx >= buf.parts.len() {
                session.chunks.remove(&req_id);
                return;
            }
            buf.parts[idx] = Some(chunk.to_string());

            if buf.parts.iter().all(|p| p.is_some()) {
                let done = session.chunks.remove(&req_id).unwrap();
                let full_b64: String = done.parts.into_iter().flatten().collect();
                Some((cb_name, done.op, full_b64))
            } else {
                send_rpc_reply(&win, &cb_name, frame_id, None, None, None);
                None
            }
        };

        if let Some((cb_name, done_op, full_b64)) = completed {
            dispatch_rpc_command(win, cb_name, frame_id, req_id, &done_op, &full_b64);
        }
    }
}

#[derive(Debug, serde::Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum OpenOutcome {
    Opened,
    /// The host's certificate differs from the remembered one. Nothing was opened.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    CertificateChanged { key: String },
}

/// Opens a native remote desktop WebView window for the selected TailRemote host.
/// `trust_key` is a changed certificate key the user has just accepted.
#[tauri::command]
pub async fn open_remote_session(
    app: AppHandle,
    host: HostConfig,
    trust_key: Option<String>,
) -> Result<OpenOutcome, String> {
    let host = host.normalized()?;
    let target_url = host.build_url()?;

    if crate::updater::is_applying() {
        return Err("Güncelleme uygulanıyor; uygulama birazdan yeniden açılacak.".to_string());
    }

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

    #[cfg(target_os = "linux")]
    if crate::linux_viewer::focus_existing(&app, &label) {
        return Ok(OpenOutcome::Opened);
    }
    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.unminimize();
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(OpenOutcome::Opened);
    }

    #[cfg(any(target_os = "windows", target_os = "linux"))]
    let accepted_key = match crate::certs::check(&app, &host, trust_key).await? {
        crate::certs::CertCheck::Accept(key) => key,
        crate::certs::CertCheck::Changed(key) => {
            return Ok(OpenOutcome::CertificateChanged { key })
        }
    };
    #[cfg(target_os = "macos")]
    let _ = trust_key;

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

    let rpc_secret = uuid::Uuid::new_v4().simple().to_string();
    let rpc_cb_name = format!("__trRpcCb_{}", &rpc_secret[..12]);
    let secret_json = serde_json::to_string(&rpc_secret).unwrap_or_else(|_| "\"\"".to_string());
    let cb_json = serde_json::to_string(&rpc_cb_name).unwrap_or_else(|_| "\"\"".to_string());
    let menu_json = serde_json::to_string(&storage::load_menu_position(&app))
        .map_err(|e| format!("Menü konumu hazırlanamadı: {e}"))?;
    let init_script = VIEWER_INIT_SCRIPT
        .replace(
            "__TAILREMOTE_INITIAL_SHOW_CURSOR__",
            if host.show_cursor { "true" } else { "false" },
        )
        .replace(
            "__TAILREMOTE_INITIAL_SHARE_CLIPBOARD__",
            if host.share_clipboard { "true" } else { "false" },
        )
        .replace(
            "__TAILREMOTE_START_FULLSCREEN__",
            if host.start_fullscreen { "true" } else { "false" },
        )
        .replace("__TAILREMOTE_MENU_POSITION__", &menu_json)
        .replace("__TAILREMOTE_RPC_SECRET__", &secret_json)
        .replace("__TAILREMOTE_RPC_CB__", &cb_json);

    #[cfg(target_os = "linux")]
    {
        let request = crate::linux_viewer::ViewerRequest {
            label: label.clone(),
            url: target_url,
            init_script,
            accepted_key,
        };
        crate::linux_viewer::open(app.clone(), request)
            .await
            .inspect_err(|_| stop_loopback_proxy(&app, &label))
            .map(|()| OpenOutcome::Opened)
    }

    #[cfg(not(target_os = "linux"))]
    {
    if let Some(state) = app.try_state::<SessionState>() {
        if let Ok(mut map) = state.rpc_sessions.lock() {
            map.insert(
                label.clone(),
                RpcSession {
                    secret: rpc_secret.clone(),
                    cb_name: rpc_cb_name.clone(),
                    chunks: HashMap::new(),
                },
            );
        }
    }
        #[cfg(not(target_os = "windows"))]
        let accepted_key = None;
        open_webview_viewer(&app, &host, label, target_url, init_script, accepted_key)
            .map(|()| OpenOutcome::Opened)
    }
}

/// Opens the viewer as a Tauri webview window (WebView2 on Windows, WKWebView on macOS).
#[cfg(not(target_os = "linux"))]
fn open_webview_viewer(
    app: &AppHandle,
    host: &HostConfig,
    label: String,
    target_url: url::Url,
    init_script: String,
    accepted_key: Option<String>,
) -> Result<(), String> {
    #[cfg(not(target_os = "windows"))]
    let _ = accepted_key;
    let window_title = format!("TailRemote - {}", host.name);
    let nav_app = app.clone();
    let nav_label = label.clone();

    #[allow(unused_mut)]
    let mut builder = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(target_url))
        .title(&window_title)
        .inner_size(1280.0, 800.0)
        .min_inner_size(640.0, 400.0)
        .center()
        .decorations(true)
        .browser_accelerator_keys(false)
        .disable_drag_drop_handler()
        .enable_clipboard_access()
        .initialization_script(init_script)
        .on_document_title_changed(|win, title| {
            handle_viewer_title_rpc(win, &title);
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
            | PermissionKind::DisplayCapture
            | PermissionKind::MediaKeySystemAccess
            | PermissionKind::WindowManagement
            | PermissionKind::Notifications => PermissionResponse::Allow,
            // TailRemote never uses them.
            PermissionKind::Camera | PermissionKind::Microphone => PermissionResponse::Deny,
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
        let data_dir = app
            .path()
            .app_local_data_dir()
            .map_err(|e| format!("Yerel veri klasörü alınamadı: {e}"))?;
        // Windows sharing a profile must also share their browser arguments, so a host with its
        // own accepted key needs its own profile.
        let (viewer_profile_dir, browser_args) = match &accepted_key {
            Some(key) => (
                data_dir.join("viewer-profiles").join(&label),
                format!("{VIEWER_WEBVIEW2_ARGS} --ignore-certificate-errors-spki-list={key}"),
            ),
            None => (data_dir.join("viewer-profile"), VIEWER_WEBVIEW2_ARGS.to_string()),
        };

        std::fs::create_dir_all(&viewer_profile_dir)
            .map_err(|e| format!("WebView2 profil klasörü oluşturulamadı: {e}"))?;

        builder = builder
            .data_directory(viewer_profile_dir)
            .additional_browser_args(&browser_args);
    }

    let viewer = builder.build().map_err(|e| {
        stop_loopback_proxy(app, &label);
        if let Some(state) = app.try_state::<SessionState>() {
            if let Ok(mut map) = state.rpc_sessions.lock() {
                map.remove(&label);
            }
        }
        format!("Uzak masaüstü penceresi açılamadı: {e}")
    })?;

    if let Some(state) = app.try_state::<SessionState>() {
        if let Ok(mut guard) = state.active_viewer_label.lock() {
            *guard = Some(label);
        }
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    register_viewer_shortcuts(app);

    let _ = viewer.set_focus();

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::rewrite_proxy_request_headers;

    #[test]
    fn rewrites_loopback_host_origin_and_referer() {
        let req = b"POST /api/transfer HTTP/1.1\r\nHost: 127.0.0.1:54321\r\nOrigin: http://127.0.0.1:54321\r\nReferer: http://127.0.0.1:54321/display/DISPLAY1\r\nContent-Length: 128\r\n\r\n";
        let (out, len, passthrough) = rewrite_proxy_request_headers(req, 54321, "192.168.1.50:7444");
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("Host: 192.168.1.50:7444\r\n"));
        assert!(text.contains("Origin: http://192.168.1.50:7444\r\n"));
        assert!(text.contains("Referer: http://192.168.1.50:7444/display/DISPLAY1\r\n"));
        assert_eq!(len, Some(128));
        assert!(!passthrough);
    }

    #[test]
    fn marks_websocket_upgrade_for_passthrough() {
        let req = b"GET /ws HTTP/1.1\r\nHost: 127.0.0.1:54321\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n";
        let (_, _, passthrough) = rewrite_proxy_request_headers(req, 54321, "192.168.1.50:7444");
        assert!(passthrough);
    }
}
