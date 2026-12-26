//! 64x64 HiDPI icon extraction (`IShellItemImageFactory::GetImage(SIIGBF_ICONONLY)` ->
//! premultiplied BGRA with `WM_GETICON` & `SHGetFileInfoW` fallbacks), plus WIC static image
//! & animated GIF frame decoding (`GifFrame`, `AnimationClock` auto-pausing when hidden/fullscreen).

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::{mpsc, Arc, Condvar, Mutex};

/// Target icon dimension in physical pixels for crisp HiDPI Dock icons.
pub const DEFAULT_ICON_SIZE: u32 = 64;
/// Extra-large/jumbo icon dimension in physical pixels for magnified Tahoe Dock icons.
pub const HI_RES_ICON_SIZE: u32 = 128;
/// Default GIF frame delay fallback (100ms) when a frame specifies 0 or <20ms delay.
pub const DEFAULT_GIF_DELAY_MS: u32 = 100;

/// Zero-copy premultiplied BGRA8 image buffer (`width * height * 4` bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconRgba {
    pub width: u32,
    pub height: u32,
    /// Premultiplied BGRA8 pixel buffer (`[B, G, R, A]` per pixel).
    pub pixels: Arc<[u8]>,
}

impl IconRgba {
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Option<Self> {
        let expected = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
        if expected == 0 || pixels.len() != expected {
            return None;
        }
        Some(Self {
            width,
            height,
            pixels: Arc::from(pixels),
        })
    }
}

/// Single decoded frame of an animated GIF icon (premultiplied BGRA8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GifFrame {
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<[u8]>,
    pub delay_ms: u32,
}

/// Collection of decoded GIF frames ready for playback by `AnimationClock`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnimatedIcon {
    pub frames: Vec<GifFrame>,
    pub loop_forever: bool,
}

/// Frame playback clock for animated GIF Dock icons.
///
/// Automatically pauses when the Dock is hidden/retracted or a fullscreen app is active
/// so background GIFs consume 0% CPU and 0 GPU uploads.
#[derive(Debug, Clone, Default)]
pub struct AnimationClock {
    elapsed_ms: u64,
    current_frame: usize,
    hidden: bool,
    fullscreen: bool,
}

impl AnimationClock {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_hidden(&mut self, hidden: bool) {
        self.hidden = hidden;
    }

    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        self.fullscreen = fullscreen;
    }

    pub fn is_paused(&self) -> bool {
        self.hidden || self.fullscreen
    }

    pub fn current_frame(&self) -> usize {
        self.current_frame
    }

    pub fn reset(&mut self) {
        self.elapsed_ms = 0;
        self.current_frame = 0;
    }

    /// Advance the clock by `dt_ms` and return the active frame index.
    /// Does not advance when paused (hidden or fullscreen) or when `frames.len() <= 1`.
    pub fn advance(&mut self, dt_ms: u64, frames: &[GifFrame]) -> usize {
        if frames.is_empty() {
            self.current_frame = 0;
            return 0;
        }
        if self.current_frame >= frames.len() {
            self.current_frame = 0;
        }
        if self.is_paused() || frames.len() == 1 || dt_ms == 0 {
            return self.current_frame;
        }

        self.elapsed_ms = self.elapsed_ms.saturating_add(dt_ms);
        // Cap loop iterations to prevent huge dt_ms spikes from stalling.
        let mut guard = 0usize;
        while guard < frames.len().saturating_mul(4).max(8) {
            let delay = frames[self.current_frame].delay_ms.max(20) as u64;
            if self.elapsed_ms < delay {
                break;
            }
            self.elapsed_ms -= delay;
            self.current_frame = (self.current_frame + 1) % frames.len();
            guard += 1;
        }
        self.current_frame
    }
}

/// Bounded LRU/FIFO cache for extracted Dock icons to prevent unbounded RAM/VRAM growth.
#[derive(Debug, Clone)]
pub struct IconCache {
    max_entries: usize,
    map: HashMap<String, IconRgba>,
    order: VecDeque<String>,
}

impl Default for IconCache {
    fn default() -> Self {
        Self::new(128)
    }
}

