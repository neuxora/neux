use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use crate::platform::events::{AppEvent, EventBus};

use crate::platform::media::{fnv1a_hex, ArtCache};
use crate::services::store::{app_data_dir, local_data_dir, write_json_atomic};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShelfItem {
    pub id: String,
    /// "file" | "url" | "text"
    pub kind: String,
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub icon_hash: Option<String>,
    pub preview: Option<String>,
    pub added_at: i64,
}

pub struct ShelfStore {
    shelf_dir: PathBuf,
    meta_path: PathBuf,
    items: Mutex<Vec<ShelfItem>>,
    art_cache: Arc<ArtCache>,
}

impl ShelfStore {
    pub fn open_default(art_cache: Arc<ArtCache>, clear_on_startup: bool) -> Self {
        let shelf_dir = local_data_dir().join("Shelf");
        let meta_path = app_data_dir().join("data").join("shelf.json");
        let _ = fs::create_dir_all(&shelf_dir);

        let mut items: Vec<ShelfItem> = if clear_on_startup {
            Vec::new()
        } else {
            fs::read_to_string(&meta_path)
                .ok()
                .and_then(|raw| serde_json::from_str::<Vec<ShelfItem>>(&raw).ok())
                .unwrap_or_default()
                .into_iter()
                .filter(|item| Path::new(&item.path).exists())
                .collect()
        };

        // Re-hydrate shell icons into the in-memory ArtCache.
        for item in &mut items {
            if let Some(hash) = extract_and_cache_icon(&item.path, &art_cache) {
                item.icon_hash = Some(hash);
            }
        }

        if clear_on_startup {
            let _ = write_json_atomic(&meta_path, &items);
        }

        Self {
            shelf_dir,
            meta_path,
            items: Mutex::new(items),
            art_cache,
        }
    }

    pub fn list(&self) -> Vec<ShelfItem> {
        self.items.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn add_files(&self, bus: &EventBus, paths: Vec<String>) -> Result<Vec<ShelfItem>, String> {
        let mut guard = self
            .items
            .lock()
            .map_err(|_| "shelf lock poisoned".to_string())?;

        for raw_path in paths {
            let trimmed = raw_path.trim();
            if trimmed.is_empty() {
                continue;
            }
            let p = Path::new(trimmed);
            if !p.exists() {
                continue;
            }
            let canonical = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
            let path_str = strip_verbatim_prefix(&canonical.to_string_lossy());

            // Avoid duplicate path entries.
            if guard.iter().any(|i| i.path.eq_ignore_ascii_case(&path_str)) {
                continue;
            }

            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| path_str.clone());
            let size_bytes = fs::metadata(p).map(|m| m.len()).unwrap_or(0);
            let kind = if path_str.to_lowercase().ends_with(".url") {
                "url"
            } else if path_str.to_lowercase().ends_with(".neuxtext")
                || path_str.to_lowercase().ends_with(".xarrtext")
            {
                "text"
            } else {
                "file"
            };
            let icon_hash = extract_and_cache_icon(&path_str, &self.art_cache);
            let now = Utc::now().timestamp_millis();
            let id = fnv1a_hex(format!("{path_str}:{now}").as_bytes());

            guard.insert(
                0,
                ShelfItem {
                    id,
                    kind: kind.to_string(),
                    name,
                    path: path_str,
                    size_bytes,
                    icon_hash,
                    preview: None,
                    added_at: now,
                },
            );
        }

        let snapshot = guard.clone();
        let _ = write_json_atomic(&self.meta_path, &snapshot);
        bus.emit(AppEvent::ShelfUpdated(snapshot.clone()));
        Ok(snapshot)
    }

