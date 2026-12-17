//! Multi-adapter Windows DXGI Desktop Duplication capture with `WDA_EXCLUDEFROMCAPTURE`,
//! 50 ms first-frame acquisition, `blur_dirty` change tracking, and `suspend()` VRAM release.

use crate::GlassError;

/// Timeout used for the very first frame after (re-)initializing duplication so frame 1
/// never stalls the render loop while still letting DXGI deliver an initial frame.
pub const FIRST_FRAME_TIMEOUT_MS: u32 = 50;

/// Non-blocking timeout used for steady-state frames.
pub const SUBSEQUENT_FRAME_TIMEOUT_MS: u32 = 0;

/// Screen-space rectangle (in physical desktop pixels) describing the region to capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CaptureRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl CaptureRect {
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub const fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }
}

/// Outcome of a single desktop capture attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureOutcome {
    /// A new desktop frame was copied into the CPU buffer (`blur_dirty == true`).
    Updated,
    /// Desktop contents did not change (`DXGI_ERROR_WAIT_TIMEOUT`; skip blur passes).
    Unchanged,
    /// Capture is currently suspended (hidden, fullscreen, or matte mode).
    Suspended,
}

/// Sets or clears `WDA_EXCLUDEFROMCAPTURE` on a Win32 HWND so the window is hidden from
/// Windows screenshots, screen sharing, and DXGI Desktop Duplication when `exclude` is `true`.
#[cfg(windows)]
pub fn set_window_exclude_from_capture(hwnd: isize, exclude: bool) -> Result<(), GlassError> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
    };

    if hwnd == 0 {
        return Err(GlassError::Capture("cannot set display affinity on null HWND".into()));
    }
    let handle = HWND(hwnd as *mut core::ffi::c_void);
    let affinity = if exclude {
        WDA_EXCLUDEFROMCAPTURE
    } else {
        WDA_NONE
    };
    // SAFETY: `handle` is a caller-supplied Win32 HWND; Win32 validates the handle and returns Err on invalid HWND.
    unsafe { SetWindowDisplayAffinity(handle, affinity) }
        .map_err(|e| GlassError::Capture(format!("SetWindowDisplayAffinity failed: {e}")))
}

#[cfg(not(windows))]
pub fn set_window_exclude_from_capture(_hwnd: isize, _exclude: bool) -> Result<(), GlassError> {
    Ok(())
}

/// Marks a Win32 HWND with `WDA_EXCLUDEFROMCAPTURE` so the window never reflects itself
/// into the DXGI Desktop Duplication backdrop texture.
pub fn exclude_window_from_capture(hwnd: isize) -> Result<(), GlassError> {
    set_window_exclude_from_capture(hwnd, true)
}

/// Multi-adapter DXGI Desktop Duplication controller for one monitor region.
pub struct DesktopCapture {
    monitor_origin: (i32, i32),
    monitor_size: (u32, u32),
    blur_dirty: bool,
    suspended: bool,
    has_acquired_first_frame: bool,
    pixels_bgra: Vec<u8>,
    captured_width: u32,
    captured_height: u32,
    #[cfg(windows)]
    backend: Option<WinDxgiBackend>,
}

#[cfg(windows)]
struct WinDxgiBackend {
    device: windows::Win32::Graphics::Direct3D11::ID3D11Device,
    context: windows::Win32::Graphics::Direct3D11::ID3D11DeviceContext,
    duplication: windows::Win32::Graphics::Dxgi::IDXGIOutputDuplication,
    staging: Option<windows::Win32::Graphics::Direct3D11::ID3D11Texture2D>,
    staging_size: (u32, u32),
    output_origin: (i32, i32),
    output_size: (u32, u32),
}

impl DesktopCapture {
    /// Creates a lazy capture handle targeting the monitor containing `monitor_origin`
    /// with physical dimensions `monitor_size`. No DXGI resources are allocated until
    /// `capture_region()` is called.
    pub fn new(monitor_origin: (i32, i32), monitor_size: (u32, u32)) -> Self {
        Self {
            monitor_origin,
            monitor_size,
            blur_dirty: false,
            suspended: false,
            has_acquired_first_frame: false,
            pixels_bgra: Vec::new(),
            captured_width: 0,
            captured_height: 0,
            #[cfg(windows)]
            backend: None,
        }
    }

    /// Returns `true` when the latest capture produced new pixels and the blur pyramid
    /// must be recomputed. Returns `false` on `DXGI_ERROR_WAIT_TIMEOUT`.
    pub fn blur_dirty(&self) -> bool {
        self.blur_dirty
    }