impl IconCache {
    pub fn new(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(8),
            map: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    pub fn get(&self, key: &str) -> Option<IconRgba> {
        self.map.get(key).cloned()
    }

    pub fn insert(&mut self, key: String, icon: IconRgba) {
        if let Some(existing) = self.map.get_mut(&key) {
            *existing = icon;
            return;
        }
        if self.map.len() >= self.max_entries {
            if let Some(oldest) = self.order.pop_front() {
                self.map.remove(&oldest);
            }
        }
        self.map.insert(key.clone(), icon);
        self.order.push_back(key);
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

/// Icons to load as `(key, path)`, the next one last.
type LoadQueue = Arc<(Mutex<VecDeque<(String, String)>>, Condvar)>;

/// Loads app icons on background threads: the shell can take over 100 ms for a single one.
pub struct IconLoader {
    queue: LoadQueue,
    done: mpsc::Receiver<(String, Option<IconRgba>)>,
    asked: HashSet<String>,
}

impl Default for IconLoader {
    fn default() -> Self {
        Self::new()
    }
}

impl IconLoader {
    /// The threads live as long as the program and sleep while there is nothing to load.
    pub fn new() -> Self {
        let queue = LoadQueue::default();
        let (tx, done) = mpsc::channel();
        for _ in 0..3 {
            let (queue, tx) = (Arc::clone(&queue), tx.clone());
            let _ = std::thread::Builder::new().name("neux-icons".into()).spawn(move || loop {
                let (key, path) = {
                    let mut q = queue.0.lock().unwrap_or_else(|e| e.into_inner());
                    loop {
                        if let Some(next) = q.pop_back() {
                            break next;
                        }
                        q = queue.1.wait(q).unwrap_or_else(|e| e.into_inner());
                    }
                };
                if tx.send((key, extract_app_icon_64(&path, None))).is_err() {
                    return;
                }
            });
        }
        Self { queue, done, asked: HashSet::new() }
    }

    /// Ask for an icon once. `now` puts it ahead of everything else that waits.
    pub fn request(&mut self, key: &str, path: &str, now: bool) {
        let new = self.asked.insert(key.to_string());
        if !new && !now {
            return;
        }
        let mut q = self.queue.0.lock().unwrap_or_else(|e| e.into_inner());
        if !new {
            let Some(at) = q.iter().position(|(k, _)| k == key) else {
                return; // Being loaded right now
            };
            q.remove(at);
        }
        let item = (key.to_string(), path.to_string());
        if now {
            q.push_back(item);
        } else {
            q.push_front(item);
        }
        self.queue.1.notify_one();
    }

    /// Icons that finished since the last call; `None` for a file without one.
    pub fn finished(&self) -> impl Iterator<Item = (String, Option<IconRgba>)> + '_ {
        self.done.try_iter()
    }

    pub fn is_idle(&self) -> bool {
        self.asked.is_empty()
    }

    pub fn allow_again(&mut self, key: &str) {
        self.asked.remove(key);
    }

    /// Drop what still waits, and allow every icon to be asked for again.
    pub fn forget(&mut self) {
        self.asked.clear();
        self.queue.0.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

/// Convert straight-alpha BGRA8 pixels to premultiplied BGRA8 in place.
pub fn premultiply_bgra_in_place(pixels: &mut [u8]) {
    for px in pixels.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if a < 255 {
            px[0] = ((px[0] as u32 * a + 127) / 255) as u8;
            px[1] = ((px[1] as u32 * a + 127) / 255) as u8;
            px[2] = ((px[2] as u32 * a + 127) / 255) as u8;
        }
    }
}

/// Pure GIF87a/GIF89a parser extracting per-frame delays in milliseconds from
/// Graphic Control Extension blocks (`0x21 0xF9 0x04`).
pub fn parse_gif_frame_delays_ms(bytes: &[u8]) -> Vec<u32> {
    if bytes.len() < 13 || (&bytes[0..6] != b"GIF89a" && &bytes[0..6] != b"GIF87a") {
        return Vec::new();
    }
    let mut delays = Vec::new();
    let mut i = 13usize;

    // Skip Global Color Table if present (packed byte bit 7).
    let packed = bytes[10];
    if (packed & 0x80) != 0 {
        let gct_size = 3usize * (1usize << ((packed & 0x07) + 1));
        i = i.saturating_add(gct_size);
    }

    let mut pending_delay: Option<u32> = None;

    while i < bytes.len() {
        match bytes[i] {
            0x3B => break, // Trailer
            0x21 => {
                // Extension introducer
                if i + 2 >= bytes.len() {
                    break;
                }
                let label = bytes[i + 1];
                if label == 0xF9 && i + 7 < bytes.len() && bytes[i + 2] == 0x04 {
                    let delay_cs = u16::from_le_bytes([bytes[i + 4], bytes[i + 5]]) as u32;
                    let delay_ms = delay_cs * 10;
                    pending_delay = Some(if delay_ms < 20 {
                        DEFAULT_GIF_DELAY_MS
                    } else {
                        delay_ms
                    });
                    i += 8; // 0x21, 0xF9, 0x04, packed, delay_lo, delay_hi, trans_idx, 0x00
                } else {
                    // Skip extension sub-blocks.
                    i += 2;
                    while i < bytes.len() {
                        let sub_len = bytes[i] as usize;
                        i += 1;
                        if sub_len == 0 {
                            break;
                        }
                        i = i.saturating_add(sub_len);
                    }
                }
            }
            0x2C => {
                // Image Descriptor
                if i + 10 > bytes.len() {
                    break;
                }
                delays.push(pending_delay.take().unwrap_or(DEFAULT_GIF_DELAY_MS));
                let local_packed = bytes[i + 9];
                i += 10;
                if (local_packed & 0x80) != 0 {
                    let lct_size = 3usize * (1usize << ((local_packed & 0x07) + 1));
                    i = i.saturating_add(lct_size);
                }
                if i >= bytes.len() {
                    break;
                }
                i += 1; // LZW minimum code size
                while i < bytes.len() {
                    let sub_len = bytes[i] as usize;
                    i += 1;
                    if sub_len == 0 {
                        break;
                    }
                    i = i.saturating_add(sub_len);
                }
            }
            _ => {
                i += 1;
            }
        }
    }

    delays
}

/// Generate a crisp rounded-squircle fallback premultiplied BGRA icon when native
/// extraction is unavailable.
pub fn generate_fallback_icon(size: u32, accent_bgra: [u8; 4]) -> IconRgba {
    let dim = size.clamp(16, 256);
    let mut pixels = vec![0u8; (dim * dim * 4) as usize];
    let half = dim as f32 * 0.5;
    let radius = dim as f32 * 0.24;
    let inset = 2.0f32;
    let box_half = half - inset - radius;

    for y in 0..dim {
        for x in 0..dim {
            let px = (x as f32 + 0.5 - half).abs();
            let py = (y as f32 + 0.5 - half).abs();
            let dx = (px - box_half).max(0.0);
            let dy = (py - box_half).max(0.0);
            let dist = (dx * dx + dy * dy).sqrt() - radius;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov > 0.0 {
                let grad = 1.0 - (y as f32 / dim as f32) * 0.22;
                let a = (cov * accent_bgra[3] as f32).round().clamp(0.0, 255.0) as u8;
                let af = a as f32 / 255.0;
                let idx = ((y * dim + x) * 4) as usize;
                pixels[idx] = (accent_bgra[0] as f32 * grad * af).round().clamp(0.0, 255.0) as u8;
                pixels[idx + 1] =
                    (accent_bgra[1] as f32 * grad * af).round().clamp(0.0, 255.0) as u8;
                pixels[idx + 2] =
                    (accent_bgra[2] as f32 * grad * af).round().clamp(0.0, 255.0) as u8;
                pixels[idx + 3] = a;
            }
        }
    }

    IconRgba {
        width: dim,
        height: dim,
        pixels: Arc::from(pixels),
    }
}

/// Apply a subtle, soft Apple-style contact drop shadow underneath transparent native
/// app icon silhouettes without adding any boxy frame or background tile.
///
/// Input and output are both premultiplied BGRA8.
pub fn apply_apple_contact_shadow(icon: &IconRgba) -> IconRgba {
    let w = icon.width as usize;
    let h = icon.height as usize;
    if w < 4 || h < 4 || icon.pixels.len() != w * h * 4 {
        return icon.clone();
    }

    let radius = ((w.max(h) as f32) * 0.045).round().clamp(1.0, 5.0) as isize;
    let offset_y = ((h as f32) * 0.032).round().clamp(1.0, 4.0) as isize;
    let shadow_strength = 0.28f32;

    // Extract source alpha channel into a float buffer.
    let mut alpha = vec![0.0f32; w * h];
    for i in 0..(w * h) {
        alpha[i] = icon.pixels[i * 4 + 3] as f32 / 255.0;
    }

    // Separable 2-pass box blur (horizontal then vertical) for a soft ambient shadow.
    let mut tmp = vec![0.0f32; w * h];
    let inv_span = 1.0 / (2 * radius + 1) as f32;
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let mut sum = 0.0f32;
            for dx in -radius..=radius {
                let sx = (x as isize + dx).clamp(0, (w - 1) as isize) as usize;
                sum += alpha[row + sx];
            }
            tmp[row + x] = sum * inv_span;
        }
    }

    let mut blurred = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut sum = 0.0f32;
            for dy in -radius..=radius {
                // Sample shifted upward so the shadow falls gently downward beneath the silhouette.
                let sy = (y as isize - offset_y + dy).clamp(0, (h - 1) as isize) as usize;
                sum += tmp[sy * w + x];
            }
            blurred[y * w + x] = (sum * inv_span * shadow_strength).clamp(0.0, 1.0);
        }
    }

    // Porter-Duff source-over: composite original premultiplied icon over black shadow.
    let mut out = vec![0u8; w * h * 4];
    for i in 0..(w * h) {
        let sb = icon.pixels[i * 4] as f32 / 255.0;
        let sg = icon.pixels[i * 4 + 1] as f32 / 255.0;
        let sr = icon.pixels[i * 4 + 2] as f32 / 255.0;
        let sa = icon.pixels[i * 4 + 3] as f32 / 255.0;

        let da = blurred[i];
        let out_a = (sa + da * (1.0 - sa)).clamp(0.0, 1.0);
        // Shadow RGB is (0, 0, 0), so premultiplied RGB stays (sb, sg, sr) clamped to out_a.
        let a_u8 = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
        out[i * 4] = ((sb * 255.0).round() as u8).min(a_u8);
        out[i * 4 + 1] = ((sg * 255.0).round() as u8).min(a_u8);
        out[i * 4 + 2] = ((sr * 255.0).round() as u8).min(a_u8);
        out[i * 4 + 3] = a_u8;
    }

    IconRgba {
        width: icon.width,
        height: icon.height,
        pixels: Arc::from(out),
    }
}

