//! [GRAIN] Slipstream clipboard marker v1.
//!
//! Tags Grain's finished dictation clipboard writes with a single extra
//! clipboard format in the SAME OS clipboard write/transaction as the plain
//! text, and marks restore / transient clipboard writes so clipboard managers
//! (including Slipstream and Windows Clipboard History) skip them.
//!
//! Never modifies the text itself and never places transcripts, audio,
//! usernames, or file paths inside the marker payload.

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::AppHandle;
use tauri_plugin_clipboard_manager::ClipboardExt;

/// Slipstream marker v1 schema version.
pub const MARKER_VERSION: u8 = 1;
/// Hard upper bound on the serialized JSON marker payload.
pub const MAX_PAYLOAD_BYTES: usize = 1024;

/// Windows custom clipboard format for finished dictations.
#[allow(dead_code)]
pub const WIN_DICTATION_FORMAT: &str = "Grain.Dictation.v1";
/// Windows format that tells clipboard monitors to skip a write.
#[allow(dead_code)]
pub const WIN_EXCLUDE_MONITOR_FORMAT: &str = "ExcludeClipboardContentFromMonitorProcessing";
/// Windows format (DWORD 0) that excludes a write from Win+V clipboard history.
#[allow(dead_code)]
pub const WIN_CLIPBOARD_HISTORY_FORMAT: &str = "CanIncludeInClipboardHistory";

/// macOS NSPasteboard type for finished dictations.
#[allow(dead_code)]
pub const MAC_DICTATION_TYPE: &str = "app.grain.dictation.v1";
/// macOS NSPasteboard transient marker type for restore / temporary writes.
#[allow(dead_code)]
pub const MAC_TRANSIENT_TYPE: &str = "org.nspasteboard.TransientType";

/// Linux X11/Wayland MIME target for finished dictations.
#[allow(dead_code)]
pub const LINUX_DICTATION_MIME: &str = "application/x-grain-dictation-v1";
/// Linux KDE / cross-manager hint for transient / secret writes.
#[allow(dead_code)]
pub const LINUX_KDE_PASSWORD_HINT_MIME: &str = "x-kde-passwordManagerHint";
#[allow(dead_code)]
pub const LINUX_KDE_PASSWORD_HINT_VALUE: &[u8] = b"secret";
/// Linux Grain transient MIME target for restore / temporary writes.
#[allow(dead_code)]
pub const LINUX_TRANSIENT_MIME: &str = "application/x-grain-transient-v1";

/// Metadata attached to one finished dictation. Reused whenever the same
/// dictation is written to the clipboard again (e.g. paste + CopyToClipboard,
/// Paste Catch retries, or tray "Copy last transcript").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DictationMeta {
    pub id: String,
    pub ts: u64,
    pub lang: Option<String>,
}

#[derive(Serialize)]
struct DictationPayload<'a> {
    v: u8,
    id: &'a str,
    ts: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    lang: Option<&'a str>,
}

impl DictationMeta {
    /// Creates metadata for a newly finished dictation with a fresh UUID v4
    /// and the current Unix timestamp in milliseconds.
    pub fn new(lang: Option<&str>) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            ts: now_unix_ms(),
            lang: sanitize_lang(lang),
        }
    }

    /// Creates metadata with an explicit `id` and `ts` (Unix ms).
    pub fn with_id_ts(id: impl Into<String>, ts: u64, lang: Option<&str>) -> Self {
        Self {
            id: id.into(),
            ts,
            lang: sanitize_lang(lang),
        }
    }

    /// Serializes the marker payload as compact UTF-8 JSON without BOM and
    /// verifies it fits strictly below [`MAX_PAYLOAD_BYTES`].
    pub fn encode_payload(&self) -> Result<Vec<u8>, String> {
        let payload = DictationPayload {
            v: MARKER_VERSION,
            id: &self.id,
            ts: self.ts,
            lang: self.lang.as_deref(),
        };
        let bytes = serde_json::to_vec(&payload)
            .map_err(|e| format!("Failed to serialize dictation marker payload: {e}"))?;
        if bytes.len() >= MAX_PAYLOAD_BYTES {
            return Err(format!(
                "Dictation marker payload ({} bytes) exceeds {MAX_PAYLOAD_BYTES} byte limit",
                bytes.len()
            ));
        }
        Ok(bytes)
    }
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// Keeps only clean BCP-47-like language tags (e.g. `en`, `en-US`, `zh-Hant`),
/// dropping `"auto"`, empty strings, and anything that could resemble a path
/// or arbitrary text.
fn sanitize_lang(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("auto")
        || trimmed.len() > 32
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return None;
    }
    Some(trimmed.replace('_', "-"))
}

