//! OLE `IDropTarget` integration for Dock HWNDs supporting drag-to-pin (`.lnk`, `.exe`,
//! `.url`, folders), drag-to-reorder insertion index calculation, and File Shelf drop
//! classification.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Semantic classification of a dropped file/folder item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropItemKind {
    /// Executable or shortcut (`.exe`, `.lnk`, `.url`) eligible to pin to the Dock Apps section.
    PinApp,
    /// Directory eligible to pin as a macOS-style Folder Stack.
    PinFolder,
    /// Regular document/media/archive file routed to the Dock File Shelf Stack.
    ShelfFile,
}

/// Which region of the Dock tray the drag cursor is currently over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DropZone {
    AppsSection,
    ShelfSection,
    #[default]
    Outside,
}

/// Classified result of a multi-file drop payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DropClassification {
    pub kind: DropItemKind,
    pub paths: Vec<PathBuf>,
}

/// Live hover state updated during `DragEnter` / `DragOver` / `DragLeave` for drawing
/// the insertion marker and highlight glow.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DragHoverState {
    pub active: bool,
    pub cursor_screen: (i32, i32),
    pub zone: DropZone,
    pub insertion_index: Option<usize>,
    pub preview_kind: Option<DropItemKind>,
}

/// High-level drop event emitted to the Dock runtime when a drop completes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DockDropEvent {
    PinItems {
        paths: Vec<PathBuf>,
        insertion_index: usize,
    },
    ReorderPinned {
        from_index: usize,
        to_index: usize,
    },
    AddToShelf {
        paths: Vec<PathBuf>,
    },
}