/// Windows centers an app's icon in a large faint frame when the app has no large one. Cut the
/// icon out of it, so it shows at the size of the others. Any other icon is returned as it is.
fn unframe_small_icon(icon: IconRgba) -> IconRgba {
    let (w, h) = (icon.width as usize, icon.height as usize);
    if w != h || w < 64 {
        return icon;
    }
    let alpha = |x: usize, y: usize| icon.pixels[(y * w + x) * 4 + 3];
    let mid = w / 2;
    let framed = (0..3).any(|i| alpha(mid, i) > 0) && (0..3).any(|i| alpha(i, mid) > 0);
    // What is solid inside the frame, as `[min, max]` of both axes together
    let edge = w / 20;
    let (mut lo, mut hi) = (w, 0);
    for y in edge..w - edge {
        for x in edge..w - edge {
            if alpha(x, y) > 96 {
                lo = lo.min(x).min(y);
                hi = hi.max(x).max(y);
            }
        }
    }
    if !framed || lo > hi || lo < w / 4 || hi >= w - w / 4 {
        return icon;
    }
    // Centered, with the small margin other icons have
    let half = (mid - lo).max(hi + 1 - mid) + w / 64;
    let (from, side) = (mid - half, half * 2);
    let mut out = Vec::with_capacity(side * side * 4);
    for y in from..from + side {
        out.extend_from_slice(&icon.pixels[(y * w + from) * 4..(y * w + from + side) * 4]);
    }
    IconRgba::new(side as u32, side as u32, out).unwrap_or(icon)
}