/// Snapshot of whatever the user's clipboard held before Grain temporarily
/// replaced it for a paste or selection capture.
pub enum PreviousClipboard {
    Empty,
    Text(String),
    Image(tauri::image::Image<'static>),
}

impl PreviousClipboard {
    /// Captures the current clipboard using Grain's lightweight policy:
    /// read text first, and only probe for an image when there is no text.
    pub fn capture(app_handle: &AppHandle) -> Self {
        let clipboard = app_handle.clipboard();
        if let Some(text) = clipboard.read_text().ok().filter(|t| !t.is_empty()) {
            return Self::Text(text);
        }
        match clipboard.read_image().ok().map(|image| image.to_owned()) {
            Some(image) => Self::Image(image),
            None => Self::Empty,
        }
    }
}

// Track the last dictation's SHA-256 text digest (never storing transcript
// text) and last tray-copied history entry so re-copying the same dictation
// reuses its `id` and `ts`.
#[derive(Default)]
struct LastDictationCache {
    last_dictation: Option<([u8; 32], DictationMeta)>,
    last_history: Option<(i64, DictationMeta)>,
}

static LAST_DICTATION: Mutex<Option<LastDictationCache>> = Mutex::new(None);

fn text_digest(text: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    hasher.finalize().into()
}

/// Records the metadata of the dictation that just finished so a subsequent
/// re-copy of the same dictation (e.g. via tray) reuses its `id`.
pub fn record_last_dictation(text: &str, meta: &DictationMeta) {
    let digest = text_digest(text.trim());
    let mut guard = LAST_DICTATION
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let cache = guard.get_or_insert_with(LastDictationCache::default);
    cache.last_dictation = Some((digest, meta.clone()));
}

#[cfg(target_os = "linux")]
pub(crate) fn last_dictation_meta(text: &str) -> Option<DictationMeta> {
    let digest = text_digest(text.trim());
    let guard = LAST_DICTATION.lock().unwrap_or_else(|e| e.into_inner());
    let (last_digest, meta) = guard.as_ref()?.last_dictation.as_ref()?;
    (*last_digest == digest).then(|| meta.clone())
}

/// Returns metadata for copying a history entry (e.g. tray "Copy last
/// transcript"), reusing the original dictation's `id` when it matches the
/// most recent dictation or a previous copy of the same history entry.
pub fn meta_for_history_copy(history_id: i64, text: &str, timestamp_secs: i64) -> DictationMeta {
    let digest = text_digest(text.trim());
    let mut guard = LAST_DICTATION
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let cache = guard.get_or_insert_with(LastDictationCache::default);

    if let Some((last_digest, meta)) = &cache.last_dictation {
        if *last_digest == digest {
            cache.last_history = Some((history_id, meta.clone()));
            return meta.clone();
        }
    }
    if let Some((cached_id, meta)) = &cache.last_history {
        if *cached_id == history_id {
            return meta.clone();
        }
    }

    let ts = u64::try_from(timestamp_secs)
        .ok()
        .and_then(|s| s.checked_mul(1000))
        .unwrap_or_else(now_unix_ms);
    let meta = DictationMeta::with_id_ts(uuid::Uuid::new_v4().to_string(), ts, None);
    cache.last_history = Some((history_id, meta.clone()));
    meta
}

/// Writes a finished dictation `text` AND its Slipstream v1 marker payload
/// atomically in a SINGLE OS clipboard write/transaction.
///
/// Never modifies `text`. Never writes transient/exclusion markers.
pub fn write_dictation(text: &str, meta: &DictationMeta) -> Result<(), String> {
    let payload = meta.encode_payload()?;
    platform::write_dictation(text, &payload)
}

/// Restores `previous` clipboard contents (or clears if empty) while attaching
/// OS transient/exclusion markers in the SAME clipboard write/transaction so
/// clipboard managers skip it. Never attaches the dictation marker.
pub fn write_transient(previous: &PreviousClipboard) -> Result<(), String> {
    platform::write_transient(previous)
}

/// Convenience wrapper for restoring plain text as a transient write.
pub fn write_transient_text(text: &str) -> Result<(), String> {
    platform::write_transient(&PreviousClipboard::Text(text.to_string()))
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
fn encode_rgba_png(img: &tauri::image::Image<'_>) -> Result<Vec<u8>, String> {
    use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder};
    if img.rgba().is_empty() || img.width() == 0 || img.height() == 0 {
        return Err("Cannot encode empty image".to_string());
    }
    let mut buf = Vec::new();
    PngEncoder::new(&mut buf)
        .write_image(
            img.rgba(),
            img.width(),
            img.height(),
            ExtendedColorType::Rgba8,
        )
        .map_err(|e| format!("Failed to encode PNG: {e}"))?;
    Ok(buf)
}

// -- Windows -------------------------------------------------------------------

#[cfg(windows)]
pub use platform::{
    win_dictation_format_id, win_set_dictation_marker, win_set_transient_markers,
};

#[cfg(windows)]
mod platform {
    use super::{
        encode_rgba_png, DictationMeta, PreviousClipboard, WIN_CLIPBOARD_HISTORY_FORMAT,
        WIN_DICTATION_FORMAT, WIN_EXCLUDE_MONITOR_FORMAT,
    };
    use std::sync::OnceLock;
    use std::thread;
    use std::time::Duration;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{GlobalFree, HANDLE};
    use windows::Win32::Graphics::Gdi::{BITMAPV5HEADER, BI_BITFIELDS, LCS_GM_IMAGES};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::{CF_DIBV5, CF_UNICODETEXT};

    const OPEN_RETRIES: usize = 10;
    const OPEN_RETRY_DELAY: Duration = Duration::from_millis(5);
    #[allow(non_upper_case_globals)]
    const LCS_sRGB: u32 = 0x7352_4742;

    fn wide_nul(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn register_format(name: &str) -> Option<u32> {
        let wide = wide_nul(name);
        let fmt = unsafe { RegisterClipboardFormatW(PCWSTR(wide.as_ptr())) };
        (fmt != 0).then_some(fmt)
    }

    /// Cached Win32 format ID for `Grain.Dictation.v1`.
    pub fn win_dictation_format_id() -> Option<u32> {
        static FMT: OnceLock<Option<u32>> = OnceLock::new();
        *FMT.get_or_init(|| register_format(WIN_DICTATION_FORMAT))
    }

    fn win_exclude_monitor_format_id() -> Option<u32> {
        static FMT: OnceLock<Option<u32>> = OnceLock::new();
        *FMT.get_or_init(|| register_format(WIN_EXCLUDE_MONITOR_FORMAT))
    }

    fn win_clipboard_history_format_id() -> Option<u32> {
        static FMT: OnceLock<Option<u32>> = OnceLock::new();
        *FMT.get_or_init(|| register_format(WIN_CLIPBOARD_HISTORY_FORMAT))
    }

    fn win_png_format_id() -> Option<u32> {
        static FMT: OnceLock<Option<u32>> = OnceLock::new();
        *FMT.get_or_init(|| register_format("PNG"))
    }

    struct ClipboardGuard;

    impl ClipboardGuard {
        fn open() -> Result<Self, String> {
            let mut last_err = None;
            for attempt in 0..OPEN_RETRIES {
                match unsafe { OpenClipboard(None) } {
                    Ok(()) => return Ok(Self),
                    Err(e) => {
                        last_err = Some(e);
                        if attempt + 1 < OPEN_RETRIES {
                            thread::sleep(OPEN_RETRY_DELAY);
                        }
                    }
                }
            }
            Err(format!(
                "OpenClipboard failed after {OPEN_RETRIES} attempts: {}",
                last_err
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "unknown error".to_string())
            ))
        }
    }

