//! Quick Mirror (Webcam Peek) — Milestone I
//!
//! Captures live webcam frames on a dedicated background thread using Win32
//! `avicap32.dll` (loaded dynamically with zero extra Cargo dependencies),
//! converts frames to top-down premultiplied-ready BGRA, and horizontally
//! mirrors them so the preview behaves like a real mirror.
//!
//! If no camera is attached or the camera is in use, `WebcamMirror` transitions
//! cleanly to `MirrorStatus::Unavailable(...)` without panicking or hanging.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

/// A single horizontally mirrored BGRA video frame.
#[derive(Debug, Clone)]
pub struct MirrorFrame {
    pub bgra: Vec<u8>,
    pub w: u32,
    pub h: u32,
    pub seq: u64,
}

/// Lifecycle state of a [`WebcamMirror`] session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirrorStatus {
    Starting,
    Active,
    Unavailable(String),
    Stopped,
}

/// Flip a `w x h` BGRA pixel buffer horizontally in-place so the webcam feed
/// acts like a real mirror. No-ops safely on empty or undersized buffers.
pub fn mirror_flip_horizontal(bgra: &mut [u8], w: usize, h: usize) {
    if w <= 1 || h == 0 {
        return;
    }
    let Some(row_bytes) = w.checked_mul(4) else {
        return;
    };
    let Some(total_bytes) = row_bytes.checked_mul(h) else {
        return;
    };
    if bgra.len() < total_bytes {
        return;
    }

    for row in bgra[..total_bytes].chunks_exact_mut(row_bytes) {
        let half = w / 2;
        for x in 0..half {
            let left = x * 4;
            let right = (w - 1 - x) * 4;
            for c in 0..4 {
                row.swap(left + c, right + c);
            }
        }
    }
}

/// Convert raw VFW video frame bytes (`BI_RGB` 32-bit, `BI_RGB` 24-bit, or `YUY2`)
/// into a top-down, horizontally mirrored BGRA buffer.
pub(crate) fn convert_raw_to_mirrored_bgra(
    raw: &[u8],
    width: usize,
    height: usize,
    bit_count: u16,
    compression: u32,
    top_down: bool,
) -> Option<Vec<u8>> {
    if width == 0 || height == 0 {
        return None;
    }
    let pixel_count = width.checked_mul(height)?;
    let out_len = pixel_count.checked_mul(4)?;
    let mut out = vec![0u8; out_len];

    const BI_RGB: u32 = 0;
    const FOURCC_YUY2: u32 = 0x3259_5559; // 'Y','U','Y','2' little-endian

    match (compression, bit_count) {
        (BI_RGB, 32) => {
            let src_stride = width.checked_mul(4)?;
            if raw.len() < src_stride.checked_mul(height)? {
                return None;
            }
            for dst_y in 0..height {
                let src_y = if top_down { dst_y } else { height - 1 - dst_y };
                let src_row = &raw[src_y * src_stride..(src_y + 1) * src_stride];
                let dst_row = &mut out[dst_y * width * 4..(dst_y + 1) * width * 4];
                for x in 0..width {
                    let i = x * 4;
                    dst_row[i] = src_row[i];
                    dst_row[i + 1] = src_row[i + 1];
                    dst_row[i + 2] = src_row[i + 2];
                    dst_row[i + 3] = 255;
                }
            }
        }
        (BI_RGB, 24) => {
            // Windows DIB rows are DWORD (4-byte) aligned.
            let src_stride = ((width.checked_mul(3)?).checked_add(3)?) & !3;
            if raw.len() < src_stride.checked_mul(height)? {
                return None;
            }
            for dst_y in 0..height {
                let src_y = if top_down { dst_y } else { height - 1 - dst_y };
                let src_row = &raw[src_y * src_stride..(src_y + 1) * src_stride];
                let dst_row = &mut out[dst_y * width * 4..(dst_y + 1) * width * 4];
                for x in 0..width {
                    let si = x * 3;
                    let di = x * 4;
                    dst_row[di] = src_row[si];
                    dst_row[di + 1] = src_row[si + 1];
                    dst_row[di + 2] = src_row[si + 2];
                    dst_row[di + 3] = 255;
                }
            }
        }
        (FOURCC_YUY2, _) => {
            let src_stride = width.checked_mul(2)?;
            if raw.len() < src_stride.checked_mul(height)? {
                return None;
            }
            for dst_y in 0..height {
                let src_y = if top_down { dst_y } else { height - 1 - dst_y };
                let src_row = &raw[src_y * src_stride..(src_y + 1) * src_stride];
                let dst_row = &mut out[dst_y * width * 4..(dst_y + 1) * width * 4];
                let mut x = 0usize;
                while x + 1 < width {
                    let si = x * 2;
                    let y0 = src_row[si] as i32;
                    let u = src_row[si + 1] as i32 - 128;
                    let y1 = src_row[si + 2] as i32;
                    let v = src_row[si + 3] as i32 - 128;

                    let (b0, g0, r0) = yuv_to_bgr(y0, u, v);
                    let (b1, g1, r1) = yuv_to_bgr(y1, u, v);

                    let d0 = x * 4;
                    dst_row[d0] = b0;
                    dst_row[d0 + 1] = g0;
                    dst_row[d0 + 2] = r0;
                    dst_row[d0 + 3] = 255;

                    let d1 = (x + 1) * 4;
                    dst_row[d1] = b1;
                    dst_row[d1 + 1] = g1;
                    dst_row[d1 + 2] = r1;
                    dst_row[d1 + 3] = 255;

                    x += 2;
                }
            }
        }
        _ => return None,
    }

    mirror_flip_horizontal(&mut out, width, height);
    Some(out)
}