/// Extract a crisp HiDPI premultiplied BGRA icon (preferring 128x128 jumbo shell icons
/// when available, falling back to 64x64, `WM_GETICON`, `ExtractIconExW`, and `SHGetFileInfoW`)
/// with a subtle Apple Tahoe contact shadow underneath transparent silhouettes.
pub fn extract_app_icon_64(exe_or_path: &str, hwnd: Option<isize>) -> Option<IconRgba> {
    extract_app_icon_hires(exe_or_path, hwnd, HI_RES_ICON_SIZE)
}

/// Extract a HiDPI premultiplied BGRA app icon at a requested target size (`64` or `128`).
pub fn extract_app_icon_hires(
    exe_or_path: &str,
    hwnd: Option<isize>,
    size: u32,
) -> Option<IconRgba> {
    let lower = exe_or_path.to_ascii_lowercase();
    if lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".webp")
        || lower.ends_with(".bmp")
        || lower.ends_with(".ico")
        || lower.ends_with(".gif")
    {
        if let Ok(img) = load_image_wic(Path::new(exe_or_path)) {
            return Some(img);
        }
    }
    platform::extract_app_icon_hires(exe_or_path, hwnd, size.clamp(32, 256))
        .map(|icon| apply_apple_contact_shadow(&unframe_small_icon(icon)))
}