    impl Drop for ClipboardGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseClipboard();
            }
        }
    }

    unsafe fn set_bytes_format(format: u32, bytes: &[u8]) -> Result<(), String> {
        let alloc_len = bytes.len().max(1);
        let hg = GlobalAlloc(GMEM_MOVEABLE, alloc_len)
            .map_err(|e| format!("GlobalAlloc({alloc_len}) failed: {e}"))?;
        let ptr = GlobalLock(hg) as *mut u8;
        if ptr.is_null() {
            let _ = GlobalFree(Some(hg));
            return Err("GlobalLock returned null".to_string());
        }
        if bytes.is_empty() {
            *ptr = 0;
        } else {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
        }
        let _ = GlobalUnlock(hg);
        if let Err(e) = SetClipboardData(format, Some(HANDLE(hg.0))) {
            let _ = GlobalFree(Some(hg));
            return Err(format!("SetClipboardData({format}) failed: {e}"));
        }
        Ok(())
    }

    unsafe fn set_unicode_text(text: &str) -> Result<(), String> {
        let wide = wide_nul(text);
        let byte_len = wide.len() * std::mem::size_of::<u16>();
        let hg = GlobalAlloc(GMEM_MOVEABLE, byte_len)
            .map_err(|e| format!("GlobalAlloc({byte_len}) failed: {e}"))?;
        let ptr = GlobalLock(hg) as *mut u16;
        if ptr.is_null() {
            let _ = GlobalFree(Some(hg));
            return Err("GlobalLock returned null".to_string());
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        let _ = GlobalUnlock(hg);
        if let Err(e) = SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(hg.0))) {
            let _ = GlobalFree(Some(hg));
            return Err(format!("SetClipboardData(CF_UNICODETEXT) failed: {e}"));
        }
        Ok(())
    }

    unsafe fn set_image_formats(img: &tauri::image::Image<'_>) -> Result<(), String> {
        let width = img.width() as usize;
        let height = img.height() as usize;
        let rgba = img.rgba();
        if width == 0 || height == 0 || rgba.len() != width * height * 4 {
            return Err("Invalid image dimensions for Windows clipboard restore".to_string());
        }

        // Write CF_DIBV5 (bottom-up 32-bit BGRA, matching arboard / standard Win32 apps).
        let header_size = std::mem::size_of::<BITMAPV5HEADER>();
        let header = BITMAPV5HEADER {
            bV5Size: header_size as u32,
            bV5Width: width as i32,
            bV5Height: height as i32,
            bV5Planes: 1,
            bV5BitCount: 32,
            bV5Compression: BI_BITFIELDS,
            bV5SizeImage: rgba.len() as u32,
            bV5RedMask: 0x00ff_0000,
            bV5GreenMask: 0x0000_ff00,
            bV5BlueMask: 0x0000_00ff,
            bV5AlphaMask: 0xff00_0000,
            bV5CSType: LCS_sRGB,
            bV5Intent: LCS_GM_IMAGES as u32,
            ..Default::default()
        };

        let mut dib = vec![0u8; header_size + rgba.len()];
        std::ptr::copy_nonoverlapping(
            (&header as *const BITMAPV5HEADER).cast::<u8>(),
            dib.as_mut_ptr(),
            header_size,
        );
        let row_bytes = width * 4;
        for y in 0..height {
            let src_row = &rgba[(height - 1 - y) * row_bytes..(height - y) * row_bytes];
            let dst_row = &mut dib[header_size + y * row_bytes..header_size + (y + 1) * row_bytes];
            for (src_px, dst_px) in src_row.chunks_exact(4).zip(dst_row.chunks_exact_mut(4)) {
                // RGBA -> BGRA
                dst_px[0] = src_px[2];
                dst_px[1] = src_px[1];
                dst_px[2] = src_px[0];
                dst_px[3] = src_px[3];
            }
        }
        set_bytes_format(CF_DIBV5.0 as u32, &dib)?;

        // Also offer PNG so modern apps preserve alpha cleanly.
        if let (Ok(png_bytes), Some(png_fmt)) = (encode_rgba_png(img), win_png_format_id()) {
            let _ = set_bytes_format(png_fmt, &png_bytes);
        }
        Ok(())
    }

    /// Sets `Grain.Dictation.v1` inside an already-open Windows clipboard session.
    ///
    /// # Safety
    /// Caller must hold the Windows clipboard open (`OpenClipboard`).
    pub unsafe fn win_set_dictation_marker(meta: &DictationMeta) -> Result<(), String> {
        let payload = meta.encode_payload()?;
        let fmt = win_dictation_format_id()
            .ok_or_else(|| format!("RegisterClipboardFormatW({WIN_DICTATION_FORMAT}) failed"))?;
        set_bytes_format(fmt, &payload)
    }

    /// Sets `ExcludeClipboardContentFromMonitorProcessing` and
    /// `CanIncludeInClipboardHistory = 0` inside an already-open Windows
    /// clipboard session.
    ///
    /// # Safety
    /// Caller must hold the Windows clipboard open (`OpenClipboard`).
    pub unsafe fn win_set_transient_markers() {
        if let Some(exclude_fmt) = win_exclude_monitor_format_id() {
            let _ = set_bytes_format(exclude_fmt, &1u32.to_ne_bytes());
        }
        if let Some(history_fmt) = win_clipboard_history_format_id() {
            let _ = set_bytes_format(history_fmt, &0u32.to_ne_bytes());
        }
    }

    pub(super) fn write_dictation(text: &str, payload: &[u8]) -> Result<(), String> {
        let fmt = win_dictation_format_id()
            .ok_or_else(|| format!("RegisterClipboardFormatW({WIN_DICTATION_FORMAT}) failed"))?;
        let _guard = ClipboardGuard::open()?;
        unsafe {
            EmptyClipboard().map_err(|e| format!("EmptyClipboard failed: {e}"))?;
            set_unicode_text(text)?;
            set_bytes_format(fmt, payload)?;
        }
        Ok(())
    }

    pub(super) fn write_transient(previous: &PreviousClipboard) -> Result<(), String> {
        let _guard = ClipboardGuard::open()?;
        unsafe {
            EmptyClipboard().map_err(|e| format!("EmptyClipboard failed: {e}"))?;
            match previous {
                PreviousClipboard::Text(text) => set_unicode_text(text)?,
                PreviousClipboard::Image(img) => set_image_formats(img)?,
                PreviousClipboard::Empty => {}
            }
            win_set_transient_markers();
        }
        Ok(())
    }
}

