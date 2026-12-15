//! Quick Mirror (Webcam Peek) — Milestone I
//!
//! Captures live webcam frames on a dedicated background thread using Windows
//! Media Foundation (`IMFSourceReader` with hardware/software video processing
//! to `MFVideoFormat_RGB32`), converts frames to top-down premultiplied-ready
//! BGRA, and horizontally mirrors them so the preview behaves like a real mirror.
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

/// Unpack a Media Foundation `MF_MT_FRAME_SIZE` attribute (`u64`):
/// upper 32 bits = width, lower 32 bits = height.
#[inline]
pub(crate) fn unpack_mf_frame_size(packed: u64) -> (u32, u32) {
    let w = (packed >> 32) as u32;
    let h = (packed & 0xFFFF_FFFF) as u32;
    (w, h)
}

/// Convert an `MFVideoFormat_RGB32` (32-bit BGRA / BGRX) buffer with a signed
/// byte `stride` (positive = top-down, negative = bottom-up) into a tightly
/// packed top-down BGRA buffer with `alpha = 255`, then horizontally mirror it.
pub(crate) fn convert_rgb32_stride_to_mirrored_bgra(
    raw: &[u8],
    width: usize,
    height: usize,
    stride: i32,
) -> Option<Vec<u8>> {
    if width == 0 || height == 0 {
        return None;
    }
    let row_bytes = width.checked_mul(4)?;
    let abs_stride = if stride == 0 {
        row_bytes
    } else {
        stride.unsigned_abs() as usize
    };
    if abs_stride < row_bytes {
        return None;
    }
    let min_required = abs_stride
        .checked_mul(height - 1)?
        .checked_add(row_bytes)?;
    if raw.len() < min_required {
        return None;
    }

    let out_len = row_bytes.checked_mul(height)?;
    let mut out = vec![0u8; out_len];
    let bottom_up = stride < 0;

    for dst_y in 0..height {
        let src_y = if bottom_up { height - 1 - dst_y } else { dst_y };
        let src_off = src_y * abs_stride;
        let src_row = &raw[src_off..src_off + row_bytes];
        let dst_row = &mut out[dst_y * row_bytes..(dst_y + 1) * row_bytes];
        for x in 0..width {
            let i = x * 4;
            dst_row[i] = src_row[i];
            dst_row[i + 1] = src_row[i + 1];
            dst_row[i + 2] = src_row[i + 2];
            dst_row[i + 3] = 255;
        }
    }

    mirror_flip_horizontal(&mut out, width, height);
    Some(out)
}

/// Convert raw video frame bytes (`BI_RGB` 32-bit, `BI_RGB` 24-bit, or `YUY2`)
/// into a top-down, horizontally mirrored BGRA buffer.
#[allow(dead_code)]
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

#[allow(dead_code)]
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
struct CoInitGuard {
    should_uninit: bool,
}

#[cfg(windows)]
impl Drop for CoInitGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                windows::Win32::System::Com::CoUninitialize();
            }
        }
    }
}

#[cfg(windows)]
struct MfGuard;

#[cfg(windows)]
impl Drop for MfGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Media::MediaFoundation::MFShutdown();
        }
    }
}

#[cfg(windows)]
unsafe fn query_reader_geometry(
    reader: &windows::Win32::Media::MediaFoundation::IMFSourceReader,
    stream_index: u32,
) -> Option<(u32, u32, i32)> {
    use windows::Win32::Media::MediaFoundation::{MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE};

    let current_type = reader.GetCurrentMediaType(stream_index).ok()?;
    let packed_size = current_type.GetUINT64(&MF_MT_FRAME_SIZE).ok()?;
    let (w, h) = unpack_mf_frame_size(packed_size);
    if w == 0 || h == 0 {
        return None;
    }
    let stride = current_type
        .GetUINT32(&MF_MT_DEFAULT_STRIDE)
        .map(|raw| raw as i32)
        .unwrap_or_else(|_| (w as i32).saturating_mul(4));
    Some((w, h, stride))
}