/// Classify a single path by extension and directory status.
pub fn classify_path(path: &Path, is_dir: bool) -> DropItemKind {
    if is_dir {
        return DropItemKind::PinFolder;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    match ext.as_deref() {
        Some("exe" | "lnk" | "url") => DropItemKind::PinApp,
        _ => DropItemKind::ShelfFile,
    }
}

/// Classify a batch of dropped paths given the active Dock drop zone.
///
/// - Dropping on `DropZone::ShelfSection` always routes items to `DropItemKind::ShelfFile`.
/// - Dropping on `DropZone::AppsSection` pins `.exe`/`.lnk`/`.url` as `PinApp` or folders as
///   `PinFolder`; mixed/document drops fall back cleanly to `ShelfFile`.
pub fn classify_drop_paths<F>(
    paths: &[PathBuf],
    is_dir_fn: F,
    zone: DropZone,
) -> DropClassification
where
    F: Fn(&Path) -> bool,
{
    if paths.is_empty() {
        return DropClassification {
            kind: DropItemKind::ShelfFile,
            paths: Vec::new(),
        };
    }

    if zone == DropZone::ShelfSection {
        return DropClassification {
            kind: DropItemKind::ShelfFile,
            paths: paths.to_vec(),
        };
    }

    let mut all_apps = true;
    let mut all_folders = true;
    for p in paths {
        match classify_path(p, is_dir_fn(p)) {
            DropItemKind::PinApp => all_folders = false,
            DropItemKind::PinFolder => all_apps = false,
            DropItemKind::ShelfFile => {
                all_apps = false;
                all_folders = false;
            }
        }
    }

    let kind = if all_apps {
        DropItemKind::PinApp
    } else if all_folders {
        DropItemKind::PinFolder
    } else {
        DropItemKind::ShelfFile
    };

    DropClassification {
        kind,
        paths: paths.to_vec(),
    }
}

/// Compute the insertion index (`0..=slot_centers.len()`) along the Dock's main axis
/// for drag-to-pin or drag-to-reorder.
pub fn compute_insertion_index(cursor_main_axis: f32, slot_centers: &[f32]) -> usize {
    for (idx, &center) in slot_centers.iter().enumerate() {
        if cursor_main_axis < center {
            return idx;
        }
    }
    slot_centers.len()
}

/// Safely reorder an item within a `Vec` from `from_index` to `to_index`.
/// Returns `true` if the vector order changed.
pub fn reorder_vec<T>(items: &mut Vec<T>, from_index: usize, to_index: usize) -> bool {
    if items.is_empty() || from_index >= items.len() {
        return false;
    }
    let clamped_to = to_index.min(items.len() - 1);
    if from_index == clamped_to {
        return false;
    }
    let item = items.remove(from_index);
    items.insert(clamped_to, item);
    true
}

/// Callback sink bridged from the COM `IDropTarget` into the Dock runtime.
pub struct DockDropSink {
    pub hover: Mutex<DragHoverState>,
    pub pending_events: Mutex<Vec<DockDropEvent>>,
    resolve_zone_and_slot: Box<dyn Fn((i32, i32)) -> (DropZone, usize) + Send + Sync>,
}

impl DockDropSink {
    pub fn new<F>(resolve_zone_and_slot: F) -> Arc<Self>
    where
        F: Fn((i32, i32)) -> (DropZone, usize) + Send + Sync + 'static,
    {
        Arc::new(Self {
            hover: Mutex::new(DragHoverState::default()),
            pending_events: Mutex::new(Vec::new()),
            resolve_zone_and_slot: Box::new(resolve_zone_and_slot),
        })
    }

    pub fn update_hover(&self, cursor_screen: (i32, i32), preview_kind: Option<DropItemKind>) {
        let (zone, slot) = (self.resolve_zone_and_slot)(cursor_screen);
        if let Ok(mut guard) = self.hover.lock() {
            guard.active = true;
            guard.cursor_screen = cursor_screen;
            guard.zone = zone;
            guard.insertion_index = if zone == DropZone::AppsSection {
                Some(slot)
            } else {
                None
            };
            guard.preview_kind = preview_kind;
        }
    }

    pub fn clear_hover(&self) {
        if let Ok(mut guard) = self.hover.lock() {
            *guard = DragHoverState::default();
        }
    }

    pub fn push_dropped_paths(&self, cursor_screen: (i32, i32), paths: Vec<PathBuf>) {
        let (zone, slot) = (self.resolve_zone_and_slot)(cursor_screen);
        let classified = classify_drop_paths(&paths, |p| p.is_dir(), zone);
        let event = match classified.kind {
            DropItemKind::PinApp | DropItemKind::PinFolder => DockDropEvent::PinItems {
                paths: classified.paths,
                insertion_index: slot,
            },
            DropItemKind::ShelfFile => DockDropEvent::AddToShelf {
                paths: classified.paths,
            },
        };
        if let Ok(mut queue) = self.pending_events.lock() {
            queue.push(event);
        }
        self.clear_hover();
    }

    pub fn drain_events(&self) -> Vec<DockDropEvent> {
        self.pending_events
            .lock()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default()
    }

    pub fn hover_snapshot(&self) -> DragHoverState {
        self.hover.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

/// RAII handle registering an OLE `IDropTarget` on a Dock HWND and revoking it on `Drop`.
pub struct DockDropRegistration {
    hwnd: isize,
    registered: bool,
}

impl DockDropRegistration {
    pub fn register(hwnd: isize, sink: Arc<DockDropSink>) -> Result<Self, String> {
        platform::register_drop_target(hwnd, sink)?;
        Ok(Self {
            hwnd,
            registered: true,
        })
    }

    pub fn is_registered(&self) -> bool {
        self.registered
    }
}

impl Drop for DockDropRegistration {
    fn drop(&mut self) {
        if self.registered {
            platform::revoke_drop_target(self.hwnd);
            self.registered = false;
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::ffi::c_void;
    use windows::core::implement;
    use windows::Win32::Foundation::{HWND, POINTL};
    use windows::Win32::System::Com::{
        IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL,
    };
    use windows::Win32::System::Ole::{
        IDropTarget, IDropTarget_Impl, OleInitialize, RegisterDragDrop, ReleaseStgMedium,
        RevokeDragDrop, CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE,
    };
    use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

    unsafe fn extract_hdrop_paths(data_obj: &IDataObject) -> Vec<PathBuf> {
        let fmt = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let Ok(mut stg): Result<STGMEDIUM, _> = data_obj.GetData(&fmt) else {
            return Vec::new();
        };
        let hdrop = HDROP(stg.u.hGlobal.0);
        let mut paths = Vec::new();
        if !hdrop.0.is_null() {
            let count = DragQueryFileW(hdrop, u32::MAX, None);
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, None);
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0u16; (len as usize) + 1];
                let copied = DragQueryFileW(hdrop, i, Some(&mut buf));
                if copied > 0 {
                    let s = String::from_utf16_lossy(&buf[..copied as usize]);
                    paths.push(PathBuf::from(s));
                }
            }
        }
        ReleaseStgMedium(&mut stg);
        paths
    }

    #[implement(IDropTarget)]
    struct DockDropTargetCom {
        sink: Arc<DockDropSink>,
        preview_kind: Mutex<Option<DropItemKind>>,
    }

    impl IDropTarget_Impl for DockDropTargetCom_Impl {
        fn DragEnter(
            &self,
            pdataobj: Option<&IDataObject>,
            _grfkeystate: MODIFIERKEYS_FLAGS,
            pt: &POINTL,
            pdweffect: *mut DROPEFFECT,
        ) -> windows_core::Result<()> {
            let paths = pdataobj
                .map(|obj| unsafe { extract_hdrop_paths(obj) })
                .unwrap_or_default();
            let preview = if paths.is_empty() {
                None
            } else {
                Some(classify_drop_paths(&paths, |p| p.is_dir(), DropZone::AppsSection).kind)
            };
            if let Ok(mut guard) = self.preview_kind.lock() {
                *guard = preview;
            }
            self.sink.update_hover((pt.x, pt.y), preview);
            if !pdweffect.is_null() {
                unsafe {
                    *pdweffect = match preview {
                        Some(DropItemKind::PinApp | DropItemKind::PinFolder) => DROPEFFECT_LINK,
                        Some(DropItemKind::ShelfFile) => DROPEFFECT_COPY,
                        None => DROPEFFECT_NONE,
                    };
                }
            }
            Ok(())
        }

        fn DragOver(
            &self,
            _grfkeystate: MODIFIERKEYS_FLAGS,
            pt: &POINTL,
            pdweffect: *mut DROPEFFECT,
        ) -> windows_core::Result<()> {
            let preview = self.preview_kind.lock().ok().and_then(|g| *g);
            self.sink.update_hover((pt.x, pt.y), preview);
            if !pdweffect.is_null() {
                unsafe {
                    *pdweffect = match preview {
                        Some(DropItemKind::PinApp | DropItemKind::PinFolder) => DROPEFFECT_LINK,
                        Some(DropItemKind::ShelfFile) => DROPEFFECT_COPY,
                        None => DROPEFFECT_NONE,
                    };
                }
            }
            Ok(())
        }

        fn DragLeave(&self) -> windows_core::Result<()> {
            if let Ok(mut guard) = self.preview_kind.lock() {
                *guard = None;
            }
            self.sink.clear_hover();
            Ok(())
        }

        fn Drop(
            &self,
            pdataobj: Option<&IDataObject>,
            _grfkeystate: MODIFIERKEYS_FLAGS,
            pt: &POINTL,
            pdweffect: *mut DROPEFFECT,
        ) -> windows_core::Result<()> {
            let paths = pdataobj
                .map(|obj| unsafe { extract_hdrop_paths(obj) })
                .unwrap_or_default();
            if paths.is_empty() {
                if !pdweffect.is_null() {
                    unsafe {
                        *pdweffect = DROPEFFECT_NONE;
                    }
                }
                self.sink.clear_hover();
                return Ok(());
            }
            if !pdweffect.is_null() {
                unsafe {
                    *pdweffect = DROPEFFECT_COPY;
                }
            }
            self.sink.push_dropped_paths((pt.x, pt.y), paths);
            Ok(())
        }
    }

    pub fn register_drop_target(raw_hwnd: isize, sink: Arc<DockDropSink>) -> Result<(), String> {
        unsafe {
            let _ = OleInitialize(None);
            let target: IDropTarget = DockDropTargetCom {
                sink,
                preview_kind: Mutex::new(None),
            }
            .into();
            RegisterDragDrop(HWND(raw_hwnd as *mut c_void), &target)
                .map_err(|e| format!("RegisterDragDrop failed: {e}"))
        }
    }

    pub fn revoke_drop_target(raw_hwnd: isize) {
        unsafe {
            let _ = RevokeDragDrop(HWND(raw_hwnd as *mut c_void));
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub fn register_drop_target(_raw_hwnd: isize, _sink: Arc<DockDropSink>) -> Result<(), String> {
        Ok(())
    }

    pub fn revoke_drop_target(_raw_hwnd: isize) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_classification_distinguishes_apps_folders_and_shelf_files() {
        assert_eq!(
            classify_path(Path::new(r"C:\Apps\Code.exe"), false),
            DropItemKind::PinApp
        );
        assert_eq!(
            classify_path(Path::new(r"C:\Desktop\Browser.LNK"), false),
            DropItemKind::PinApp
        );
        assert_eq!(
            classify_path(Path::new(r"C:\Links\Neux.url"), false),
            DropItemKind::PinApp
        );
        assert_eq!(
            classify_path(Path::new(r"C:\Users\Vaii\Downloads"), true),
            DropItemKind::PinFolder
        );
        assert_eq!(
            classify_path(Path::new(r"C:\Docs\report.pdf"), false),
            DropItemKind::ShelfFile
        );
    }

    #[test]
    fn shelf_zone_forces_shelf_classification() {
        let paths = vec![PathBuf::from(r"C:\Apps\Code.exe")];
        let shelf = classify_drop_paths(&paths, |_| false, DropZone::ShelfSection);
        assert_eq!(shelf.kind, DropItemKind::ShelfFile);

        let apps = classify_drop_paths(&paths, |_| false, DropZone::AppsSection);
        assert_eq!(apps.kind, DropItemKind::PinApp);
    }

    #[test]
    fn insertion_index_and_reorder_work_across_edges() {
        let centers = [100.0, 160.0, 220.0, 280.0];
        assert_eq!(compute_insertion_index(50.0, &centers), 0);
        assert_eq!(compute_insertion_index(120.0, &centers), 1);
        assert_eq!(compute_insertion_index(219.9, &centers), 2);
        assert_eq!(compute_insertion_index(300.0, &centers), 4);

        let mut list = vec!["a", "b", "c", "d"];
        assert!(reorder_vec(&mut list, 3, 1));
        assert_eq!(list, vec!["a", "d", "b", "c"]);
        assert!(!reorder_vec(&mut list, 1, 1));
    }

    #[test]
    fn drop_sink_emits_pin_and_shelf_events() {
        let sink = DockDropSink::new(|(x, _)| {
            if x < 500 {
                (DropZone::AppsSection, 2)
            } else {
                (DropZone::ShelfSection, 0)
            }
        });

        sink.update_hover((200, 1040), Some(DropItemKind::PinApp));
        let hover = sink.hover_snapshot();
        assert!(hover.active);
        assert_eq!(hover.insertion_index, Some(2));

        sink.push_dropped_paths((200, 1040), vec![PathBuf::from("app.exe")]);
        sink.push_dropped_paths((700, 1040), vec![PathBuf::from("photo.png")]);

        let events = sink.drain_events();
        assert_eq!(events.len(), 2);
        assert_eq!(
            events[0],
            DockDropEvent::PinItems {
                paths: vec![PathBuf::from("app.exe")],
                insertion_index: 2,
            }
        );
        assert_eq!(
            events[1],
            DockDropEvent::AddToShelf {
                paths: vec![PathBuf::from("photo.png")],
            }
        );
    }
}