// -- macOS ---------------------------------------------------------------------

#[cfg(target_os = "macos")]
mod platform {
    use super::{encode_rgba_png, PreviousClipboard, MAC_DICTATION_TYPE, MAC_TRANSIENT_TYPE};
    use objc2::{rc::autoreleasepool, runtime::ProtocolObject, AnyThread};
    use objc2_app_kit::{
        NSImage, NSPasteboard, NSPasteboardItem, NSPasteboardTypePNG, NSPasteboardTypeString,
        NSPasteboardTypeTIFF,
    };
    use objc2_foundation::{NSArray, NSData, NSString};

    pub(super) fn write_dictation(text: &str, payload: &[u8]) -> Result<(), String> {
        autoreleasepool(|_| {
            let item = NSPasteboardItem::new();
            let text_ns = NSString::from_str(text);
            // SAFETY: NSPasteboardTypeString is a read-only AppKit constant ("public.utf8-plain-text").
            let text_type = unsafe { NSPasteboardTypeString };
            if !item.setString_forType(&text_ns, text_type) {
                return Err("NSPasteboardItem setString:forType: failed".to_string());
            }

            let marker_type = NSString::from_str(MAC_DICTATION_TYPE);
            let marker_data = NSData::with_bytes(payload);
            if !item.setData_forType(&marker_data, &marker_type) {
                return Err("NSPasteboardItem setData:forType: failed for dictation marker".to_string());
            }

            let pasteboard = NSPasteboard::generalPasteboard();
            pasteboard.clearContents();
            let objects = NSArray::from_retained_slice(&[ProtocolObject::from_retained(item)]);
            if !pasteboard.writeObjects(&objects) {
                return Err("NSPasteboard writeObjects: returned false".to_string());
            }
            Ok(())
        })
    }

    pub(super) fn write_transient(previous: &PreviousClipboard) -> Result<(), String> {
        autoreleasepool(|_| {
            let item = NSPasteboardItem::new();
            match previous {
                PreviousClipboard::Text(text) => {
                    let text_ns = NSString::from_str(text);
                    // SAFETY: NSPasteboardTypeString is a read-only AppKit constant.
                    let text_type = unsafe { NSPasteboardTypeString };
                    if !item.setString_forType(&text_ns, text_type) {
                        return Err("NSPasteboardItem setString:forType: failed on restore".to_string());
                    }
                }
                PreviousClipboard::Image(img) => {
                    let png_bytes = encode_rgba_png(img)?;
                    let png_data = NSData::with_bytes(&png_bytes);
                    // SAFETY: NSPasteboardTypePNG/TIFF are read-only AppKit constants.
                    let png_type = unsafe { NSPasteboardTypePNG };
                    let _ = item.setData_forType(&png_data, png_type);
                    if let Some(ns_image) = NSImage::initWithData(NSImage::alloc(), &png_data) {
                        if let Some(tiff_data) = ns_image.TIFFRepresentation() {
                            let tiff_type = unsafe { NSPasteboardTypeTIFF };
                            let _ = item.setData_forType(&tiff_data, tiff_type);
                        }
                    }
                }
                PreviousClipboard::Empty => {}
            }

            let transient_type = NSString::from_str(MAC_TRANSIENT_TYPE);
            let empty_data = NSData::with_bytes(&[]);
            if !item.setData_forType(&empty_data, &transient_type) {
                return Err("NSPasteboardItem setData:forType: failed for transient marker".to_string());
            }

            let pasteboard = NSPasteboard::generalPasteboard();
            pasteboard.clearContents();
            let objects = NSArray::from_retained_slice(&[ProtocolObject::from_retained(item)]);
            if !pasteboard.writeObjects(&objects) {
                return Err("NSPasteboard writeObjects: returned false on transient write".to_string());
            }
            Ok(())
        })
    }
}

// -- Linux (Wayland + X11) -----------------------------------------------------

#[cfg(target_os = "linux")]
mod platform {
    use super::{
        encode_rgba_png, PreviousClipboard, LINUX_DICTATION_MIME, LINUX_KDE_PASSWORD_HINT_MIME,
        LINUX_KDE_PASSWORD_HINT_VALUE, LINUX_TRANSIENT_MIME,
    };
    use crate::utils::is_wayland;

    pub(super) fn write_dictation(text: &str, payload: &[u8]) -> Result<(), String> {
        if is_wayland() {
            match wayland::write_dictation(text, payload) {
                Ok(()) => return Ok(()),
                Err(wl_err) => {
                    log::debug!(
                        "Wayland data-control dictation write unavailable ({wl_err}); trying X11"
                    );
                    if std::env::var_os("DISPLAY").is_some() {
                        return x11::write_dictation(text, payload);
                    }
                    return Err(wl_err);
                }
            }
        }
        x11::write_dictation(text, payload)
    }

    pub(super) fn write_transient(previous: &PreviousClipboard) -> Result<(), String> {
        if is_wayland() {
            match wayland::write_transient(previous) {
                Ok(()) => return Ok(()),
                Err(wl_err) => {
                    log::debug!(
                        "Wayland data-control transient write unavailable ({wl_err}); trying X11"
                    );
                    if std::env::var_os("DISPLAY").is_some() {
                        return x11::write_transient(previous);
                    }
                    return Err(wl_err);
                }
            }
        }
        x11::write_transient(previous)
    }

    mod wayland {
        use super::*;
        use wl_clipboard_rs::copy::{self, ClipboardType, MimeSource, MimeType, Options, Seat, Source};

        pub(super) fn write_dictation(text: &str, payload: &[u8]) -> Result<(), String> {
            let mut opts = Options::new();
            opts.clipboard(ClipboardType::Regular);
            let sources = vec![
                MimeSource {
                    source: Source::Bytes(text.as_bytes().to_vec().into_boxed_slice()),
                    mime_type: MimeType::Text,
                },
                MimeSource {
                    source: Source::Bytes(payload.to_vec().into_boxed_slice()),
                    mime_type: MimeType::Specific(LINUX_DICTATION_MIME.to_string()),
                },
            ];
            opts.copy_multi(sources)
                .map_err(|e| format!("wl-clipboard-rs copy_multi failed: {e}"))
        }

