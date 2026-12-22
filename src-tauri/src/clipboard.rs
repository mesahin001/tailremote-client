use serde::{Deserialize, Serialize};
use tauri::AppHandle;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ClipboardData {
    pub text: Option<String>,
    pub png_base64: Option<String>,
}

const B64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;

        out.push(B64_TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(B64_TABLE[((triple >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            B64_TABLE[((triple >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64_TABLE[(triple & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

pub fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    fn val(b: u8) -> Result<u8, String> {
        match b {
            b'A'..=b'Z' => Ok(b - b'A'),
            b'a'..=b'z' => Ok(b - b'a' + 26),
            b'0'..=b'9' => Ok(b - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(format!("Geçersiz base64 karakteri: {}", b as char)),
        }
    }

    let cleaned: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if cleaned.len() % 4 != 0 {
        return Err("Base64 uzunluğu 4'ün katı değil".to_string());
    }

    let mut out = Vec::with_capacity((cleaned.len() / 4) * 3);
    for quad in cleaned.chunks_exact(4) {
        let a = val(quad[0])?;
        let b = val(quad[1])?;
        let c = if quad[2] == b'=' { 0 } else { val(quad[2])? };
        let d = if quad[3] == b'=' { 0 } else { val(quad[3])? };

        let triple = ((a as u32) << 18) | ((b as u32) << 12) | ((c as u32) << 6) | (d as u32);
        out.push(((triple >> 16) & 0xff) as u8);
        if quad[2] != b'=' {
            out.push(((triple >> 8) & 0xff) as u8);
        }
        if quad[3] != b'=' {
            out.push((triple & 0xff) as u8);
        }
    }
    Ok(out)
}

pub async fn read_clipboard(app: &AppHandle) -> Result<ClipboardData, String> {
    platform::read_clipboard(app).await
}

pub async fn write_clipboard(
    app: &AppHandle,
    text: Option<String>,
    png_base64: Option<String>,
) -> Result<(), String> {
    let png_bytes = match png_base64 {
        Some(ref b64) if !b64.is_empty() => Some(base64_decode(b64)?),
        _ => None,
    };
    if text.is_none() && png_bytes.is_none() {
        return Ok(());
    }
    platform::write_clipboard(app, text, png_bytes).await
}

#[cfg(target_os = "linux")]
mod platform {
    use super::{base64_encode, ClipboardData};
    use gtk::gdk_pixbuf::prelude::PixbufLoaderExt;
    use gtk::gdk_pixbuf::PixbufLoader;
    use tauri::AppHandle;
    use tokio::sync::oneshot;

    pub async fn read_clipboard(app: &AppHandle) -> Result<ClipboardData, String> {
        let (tx, rx) = oneshot::channel();
        app.run_on_main_thread(move || {
            let cb = gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD);
            let text = cb
                .wait_for_text()
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty());
            let png_base64 = cb.wait_for_image().and_then(|pixbuf| {
                pixbuf
                    .save_to_bufferv("png", &[])
                    .ok()
                    .map(|bytes| base64_encode(&bytes))
            });
            let _ = tx.send(ClipboardData { text, png_base64 });
        })
        .map_err(|e| format!("Ana iş parçacığına erişilemedi: {e}"))?;

        rx.await.map_err(|e| format!("Pano okunamadı: {e}"))
    }

    pub async fn write_clipboard(
        app: &AppHandle,
        text: Option<String>,
        png_bytes: Option<Vec<u8>>,
    ) -> Result<(), String> {
        let (tx, rx) = oneshot::channel();
        app.run_on_main_thread(move || {
            let cb = gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD);
            let mut result = Ok(());

            if let Some(bytes) = png_bytes {
                match PixbufLoader::with_type("png") {
                    Ok(loader) => {
                        if let Err(e) = loader.write(&bytes).and_then(|_| loader.close()) {
                            result = Err(format!("PNG görsel çözülemedi: {e}"));
                        } else if let Some(pixbuf) = loader.pixbuf() {
                            cb.set_image(&pixbuf);
                            cb.store();
                        }
                    }
                    Err(e) => result = Err(format!("PixbufLoader başlatılamadı: {e}")),
                }
            } else if let Some(t) = text {
                cb.set_text(&t);
                cb.store();
            }

            let _ = tx.send(result);
        })
        .map_err(|e| format!("Ana iş parçacığına erişilemedi: {e}"))?;

        rx.await.map_err(|e| format!("Pano yazılamadı: {e}"))?
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::{base64_encode, ClipboardData};
    use core::ffi::c_void;
    use std::ptr;
    use std::time::Duration;
    use tauri::AppHandle;

    const CF_UNICODETEXT: u32 = 13;
    const GMEM_MOVEABLE: u32 = 0x0002;

    #[link(name = "user32")]
    extern "system" {
        fn OpenClipboard(h_wnd_new_owner: *mut c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn EmptyClipboard() -> i32;
        fn IsClipboardFormatAvailable(format: u32) -> i32;
        fn GetClipboardData(u_format: u32) -> *mut c_void;
        fn SetClipboardData(u_format: u32, h_mem: *mut c_void) -> *mut c_void;
        fn RegisterClipboardFormatA(lpsz_format: *const u8) -> u32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalAlloc(u_flags: u32, dw_bytes: usize) -> *mut c_void;
        fn GlobalLock(h_mem: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(h_mem: *mut c_void) -> i32;
        fn GlobalSize(h_mem: *mut c_void) -> usize;
        fn GlobalFree(h_mem: *mut c_void) -> *mut c_void;
    }

    struct ClipboardGuard;

    impl ClipboardGuard {
        fn open() -> Result<Self, String> {
            for _ in 0..8 {
                if unsafe { OpenClipboard(ptr::null_mut()) } != 0 {
                    return Ok(Self);
                }
                std::thread::sleep(Duration::from_millis(8));
            }
            Err("Windows panosu açılamadı".to_string())
        }
    }

    impl Drop for ClipboardGuard {
        fn drop(&mut self) {
            unsafe {
                CloseClipboard();
            }
        }
    }

    unsafe fn alloc_and_copy(bytes: &[u8]) -> Result<*mut c_void, String> {
        let h_mem = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
        if h_mem.is_null() {
            return Err("GlobalAlloc başarısız".to_string());
        }
        let locked = GlobalLock(h_mem) as *mut u8;
        if locked.is_null() {
            GlobalFree(h_mem);
            return Err("GlobalLock başarısız".to_string());
        }
        ptr::copy_nonoverlapping(bytes.as_ptr(), locked, bytes.len());
        GlobalUnlock(h_mem);
        Ok(h_mem)
    }

    pub async fn read_clipboard(_app: &AppHandle) -> Result<ClipboardData, String> {
        tokio::task::spawn_blocking(|| {
            let _guard = ClipboardGuard::open()?;
            let mut text = None;
            let mut png_base64 = None;

            unsafe {
                if IsClipboardFormatAvailable(CF_UNICODETEXT) != 0 {
                    let handle = GetClipboardData(CF_UNICODETEXT);
                    if !handle.is_null() {
                        let size_bytes = GlobalSize(handle);
                        let ptr = GlobalLock(handle) as *const u16;
                        if !ptr.is_null() && size_bytes >= 2 {
                            let max_units = size_bytes / 2;
                            let slice = std::slice::from_raw_parts(ptr, max_units);
                            let len = slice.iter().position(|&c| c == 0).unwrap_or(max_units);
                            let val = String::from_utf16_lossy(&slice[..len]);
                            if !val.is_empty() {
                                text = Some(val);
                            }
                            GlobalUnlock(handle);
                        }
                    }
                }

                let png_fmt = RegisterClipboardFormatA(b"PNG\0".as_ptr());
                if png_fmt != 0 && IsClipboardFormatAvailable(png_fmt) != 0 {
                    let handle = GetClipboardData(png_fmt);
                    if !handle.is_null() {
                        let size_bytes = GlobalSize(handle);
                        let ptr = GlobalLock(handle) as *const u8;
                        if !ptr.is_null() && size_bytes > 0 {
                            let slice = std::slice::from_raw_parts(ptr, size_bytes);
                            png_base64 = Some(base64_encode(slice));
                            GlobalUnlock(handle);
                        }
                    }
                }
            }

            Ok(ClipboardData { text, png_base64 })
        })
        .await
        .map_err(|e| format!("Pano görevi hatası: {e}"))?
    }

    pub async fn write_clipboard(
        _app: &AppHandle,
        text: Option<String>,
        png_bytes: Option<Vec<u8>>,
    ) -> Result<(), String> {
        tokio::task::spawn_blocking(move || {
            let _guard = ClipboardGuard::open()?;
            unsafe {
                if EmptyClipboard() == 0 {
                    return Err("Pano temizlenemedi".to_string());
                }

                if let Some(bytes) = png_bytes {
                    let png_fmt = RegisterClipboardFormatA(b"PNG\0".as_ptr());
                    if png_fmt == 0 {
                        return Err("PNG pano formatı kaydedilemedi".to_string());
                    }
                    let h_mem = alloc_and_copy(&bytes)?;
                    if SetClipboardData(png_fmt, h_mem).is_null() {
                        GlobalFree(h_mem);
                        return Err("PNG panoya yazılamadı".to_string());
                    }
                }
                if let Some(t) = text {
                    let mut utf16: Vec<u16> = t.encode_utf16().collect();
                    utf16.push(0);
                    let byte_slice = std::slice::from_raw_parts(
                        utf16.as_ptr() as *const u8,
                        utf16.len() * 2,
                    );
                    let h_mem = alloc_and_copy(byte_slice)?;
                    if SetClipboardData(CF_UNICODETEXT, h_mem).is_null() {
                        GlobalFree(h_mem);
                        return Err("Metin panoya yazılamadı".to_string());
                    }
                }
            }
            Ok(())
        })
        .await
        .map_err(|e| format!("Pano yazma görevi hatası: {e}"))?
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::{base64_encode, ClipboardData};
    use std::io::Write;
    use std::process::{Command, Stdio};
    use tauri::AppHandle;

    fn hex_to_bytes(hex: &str) -> Option<Vec<u8>> {
        let cleaned: Vec<u8> = hex
            .bytes()
            .filter(|b| b.is_ascii_hexdigit())
            .collect();
        if cleaned.len() < 2 || cleaned.len() % 2 != 0 {
            return None;
        }
        let mut out = Vec::with_capacity(cleaned.len() / 2);
        for pair in cleaned.chunks_exact(2) {
            let s = std::str::from_utf8(pair).ok()?;
            out.push(u8::from_str_radix(s, 16).ok()?);
        }
        Some(out)
    }

    pub async fn read_clipboard(_app: &AppHandle) -> Result<ClipboardData, String> {
        tokio::task::spawn_blocking(|| {
            let text = Command::new("pbpaste")
                .env("LANG", "en_US.UTF-8")
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
                .filter(|s| !s.is_empty());

            let png_base64 = if text.is_none() {
                Command::new("osascript")
                    .args(["-e", "try\nget the clipboard as «class PNGf»\nend try"])
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .and_then(|o| {
                        let stdout = String::from_utf8_lossy(&o.stdout);
                        let start = stdout.find("PNGf")? + 4;
                        let end = stdout.rfind('»')?;
                        let bytes = hex_to_bytes(&stdout[start..end])?;
                        Some(base64_encode(&bytes))
                    })
            } else {
                None
            };

            Ok(ClipboardData { text, png_base64 })
        })
        .await
        .map_err(|e| format!("macOS pano okuma hatası: {e}"))?
    }

    pub async fn write_clipboard(
        _app: &AppHandle,
        text: Option<String>,
        png_bytes: Option<Vec<u8>>,
    ) -> Result<(), String> {
        tokio::task::spawn_blocking(move || {
            if let Some(bytes) = png_bytes {
                let tmp = std::env::temp_dir()
                    .join(format!("tailremote-clip-{}.png", uuid::Uuid::new_v4()));
                std::fs::write(&tmp, &bytes).map_err(|e| format!("Geçici PNG yazılamadı: {e}"))?;
                let script = format!(
                    "set the clipboard to (read (POSIX file \"{}\") as «class PNGf»)",
                    tmp.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"")
                );
                let out = Command::new("osascript")
                    .args(["-e", &script])
                    .output()
                    .map_err(|e| format!("osascript çalıştırılamadı: {e}"))?;
                let _ = std::fs::remove_file(&tmp);
                if !out.status.success() {
                    return Err("Görsel macOS panosuna yazılamadı".to_string());
                }
            } else if let Some(t) = text {
                let mut child = Command::new("pbcopy")
                    .env("LANG", "en_US.UTF-8")
                    .stdin(Stdio::piped())
                    .spawn()
                    .map_err(|e| format!("pbcopy başlatılamadı: {e}"))?;
                if let Some(mut stdin) = child.stdin.take() {
                    stdin
                        .write_all(t.as_bytes())
                        .map_err(|e| format!("pbcopy verisi yazılamadı: {e}"))?;
                }
                let status = child
                    .wait()
                    .map_err(|e| format!("pbcopy bekleme hatası: {e}"))?;
                if !status.success() {
                    return Err("pbcopy başarısız oldu".to_string());
                }
            }
            Ok(())
        })
        .await
        .map_err(|e| format!("macOS pano yazma hatası: {e}"))?
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
mod platform {
    use super::ClipboardData;
    use tauri::AppHandle;

    pub async fn read_clipboard(_app: &AppHandle) -> Result<ClipboardData, String> {
        Ok(ClipboardData::default())
    }

    pub async fn write_clipboard(
        _app: &AppHandle,
        _text: Option<String>,
        _png_bytes: Option<Vec<u8>>,
    ) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{base64_decode, base64_encode};

    #[test]
    fn base64_roundtrip_ascii_and_utf8() {
        let samples: &[&[u8]] = &[
            b"",
            b"a",
            b"ab",
            b"abc",
            b"Merhaba TailRemote: 12345!",
            "Türkçe karakterler: şğüöçıŞĞÜÖÇİ 🚀".as_bytes(),
            &[0, 1, 2, 127, 128, 254, 255],
        ];
        for &sample in samples {
            let encoded = base64_encode(sample);
            let decoded = base64_decode(&encoded).expect("base64_decode should succeed");
            assert_eq!(decoded.as_slice(), sample);
        }
    }

    #[test]
    fn base64_rejects_invalid_input() {
        assert!(base64_decode("abc").is_err());
        assert!(base64_decode("ab!d").is_err());
    }
}