    pub fn add_text(
        &self,
        bus: &EventBus,
        text: String,
        title: Option<String>,
    ) -> Result<ShelfItem, String> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err("text snippet cannot be empty".to_string());
        }
        let _ = fs::create_dir_all(&self.shelf_dir);

        let now = Utc::now().timestamp_millis();
        let id = fnv1a_hex(format!("{trimmed}:{now}").as_bytes());
        let is_url = trimmed.starts_with("http://") || trimmed.starts_with("https://");

        let (kind, filename, file_contents) = if is_url {
            let safe_title = sanitize_filename(
                title
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("Link"),
            );
            (
                "url".to_string(),
                format!("{safe_title}-{}.url", &id[..6]),
                format!("[InternetShortcut]\r\nURL={trimmed}\r\n"),
            )
        } else {
            let derived = title
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.to_string())
                .unwrap_or_else(|| {
                    trimmed
                        .lines()
                        .next()
                        .unwrap_or("Snippet")
                        .chars()
                        .take(32)
                        .collect()
                });
            let safe_title = sanitize_filename(&derived);
            (
                "text".to_string(),
                format!("{safe_title}-{}.neuxtext", &id[..6]),
                trimmed.to_string(),
            )
        };

        let target_path = self.shelf_dir.join(&filename);
        fs::write(&target_path, file_contents.as_bytes())
            .map_err(|e| format!("failed to write shelf item: {e}"))?;
        let path_str = target_path.to_string_lossy().to_string();
        let size_bytes = file_contents.len() as u64;
        let icon_hash = extract_and_cache_icon(&path_str, &self.art_cache);
        let preview = Some(trimmed.chars().take(120).collect());

        let item = ShelfItem {
            id,
            kind,
            name: filename,
            path: path_str,
            size_bytes,
            icon_hash,
            preview,
            added_at: now,
        };

        let mut guard = self
            .items
            .lock()
            .map_err(|_| "shelf lock poisoned".to_string())?;
        guard.insert(0, item.clone());
        let snapshot = guard.clone();
        let _ = write_json_atomic(&self.meta_path, &snapshot);
        bus.emit(AppEvent::ShelfUpdated(snapshot));
        Ok(item)
    }

    /// G2: encode a BGRA screenshot as PNG into the shelf dir and add it as a shelf item.
    pub fn add_png(&self, bus: &EventBus, bgra: &[u8], w: u32, h: u32) -> Result<(), String> {
        let _ = fs::create_dir_all(&self.shelf_dir);
        let name = format!("Screenshot-{}.png", chrono::Local::now().format("%Y%m%d-%H%M%S"));
        let path = self.shelf_dir.join(name);
        encode_png(&path, bgra, w, h)?;
        self.add_files(bus, vec![path.to_string_lossy().to_string()]).map(|_| ())
    }

    pub fn remove(&self, bus: &EventBus, id: &str) -> Result<Vec<ShelfItem>, String> {
        let mut guard = self
            .items
            .lock()
            .map_err(|_| "shelf lock poisoned".to_string())?;
        if let Some(pos) = guard.iter().position(|i| i.id == id) {
            let removed = guard.remove(pos);
            // Clean up managed `.url` / `.neuxtext` files stored inside Shelf dir.
            if Path::new(&removed.path).starts_with(&self.shelf_dir) {
                let _ = fs::remove_file(&removed.path);
            }
        }
        let snapshot = guard.clone();
        let _ = write_json_atomic(&self.meta_path, &snapshot);
        bus.emit(AppEvent::ShelfUpdated(snapshot.clone()));
        Ok(snapshot)
    }

    pub fn clear(&self, bus: &EventBus) -> Result<(), String> {
        let mut guard = self
            .items
            .lock()
            .map_err(|_| "shelf lock poisoned".to_string())?;
        for item in guard.drain(..) {
            if Path::new(&item.path).starts_with(&self.shelf_dir) {
                let _ = fs::remove_file(&item.path);
            }
        }
        let empty: Vec<ShelfItem> = Vec::new();
        let _ = write_json_atomic(&self.meta_path, &empty);
        bus.emit(AppEvent::ShelfUpdated(empty));
        Ok(())
    }

    pub fn open_item(&self, id: &str) -> Result<(), String> {
        let path = self
            .items
            .lock()
            .map_err(|_| "shelf lock poisoned".to_string())?
            .iter()
            .find(|i| i.id == id)
            .map(|i| i.path.clone())
            .ok_or_else(|| "shelf item not found".to_string())?;

        #[cfg(windows)]
        {
            use windows::core::{w, HSTRING};
            use windows::Win32::UI::Shell::ShellExecuteW;
            use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

            let wide_path = HSTRING::from(&path);
            unsafe {
                ShellExecuteW(None, w!("open"), &wide_path, None, None, SW_SHOWNORMAL);
            }
        }
        #[cfg(not(windows))]
        {
            let _ = path;
        }
        Ok(())
    }

    /// Initiate a native Win32 OLE outbound drag-and-drop (`DoDragDrop` with `CF_HDROP`).
    pub fn start_drag(&self, ids: Vec<String>) -> Result<(), String> {
        let paths: Vec<String> = {
            let guard = self
                .items
                .lock()
                .map_err(|_| "shelf lock poisoned".to_string())?;
            guard
                .iter()
                .filter(|item| ids.iter().any(|id| id == &item.id))
                .filter(|item| Path::new(&item.path).exists())
                .map(|item| item.path.clone())
                .collect()
        };

        if paths.is_empty() {
            return Err("no valid shelf items to drag".to_string());
        }

        #[cfg(windows)]
        {
            // Run DoDragDrop on a dedicated STA thread with OleInitialize so it never blocks Tauri's IPC pool.
            std::thread::Builder::new()
                .name("neux-ole-drag".to_string())
                .spawn(move || {
                    let _ = perform_ole_hdrop_drag(paths);
                })
                .map_err(|e| format!("failed to spawn drag thread: {e}"))?;
        }

        Ok(())
    }

    /// Same as `start_drag` but runs `DoDragDrop` on the calling (UI) thread so it owns the
    /// mouse capture. Blocks until the drag ends and pumps messages: call outside any `APP` borrow.
    pub fn start_drag_blocking(&self, ids: Vec<String>) -> Result<(), String> {
        let paths: Vec<String> = {
            let guard = self.items.lock().map_err(|_| "shelf lock poisoned".to_string())?;
            guard
                .iter()
                .filter(|i| ids.contains(&i.id) && Path::new(&i.path).exists())
                .map(|i| i.path.clone())
                .collect()
        };
        if paths.is_empty() {
            return Err("no valid shelf items to drag".to_string());
        }
        #[cfg(windows)]
        perform_ole_hdrop_drag(paths).map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// WIC PNG encode of a BGRA bitmap (call off the UI thread; initializes COM for the caller).
#[cfg(windows)]
fn encode_png(path: &Path, bgra: &[u8], w: u32, h: u32) -> Result<(), String> {
    use windows::core::{Interface, PCWSTR};
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA,
        IWICImagingFactory, WICBitmapEncoderNoCache,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, IStream, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
    };

    if bgra.len() < (w as usize) * (h as usize) * 4 {
        return Err("bitmap buffer too small".to_string());
    }
    let e = |what: &str| {
        let what = what.to_string();
        move |err: windows::core::Error| format!("PNG {what}: {err}")
    };
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).map_err(e("factory"))?;
        let stream = wic.CreateStream().map_err(e("stream"))?;
        let wide: Vec<u16> = path.to_string_lossy().encode_utf16().chain(Some(0)).collect();
        stream
            .InitializeFromFilename(PCWSTR(wide.as_ptr()), 0x4000_0000) // GENERIC_WRITE
            .map_err(e("open"))?;
        let istream: IStream = stream.cast().map_err(e("cast"))?;
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null()).map_err(e("encoder"))?;
        encoder.Initialize(&istream, WICBitmapEncoderNoCache).map_err(e("init"))?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut()).map_err(e("frame"))?;
        let frame = frame.ok_or("PNG frame missing")?;
        frame.Initialize(None).map_err(e("frame init"))?;
        frame.SetSize(w, h).map_err(e("size"))?;
        let mut fmt = GUID_WICPixelFormat32bppBGRA;
        frame.SetPixelFormat(&mut fmt).map_err(e("format"))?;
        frame.WritePixels(h, w * 4, &bgra[..(w as usize) * (h as usize) * 4]).map_err(e("pixels"))?;
        frame.Commit().map_err(e("frame commit"))?;
        encoder.Commit().map_err(e("commit"))?;
    }
    Ok(())
}