        pub(super) fn write_transient(previous: &PreviousClipboard) -> Result<(), String> {
            let mut opts = Options::new();
            opts.clipboard(ClipboardType::Regular);

            let mut sources = Vec::with_capacity(3);
            match previous {
                PreviousClipboard::Text(text) => {
                    sources.push(MimeSource {
                        source: Source::Bytes(text.as_bytes().to_vec().into_boxed_slice()),
                        mime_type: MimeType::Text,
                    });
                }
                PreviousClipboard::Image(img) => {
                    let png = encode_rgba_png(img)?;
                    sources.push(MimeSource {
                        source: Source::Bytes(png.into_boxed_slice()),
                        mime_type: MimeType::Specific("image/png".to_string()),
                    });
                }
                PreviousClipboard::Empty => {
                    return copy::clear(ClipboardType::Regular, Seat::All)
                        .map_err(|e| format!("wl-clipboard-rs clear failed: {e}"));
                }
            }

            sources.push(MimeSource {
                source: Source::Bytes(LINUX_KDE_PASSWORD_HINT_VALUE.to_vec().into_boxed_slice()),
                mime_type: MimeType::Specific(LINUX_KDE_PASSWORD_HINT_MIME.to_string()),
            });
            sources.push(MimeSource {
                source: Source::Bytes(Box::new([])),
                mime_type: MimeType::Specific(LINUX_TRANSIENT_MIME.to_string()),
            });

            opts.copy_multi(sources)
                .map_err(|e| format!("wl-clipboard-rs transient copy_multi failed: {e}"))
        }
    }

    mod x11 {
        use super::*;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, Mutex};
        use std::thread;
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::{
            Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, PropMode,
            SelectionNotifyEvent, SelectionRequestEvent, Time, WindowClass, SELECTION_NOTIFY_EVENT,
        };
        use x11rb::protocol::Event;
        use x11rb::rust_connection::RustConnection;
        use x11rb::wrapper::ConnectionExt as _;
        use x11rb::{COPY_DEPTH_FROM_PARENT, COPY_FROM_PARENT, NONE};

        x11rb::atom_manager! {
            Atoms: AtomsCookie {
                CLIPBOARD,
                TARGETS,
                ATOM,
                UTF8_STRING,
                STRING,
                TEXT,
                UTF8_MIME: b"text/plain;charset=utf-8",
                UTF8_MIME_UPPER: b"text/plain;charset=UTF-8",
                TEXT_PLAIN: b"text/plain",
                IMAGE_PNG: b"image/png",
                GRAIN_DICTATION: LINUX_DICTATION_MIME.as_bytes(),
                KDE_PASSWORD_HINT: LINUX_KDE_PASSWORD_HINT_MIME.as_bytes(),
                GRAIN_TRANSIENT: LINUX_TRANSIENT_MIME.as_bytes(),
            }
        }

        enum OfferedContent {
            Text(Vec<u8>),
            Png(Vec<u8>),
        }

        struct SelectionOffer {
            content: OfferedContent,
            extra: Vec<(Atom, Vec<u8>)>,
        }

        struct X11Owner {
            conn: RustConnection,
            win_id: u32,
            atoms: Atoms,
            offer: Mutex<Option<SelectionOffer>>,
            stopped: AtomicBool,
        }

        static OWNER: Mutex<Option<Arc<X11Owner>>> = Mutex::new(None);

        impl X11Owner {
            fn connect() -> Result<Arc<Self>, String> {
                let (conn, screen_num) = RustConnection::connect(None)
                    .map_err(|e| format!("X11 connect failed: {e}"))?;
                let screen = conn
                    .setup()
                    .roots
                    .get(screen_num)
                    .ok_or_else(|| "X11 screen not found".to_string())?;
                let win_id = conn
                    .generate_id()
                    .map_err(|e| format!("X11 generate_id failed: {e}"))?;
                conn.create_window(
                    COPY_DEPTH_FROM_PARENT,
                    win_id,
                    screen.root,
                    0,
                    0,
                    1,
                    1,
                    0,
                    WindowClass::COPY_FROM_PARENT,
                    COPY_FROM_PARENT,
                    &CreateWindowAux::new().event_mask(EventMask::STRUCTURE_NOTIFY),
                )
                .map_err(|e| format!("X11 create_window failed: {e}"))?;
                let atoms = Atoms::new(&conn)
                    .map_err(|e| format!("X11 intern atoms failed: {e}"))?
                    .reply()
                    .map_err(|e| format!("X11 intern atoms reply failed: {e}"))?;
                conn.flush().map_err(|e| format!("X11 flush failed: {e}"))?;

                let owner = Arc::new(Self {
                    conn,
                    win_id,
                    atoms,
                    offer: Mutex::new(None),
                    stopped: AtomicBool::new(false),
                });

                let worker = Arc::clone(&owner);
                thread::Builder::new()
                    .name("grain-x11-clipboard".to_string())
                    .spawn(move || worker.serve_loop())
                    .map_err(|e| format!("Failed to spawn X11 clipboard thread: {e}"))?;

                Ok(owner)
            }

            fn serve_loop(self: Arc<Self>) {
                loop {
                    match self.conn.wait_for_event() {
                        Ok(Event::DestroyNotify(_)) => break,
                        Ok(Event::SelectionClear(ev)) => {
                            if ev.selection == self.atoms.CLIPBOARD {
                                if let Ok(mut guard) = self.offer.lock() {
                                    *guard = None;
                                }
                            }
                        }
                        Ok(Event::SelectionRequest(req)) => {
                            self.handle_request(req);
                        }
                        Ok(_) => {}
                        Err(e) => {
                            log::warn!("X11 clipboard event loop ended: {e}");
                            break;
                        }
                    }
                }
                self.stopped.store(true, Ordering::Relaxed);
            }