    /// Clears `blur_dirty` after the renderer has consumed the updated backdrop.
    pub fn clear_blur_dirty(&mut self) {
        self.blur_dirty = false;
    }

    /// Returns `true` if capture is currently suspended (all DXGI & staging resources dropped).
    pub fn is_suspended(&self) -> bool {
        self.suspended
    }

    /// Latest captured BGRA8 pixel buffer (tightly packed `captured_width * 4` stride).
    pub fn pixels_bgra(&self) -> &[u8] {
        &self.pixels_bgra
    }

    /// Dimensions `(width, height)` of the latest captured pixel buffer.
    pub fn captured_size(&self) -> (u32, u32) {
        (self.captured_width, self.captured_height)
    }

    /// Drops `IDXGIOutputDuplication`, staging `ID3D11Texture2D`, D3D11 device/context,
    /// and CPU pixel buffer to free VRAM and RAM when hidden, fullscreen, or matte.
    pub fn suspend(&mut self) {
        #[cfg(windows)]
        {
            self.backend = None;
        }
        self.pixels_bgra.clear();
        self.pixels_bgra.shrink_to_fit();
        self.captured_width = 0;
        self.captured_height = 0;
        self.blur_dirty = false;
        self.has_acquired_first_frame = false;
        self.suspended = true;
    }

    /// Resumes capture after `suspend()`. DXGI duplication will lazily re-initialize on
    /// the next `capture_region()` call with the 50 ms first-frame timeout.
    pub fn resume(&mut self) {
        self.suspended = false;
    }

    /// Updates the target monitor geometry (e.g., on display topology change) and drops
    /// any stale duplication session.
    pub fn set_monitor_bounds(&mut self, origin: (i32, i32), size: (u32, u32)) {
        if self.monitor_origin != origin || self.monitor_size != size {
            self.monitor_origin = origin;
            self.monitor_size = size;
            #[cfg(windows)]
            {
                self.backend = None;
            }
            self.has_acquired_first_frame = false;
            self.blur_dirty = false;
        }
    }

    /// Captures the desktop region `rect` (in virtual desktop coordinates) into `pixels_bgra()`.
    pub fn capture_region(&mut self, rect: CaptureRect) -> Result<CaptureOutcome, GlassError> {
        if self.suspended || rect.is_empty() {
            self.blur_dirty = false;
            return Ok(CaptureOutcome::Suspended);
        }

        #[cfg(windows)]
        {
            self.capture_region_windows(rect)
        }
        #[cfg(not(windows))]
        {
            let _ = rect;
            self.blur_dirty = false;
            Ok(CaptureOutcome::Unchanged)
        }
    }
}

#[cfg(windows)]
impl DesktopCapture {
    fn capture_region_windows(&mut self, rect: CaptureRect) -> Result<CaptureOutcome, GlassError> {
        if self.backend.is_none() {
            let backend = WinDxgiBackend::create(self.monitor_origin)?;
            self.backend = Some(backend);
            self.has_acquired_first_frame = false;
        }

        let timeout_ms = if self.has_acquired_first_frame {
            SUBSEQUENT_FRAME_TIMEOUT_MS
        } else {
            FIRST_FRAME_TIMEOUT_MS
        };

        let backend = self.backend.as_mut().expect("backend initialized");
        match backend.acquire_and_copy(rect, timeout_ms, &mut self.pixels_bgra)? {
            AcquireStatus::Updated { width, height } => {
                self.captured_width = width;
                self.captured_height = height;
                self.has_acquired_first_frame = true;
                self.blur_dirty = true;
                Ok(CaptureOutcome::Updated)
            }
            AcquireStatus::Unchanged => {
                self.blur_dirty = false;
                Ok(CaptureOutcome::Unchanged)
            }
            AcquireStatus::Lost => {
                self.backend = None;
                self.has_acquired_first_frame = false;
                self.blur_dirty = false;
                Ok(CaptureOutcome::Unchanged)
            }
        }
    }
}

#[cfg(windows)]
enum AcquireStatus {
    Updated { width: u32, height: u32 },
    Unchanged,
    Lost,
}

