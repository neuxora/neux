use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use crate::platform::events::{AppEvent, EventBus};

use crate::platform::media::fnv1a_hex;
use crate::services::store::{app_data_dir, write_json_atomic, SettingsState};
use crate::services::WidgetService;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardItem {
    pub id: String,
    pub text: String,
    pub pinned: bool,
    pub timestamp: i64,
}

pub struct ClipboardService {
    meta_path: PathBuf,
    items: Arc<Mutex<Vec<ClipboardItem>>>,
    max_items: Arc<AtomicUsize>,
    persist: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
    bus: Arc<Mutex<Option<EventBus>>>,
}

impl ClipboardService {
    pub fn new(initial_max: u32, initial_keep: bool) -> Self {
        let meta_path = app_data_dir().join("data").join("clipboard.json");
        let items = if initial_keep {
            fs::read_to_string(&meta_path)
                .ok()
                .and_then(|raw| serde_json::from_str::<Vec<ClipboardItem>>(&raw).ok())
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        Self {
            meta_path,
            items: Arc::new(Mutex::new(items)),
            max_items: Arc::new(AtomicUsize::new(initial_max.clamp(5, 50) as usize)),
            persist: Arc::new(AtomicBool::new(initial_keep)),
            running: Arc::new(AtomicBool::new(false)),
            bus: Arc::new(Mutex::new(None)),
        }
    }

    pub fn list(&self) -> Vec<ClipboardItem> {
        self.items.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn copy(&self, id: &str) -> Result<(), String> {
        let text = self
            .items
            .lock()
            .map_err(|_| "clipboard lock poisoned".to_string())?
            .iter()
            .find(|i| i.id == id)
            .map(|i| i.text.clone())
            .ok_or_else(|| "clipboard item not found".to_string())?;

        set_clipboard_unicode_text(&text)
    }

    pub fn pin(&self, bus: &EventBus, id: &str, pinned: bool) -> Result<Vec<ClipboardItem>, String> {
        let mut guard = self
            .items
            .lock()
            .map_err(|_| "clipboard lock poisoned".to_string())?;
        if let Some(item) = guard.iter_mut().find(|i| i.id == id) {
            item.pinned = pinned;
        }
        sort_clipboard_items(&mut guard);
        let snapshot = guard.clone();
        self.save_if_enabled(&snapshot);
        bus.emit(AppEvent::ClipboardUpdated(snapshot.clone()));
        Ok(snapshot)
    }

    pub fn clear(
        &self,
        bus: &EventBus,
        keep_pinned: bool,
    ) -> Result<Vec<ClipboardItem>, String> {
        let mut guard = self
            .items
            .lock()
            .map_err(|_| "clipboard lock poisoned".to_string())?;
        if keep_pinned {
            guard.retain(|i| i.pinned);
        } else {
            guard.clear();
        }
        let snapshot = guard.clone();
        self.save_if_enabled(&snapshot);
        bus.emit(AppEvent::ClipboardUpdated(snapshot.clone()));
        Ok(snapshot)
    }

    fn save_if_enabled(&self, snapshot: &[ClipboardItem]) {
        if self.persist.load(Ordering::Relaxed) {
            let _ = write_json_atomic(&self.meta_path, &snapshot);
        }
    }

    fn push_captured_text(
        items: &Mutex<Vec<ClipboardItem>>,
        max_items: usize,
        persist: bool,
        meta_path: &PathBuf,
        bus: &Mutex<Option<EventBus>>,
        text: String,
    ) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let Ok(mut guard) = items.lock() else {
            return;
        };

        // Move existing entry to top (preserving pinned flag) if duplicate.
        let mut was_pinned = false;
        if let Some(pos) = guard.iter().position(|i| i.text == text) {
            was_pinned = guard[pos].pinned;
            guard.remove(pos);
        }

        let now = Utc::now().timestamp_millis();
        let id = fnv1a_hex(text.as_bytes());
        guard.insert(
            0,
            ClipboardItem {
                id,
                text,
                pinned: was_pinned,
                timestamp: now,
            },
        );

        sort_clipboard_items(&mut guard);
        // Trim unpinned entries past `max_items`.
        while guard.len() > max_items {
            if let Some(pos) = guard.iter().rposition(|i| !i.pinned) {
                guard.remove(pos);
            } else {
                break;
            }
        }

        let snapshot = guard.clone();
        drop(guard);

        if persist {
            let _ = write_json_atomic(meta_path, &snapshot);
        }
        if let Ok(bus_guard) = bus.lock() {
            if let Some(ref b) = *bus_guard {
                b.emit(AppEvent::ClipboardUpdated(snapshot));
            }
        }
    }
}

fn sort_clipboard_items(items: &mut [ClipboardItem]) {
    items.sort_by(|a, b| b.pinned.cmp(&a.pinned).then_with(|| b.timestamp.cmp(&a.timestamp)));
}

impl WidgetService for ClipboardService {
    fn id(&self) -> &'static str {
        "clipboard"
    }