            fn handle_request(&self, req: SelectionRequestEvent) {
                let target_prop = if req.property == NONE {
                    req.target
                } else {
                    req.property
                };

                let success = if req.selection != self.atoms.CLIPBOARD {
                    false
                } else if let Ok(guard) = self.offer.lock() {
                    if let Some(offer) = guard.as_ref() {
                        if req.target == self.atoms.TARGETS {
                            let mut targets = Vec::with_capacity(8 + offer.extra.len());
                            targets.push(self.atoms.TARGETS);
                            match &offer.content {
                                OfferedContent::Text(_) => {
                                    targets.push(self.atoms.UTF8_STRING);
                                    targets.push(self.atoms.UTF8_MIME);
                                    targets.push(self.atoms.UTF8_MIME_UPPER);
                                    targets.push(self.atoms.TEXT_PLAIN);
                                    targets.push(self.atoms.STRING);
                                    targets.push(self.atoms.TEXT);
                                }
                                OfferedContent::Png(_) => {
                                    targets.push(self.atoms.IMAGE_PNG);
                                }
                            }
                            for (atom, _) in &offer.extra {
                                targets.push(*atom);
                            }
                            self.conn
                                .change_property32(
                                    PropMode::REPLACE,
                                    req.requestor,
                                    target_prop,
                                    self.atoms.ATOM,
                                    &targets,
                                )
                                .is_ok()
                        } else if let Some(bytes) = self.resolve_bytes(offer, req.target) {
                            self.conn
                                .change_property8(
                                    PropMode::REPLACE,
                                    req.requestor,
                                    target_prop,
                                    req.target,
                                    bytes,
                                )
                                .is_ok()
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                } else {
                    false
                };

                let notify = SelectionNotifyEvent {
                    response_type: SELECTION_NOTIFY_EVENT,
                    sequence: req.sequence,
                    time: req.time,
                    requestor: req.requestor,
                    selection: req.selection,
                    target: req.target,
                    property: if success {
                        target_prop
                    } else {
                        AtomEnum::NONE.into()
                    },
                };
                let _ = self.conn.send_event(
                    false,
                    req.requestor,
                    EventMask::NO_EVENT,
                    notify,
                );
                let _ = self.conn.flush();
            }

            fn resolve_bytes<'a>(
                &self,
                offer: &'a SelectionOffer,
                target: Atom,
            ) -> Option<&'a [u8]> {
                match &offer.content {
                    OfferedContent::Text(bytes)
                        if target == self.atoms.UTF8_STRING
                            || target == self.atoms.UTF8_MIME
                            || target == self.atoms.UTF8_MIME_UPPER
                            || target == self.atoms.TEXT_PLAIN
                            || target == self.atoms.STRING
                            || target == self.atoms.TEXT =>
                    {
                        return Some(bytes.as_slice());
                    }
                    OfferedContent::Png(bytes) if target == self.atoms.IMAGE_PNG => {
                        return Some(bytes.as_slice());
                    }
                    _ => {}
                }
                offer
                    .extra
                    .iter()
                    .find(|(atom, _)| *atom == target)
                    .map(|(_, bytes)| bytes.as_slice())
            }

            fn publish(&self, offer: SelectionOffer) -> Result<(), String> {
                {
                    let mut guard = self.offer.lock().unwrap_or_else(|e| e.into_inner());
                    *guard = Some(offer);
                }
                self.conn
                    .set_selection_owner(self.win_id, self.atoms.CLIPBOARD, Time::CURRENT_TIME)
                    .map_err(|e| format!("X11 set_selection_owner failed: {e}"))?;
                self.conn.flush().map_err(|e| format!("X11 flush failed: {e}"))
            }

            fn clear(&self) -> Result<(), String> {
                {
                    let mut guard = self.offer.lock().unwrap_or_else(|e| e.into_inner());
                    *guard = None;
                }
                self.conn
                    .set_selection_owner(NONE, self.atoms.CLIPBOARD, Time::CURRENT_TIME)
                    .map_err(|e| format!("X11 clear selection failed: {e}"))?;
                self.conn.flush().map_err(|e| format!("X11 flush failed: {e}"))
            }
        }

        fn with_owner<T>(f: impl FnOnce(&X11Owner) -> Result<T, String>) -> Result<T, String> {
            let owner = {
                let mut slot = OWNER.lock().unwrap_or_else(|e| e.into_inner());
                let needs_new = slot
                    .as_ref()
                    .is_none_or(|o| o.stopped.load(Ordering::Relaxed));
                if needs_new {
                    *slot = Some(X11Owner::connect()?);
                }
                Arc::clone(slot.as_ref().expect("initialized above"))
            };
            f(&owner)
        }

        pub(super) fn write_dictation(text: &str, payload: &[u8]) -> Result<(), String> {
            with_owner(|owner| {
                owner.publish(SelectionOffer {
                    content: OfferedContent::Text(text.as_bytes().to_vec()),
                    extra: vec![(owner.atoms.GRAIN_DICTATION, payload.to_vec())],
                })
            })
        }

        pub(super) fn write_transient(previous: &PreviousClipboard) -> Result<(), String> {
            with_owner(|owner| {
                let content = match previous {
                    PreviousClipboard::Text(text) => {
                        OfferedContent::Text(text.as_bytes().to_vec())
                    }
                    PreviousClipboard::Image(img) => OfferedContent::Png(encode_rgba_png(img)?),
                    PreviousClipboard::Empty => return owner.clear(),
                };
                owner.publish(SelectionOffer {
                    content,
                    extra: vec![
                        (
                            owner.atoms.KDE_PASSWORD_HINT,
                            LINUX_KDE_PASSWORD_HINT_VALUE.to_vec(),
                        ),
                        (owner.atoms.GRAIN_TRANSIENT, Vec::new()),
                    ],
                })
            })
        }
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
mod platform {
    use super::PreviousClipboard;

    pub(super) fn write_dictation(_text: &str, _payload: &[u8]) -> Result<(), String> {
        Err("Clipboard marker is not implemented on this platform".to_string())
    }