#[inline]
fn yuv_to_bgr(y: i32, u: i32, v: i32) -> (u8, u8, u8) {
    let c = (y - 16).max(0);
    let r = (298 * c + 409 * v + 128) >> 8;
    let g = (298 * c - 100 * u - 208 * v + 128) >> 8;
    let b = (298 * c + 516 * u + 128) >> 8;
    (
        b.clamp(0, 255) as u8,
        g.clamp(0, 255) as u8,
        r.clamp(0, 255) as u8,
    )
}

/// Handle to a live background webcam mirror capture session.
pub struct WebcamMirror {
    running: Arc<AtomicBool>,
    status: Arc<Mutex<MirrorStatus>>,
    latest: Arc<Mutex<Option<MirrorFrame>>>,
    worker: Option<JoinHandle<()>>,
}

impl WebcamMirror {
    /// Start capturing from the default system webcam on a background thread.
    pub fn start() -> Result<Self, String> {
        let running = Arc::new(AtomicBool::new(true));
        let status = Arc::new(Mutex::new(MirrorStatus::Starting));
        let latest = Arc::new(Mutex::new(None));

        let running_bg = Arc::clone(&running);
        let status_bg = Arc::clone(&status);
        let latest_bg = Arc::clone(&latest);

        let handle = std::thread::Builder::new()
            .name("neux-webcam-mirror".to_string())
            .spawn(move || {
                #[cfg(windows)]
                run_capture_loop(running_bg, status_bg, latest_bg);

                #[cfg(not(windows))]
                {
                    let _ = (running_bg, latest_bg);
                    set_status(
                        &status_bg,
                        MirrorStatus::Unavailable("Webcam capture requires Windows".to_string()),
                    );
                }
            })
            .map_err(|e| format!("failed to spawn webcam mirror thread: {e}"))?;

        Ok(Self {
            running,
            status,
            latest,
            worker: Some(handle),
        })
    }

    /// Return the most recently captured mirrored BGRA frame, if any.
    pub fn latest_frame(&self) -> Option<MirrorFrame> {
        self.latest.lock().ok().and_then(|g| g.clone())
    }