/// Load a static image (PNG, ICO, BMP, JPEG, WebP) via WIC into premultiplied BGRA8.
pub fn load_image_wic(path: &Path) -> Result<IconRgba, String> {
    platform::load_image_wic(path)
}

/// Decode all frames of an animated GIF via WIC into premultiplied BGRA8 `GifFrame`s
/// with accurate per-frame delays.
pub fn load_gif_wic(path: &Path) -> Result<AnimatedIcon, String> {
    platform::load_gif_wic(path)
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::ffi::c_void;
    use std::mem::size_of;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{GENERIC_READ, HWND, LPARAM, SIZE, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
    };
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
        WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnLoad,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        ExtractIconExW, IShellItemImageFactory, SHCreateItemFromParsingName, SHGetFileInfoW,
        SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SIIGBF_ICONONLY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, GetClassLongPtrW, GetIconInfo, SendMessageTimeoutW, GCLP_HICON, GCLP_HICONSM,
        HICON, ICONINFO, ICON_BIG, ICON_SMALL, ICON_SMALL2, SMTO_ABORTIFHUNG, WM_GETICON,
    };

    fn wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn ensure_com_init() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
    }

    unsafe fn hbitmap_to_premultiplied_bgra(hbmp: HBITMAP) -> Option<IconRgba> {
        let mut bm = BITMAP::default();
        if GetObjectW(hbmp, size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut c_void)) == 0
        {
            return None;
        }
        let width = bm.bmWidth.max(0) as u32;
        let height = bm.bmHeight.unsigned_abs();
        if width == 0 || height == 0 {
            return None;
        }

        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32), // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut pixels = vec![0u8; (width as usize) * (height as usize) * 4];
        let hdc = CreateCompatibleDC(None);
        if hdc.0.is_null() {
            return None;
        }
        let scanlines = GetDIBits(
            hdc,
            hbmp,
            0,
            height,
            Some(pixels.as_mut_ptr() as *mut c_void),
            &mut bi,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(hdc);
        if scanlines == 0 {
            return None;
        }

        // If all alpha bytes are zero (legacy 24-bit icon without alpha channel), promote non-black to opaque.
        let has_alpha = pixels.chunks_exact(4).any(|px| px[3] != 0);
        if !has_alpha {
            for px in pixels.chunks_exact_mut(4) {
                if px[0] != 0 || px[1] != 0 || px[2] != 0 {
                    px[3] = 255;
                }
            }
        } else {
            premultiply_bgra_in_place(&mut pixels);
        }

        IconRgba::new(width, height, pixels)
    }

    unsafe fn hicon_to_icon_rgba(hicon: HICON) -> Option<IconRgba> {
        if hicon.0.is_null() {
            return None;
        }
        let mut info = ICONINFO::default();
        if GetIconInfo(hicon, &mut info).is_err() {
            return None;
        }
        let result = if !info.hbmColor.0.is_null() {
            hbitmap_to_premultiplied_bgra(info.hbmColor)
        } else {
            None
        };
        if !info.hbmColor.0.is_null() {
            let _ = DeleteObject(info.hbmColor);
        }
        if !info.hbmMask.0.is_null() {
            let _ = DeleteObject(info.hbmMask);
        }
        result
    }

    fn extract_via_shell_item(path: &str, size: i32) -> Option<IconRgba> {
        if path.trim().is_empty() {
            return None;
        }
        ensure_com_init();
        let wide = wide_null(path);
        unsafe {
            let factory: IShellItemImageFactory =
                SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;
            let hbmp = factory
                .GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY)
                .ok()?;
            let icon = hbitmap_to_premultiplied_bgra(hbmp);
            let _ = DeleteObject(hbmp);
            icon
        }
    }

    fn extract_via_wm_geticon(raw_hwnd: isize) -> Option<IconRgba> {
        let hwnd = HWND(raw_hwnd as *mut c_void);
        if hwnd.0.is_null() {
            return None;
        }
        unsafe {
            for kind in [ICON_BIG, ICON_SMALL2, ICON_SMALL] {
                let mut res: usize = 0;
                let ok = SendMessageTimeoutW(
                    hwnd,
                    WM_GETICON,
                    WPARAM(kind as usize),
                    LPARAM(0),
                    SMTO_ABORTIFHUNG,
                    80,
                    Some(&mut res),
                );
                if ok.0 != 0 && res != 0 {
                    if let Some(icon) = hicon_to_icon_rgba(HICON(res as *mut c_void)) {
                        return Some(icon);
                    }
                }
            }
            for idx in [GCLP_HICON, GCLP_HICONSM] {
                let h = GetClassLongPtrW(hwnd, idx);
                if h != 0 {
                    if let Some(icon) = hicon_to_icon_rgba(HICON(h as *mut c_void)) {
                        return Some(icon);
                    }
                }
            }
        }
        None
    }

    fn extract_via_shgetfileinfo(path: &str) -> Option<IconRgba> {
        if path.trim().is_empty() {
            return None;
        }
        let wide = wide_null(path);
        let mut sfi = SHFILEINFOW::default();
        unsafe {
            let ok = SHGetFileInfoW(
                PCWSTR(wide.as_ptr()),
                Default::default(),
                Some(&mut sfi),
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON,
            );
            if ok == 0 || sfi.hIcon.0.is_null() {
                return None;
            }
            let icon = hicon_to_icon_rgba(sfi.hIcon);
            let _ = DestroyIcon(sfi.hIcon);
            icon
        }
    }

    fn extract_via_extracticonex(path: &str) -> Option<IconRgba> {
        if path.trim().is_empty() {
            return None;
        }
        let wide = wide_null(path);
        let mut large_icon = HICON::default();
        unsafe {
            let count = ExtractIconExW(
                PCWSTR(wide.as_ptr()),
                0,
                Some(&mut large_icon),
                None,
                1,
            );
            if count == 0 || large_icon.0.is_null() {
                return None;
            }
            let icon = hicon_to_icon_rgba(large_icon);
            let _ = DestroyIcon(large_icon);
            icon
        }
    }

    pub fn extract_app_icon_hires(
        exe_or_path: &str,
        hwnd: Option<isize>,
        size: u32,
    ) -> Option<IconRgba> {
        if let Some(icon) = extract_via_shell_item(exe_or_path, size as i32) {
            return Some(icon);
        }
        if size != DEFAULT_ICON_SIZE {
            if let Some(icon) = extract_via_shell_item(exe_or_path, DEFAULT_ICON_SIZE as i32) {
                return Some(icon);
            }
        }
        if let Some(raw) = hwnd {
            if let Some(icon) = extract_via_wm_geticon(raw) {
                return Some(icon);
            }
        }
        if let Some(icon) = extract_via_extracticonex(exe_or_path) {
            return Some(icon);
        }
        extract_via_shgetfileinfo(exe_or_path)
    }

    pub fn load_image_wic(path: &Path) -> Result<IconRgba, String> {
        ensure_com_init();
        let wide = wide_null(&path.to_string_lossy());
        unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| format!("WIC factory error: {e}"))?;
            let decoder = factory
                .CreateDecoderFromFilename(
                    PCWSTR(wide.as_ptr()),
                    None,
                    GENERIC_READ,
                    WICDecodeMetadataCacheOnLoad,
                )
                .map_err(|e| format!("WIC decoder error: {e}"))?;
            let frame = decoder
                .GetFrame(0)
                .map_err(|e| format!("WIC frame error: {e}"))?;
            let converter = factory
                .CreateFormatConverter()
                .map_err(|e| format!("WIC converter error: {e}"))?;
            converter
                .Initialize(
                    &frame,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .map_err(|e| format!("WIC convert init error: {e}"))?;

            let mut width = 0u32;
            let mut height = 0u32;
            converter
                .GetSize(&mut width, &mut height)
                .map_err(|e| format!("WIC GetSize error: {e}"))?;
            let stride = width
                .checked_mul(4)
                .ok_or_else(|| "image width overflow".to_string())?;
            let mut pixels = vec![0u8; (stride as usize) * (height as usize)];
            converter
                .CopyPixels(std::ptr::null(), stride, &mut pixels)
                .map_err(|e| format!("WIC CopyPixels error: {e}"))?;

            IconRgba::new(width, height, pixels)
                .ok_or_else(|| "decoded WIC image had zero dimensions".to_string())
        }
    }

    pub fn load_gif_wic(path: &Path) -> Result<AnimatedIcon, String> {
        ensure_com_init();
        let raw_bytes = std::fs::read(path).map_err(|e| format!("failed reading GIF: {e}"))?;
        let parsed_delays = parse_gif_frame_delays_ms(&raw_bytes);
        let wide = wide_null(&path.to_string_lossy());

        unsafe {
            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| format!("WIC factory error: {e}"))?;
            let decoder = factory
                .CreateDecoderFromFilename(
                    PCWSTR(wide.as_ptr()),
                    None,
                    GENERIC_READ,
                    WICDecodeMetadataCacheOnLoad,
                )
                .map_err(|e| format!("WIC GIF decoder error: {e}"))?;
            let count = decoder
                .GetFrameCount()
                .map_err(|e| format!("WIC GetFrameCount error: {e}"))?;
            let mut frames = Vec::with_capacity(count as usize);

            for idx in 0..count {
                let frame = decoder
                    .GetFrame(idx)
                    .map_err(|e| format!("WIC GIF frame {idx} error: {e}"))?;
                let converter = factory
                    .CreateFormatConverter()
                    .map_err(|e| format!("WIC converter error: {e}"))?;
                converter
                    .Initialize(
                        &frame,
                        &GUID_WICPixelFormat32bppPBGRA,
                        WICBitmapDitherTypeNone,
                        None,
                        0.0,
                        WICBitmapPaletteTypeCustom,
                    )
                    .map_err(|e| format!("WIC convert init error: {e}"))?;

                let mut width = 0u32;
                let mut height = 0u32;
                converter
                    .GetSize(&mut width, &mut height)
                    .map_err(|e| format!("WIC GetSize error: {e}"))?;
                let stride = width
                    .checked_mul(4)
                    .ok_or_else(|| "GIF frame width overflow".to_string())?;
                let mut pixels = vec![0u8; (stride as usize) * (height as usize)];
                converter
                    .CopyPixels(std::ptr::null(), stride, &mut pixels)
                    .map_err(|e| format!("WIC CopyPixels error: {e}"))?;

                let delay_ms = parsed_delays
                    .get(idx as usize)
                    .copied()
                    .unwrap_or(DEFAULT_GIF_DELAY_MS);
                frames.push(GifFrame {
                    width,
                    height,
                    pixels: Arc::from(pixels),
                    delay_ms,
                });
            }

            Ok(AnimatedIcon {
                frames,
                loop_forever: true,
            })
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub fn extract_app_icon_hires(
        _exe_or_path: &str,
        _hwnd: Option<isize>,
        size: u32,
    ) -> Option<IconRgba> {
        Some(generate_fallback_icon(size, [250, 200, 90, 255]))
    }

    pub fn load_image_wic(_path: &Path) -> Result<IconRgba, String> {
        Err("WIC image loading requires Windows".to_string())
    }

    pub fn load_gif_wic(_path: &Path) -> Result<AnimatedIcon, String> {
        Err("WIC GIF decoding requires Windows".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_icons_lose_their_frame_and_others_stay() {
        let draw = |from: usize, to: usize, frame: bool| {
            let mut px = vec![0u8; 128 * 128 * 4];
            for y in 0..128 {
                for x in 0..128 {
                    let edge = x == 1 || y == 1 || x == 126 || y == 126;
                    if (from..to).contains(&x) && (from..to).contains(&y) {
                        px[(y * 128 + x) * 4 + 3] = 255;
                    } else if frame && edge {
                        px[(y * 128 + x) * 4 + 3] = 80;
                    }
                }
            }
            IconRgba::new(128, 128, px).unwrap()
        };
        assert_eq!(unframe_small_icon(draw(40, 88, true)).width, 52);
        for icon in [draw(40, 88, false), draw(0, 128, false), draw(10, 118, true)] {
            assert_eq!(unframe_small_icon(icon.clone()), icon);
        }
    }

    #[test]
    fn premultiply_bgra_scales_rgb_by_alpha() {
        let mut px = [200u8, 100, 50, 128, 255, 255, 255, 0];
        premultiply_bgra_in_place(&mut px);
        assert_eq!(px[3], 128);
        assert!((px[0] as i32 - 100).abs() <= 1);
        assert!((px[1] as i32 - 50).abs() <= 1);
        assert_eq!(&px[4..8], &[0, 0, 0, 0]);
    }

    #[test]
    fn animation_clock_auto_pauses_when_hidden_or_fullscreen() {
        let frames = vec![
            GifFrame {
                width: 1,
                height: 1,
                pixels: Arc::from([0u8; 4]),
                delay_ms: 50,
            },
            GifFrame {
                width: 1,
                height: 1,
                pixels: Arc::from([0u8; 4]),
                delay_ms: 50,
            },
        ];

        let mut clock = AnimationClock::new();
        assert_eq!(clock.advance(60, &frames), 1);

        clock.set_hidden(true);
        assert!(clock.is_paused());
        assert_eq!(clock.advance(200, &frames), 1); // stays paused

        clock.set_hidden(false);
        clock.set_fullscreen(true);
        assert!(clock.is_paused());
        assert_eq!(clock.advance(200, &frames), 1); // stays paused

        clock.set_fullscreen(false);
        assert!(!clock.is_paused());
        assert_eq!(clock.advance(50, &frames), 0); // resumes and wraps
    }

    #[test]
    fn parse_gif_delays_extracts_gce_blocks() {
        // Minimal synthetic GIF89a with 2 frames: 80ms (8 cs) and 0ms (-> 100ms fallback).
        let mut gif = Vec::new();
        gif.extend_from_slice(b"GIF89a");
        gif.extend_from_slice(&[1, 0, 1, 0, 0x00, 0, 0]); // Logical screen descriptor (no GCT)
        // GCE #1: 8 centiseconds = 80ms
        gif.extend_from_slice(&[0x21, 0xF9, 0x04, 0x00, 0x08, 0x00, 0x00, 0x00]);
        // Image descriptor #1 + minimal LZW
        gif.extend_from_slice(&[0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0x00, 0x02, 0x00]);
        // GCE #2: 0 centiseconds -> fallback 100ms
        gif.extend_from_slice(&[0x21, 0xF9, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00]);
        // Image descriptor #2 + minimal LZW
        gif.extend_from_slice(&[0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0x00, 0x02, 0x00]);
        gif.push(0x3B); // Trailer

        assert_eq!(parse_gif_frame_delays_ms(&gif), vec![80, DEFAULT_GIF_DELAY_MS]);
    }

    #[test]
    fn icon_loader_answers_every_request_once() {
        let mut loader = IconLoader::new();
        for i in 0..20 {
            let key = format!("k{i}");
            loader.request(&key, "C:\\neux-no-such-file.exe", i % 2 == 0);
            loader.request(&key, "C:\\neux-no-such-file.exe", true);
        }
        let mut keys = Vec::new();
        while keys.len() < 20 {
            let next = loader.done.recv_timeout(std::time::Duration::from_secs(20));
            keys.push(next.expect("an answer for every icon").0);
        }
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), 20);
        assert_eq!(loader.finished().count(), 0);
        assert!(!loader.is_idle());
        loader.forget();
        assert!(loader.is_idle());
    }

    #[test]
    fn icon_cache_bounds_memory() {
        let mut cache = IconCache::new(8);
        let icon = generate_fallback_icon(32, [250, 200, 90, 255]);
        for i in 0..15 {
            cache.insert(format!("app-{i}"), icon.clone());
        }
        assert_eq!(cache.len(), 8);
        assert!(cache.get("app-0").is_none());
        assert!(cache.get("app-14").is_some());
    }

    #[test]
    fn apple_contact_shadow_preserves_transparency_and_premultiplied_invariant() {
        // 32x32 transparent canvas with a centered 12x12 opaque cyan square.
        let mut px = vec![0u8; 32 * 32 * 4];
        for y in 10..22 {
            for x in 10..22 {
                let idx = (y * 32 + x) * 4;
                px[idx] = 250; // B
                px[idx + 1] = 200; // G
                px[idx + 2] = 90; // R
                px[idx + 3] = 255; // A
            }
        }
        let src = IconRgba::new(32, 32, px).unwrap();
        let shadowed = apply_apple_contact_shadow(&src);
        assert_eq!(shadowed.width, 32);
        assert_eq!(shadowed.height, 32);

        // Far corner remains completely transparent (no boxy frame added).
        assert_eq!(shadowed.pixels[3], 0);
        // Pixel immediately below the silhouette picks up a soft contact shadow.
        let below_idx = (23 * 32 + 16) * 4;
        assert!(shadowed.pixels[below_idx + 3] > 0, "expected shadow below silhouette");
        assert!(shadowed.pixels[below_idx + 3] < 120, "shadow should remain subtle");

        // Premultiplied BGRA invariant holds for every pixel.
        for p in shadowed.pixels.chunks_exact(4) {
            assert!(p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]);
        }
    }
}