    fn is_enabled(&self, settings: &SettingsState) -> bool {
        settings.shelf.clipboard_enabled
    }

    fn on_settings_changed(&self, settings: &serde_json::Value) {
        if let Some(shelf) = settings.get("shelf") {
            if let Some(max) = shelf.get("clipboardMax").and_then(|v| v.as_u64()) {
                self.max_items
                    .store((max as usize).clamp(5, 50), Ordering::Relaxed);
            }
            if let Some(keep) = shelf.get("clipboardKeep").and_then(|v| v.as_bool()) {
                self.persist.store(keep, Ordering::Relaxed);
            }
        }
    }

    fn start(&self, bus: EventBus) -> Result<(), String> {
        if let Ok(mut g) = self.bus.lock() {
            *g = Some(bus);
        }
        if self.running.swap(true, Ordering::SeqCst) {
            return Ok(());
        }

        let items = Arc::clone(&self.items);
        let max_items = Arc::clone(&self.max_items);
        let persist = Arc::clone(&self.persist);
        let running = Arc::clone(&self.running);
        let bus_ref = Arc::clone(&self.bus);
        let meta_path = self.meta_path.clone();

        std::thread::Builder::new()
            .name("xarr-clipboard-listener".to_string())
            .spawn(move || {
                #[cfg(windows)]
                run_clipboard_listener_loop(
                    items,
                    max_items,
                    persist,
                    running,
                    bus_ref,
                    meta_path,
                );
            })
            .map_err(|e| format!("failed to spawn clipboard listener: {e}"))?;

        Ok(())
    }

    fn stop(&self) -> Result<(), String> {
        self.running.store(false, Ordering::SeqCst);
        Ok(())
    }
}