    /// Return the current capture lifecycle status.
    pub fn status(&self) -> MirrorStatus {
        self.status
            .lock()
            .map(|g| g.clone())
            .unwrap_or(MirrorStatus::Stopped)
    }

    /// Stop the capture thread and release camera resources. Idempotent.
    pub fn stop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        if let Ok(mut g) = self.latest.lock() {
            *g = None;
        }
        set_status(&self.status, MirrorStatus::Stopped);
    }
}

impl Drop for WebcamMirror {
    fn drop(&mut self) {
        self.stop();
    }
}

fn set_status(slot: &Mutex<MirrorStatus>, next: MirrorStatus) {
    if let Ok(mut g) = slot.lock() {
        *g = next;
    }
}

#[cfg(windows)]
fn has_present_camera_device() -> bool {
    use windows::core::GUID;
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiEnumDeviceInterfaces,
        SetupDiGetClassDevsW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
        SP_DEVINFO_DATA,
    };

    // KSCATEGORY_VIDEO_CAMERA: {E5323777-F976-4F5B-9B55-B94699C46E44}
    const KSCATEGORY_VIDEO_CAMERA: GUID =
        GUID::from_u128(0xe5323777_f976_4f5b_9b55_b94699c46e44);
    // GUID_DEVCLASS_CAMERA: {CA3E7AB9-B4C3-4AE6-8251-579EF933890F}
    const GUID_DEVCLASS_CAMERA: GUID = GUID::from_u128(0xca3e7ab9_b4c3_4ae6_8251_579ef933890f);

    unsafe {
        if let Ok(hdev) = SetupDiGetClassDevsW(
            Some(&KSCATEGORY_VIDEO_CAMERA),
            None,
            None,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        ) {
            let mut iface = SP_DEVICE_INTERFACE_DATA {
                cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                ..Default::default()
            };
            let found =
                SetupDiEnumDeviceInterfaces(hdev, None, &KSCATEGORY_VIDEO_CAMERA, 0, &mut iface)
                    .is_ok();
            let _ = SetupDiDestroyDeviceInfoList(hdev);
            if found {
                return true;
            }
        }

        if let Ok(hdev) =
            SetupDiGetClassDevsW(Some(&GUID_DEVCLASS_CAMERA), None, None, DIGCF_PRESENT)
        {
            let mut info = SP_DEVINFO_DATA {
                cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
                ..Default::default()
            };
            let found = SetupDiEnumDeviceInfo(hdev, 0, &mut info).is_ok();
            let _ = SetupDiDestroyDeviceInfoList(hdev);
            if found {
                return true;
            }
        }
    }

    false
}