#[cfg(windows)]
fn run_capture_loop(
    running: Arc<AtomicBool>,
    status: Arc<Mutex<MirrorStatus>>,
    latest: Arc<Mutex<Option<MirrorFrame>>>,
) {
    use std::ffi::c_void;
    use std::time::Duration;
    use windows::Win32::Media::MediaFoundation::{
        IMFActivate, IMFAttributes, IMFMediaSource, IMFMediaType, IMFSample, IMFSourceReader,
        MFCreateAttributes, MFCreateMediaType, MFCreateSourceReaderFromMediaSource,
        MFEnumDeviceSources, MFMediaType_Video, MFStartup, MFVideoFormat_RGB32,
        MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED,
        MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
        MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_VERSION, MFSTARTUP_NOSOCKET,
    };
    use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};

    unsafe {
        let co_hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _co_guard = CoInitGuard {
            should_uninit: co_hr.is_ok(),
        };

        if MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_err() {
            set_status(
                &status,
                MirrorStatus::Unavailable("Media Foundation failed to start".to_string()),
            );
            return;
        }
        let _mf_guard = MfGuard;

        // Scope all MF COM objects so they are released before MFShutdown / CoUninitialize.
        {
            let mut enum_attrs: Option<IMFAttributes> = None;
            if MFCreateAttributes(&mut enum_attrs, 1).is_err() {
                set_status(
                    &status,
                    MirrorStatus::Unavailable("Failed to enumerate cameras".to_string()),
                );
                return;
            }
            let Some(enum_attrs) = enum_attrs else {
                set_status(
                    &status,
                    MirrorStatus::Unavailable("Failed to enumerate cameras".to_string()),
                );
                return;
            };
            if enum_attrs
                .SetGUID(
                    &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                    &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
                )
                .is_err()
            {
                set_status(
                    &status,
                    MirrorStatus::Unavailable("Failed to enumerate cameras".to_string()),
                );
                return;
            }

            let mut devices_ptr: *mut Option<IMFActivate> = std::ptr::null_mut();
            let mut count: u32 = 0;
            if MFEnumDeviceSources(&enum_attrs, &mut devices_ptr, &mut count).is_err() {
                set_status(
                    &status,
                    MirrorStatus::Unavailable("No camera detected".to_string()),
                );
                return;
            }

            let mut devices: Vec<IMFActivate> = Vec::with_capacity(count as usize);
            if !devices_ptr.is_null() {
                for i in 0..count as usize {
                    if let Some(act) = std::ptr::read(devices_ptr.add(i)) {
                        devices.push(act);
                    }
                }
                CoTaskMemFree(Some(devices_ptr as *const c_void));
            }

            if devices.is_empty() {
                set_status(
                    &status,
                    MirrorStatus::Unavailable("No camera detected".to_string()),
                );
                return;
            }

            if !running.load(Ordering::Relaxed) {
                return;
            }

            // Prepare source reader attributes with video processing enabled so MF
            // automatically converts NV12/YUY2/MJPG streams into RGB32 (BGRA).
            let mut reader_attrs: Option<IMFAttributes> = None;
            if MFCreateAttributes(&mut reader_attrs, 1).is_err() {
                set_status(
                    &status,
                    MirrorStatus::Unavailable("Failed to configure camera reader".to_string()),
                );
                return;
            }
            let Some(reader_attrs) = reader_attrs else {
                set_status(
                    &status,
                    MirrorStatus::Unavailable("Failed to configure camera reader".to_string()),
                );
                return;
            };
            let _ = reader_attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);

            let stream_index = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

            // Activate the first working camera device and configure RGB32 output.
            let mut opened: Option<(IMFMediaSource, IMFSourceReader, u32, u32, i32)> = None;
            for activate in &devices {
                let Ok(source) = activate.ActivateObject::<IMFMediaSource>() else {
                    continue;
                };
                let Ok(reader) = MFCreateSourceReaderFromMediaSource(&source, &reader_attrs) else {
                    let _ = source.Shutdown();
                    continue;
                };
                let Ok(media_type): Result<IMFMediaType, _> = MFCreateMediaType() else {
                    let _ = source.Shutdown();
                    continue;
                };
                if media_type
                    .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                    .is_err()
                    || media_type
                        .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
                        .is_err()
                    || reader
                        .SetCurrentMediaType(stream_index, None, &media_type)
                        .is_err()
                {
                    let _ = source.Shutdown();
                    continue;
                }

                let Some((w, h, stride)) = query_reader_geometry(&reader, stream_index) else {
                    let _ = source.Shutdown();
                    continue;
                };

                opened = Some((source, reader, w, h, stride));
                break;
            }

            drop(devices);

            let Some((source, reader, mut width, mut height, mut stride)) = opened else {
                set_status(
                    &status,
                    MirrorStatus::Unavailable("Camera is busy or unsupported".to_string()),
                );
                return;
            };

            let mut seq: u64 = 0;
            let mut activated = false;

            while running.load(Ordering::Relaxed) {
                let mut stream_flags: u32 = 0;
                let mut sample: Option<IMFSample> = None;

                let read_res = reader.ReadSample(
                    stream_index,
                    0,
                    None,
                    Some(&mut stream_flags),
                    None,
                    Some(&mut sample),
                );

                if read_res.is_err() {
                    if !activated && running.load(Ordering::Relaxed) {
                        set_status(
                            &status,
                            MirrorStatus::Unavailable("Camera stream interrupted".to_string()),
                        );
                    }
                    break;
                }

                if (stream_flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0 {
                    if let Some((w, h, s)) = query_reader_geometry(&reader, stream_index) {
                        width = w;
                        height = h;
                        stride = s;
                    }
                }

                if (stream_flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                    break;
                }

                if let Some(sample) = sample {
                    if let Ok(buffer) = sample.ConvertToContiguousBuffer() {
                        let mut data_ptr: *mut u8 = std::ptr::null_mut();
                        let mut current_len: u32 = 0;
                        if buffer.Lock(&mut data_ptr, None, Some(&mut current_len)).is_ok() {
                            if !data_ptr.is_null() && current_len > 0 {
                                let raw =
                                    std::slice::from_raw_parts(data_ptr, current_len as usize);
                                if let Some(bgra) = convert_rgb32_stride_to_mirrored_bgra(
                                    raw,
                                    width as usize,
                                    height as usize,
                                    stride,
                                ) {
                                    seq = seq.wrapping_add(1);
                                    let frame = MirrorFrame {
                                        bgra,
                                        w: width,
                                        h: height,
                                        seq,
                                    };
                                    if let Ok(mut g) = latest.lock() {
                                        *g = Some(frame);
                                    }
                                    if !activated {
                                        set_status(&status, MirrorStatus::Active);
                                        activated = true;
                                    }
                                }
                            }
                            let _ = buffer.Unlock();
                        }
                    }
                } else {
                    std::thread::sleep(Duration::from_millis(16));
                }
            }

            drop(reader);
            let _ = source.Shutdown();
            drop(source);
        }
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
    fn unpack_mf_frame_size_and_negative_stride_conversion() {
        // MF_MT_FRAME_SIZE packs width in the upper 32 bits and height in the lower 32 bits.
        let packed: u64 = (1280u64 << 32) | 720u64;
        assert_eq!(unpack_mf_frame_size(packed), (1280, 720));

        // 2x2 RGB32 buffer with negative stride (-12 bytes/row: 8 pixel bytes + 4 padding bytes).
        // Bottom row (memory offset 0):  left=(1,2,3,0),  right=(4,5,6,0)
        // Top row    (memory offset 12): left=(7,8,9,0),  right=(10,11,12,0)
        let raw = vec![
            1, 2, 3, 0, 4, 5, 6, 0, 99, 99, 99, 99, // src_y = 0 (bottom)
            7, 8, 9, 0, 10, 11, 12, 0, 88, 88, 88, 88, // src_y = 1 (top)
        ];
        let out = convert_rgb32_stride_to_mirrored_bgra(&raw, 2, 2, -12).unwrap();
        // Top-down + horizontally mirrored + alpha forced to 255:
        // dst_y = 0: (10,11,12,255), (7,8,9,255)
        // dst_y = 1: (4,5,6,255), (1,2,3,255)
        assert_eq!(
            out,
            vec![
                10, 11, 12, 255, 7, 8, 9, 255, // row 0
                4, 5, 6, 255, 1, 2, 3, 255, // row 1
            ]
        );

        // Positive stride (+12 bytes/row) stays top-down and mirrors horizontally.
        let out_top_down = convert_rgb32_stride_to_mirrored_bgra(&raw, 2, 2, 12).unwrap();
        assert_eq!(
            out_top_down,
            vec![
                4, 5, 6, 255, 1, 2, 3, 255, // row 0
                10, 11, 12, 255, 7, 8, 9, 255, // row 1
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