#[cfg(windows)]
fn run_clipboard_listener_loop(
    items: Arc<Mutex<Vec<ClipboardItem>>>,
    max_items: Arc<AtomicUsize>,
    persist: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
    app_handle: Arc<Mutex<Option<EventBus>>>,
    meta_path: PathBuf,
) {
    use std::time::Duration;
    use windows::core::w;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::DataExchange::{
        AddClipboardFormatListener, GetClipboardSequenceNumber, RemoveClipboardFormatListener,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, PeekMessageW,
        RegisterClassW, TranslateMessage, HWND_MESSAGE, MSG, PM_REMOVE, WM_CLIPBOARDUPDATE,
        WNDCLASSW,
    };

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    unsafe {
        let hinstance = GetModuleHandleW(None).unwrap_or_default();
        let class_name = w!("XarrIslandClipboardListener");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let Ok(hwnd) = CreateWindowExW(
            Default::default(),
            class_name,
            w!(""),
            Default::default(),
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            None,
            hinstance,
            None,
        ) else {
            return;
        };

        let _ = AddClipboardFormatListener(hwnd);
        let mut last_seq = GetClipboardSequenceNumber();
        let mut msg = MSG::default();

        while running.load(Ordering::Relaxed) {
            let mut saw_update = false;
            while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_CLIPBOARDUPDATE {
                    saw_update = true;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            let cur_seq = GetClipboardSequenceNumber();
            if saw_update || cur_seq != last_seq {
                last_seq = cur_seq;
                if let Some(text) = read_clipboard_unicode_text_safe() {
                    ClipboardService::push_captured_text(
                        &items,
                        max_items.load(Ordering::Relaxed),
                        persist.load(Ordering::Relaxed),
                        &meta_path,
                        &app_handle,
                        text,
                    );
                } else if windows::Win32::System::DataExchange::IsClipboardFormatAvailable(
                    windows::Win32::System::Ole::CF_DIB.0 as u32,
                )
                .is_ok()
                {
                    // G2: bitmap without text (Win+Shift+S / PrintScreen). The UI thread reads it.
                    if let Ok(g) = app_handle.lock() {
                        if let Some(b) = g.as_ref() {
                            b.emit(AppEvent::ClipboardImage);
                        }
                    }
                }
            }

            std::thread::sleep(Duration::from_millis(80));
        }

        let _ = RemoveClipboardFormatListener(hwnd);
        let _ = DestroyWindow(hwnd);
    }
}

/// Read `CF_UNICODETEXT` while strictly honoring password-manager exclusion formats:
/// - `ExcludeClipboardContentFromMonitorProcessing`
/// - `Clipboard Viewer Ignore`
/// - `CanIncludeInClipboardHistory` (skipped when DWORD == 0)
#[cfg(windows)]
fn read_clipboard_unicode_text_safe() -> Option<String> {
    use windows::core::w;
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
        RegisterClipboardFormatW,
    };
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    use windows::Win32::System::Ole::CF_UNICODETEXT;

    unsafe {
        let fmt_exclude =
            RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
        let fmt_ignore = RegisterClipboardFormatW(w!("Clipboard Viewer Ignore"));
        let fmt_can_history = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));

        if OpenClipboard(None).is_err() {
            return None;
        }

        let result = (|| {
            if fmt_exclude != 0 && IsClipboardFormatAvailable(fmt_exclude).is_ok() {
                return None;
            }
            if fmt_ignore != 0 && IsClipboardFormatAvailable(fmt_ignore).is_ok() {
                return None;
            }
            if fmt_can_history != 0 && IsClipboardFormatAvailable(fmt_can_history).is_ok() {
                if let Ok(handle) = GetClipboardData(fmt_can_history) {
                    let hglobal = HGLOBAL(handle.0);
                    let ptr = GlobalLock(hglobal);
                    if !ptr.is_null() {
                        let allow = *(ptr as *const u32);
                        let _ = GlobalUnlock(hglobal);
                        if allow == 0 {
                            return None;
                        }
                    }
                }
            }

            if IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_err() {
                return None;
            }
            let handle = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
            let hglobal = HGLOBAL(handle.0);
            let ptr = GlobalLock(hglobal) as *const u16;
            if ptr.is_null() {
                return None;
            }

            let mut len = 0usize;
            while len < 65536 && *ptr.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let text = String::from_utf16_lossy(slice);
            let _ = GlobalUnlock(hglobal);
            Some(text)
        })();

        let _ = CloseClipboard();
        result
    }
}

#[cfg(windows)]
pub(crate) fn set_clipboard_unicode_text(text: &str) -> Result<(), String> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::CF_UNICODETEXT;

    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    let byte_len = wide.len() * std::mem::size_of::<u16>();

    unsafe {
        OpenClipboard(None).map_err(|e| format!("OpenClipboard failed: {e}"))?;
        let res = (|| {
            EmptyClipboard().map_err(|e| format!("EmptyClipboard failed: {e}"))?;
            let hglobal =
                GlobalAlloc(GMEM_MOVEABLE, byte_len).map_err(|e| format!("GlobalAlloc: {e}"))?;
            let ptr = GlobalLock(hglobal) as *mut u16;
            if ptr.is_null() {
                return Err("GlobalLock failed".to_string());
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            let _ = GlobalUnlock(hglobal);
            SetClipboardData(CF_UNICODETEXT.0 as u32, HANDLE(hglobal.0))
                .map_err(|e| format!("SetClipboardData failed: {e}"))?;
            Ok(())
        })();
        let _ = CloseClipboard();
        res
    }
}

#[cfg(not(windows))]
pub(crate) fn set_clipboard_unicode_text(_text: &str) -> Result<(), String> {
    Ok(())
}