#[cfg(windows)]
fn run_capture_loop(
    running: Arc<AtomicBool>,
    status: Arc<Mutex<MirrorStatus>>,
    latest: Arc<Mutex<Option<MirrorFrame>>>,
) {
    use std::ffi::c_void;
    use std::time::Duration;
    use windows::core::{s, w, PCWSTR};
    use windows::Win32::Foundation::{FreeLibrary, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Gdi::BITMAPINFOHEADER;
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::Win32::UI::WindowsAndMessaging::{
        DestroyWindow, DispatchMessageW, PeekMessageW, SendMessageW, TranslateMessage,
        HWND_MESSAGE, MSG, PM_REMOVE,
    };

    const WM_CAP_START: u32 = 0x0400;
    const WM_CAP_SET_CALLBACK_FRAME: u32 = WM_CAP_START + 5;
    const WM_CAP_GET_USER_DATA: u32 = WM_CAP_START + 8;
    const WM_CAP_SET_USER_DATA: u32 = WM_CAP_START + 9;
    const WM_CAP_DRIVER_CONNECT: u32 = WM_CAP_START + 10;
    const WM_CAP_DRIVER_DISCONNECT: u32 = WM_CAP_START + 11;
    const WM_CAP_GET_VIDEOFORMAT: u32 = WM_CAP_START + 44;
    const WM_CAP_SET_VIDEOFORMAT: u32 = WM_CAP_START + 45;
    const WM_CAP_GRAB_FRAME_NOSTOP: u32 = WM_CAP_START + 61;

    type CapCreateCaptureWindowWFn = unsafe extern "system" fn(
        lpsz_window_name: PCWSTR,
        dw_style: u32,
        x: i32,
        y: i32,
        n_width: i32,
        n_height: i32,
        hwnd_parent: HWND,
        n_id: i32,
    ) -> HWND;

    #[repr(C)]
    struct VideoHdr {
        lp_data: *mut u8,
        dw_buffer_length: u32,
        dw_bytes_used: u32,
        dw_time_captured: u32,
        dw_user: usize,
        dw_flags: u32,
        dw_reserved: [usize; 4],
    }

    struct CallbackContext {
        latest: Arc<Mutex<Option<MirrorFrame>>>,
        width: usize,
        height: usize,
        bit_count: u16,
        compression: u32,
        top_down: bool,
        seq: u64,
    }

    unsafe extern "system" fn frame_callback(hwnd: HWND, vh: *const VideoHdr) -> LRESULT {
        if vh.is_null() {
            return LRESULT(1);
        }
        let user_ptr = SendMessageW(hwnd, WM_CAP_GET_USER_DATA, WPARAM(0), LPARAM(0)).0;
        if user_ptr == 0 {
            return LRESULT(1);
        }
        let ctx = &mut *(user_ptr as *mut CallbackContext);
        let hdr = &*vh;
        if hdr.lp_data.is_null() || hdr.dw_bytes_used == 0 {
            return LRESULT(1);
        }
        let byte_len = (hdr.dw_bytes_used as usize).min(hdr.dw_buffer_length as usize);
        let raw = std::slice::from_raw_parts(hdr.lp_data, byte_len);

        if let Some(bgra) = convert_raw_to_mirrored_bgra(
            raw,
            ctx.width,
            ctx.height,
            ctx.bit_count,
            ctx.compression,
            ctx.top_down,
        ) {
            ctx.seq = ctx.seq.wrapping_add(1);
            let frame = MirrorFrame {
                bgra,
                w: ctx.width as u32,
                h: ctx.height as u32,
                seq: ctx.seq,
            };
            if let Ok(mut g) = ctx.latest.lock() {
                *g = Some(frame);
            }
        }
        LRESULT(1)
    }

    // Fast hardware presence check avoids driver dialogs / hangs on camera-less machines.
    if !has_present_camera_device() {
        set_status(
            &status,
            MirrorStatus::Unavailable("No camera detected".to_string()),
        );
        return;
    }

    unsafe {
        let Ok(hmod) = LoadLibraryW(w!("avicap32.dll")) else {
            set_status(
                &status,
                MirrorStatus::Unavailable("No camera detected".to_string()),
            );
            return;
        };

        let Some(proc_addr) = GetProcAddress(hmod, s!("capCreateCaptureWindowW")) else {
            let _ = FreeLibrary(hmod);
            set_status(
                &status,
                MirrorStatus::Unavailable("No camera detected".to_string()),
            );
            return;
        };

        let cap_create: CapCreateCaptureWindowWFn = std::mem::transmute(proc_addr);
        let cap_hwnd = cap_create(w!("NeuxMirror"), 0, 0, 0, 320, 240, HWND_MESSAGE, 0);
        if cap_hwnd.0.is_null() {
            let _ = FreeLibrary(hmod);
            set_status(
                &status,
                MirrorStatus::Unavailable("No camera detected".to_string()),
            );
            return;
        }

        let connected =
            SendMessageW(cap_hwnd, WM_CAP_DRIVER_CONNECT, WPARAM(0), LPARAM(0)).0 != 0;
        if !connected {
            let _ = DestroyWindow(cap_hwnd);
            let _ = FreeLibrary(hmod);
            set_status(
                &status,
                MirrorStatus::Unavailable("No camera detected".to_string()),
            );
            return;
        }

        // Inspect current format and try switching to 32-bit BI_RGB if supported.
        let fmt_size =
            SendMessageW(cap_hwnd, WM_CAP_GET_VIDEOFORMAT, WPARAM(0), LPARAM(0)).0 as usize;
        let mut fmt_buf = vec![0u8; fmt_size.max(std::mem::size_of::<BITMAPINFOHEADER>())];
        if fmt_size >= std::mem::size_of::<BITMAPINFOHEADER>() {
            SendMessageW(
                cap_hwnd,
                WM_CAP_GET_VIDEOFORMAT,
                WPARAM(fmt_buf.len()),
                LPARAM(fmt_buf.as_mut_ptr() as isize),
            );
            let hdr_ptr = fmt_buf.as_mut_ptr() as *mut BITMAPINFOHEADER;
            let mut preferred = *hdr_ptr;
            preferred.biCompression = 0; // BI_RGB
            preferred.biBitCount = 32;
            preferred.biSizeImage =
                (preferred.biWidth.unsigned_abs()) * (preferred.biHeight.unsigned_abs()) * 4;
            let _ = SendMessageW(
                cap_hwnd,
                WM_CAP_SET_VIDEOFORMAT,
                WPARAM(std::mem::size_of::<BITMAPINFOHEADER>()),
                LPARAM(&preferred as *const BITMAPINFOHEADER as isize),
            );
            // Re-read the active format accepted by the driver.
            SendMessageW(
                cap_hwnd,
                WM_CAP_GET_VIDEOFORMAT,
                WPARAM(fmt_buf.len()),
                LPARAM(fmt_buf.as_mut_ptr() as isize),
            );
        }

        let active_hdr = *(fmt_buf.as_ptr() as *const BITMAPINFOHEADER);
        let width = active_hdr.biWidth.unsigned_abs() as usize;
        let height = active_hdr.biHeight.unsigned_abs() as usize;
        if width == 0 || height == 0 {
            let _ = SendMessageW(cap_hwnd, WM_CAP_DRIVER_DISCONNECT, WPARAM(0), LPARAM(0));
            let _ = DestroyWindow(cap_hwnd);
            let _ = FreeLibrary(hmod);
            set_status(
                &status,
                MirrorStatus::Unavailable("Camera returned empty format".to_string()),
            );
            return;
        }

        let mut ctx = Box::new(CallbackContext {
            latest,
            width,
            height,
            bit_count: active_hdr.biBitCount,
            compression: active_hdr.biCompression,
            top_down: active_hdr.biHeight < 0,
            seq: 0,
        });

        let ctx_ptr = (&mut *ctx as *mut CallbackContext) as *mut c_void as isize;
        let _ = SendMessageW(cap_hwnd, WM_CAP_SET_USER_DATA, WPARAM(0), LPARAM(ctx_ptr));
        let _ = SendMessageW(
            cap_hwnd,
            WM_CAP_SET_CALLBACK_FRAME,
            WPARAM(0),
            LPARAM(frame_callback as *const () as isize),
        );

        set_status(&status, MirrorStatus::Active);

        let mut msg = MSG::default();
        while running.load(Ordering::Relaxed) {
            let _ = SendMessageW(cap_hwnd, WM_CAP_GRAB_FRAME_NOSTOP, WPARAM(0), LPARAM(0));
            while PeekMessageW(&mut msg, cap_hwnd, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            std::thread::sleep(Duration::from_millis(33));
        }

        let _ = SendMessageW(cap_hwnd, WM_CAP_SET_CALLBACK_FRAME, WPARAM(0), LPARAM(0));
        let _ = SendMessageW(cap_hwnd, WM_CAP_SET_USER_DATA, WPARAM(0), LPARAM(0));
        let _ = SendMessageW(cap_hwnd, WM_CAP_DRIVER_DISCONNECT, WPARAM(0), LPARAM(0));
        let _ = DestroyWindow(cap_hwnd);
        let _ = FreeLibrary(hmod);
        drop(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirror_flip_horizontal_reverses_each_row() {
        // 3x2 BGRA image with distinct pixels per coordinate
        let mut buf = vec![
            // Row 0: P0, P1, P2
            1, 2, 3, 255, 10, 20, 30, 255, 100, 110, 120, 255,
            // Row 1: P3, P4, P5
            4, 5, 6, 255, 40, 50, 60, 255, 200, 210, 220, 255,
        ];
        mirror_flip_horizontal(&mut buf, 3, 2);
        assert_eq!(
            buf,
            vec![
                // Row 0 reversed: P2, P1, P0
                100, 110, 120, 255, 10, 20, 30, 255, 1, 2, 3, 255,
                // Row 1 reversed: P5, P4, P3
                200, 210, 220, 255, 40, 50, 60, 255, 4, 5, 6, 255,
            ]
        );
    }

    #[test]
    fn mirror_flip_horizontal_handles_edge_cases_without_panicking() {
        let mut one_px = vec![9, 8, 7, 255];
        mirror_flip_horizontal(&mut one_px, 1, 1);
        assert_eq!(one_px, vec![9, 8, 7, 255]);

        let mut short = vec![1, 2, 3];
        mirror_flip_horizontal(&mut short, 2, 2);
        assert_eq!(short, vec![1, 2, 3]);

        let mut empty: Vec<u8> = Vec::new();
        mirror_flip_horizontal(&mut empty, 0, 0);
        assert!(empty.is_empty());
    }

    #[test]
    fn convert_24bit_bottom_up_dib_flips_vertically_and_horizontally() {
        // 2x2 24-bit BGR bottom-up DIB: each row is 6 bytes + 2 bytes DWORD padding = 8 bytes.
        // Bottom row (dst_y = 1): left=(1,2,3), right=(4,5,6)
        // Top row    (dst_y = 0): left=(7,8,9), right=(10,11,12)
        let raw = vec![
            1, 2, 3, 4, 5, 6, 0, 0, // src_y = 0 (bottom)
            7, 8, 9, 10, 11, 12, 0, 0, // src_y = 1 (top)
        ];
        let out = convert_raw_to_mirrored_bgra(&raw, 2, 2, 24, 0, false).unwrap();
        // After vertical flip + horizontal mirror:
        // dst_y = 0: (10,11,12,255), (7,8,9,255)
        // dst_y = 1: (4,5,6,255), (1,2,3,255)
        assert_eq!(
            out,
            vec![
                10, 11, 12, 255, 7, 8, 9, 255, // row 0
                4, 5, 6, 255, 1, 2, 3, 255, // row 1
            ]
        );
    }

    #[test]
    fn mirror_status_lifecycle_transitions_cleanly_on_stop() {
        let mut mirror = WebcamMirror::start().expect("mirror thread should spawn");
        // Wait briefly for the worker to either activate or report unavailable.
        for _ in 0..20 {
            if mirror.status() != MirrorStatus::Starting {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let s = mirror.status();
        assert!(
            matches!(
                s,
                MirrorStatus::Starting | MirrorStatus::Active | MirrorStatus::Unavailable(_)
            ),
            "unexpected status before stop: {s:?}"
        );

        mirror.stop();
        assert_eq!(mirror.status(), MirrorStatus::Stopped);
        assert!(mirror.latest_frame().is_none());
        // Calling stop() a second time must be idempotent.
        mirror.stop();
        assert_eq!(mirror.status(), MirrorStatus::Stopped);
    }
}