    pub(super) fn write_transient(_previous: &PreviousClipboard) -> Result<(), String> {
        Err("Clipboard transient marker is not implemented on this platform".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn os_format_identifiers_match_slipstream_v1_spec() {
        assert_eq!(WIN_DICTATION_FORMAT, "Grain.Dictation.v1");
        assert_eq!(
            WIN_EXCLUDE_MONITOR_FORMAT,
            "ExcludeClipboardContentFromMonitorProcessing"
        );
        assert_eq!(WIN_CLIPBOARD_HISTORY_FORMAT, "CanIncludeInClipboardHistory");
        assert_eq!(MAC_DICTATION_TYPE, "app.grain.dictation.v1");
        assert_eq!(MAC_TRANSIENT_TYPE, "org.nspasteboard.TransientType");
        assert_eq!(LINUX_DICTATION_MIME, "application/x-grain-dictation-v1");
        assert_eq!(LINUX_KDE_PASSWORD_HINT_MIME, "x-kde-passwordManagerHint");
        assert_eq!(LINUX_KDE_PASSWORD_HINT_VALUE, b"secret");
        assert_eq!(LINUX_TRANSIENT_MIME, "application/x-grain-transient-v1");
    }

    #[test]
    fn payload_schema_has_no_bom_fits_under_1kb_and_omits_auto_lang() {
        let meta = DictationMeta::new(Some("auto"));
        let bytes = meta.encode_payload().expect("payload encodes");

        assert!(
            !bytes.starts_with(&[0xEF, 0xBB, 0xBF]),
            "payload must not include a UTF-8 BOM"
        );
        assert!(
            bytes.len() < MAX_PAYLOAD_BYTES,
            "payload must be strictly under 1 KB"
        );

        let parsed: Value = serde_json::from_slice(&bytes).expect("valid UTF-8 JSON");
        let obj = parsed.as_object().expect("JSON object");
        assert_eq!(obj.get("v").and_then(Value::as_u64), Some(1));
        assert!(obj.get("ts").and_then(Value::as_u64).unwrap_or(0) > 0);
        let id = obj.get("id").and_then(Value::as_str).expect("id string");
        assert!(
            uuid::Uuid::parse_str(id).is_ok(),
            "id must be a valid UUID: {id}"
        );
        assert!(
            !obj.contains_key("lang"),
            "'auto' language must be omitted from payload"
        );
        assert_eq!(
            obj.len(),
            3,
            "payload must contain only v, id, ts (never transcript/paths/usernames)"
        );
    }

    #[test]
    fn payload_includes_sanitized_lang_when_known() {
        let meta = DictationMeta::with_id_ts(
            "550e8400-e29b-41d4-a716-446655440000",
            1_700_000_000_123,
            Some("en_US"),
        );
        let bytes = meta.encode_payload().expect("payload encodes");
        let parsed: Value = serde_json::from_slice(&bytes).expect("valid UTF-8 JSON");
        let obj = parsed.as_object().expect("JSON object");

        assert_eq!(obj.get("v").and_then(Value::as_u64), Some(1));
        assert_eq!(
            obj.get("id").and_then(Value::as_str),
            Some("550e8400-e29b-41d4-a716-446655440000")
        );
        assert_eq!(
            obj.get("ts").and_then(Value::as_u64),
            Some(1_700_000_000_123)
        );
        assert_eq!(obj.get("lang").and_then(Value::as_str), Some("en-US"));
        assert_eq!(obj.len(), 4);
        assert!(bytes.len() < MAX_PAYLOAD_BYTES);
    }

    #[test]
    fn sanitize_lang_rejects_paths_and_unsafe_strings() {
        assert_eq!(sanitize_lang(None), None);
        assert_eq!(sanitize_lang(Some("")), None);
        assert_eq!(sanitize_lang(Some("   ")), None);
        assert_eq!(sanitize_lang(Some("auto")), None);
        assert_eq!(sanitize_lang(Some("AUTO")), None);
        assert_eq!(sanitize_lang(Some("C:\\Users\\alice\\file.wav")), None);
        assert_eq!(sanitize_lang(Some("/home/alice/secret")), None);
        assert_eq!(sanitize_lang(Some("hello world transcript")), None);
        assert_eq!(
            sanitize_lang(Some("a-very-long-invalid-language-tag-exceeding-limit")),
            None
        );
        assert_eq!(sanitize_lang(Some("pt-BR")), Some("pt-BR".to_string()));
        assert_eq!(sanitize_lang(Some("zh-Hant")), Some("zh-Hant".to_string()));
    }

    #[test]
    fn distinct_dictations_get_fresh_uuids_while_reused_meta_keeps_id() {
        let first = DictationMeta::new(Some("en-US"));
        let second = DictationMeta::new(Some("en-US"));
        assert_ne!(first.id, second.id);

        let p1 = first.encode_payload().expect("first encode");
        let p2 = first.encode_payload().expect("second encode");
        assert_eq!(p1, p2, "re-writing the same dictation reuses its exact id/ts");
    }

    #[test]
    fn payload_rejects_oversized_id() {
        let huge = "x".repeat(MAX_PAYLOAD_BYTES);
        let meta = DictationMeta::with_id_ts(huge, 123, None);
        assert!(meta.encode_payload().is_err());
    }

    #[test]
    fn history_copy_reuses_last_dictation_id_and_caches_older_entries() {
        let meta = DictationMeta::new(Some("en-US"));
        record_last_dictation("Check quarterly numbers.", &meta);

        let reused = meta_for_history_copy(42, "Check quarterly numbers.", 1_700_000_000);
        assert_eq!(reused.id, meta.id);
        assert_eq!(reused.ts, meta.ts);

        let older_first = meta_for_history_copy(41, "An older dictation", 1_699_000_000);
        let older_second = meta_for_history_copy(41, "An older dictation", 1_699_000_000);
        assert_ne!(older_first.id, meta.id);
        assert_eq!(older_first.id, older_second.id);
        assert_eq!(older_first.ts, 1_699_000_000_000);
    }

    #[cfg(windows)]
    mod win_clipboard_tests {
        use super::*;
        use std::sync::Mutex;
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::HGLOBAL;
        use windows::Win32::System::DataExchange::{
            CloseClipboard, EnumClipboardFormats, GetClipboardData, OpenClipboard,
            RegisterClipboardFormatW,
        };
        use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
        use windows::Win32::System::Ole::{CF_DIBV5, CF_UNICODETEXT};

        static CLIPBOARD_TEST_LOCK: Mutex<()> = Mutex::new(());

        fn read_clipboard_formats() -> (Vec<u32>, Option<String>, Option<Vec<u8>>, Option<u32>) {
            let dictation_fmt = win_dictation_format_id().expect("dictation format registered");
            let history_fmt = {
                let w: Vec<u16> = WIN_CLIPBOARD_HISTORY_FORMAT
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect();
                unsafe { RegisterClipboardFormatW(PCWSTR(w.as_ptr())) }
            };

            unsafe {
                OpenClipboard(None).expect("OpenClipboard for verification");
                let mut formats = Vec::new();
                let mut f = 0u32;
                loop {
                    f = EnumClipboardFormats(f);
                    if f == 0 {
                        break;
                    }
                    formats.push(f);
                }

                let text = GetClipboardData(CF_UNICODETEXT.0 as u32).ok().and_then(|h| {
                    let hg = HGLOBAL(h.0);
                    let ptr = GlobalLock(hg) as *const u16;
                    if ptr.is_null() {
                        return None;
                    }
                    let mut len = 0usize;
                    while *ptr.add(len) != 0 {
                        len += 1;
                    }
                    let slice = std::slice::from_raw_parts(ptr, len);
                    let s = String::from_utf16_lossy(slice);
                    let _ = GlobalUnlock(hg);
                    Some(s)
                });

                let marker = GetClipboardData(dictation_fmt).ok().and_then(|h| {
                    let hg = HGLOBAL(h.0);
                    let size = GlobalSize(hg);
                    let ptr = GlobalLock(hg) as *const u8;
                    if ptr.is_null() || size == 0 {
                        return None;
                    }
                    let bytes = std::slice::from_raw_parts(ptr, size).to_vec();
                    let _ = GlobalUnlock(hg);
                    Some(bytes)
                });

                let history_val = GetClipboardData(history_fmt).ok().and_then(|h| {
                    let hg = HGLOBAL(h.0);
                    let size = GlobalSize(hg);
                    let ptr = GlobalLock(hg) as *const u8;
                    if ptr.is_null() || size < 4 {
                        return None;
                    }
                    let mut arr = [0u8; 4];
                    arr.copy_from_slice(std::slice::from_raw_parts(ptr, 4));
                    let _ = GlobalUnlock(hg);
                    Some(u32::from_ne_bytes(arr))
                });

                let _ = CloseClipboard();
                (formats, text, marker, history_val)
            }
        }

        fn reg(name: &str) -> u32 {
            let w: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
            unsafe { RegisterClipboardFormatW(PCWSTR(w.as_ptr())) }
        }

        #[test]
        fn windows_dictation_and_transient_clipboard_roundtrip() {
            let _lock = CLIPBOARD_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

            // Snapshot any existing text on the developer's clipboard so we put it back.
            let (_, original_text, _, _) = read_clipboard_formats();

            let dictation_fmt = win_dictation_format_id().expect("Grain.Dictation.v1 registered");
            let exclude_fmt = reg(WIN_EXCLUDE_MONITOR_FORMAT);
            let history_fmt = reg(WIN_CLIPBOARD_HISTORY_FORMAT);
            let png_fmt = reg("PNG");

            // 1. Dictation write: CF_UNICODETEXT + Grain.Dictation.v1, NO exclude marker.
            let meta = DictationMeta::new(Some("en-US"));
            let sample_text = "Hello Slipstream — café 日本語";
            write_dictation(sample_text, &meta).expect("write_dictation succeeds");

            let (formats, text, marker, _) = read_clipboard_formats();
            assert_eq!(text.as_deref(), Some(sample_text));
            assert!(formats.contains(&(CF_UNICODETEXT.0 as u32)));
            assert!(formats.contains(&dictation_fmt));
            assert!(
                !formats.contains(&exclude_fmt),
                "dictation write must not carry ExcludeClipboardContentFromMonitorProcessing"
            );
            let marker_bytes = marker.expect("Grain.Dictation.v1 payload present");
            assert!(!marker_bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
            assert!(marker_bytes.len() < MAX_PAYLOAD_BYTES);
            let parsed: Value = serde_json::from_slice(&marker_bytes).expect("valid JSON");
            assert_eq!(parsed["v"], 1);
            assert_eq!(parsed["id"], meta.id);
            assert_eq!(parsed["ts"], meta.ts);
            assert_eq!(parsed["lang"], "en-US");

            // 2. Transient text restore: previous text + exclude + history=0, NO dictation marker.
            let prev = PreviousClipboard::Text("user previous clipboard".to_string());
            write_transient(&prev).expect("write_transient(Text) succeeds");
            let (formats, text, marker, history_val) = read_clipboard_formats();
            assert_eq!(text.as_deref(), Some("user previous clipboard"));
            assert!(formats.contains(&exclude_fmt));
            assert!(formats.contains(&history_fmt));
            assert_eq!(history_val, Some(0));
            assert!(
                !formats.contains(&dictation_fmt) && marker.is_none(),
                "transient restore must NOT carry Grain.Dictation.v1"
            );

            // 3. Transient image restore: CF_DIBV5 + PNG + exclude + history=0, NO dictation marker.
            let img = tauri::image::Image::new_owned(
                vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255],
                2,
                2,
            );
            write_transient(&PreviousClipboard::Image(img))
                .expect("write_transient(Image) succeeds");
            let (formats, text, marker, history_val) = read_clipboard_formats();
            assert!(text.is_none());
            assert!(formats.contains(&(CF_DIBV5.0 as u32)));
            assert!(formats.contains(&png_fmt));
            assert!(formats.contains(&exclude_fmt));
            assert!(formats.contains(&history_fmt));
            assert_eq!(history_val, Some(0));
            assert!(!formats.contains(&dictation_fmt) && marker.is_none());

            // 4. Transient empty restore: no text, exclude + history=0, NO dictation marker.
            write_transient(&PreviousClipboard::Empty).expect("write_transient(Empty) succeeds");
            let (formats, text, marker, history_val) = read_clipboard_formats();
            assert!(text.is_none());
            assert!(formats.contains(&exclude_fmt));
            assert!(formats.contains(&history_fmt));
            assert_eq!(history_val, Some(0));
            assert!(!formats.contains(&dictation_fmt) && marker.is_none());

            // Restore developer's original clipboard text if there was any.
            if let Some(orig) = original_text {
                let _ = write_transient_text(&orig);
            }
        }
    }
}