#[cfg(not(windows))]
fn encode_png(_path: &Path, _bgra: &[u8], _w: u32, _h: u32) -> Result<(), String> {
    Err("PNG encode is Windows-only".to_string())
}

/// Inbound drop contents: file paths (CF_HDROP) or text / URL (CF_UNICODETEXT).
#[derive(Default)]
pub struct DropPayload {
    pub files: Vec<String>,
    pub text: Option<String>,
}

#[cfg(windows)]
fn drop_format(cf: u16) -> windows::Win32::System::Com::FORMATETC {
    use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
    FORMATETC {
        cfFormat: cf,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

/// True if the dragged data object carries files or text we can shelve.
#[cfg(windows)]
pub fn drop_has_payload(data: &windows::Win32::System::Com::IDataObject) -> bool {
    use windows::Win32::System::Ole::{CF_HDROP, CF_UNICODETEXT};
    unsafe {
        data.QueryGetData(&drop_format(CF_HDROP.0)).is_ok()
            || data.QueryGetData(&drop_format(CF_UNICODETEXT.0)).is_ok()
    }
}

/// Read files (preferred) or text out of a dropped data object.
#[cfg(windows)]
pub fn extract_drop_payload(data: &windows::Win32::System::Com::IDataObject) -> DropPayload {
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows::Win32::System::Ole::{ReleaseStgMedium, CF_HDROP, CF_UNICODETEXT};
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

    let mut out = DropPayload::default();
    unsafe {
        if let Ok(mut stg) = data.GetData(&drop_format(CF_HDROP.0)) {
            let hdrop = HDROP(stg.u.hGlobal.0);
            let n = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
            for i in 0..n {
                let len = DragQueryFileW(hdrop, i, None) as usize;
                let mut buf = vec![0u16; len + 1];
                let got = DragQueryFileW(hdrop, i, Some(&mut buf)) as usize;
                out.files.push(String::from_utf16_lossy(&buf[..got.min(len)]));
            }
            ReleaseStgMedium(&mut stg);
        } else if let Ok(mut stg) = data.GetData(&drop_format(CF_UNICODETEXT.0)) {
            let h = stg.u.hGlobal;
            let max = GlobalSize(h) / 2;
            let p = GlobalLock(h) as *const u16;
            if !p.is_null() {
                let mut len = 0;
                while len < max && *p.add(len) != 0 {
                    len += 1;
                }
                out.text = Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, len)));
                let _ = GlobalUnlock(h);
            }
            ReleaseStgMedium(&mut stg);
        }
    }
    out
}