#[cfg(windows)]
impl WinDxgiBackend {
    fn acquire_and_copy(
        &mut self,
        rect: CaptureRect,
        timeout_ms: u32,
        pixels_bgra: &mut Vec<u8>,
    ) -> Result<AcquireStatus, GlassError> {
        use windows::Win32::Graphics::Direct3D11::{
            ID3D11Texture2D, D3D11_BOX, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ,
        };
        use windows::Win32::Graphics::Dxgi::{
            IDXGIOutputDuplication, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_INVALID_CALL,
            DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
        };
        use windows_core::Interface;

        let mut frame_info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut desktop_resource = None;

        // SAFETY: Valid COM interface pointer owned by `self`.
        let acquire_res = unsafe {
            self.duplication
                .AcquireNextFrame(timeout_ms, &mut frame_info, &mut desktop_resource)
        };

        if let Err(err) = acquire_res {
            let code = err.code();
            if code == DXGI_ERROR_WAIT_TIMEOUT {
                return Ok(AcquireStatus::Unchanged);
            }
            if code == DXGI_ERROR_ACCESS_LOST || code == DXGI_ERROR_INVALID_CALL {
                return Ok(AcquireStatus::Lost);
            }
            return Err(GlassError::Capture(format!(
                "AcquireNextFrame failed: {err}"
            )));
        }

        // Guarantee `ReleaseFrame` runs on every exit path after a successful acquire.
        struct FrameGuard(IDXGIOutputDuplication);
        impl Drop for FrameGuard {
            fn drop(&mut self) {
                // SAFETY: Paired with successful `AcquireNextFrame`.
                unsafe {
                    let _ = self.0.ReleaseFrame();
                }
            }
        }
        let _guard = FrameGuard(self.duplication.clone());

        let resource = desktop_resource
            .ok_or_else(|| GlassError::Capture("AcquireNextFrame returned null resource".into()))?;
        let desktop_tex: ID3D11Texture2D = resource
            .cast()
            .map_err(|e| GlassError::Capture(format!("cast to ID3D11Texture2D failed: {e}")))?;

        // Convert virtual desktop coordinates to output-local coordinates and clamp to output bounds.
        let local_x = (rect.x - self.output_origin.0).max(0) as u32;
        let local_y = (rect.y - self.output_origin.1).max(0) as u32;
        let out_w = self.output_size.0;
        let out_h = self.output_size.1;
        if local_x >= out_w || local_y >= out_h {
            return Ok(AcquireStatus::Unchanged);
        }

        let copy_w = rect.width.min(out_w - local_x).max(1);
        let copy_h = rect.height.min(out_h - local_y).max(1);

        self.ensure_staging(copy_w, copy_h)?;
        let staging = self.staging.as_ref().expect("staging texture created");

        let src_box = D3D11_BOX {
            left: local_x,
            top: local_y,
            front: 0,
            right: local_x + copy_w,
            bottom: local_y + copy_h,
            back: 1,
        };

        // SAFETY: `src_box` is clamped within `[0..out_w, 0..out_h]` and staging is `(copy_w, copy_h)`.
        unsafe {
            self.context.CopySubresourceRegion(
                staging,
                0,
                0,
                0,
                0,
                &desktop_tex,
                0,
                Some(&src_box),
            );
        }

        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: `staging` is created with `D3D11_USAGE_STAGING` and `D3D11_CPU_ACCESS_READ`.
        unsafe {
            self.context
                .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
        }
        .map_err(|e| GlassError::Capture(format!("staging texture Map failed: {e}")))?;

        let row_bytes = (copy_w as usize) * 4;
        let total_bytes = row_bytes * (copy_h as usize);
        if pixels_bgra.len() != total_bytes {
            pixels_bgra.resize(total_bytes, 0);
        }

        let src_pitch = mapped.RowPitch as usize;
        let src_base = mapped.pData as *const u8;
        if !src_base.is_null() {
            for row in 0..(copy_h as usize) {
                // SAFETY: `mapped.pData` is valid for `copy_h * src_pitch` bytes while mapped.
                let src_slice = unsafe {
                    core::slice::from_raw_parts(src_base.add(row * src_pitch), row_bytes)
                };
                let dst_start = row * row_bytes;
                pixels_bgra[dst_start..dst_start + row_bytes].copy_from_slice(src_slice);
            }
        }

        // SAFETY: Paired with successful `Map`.
        unsafe {
            self.context.Unmap(staging, 0);
        }

        Ok(AcquireStatus::Updated {
            width: copy_w,
            height: copy_h,
        })
    }

    fn create(target_origin: (i32, i32)) -> Result<Self, GlassError> {
        use windows::Win32::Foundation::HMODULE;
        use windows::Win32::Graphics::Direct3D::{
            D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0,
        };
        use windows::Win32::Graphics::Direct3D11::{
            D3D11CreateDevice, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
        };
        use windows::Win32::Graphics::Dxgi::{
            CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory1, IDXGIOutput1,
        };
        use windows_core::Interface;

        // SAFETY: Standard DXGI factory creation.
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }
            .map_err(|e| GlassError::Capture(format!("CreateDXGIFactory1 failed: {e}")))?;