fn strip_verbatim_prefix(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        path.to_string()
    }
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "item".to_string()
    } else {
        trimmed.chars().take(48).collect()
    }
}

/// Extract shell icon via `SHGetFileInfoW`, encode as 32-bit BMP, and cache under `icon/<hash>`.
#[cfg(windows)]
fn extract_and_cache_icon(path: &str, art_cache: &ArtCache) -> Option<String> {
    use std::mem::size_of;
    use windows::core::HSTRING;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
    use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON};
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, DrawIconEx, DI_NORMAL};

    let wide = HSTRING::from(path);
    unsafe {
        let mut sfi = SHFILEINFOW::default();
        let res = SHGetFileInfoW(
            &wide,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut sfi),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if res == 0 || sfi.hIcon.is_invalid() {
            return None;
        }

        let size: i32 = 32;
        let hdc = CreateCompatibleDC(None);
        if hdc.is_invalid() {
            let _ = DestroyIcon(sfi.hIcon);
            return None;
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: size, // bottom-up DIB for standard BMP
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let hbm = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok();
        let bmp_bytes = if let Some(hbm) = hbm {
            if !bits.is_null() {
                let pixel_len = (size * size * 4) as usize;
                std::ptr::write_bytes(bits as *mut u8, 0, pixel_len);
                let old = SelectObject(hdc, hbm);
                let _ = DrawIconEx(hdc, 0, 0, sfi.hIcon, size, size, 0, None, DI_NORMAL);
                SelectObject(hdc, old);

                let pixel_slice = std::slice::from_raw_parts(bits as *const u8, pixel_len);
                let file_size = 14 + 40 + pixel_len;
                let mut bmp = Vec::with_capacity(file_size);
                // BITMAPFILEHEADER (14 bytes)
                bmp.extend_from_slice(b"BM");
                bmp.extend_from_slice(&(file_size as u32).to_le_bytes());
                bmp.extend_from_slice(&0u32.to_le_bytes());
                bmp.extend_from_slice(&(54u32).to_le_bytes());
                // BITMAPINFOHEADER (40 bytes)
                bmp.extend_from_slice(&(40u32).to_le_bytes());
                bmp.extend_from_slice(&size.to_le_bytes());
                bmp.extend_from_slice(&size.to_le_bytes());
                bmp.extend_from_slice(&1u16.to_le_bytes());
                bmp.extend_from_slice(&32u16.to_le_bytes());
                bmp.extend_from_slice(&0u32.to_le_bytes());
                bmp.extend_from_slice(&(pixel_len as u32).to_le_bytes());
                bmp.extend_from_slice(&0i32.to_le_bytes());
                bmp.extend_from_slice(&0i32.to_le_bytes());
                bmp.extend_from_slice(&0u32.to_le_bytes());
                bmp.extend_from_slice(&0u32.to_le_bytes());
                bmp.extend_from_slice(pixel_slice);

                let _ = DeleteObject(hbm);
                Some(bmp)
            } else {
                let _ = DeleteObject(hbm);
                None
            }
        } else {
            None
        };

        let _ = DeleteDC(hdc);
        let _ = DestroyIcon(sfi.hIcon);

        bmp_bytes.map(|bytes| {
            let hash = fnv1a_hex(&bytes);
            art_cache.insert(format!("icon/{hash}"), bytes, "image/bmp");
            hash
        })
    }
}

#[cfg(not(windows))]
fn extract_and_cache_icon(_path: &str, _art_cache: &ArtCache) -> Option<String> {
    None
}

#[cfg(windows)]
fn perform_ole_hdrop_drag(paths: Vec<String>) -> windows::core::Result<()> {
    use std::mem::size_of;
    use windows::core::{implement, Error, HRESULT};
    use windows::Win32::Foundation::{
        BOOL, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, DV_E_FORMATETC,
        E_NOTIMPL, S_OK,
    };
    use windows::Win32::System::Com::{
        IAdviseSink, IDataObject, IDataObject_Impl, IEnumFORMATETC, IEnumSTATDATA, DVASPECT_CONTENT,
        FORMATETC, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GHND};
    use windows::Win32::System::Ole::{
        DoDragDrop, IDropSource, IDropSource_Impl, OleInitialize, OleUninitialize, CF_HDROP,
        DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE,
    };
    use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
    use windows::Win32::UI::Shell::DROPFILES;

    #[implement(IDropSource)]
    struct ShelfDropSource;

    impl IDropSource_Impl for ShelfDropSource_Impl {
        fn QueryContinueDrag(&self, escape_pressed: BOOL, key_state: MODIFIERKEYS_FLAGS) -> HRESULT {
            if escape_pressed.as_bool() {
                DRAGDROP_S_CANCEL
            } else if (key_state.0 & MK_LBUTTON.0) == 0 {
                DRAGDROP_S_DROP
            } else {
                S_OK
            }
        }

        fn GiveFeedback(&self, _effect: DROPEFFECT) -> HRESULT {
            DRAGDROP_S_USEDEFAULTCURSORS
        }
    }

    #[implement(IDataObject)]
    struct HdropDataObject {
        paths: Vec<String>,
    }

    impl IDataObject_Impl for HdropDataObject_Impl {
        fn GetData(&self, format_in: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
            let fmt = unsafe { &*format_in };
            if fmt.cfFormat != CF_HDROP.0
                || (fmt.tymed & TYMED_HGLOBAL.0 as u32) == 0
                || fmt.dwAspect != DVASPECT_CONTENT.0
            {
                return Err(Error::from(DV_E_FORMATETC));
            }

            let mut wide_chars: Vec<u16> = Vec::new();
            for p in &self.paths {
                wide_chars.extend(p.encode_utf16());
                wide_chars.push(0);
            }
            wide_chars.push(0); // double null terminator

            let total_bytes = size_of::<DROPFILES>() + wide_chars.len() * size_of::<u16>();
            unsafe {
                let hglobal = GlobalAlloc(GHND, total_bytes)?;
                let ptr = GlobalLock(hglobal);
                if ptr.is_null() {
                    return Err(Error::from(DV_E_FORMATETC));
                }
                let header = ptr as *mut DROPFILES;
                (*header).pFiles = size_of::<DROPFILES>() as u32;
                (*header).fWide = BOOL(1);

                let dst = (ptr as *mut u8).add(size_of::<DROPFILES>()) as *mut u16;
                std::ptr::copy_nonoverlapping(wide_chars.as_ptr(), dst, wide_chars.len());
                let _ = GlobalUnlock(hglobal);

                Ok(STGMEDIUM {
                    tymed: TYMED_HGLOBAL.0 as u32,
                    u: STGMEDIUM_0 { hGlobal: hglobal },
                    pUnkForRelease: std::mem::ManuallyDrop::new(None),
                })
            }
        }

        fn GetDataHere(
            &self,
            _pformatetc: *const FORMATETC,
            _pmedium: *mut STGMEDIUM,
        ) -> windows::core::Result<()> {
            Err(Error::from(E_NOTIMPL))
        }

        fn QueryGetData(&self, format_in: *const FORMATETC) -> HRESULT {
            let fmt = unsafe { &*format_in };
            if fmt.cfFormat == CF_HDROP.0
                && (fmt.tymed & TYMED_HGLOBAL.0 as u32) != 0
                && fmt.dwAspect == DVASPECT_CONTENT.0
            {
                S_OK
            } else {
                DV_E_FORMATETC
            }
        }

        fn GetCanonicalFormatEtc(
            &self,
            _pformatectin: *const FORMATETC,
            pformatetcout: *mut FORMATETC,
        ) -> HRESULT {
            unsafe {
                if !pformatetcout.is_null() {
                    (*pformatetcout).ptd = std::ptr::null_mut();
                }
            }
            E_NOTIMPL
        }

        fn SetData(
            &self,
            _pformatetc: *const FORMATETC,
            _pmedium: *const STGMEDIUM,
            _frelease: BOOL,
        ) -> windows::core::Result<()> {
            Err(Error::from(E_NOTIMPL))
        }

        fn EnumFormatEtc(&self, _dwdirection: u32) -> windows::core::Result<IEnumFORMATETC> {
            Err(Error::from(E_NOTIMPL))
        }

        fn DAdvise(
            &self,
            _pformatetc: *const FORMATETC,
            _advf: u32,
            _padvsink: Option<&IAdviseSink>,
        ) -> windows::core::Result<u32> {
            Err(Error::from(E_NOTIMPL))
        }

        fn DUnadvise(&self, _dwconnection: u32) -> windows::core::Result<()> {
            Err(Error::from(E_NOTIMPL))
        }

        fn EnumDAdvise(&self) -> windows::core::Result<IEnumSTATDATA> {
            Err(Error::from(E_NOTIMPL))
        }
    }

    unsafe {
        OleInitialize(None)?;
        let data_obj: IDataObject = HdropDataObject { paths }.into();
        let drop_src: IDropSource = ShelfDropSource.into();
        let mut effect = DROPEFFECT::default();
        let _ = DoDragDrop(
            &data_obj,
            &drop_src,
            DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK,
            &mut effect,
        );
        OleUninitialize();
    }
    Ok(())
}