        let mut best_match = None;
        let mut fallback = None;

        let mut adapter_idx = 0u32;
        while let Ok(adapter) = unsafe { factory.EnumAdapters1(adapter_idx) } {
            adapter_idx += 1;
            let mut output_idx = 0u32;
            while let Ok(output) = unsafe { adapter.EnumOutputs(output_idx) } {
                output_idx += 1;
                let Ok(desc) = (unsafe { output.GetDesc() }) else {
                    continue;
                };
                let r = desc.DesktopCoordinates;
                let origin = (r.left, r.top);
                let size = (
                    (r.right - r.left).max(1) as u32,
                    (r.bottom - r.top).max(1) as u32,
                );

                let contains_origin = target_origin.0 >= r.left
                    && target_origin.0 < r.right
                    && target_origin.1 >= r.top
                    && target_origin.1 < r.bottom;

                if contains_origin {
                    best_match = Some((adapter.clone(), output, origin, size));
                    break;
                }
                if fallback.is_none() {
                    fallback = Some((adapter.clone(), output, origin, size));
                }
            }
            if best_match.is_some() {
                break;
            }
        }

        let (adapter, output, output_origin, output_size) = best_match
            .or(fallback)
            .ok_or_else(|| GlassError::Capture("no DXGI display outputs found".into()))?;

        let adapter_base: IDXGIAdapter = adapter
            .cast()
            .map_err(|e| GlassError::Capture(format!("cast to IDXGIAdapter failed: {e}")))?;

        let feature_levels = [D3D_FEATURE_LEVEL_11_0];
        let mut device = None;
        let mut context = None;

        // SAFETY: Creating a dedicated D3D11 device on the matched DXGI adapter for output duplication.
        unsafe {
            D3D11CreateDevice(
                &adapter_base,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        }
        .map_err(|e| GlassError::Capture(format!("D3D11CreateDevice failed: {e}")))?;

        let device =
            device.ok_or_else(|| GlassError::Capture("D3D11CreateDevice returned null device".into()))?;
        let context = context
            .ok_or_else(|| GlassError::Capture("D3D11CreateDevice returned null context".into()))?;

        let output1: IDXGIOutput1 = output
            .cast()
            .map_err(|e| GlassError::Capture(format!("cast to IDXGIOutput1 failed: {e}")))?;

        // SAFETY: `device` belongs to the same adapter as `output1`.
        let duplication = unsafe { output1.DuplicateOutput(&device) }
            .map_err(|e| GlassError::Capture(format!("DuplicateOutput failed: {e}")))?;

        Ok(Self {
            device,
            context,
            duplication,
            staging: None,
            staging_size: (0, 0),
            output_origin,
            output_size,
        })
    }

    fn ensure_staging(&mut self, width: u32, height: u32) -> Result<(), GlassError> {
        use windows::Win32::Graphics::Direct3D11::{
            D3D11_CPU_ACCESS_READ, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
        };
        use windows::Win32::Graphics::Dxgi::Common::{
            DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
        };

        if self.staging.is_some() && self.staging_size == (width, height) {
            return Ok(());
        }

        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };

        let mut tex = None;
        // SAFETY: Valid `D3D11_TEXTURE2D_DESC` for CPU-readable staging texture.
        unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut tex)) }
            .map_err(|e| GlassError::Capture(format!("CreateTexture2D(staging) failed: {e}")))?;

        self.staging = tex;
        self.staging_size = (width, height);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_suspend_and_resume_lifecycle() {
        let mut cap = DesktopCapture::new((0, 0), (1920, 1080));
        assert!(!cap.is_suspended());
        assert!(!cap.blur_dirty());

        cap.suspend();
        assert!(cap.is_suspended());
        assert_eq!(cap.captured_size(), (0, 0));
        assert!(cap.pixels_bgra().is_empty());

        let outcome = cap
            .capture_region(CaptureRect::new(0, 0, 640, 64))
            .expect("suspended capture returns Ok");
        assert_eq!(outcome, CaptureOutcome::Suspended);

        cap.resume();
        assert!(!cap.is_suspended());
    }

    #[test]
    fn empty_capture_rect_returns_suspended_without_allocating() {
        let mut cap = DesktopCapture::new((0, 0), (1920, 1080));
        let outcome = cap
            .capture_region(CaptureRect::new(0, 0, 0, 64))
            .expect("empty rect returns Ok");
        assert_eq!(outcome, CaptureOutcome::Suspended);
        assert!(!cap.blur_dirty());
    }
}
