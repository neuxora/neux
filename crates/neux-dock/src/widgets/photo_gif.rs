//! Photo & Animated GIF Dock widget with native WIC multi-frame decoding.

use std::path::Path;

use super::{
    push_pill_chrome, DockWidget, PopupButton, WidgetAction, WidgetCommand, WidgetPopupModel,
    WidgetRect,
};
use crate::{DockWidgetsConfig, UiQuad};

/// Dedicated high-bit texture ID namespace (`"PHOT"` prefix) for Photo/GIF frames so they
/// never collide with app icons, iOS icons, SF symbols, or text bitmaps in `UiRenderer`.
pub const PHOTO_GIF_TEX_NAMESPACE: u64 = 0x5048_4F54_0000_0000;

/// Maximum number of frames decoded from a single animated GIF to bound memory usage.
const MAX_GIF_FRAMES: u32 = 90;

/// Maximum decoded dimension (width or height in pixels) before downscaling via WIC.
const MAX_DECODED_DIM: u32 = 256;

/// Default frame delay in milliseconds when a GIF frame omits or zeroes `/grctlext/Delay`.
const DEFAULT_GIF_DELAY_MS: u32 = 100;

/// Minimum allowed GIF frame delay in milliseconds (matches browser/macOS clamping).
const MIN_GIF_DELAY_MS: u32 = 20;

/// A single decoded premultiplied BGRA8 frame of a static image or animated GIF.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhotoGifFrame {
    pub width: u32,
    pub height: u32,
    pub delay_ms: u32,
    pub pixels_bgra: Vec<u8>,
}

/// User-selectable popup size presets for the Photo & GIF widget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PhotoSizePreset {
    Small,
    #[default]
    Medium,
    Large,
}

impl PhotoSizePreset {
    pub const fn popup_width(self) -> f32 {
        match self {
            Self::Small => 260.0,
            Self::Medium => 340.0,
            Self::Large => 440.0,
        }
    }
}

/// Dock widget displaying a user-chosen static photo (PNG/JPG/WebP) or animated GIF.
#[derive(Debug, Default)]
pub struct PhotoGifWidget {
    pub media_path: Option<String>,
    pub frames: Vec<PhotoGifFrame>,
    pub current_frame: usize,
    pub elapsed_ms: f32,
    pub size_preset: PhotoSizePreset,
    generation: u64,
}

impl PhotoGifWidget {
    /// Load and decode a static image or animated GIF from disk via WIC.
    pub fn load_file(&mut self, path: impl AsRef<Path>) -> Result<(), String> {
        let path = path.as_ref();
        let frames = decode_media_frames(path)?;
        if frames.is_empty() {
            return Err("decoded image contained zero frames".to_string());
        }
        self.set_frames(Some(path.to_string_lossy().into_owned()), frames);
        Ok(())
    }

    /// Replace the widget's frames directly (also used by tests and async host loaders).
    pub fn set_frames(&mut self, media_path: Option<String>, frames: Vec<PhotoGifFrame>) {
        self.generation = self.generation.wrapping_add(1).max(1);
        self.media_path = media_path;
        self.frames = frames;
        self.current_frame = 0;
        self.elapsed_ms = 0.0;
    }

    /// Clear the loaded photo or GIF.
    pub fn clear(&mut self) {
        self.media_path = None;
        self.frames.clear();
        self.current_frame = 0;
        self.elapsed_ms = 0.0;
    }

    /// Returns `true` when multiple animated frames are loaded.
    pub fn is_animated(&self) -> bool {
        self.frames.len() > 1
    }

    /// Return the active frame as `(tex_id, width, height, pixels_bgra)` so `runtime.rs`
    /// can upload and render the live animated GIF frame in both the Dock icon and popup.
    pub fn current_frame_bgra(&self) -> Option<(u64, u32, u32, &[u8])> {
        let frame = self.frames.get(self.current_frame)?;
        if frame.width == 0 || frame.height == 0 || frame.pixels_bgra.is_empty() {
            return None;
        }
        let gen = (self.generation.max(1) & 0xFFFF) << 16;
        let idx = (self.current_frame as u64) & 0xFFFF;
        let tex_id = PHOTO_GIF_TEX_NAMESPACE | gen | idx;
        Some((tex_id, frame.width, frame.height, frame.pixels_bgra.as_slice()))
    }
}

impl DockWidget for PhotoGifWidget {
    fn id(&self) -> &'static str {
        "photo_gif"
    }

    fn label(&self) -> &'static str {
        "Photo & GIF"
    }

    fn bar_width_logical(&self, bar_height: f32) -> f32 {
        (bar_height * 1.35).clamp(66.0, 92.0)
    }

    fn is_visible(&self, config: &DockWidgetsConfig) -> bool {
        config.photo_gif
    }

    fn tick(&mut self, dt_secs: f32) -> bool {
        if self.frames.len() <= 1 || !dt_secs.is_finite() || dt_secs <= 0.0 {
            return false;
        }
        self.elapsed_ms += dt_secs * 1000.0;
        let mut advanced = false;
        // Bound catch-up steps per tick to avoid long loops after system sleep.
        let mut steps = 0usize;
        while steps < 8 {
            let delay = self.frames[self.current_frame]
                .delay_ms
                .max(MIN_GIF_DELAY_MS) as f32;
            if self.elapsed_ms < delay {
                break;
            }
            self.elapsed_ms -= delay;
            self.current_frame = (self.current_frame + 1) % self.frames.len();
            advanced = true;
            steps += 1;
        }
        if steps == 8 {
            self.elapsed_ms = 0.0;
        }
        advanced
    }

    fn build_bar_quads(
        &self,
        bounds: WidgetRect,
        hovered: bool,
        pressed: bool,
        out: &mut Vec<UiQuad>,
    ) {
        let accent = [0.96, 0.44, 0.72, 1.0];
        push_pill_chrome(bounds, hovered, pressed, accent, out);
    }

    fn build_popup_model(&self) -> Option<WidgetPopupModel> {
        let mut model = WidgetPopupModel::new(self.id(), "Photo & GIF");
        model.accent_rgba = [0.96, 0.44, 0.72, 1.0];
        model.width_logical = self.size_preset.popup_width();
        model.subtitle = match &self.media_path {
            Some(path) => {
                let name = Path::new(path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(path.as_str());
                if self.is_animated() {
                    Some(format!("{name} · {} frames", self.frames.len()))
                } else {
                    Some(name.to_string())
                }
            }
            None => Some("Choose a photo or animated GIF".to_string()),
        };

        model.footer_actions = vec![
            PopupButton::primary(
                "Choose Photo / GIF",
                WidgetAction::Trigger("choose_photo_gif".into()),
            ),
            PopupButton::new("Clear", WidgetAction::Trigger("clear_photo_gif".into())),
        ];

        Some(model)
    }

    fn handle_action(&mut self, action: &WidgetAction) -> WidgetCommand {
        match action {
            WidgetAction::Click => WidgetCommand::OpenPopup(self.id()),
            WidgetAction::Trigger(cmd) if cmd == "choose_photo_gif" => WidgetCommand::ChoosePhotoGif,
            WidgetAction::Trigger(cmd) if cmd == "size_s" => {
                self.size_preset = PhotoSizePreset::Small;
                WidgetCommand::Redraw
            }
            WidgetAction::Trigger(cmd) if cmd == "size_m" => {
                self.size_preset = PhotoSizePreset::Medium;
                WidgetCommand::Redraw
            }
            WidgetAction::Trigger(cmd) if cmd == "size_l" => {
                self.size_preset = PhotoSizePreset::Large;
                WidgetCommand::Redraw
            }
            WidgetAction::Trigger(cmd) if cmd == "clear_photo_gif" => {
                self.clear();
                WidgetCommand::SavePhotoGif(String::new())
            }
            WidgetAction::DropFiles(paths) => {
                for p in paths {
                    if is_supported_media_path(p) && self.load_file(p).is_ok() {
                        return WidgetCommand::SavePhotoGif(p.to_string_lossy().into_owned());
                    }
                }
                WidgetCommand::Redraw
            }
            WidgetAction::Custom { name, payload } if name == "set_media_path" => {
                let trimmed = payload.trim();
                if trimmed.is_empty() {
                    if self.media_path.is_some() {
                        self.clear();
                    }
                } else if self.media_path.as_deref() != Some(trimmed) {
                    let _ = self.load_file(trimmed);
                }
                WidgetCommand::Redraw
            }
            _ => WidgetCommand::None,
        }
    }

    fn bar_pill_text(&self) -> Option<String> {
        if self.is_animated() {
            Some("GIF".into())
        } else {
            Some("Photo".into())
        }
    }

    fn live_frame_bgra(&self) -> Option<(u64, u32, u32, &[u8])> {
        self.current_frame_bgra()
    }
}

fn is_supported_media_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp"
            )
        })
}

/// Decode a static image (PNG/JPG/WebP) or multi-frame animated GIF into premultiplied BGRA8 frames.
pub fn decode_media_frames(path: &Path) -> Result<Vec<PhotoGifFrame>, String> {
    #[cfg(windows)]
    {
        platform::decode_media_frames_wic(path)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("WIC image decoding is only available on Windows".to_string())
    }
}

#[cfg(windows)]
mod platform {
    use std::path::Path;

    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapFrameDecode,
        IWICBitmapSource, IWICImagingFactory, WICBitmapDitherTypeNone,
        WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
        WICDecodeMetadataCacheOnLoad,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
    };

    use super::{PhotoGifFrame, DEFAULT_GIF_DELAY_MS, MAX_DECODED_DIM, MAX_GIF_FRAMES, MIN_GIF_DELAY_MS};

    pub fn decode_media_frames_wic(path: &Path) -> Result<Vec<PhotoGifFrame>, String> {
        if !path.is_file() {
            return Err(format!("file does not exist: {}", path.display()));
        }

        let wide_path: Vec<u16> = path
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);

            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| format!("WIC factory creation failed: {e}"))?;

            let decoder = factory
                .CreateDecoderFromFilename(
                    PCWSTR(wide_path.as_ptr()),
                    None,
                    GENERIC_READ,
                    WICDecodeMetadataCacheOnLoad,
                )
                .map_err(|e| format!("WIC CreateDecoderFromFilename failed: {e}"))?;

            let frame_count = decoder
                .GetFrameCount()
                .map_err(|e| format!("WIC GetFrameCount failed: {e}"))?
                .min(MAX_GIF_FRAMES);

            if frame_count == 0 {
                return Err("image has zero frames".to_string());
            }

            // Read optional logical canvas size for multi-frame GIF compositing.
            let canvas_dims = if frame_count > 1 {
                decoder.GetMetadataQueryReader().ok().and_then(|reader| {
                    let cw = read_meta_u32(&reader, w!("/logscrdesc/Width"))?;
                    let ch = read_meta_u32(&reader, w!("/logscrdesc/Height"))?;
                    if cw > 0 && ch > 0 && cw <= 4096 && ch <= 4096 {
                        Some((cw, ch))
                    } else {
                        None
                    }
                })
            } else {
                None
            };

            let mut frames = Vec::with_capacity(frame_count as usize);

            if let Some((cw, ch)) = canvas_dims {
                // Multi-frame GIF compositing onto a logical canvas.
                let canvas_bytes = (cw as usize)
                    .checked_mul(ch as usize)
                    .and_then(|px| px.checked_mul(4))
                    .ok_or_else(|| "GIF canvas dimensions overflow".to_string())?;
                let mut canvas = vec![0u8; canvas_bytes];

                for i in 0..frame_count {
                    let frame = decoder
                        .GetFrame(i)
                        .map_err(|e| format!("WIC GetFrame({i}) failed: {e}"))?;
                    let delay_ms = read_frame_delay_ms(&frame);
                    let (left, top, disposal) = read_frame_gif_placement(&frame);

                    let (fw, fh, f_pixels) = convert_frame_to_pbgra(&factory, &frame, false)?;

                    let saved_before = if disposal == 3 {
                        Some(canvas.clone())
                    } else {
                        None
                    };

                    // Composite premultiplied BGRA8 sub-frame onto logical canvas.
                    composite_pbgra_over(&mut canvas, cw, ch, &f_pixels, fw, fh, left, top);

                    let (out_w, out_h, out_pixels) =
                        downscale_bgra_if_needed(cw, ch, &canvas, MAX_DECODED_DIM);
                    frames.push(PhotoGifFrame {
                        width: out_w,
                        height: out_h,
                        delay_ms,
                        pixels_bgra: out_pixels,
                    });

                    // Apply GIF disposal method for the next frame.
                    if disposal == 2 {
                        clear_rect_bgra(&mut canvas, cw, ch, left, top, fw, fh);
                    } else if let Some(prev) = saved_before {
                        canvas = prev;
                    }
                }
            } else {
                for i in 0..frame_count {
                    let frame = decoder
                        .GetFrame(i)
                        .map_err(|e| format!("WIC GetFrame({i}) failed: {e}"))?;
                    let delay_ms = if frame_count > 1 {
                        read_frame_delay_ms(&frame)
                    } else {
                        0
                    };
                    let (w, h, pixels) = convert_frame_to_pbgra(&factory, &frame, true)?;
                    frames.push(PhotoGifFrame {
                        width: w,
                        height: h,
                        delay_ms,
                        pixels_bgra: pixels,
                    });
                }
            }

            Ok(frames)
        }
    }

    unsafe fn convert_frame_to_pbgra(
        factory: &IWICImagingFactory,
        frame: &IWICBitmapFrameDecode,
        scale_down: bool,
    ) -> Result<(u32, u32, Vec<u8>), String> {
        let mut width = 0u32;
        let mut height = 0u32;
        frame
            .GetSize(&mut width, &mut height)
            .map_err(|e| format!("WIC GetSize failed: {e}"))?;
        if width == 0 || height == 0 {
            return Err("decoded frame has zero dimensions".to_string());
        }

        let source: IWICBitmapSource = if scale_down && (width > MAX_DECODED_DIM || height > MAX_DECODED_DIM)
        {
            let scale = (MAX_DECODED_DIM as f32 / width.max(height) as f32).min(1.0);
            let dst_w = ((width as f32 * scale).round() as u32).max(1);
            let dst_h = ((height as f32 * scale).round() as u32).max(1);
            let scaler = factory
                .CreateBitmapScaler()
                .map_err(|e| format!("WIC CreateBitmapScaler failed: {e}"))?;
            scaler
                .Initialize(frame, dst_w, dst_h, WICBitmapInterpolationModeFant)
                .map_err(|e| format!("WIC scaler Initialize failed: {e}"))?;
            width = dst_w;
            height = dst_h;
            scaler.into()
        } else {
            frame.clone().into()
        };

        let converter = factory
            .CreateFormatConverter()
            .map_err(|e| format!("WIC CreateFormatConverter failed: {e}"))?;
        converter
            .Initialize(
                &source,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .map_err(|e| format!("WIC converter Initialize failed: {e}"))?;

        let stride = width
            .checked_mul(4)
            .ok_or_else(|| "frame stride overflow".to_string())?;
        let byte_len = (stride as usize)
            .checked_mul(height as usize)
            .ok_or_else(|| "frame byte length overflow".to_string())?;
        let mut pixels = vec![0u8; byte_len];
        converter
            .CopyPixels(std::ptr::null(), stride, &mut pixels)
            .map_err(|e| format!("WIC CopyPixels failed: {e}"))?;

        Ok((width, height, pixels))
    }

    unsafe fn read_frame_delay_ms(frame: &IWICBitmapFrameDecode) -> u32 {
        let Ok(reader) = frame.GetMetadataQueryReader() else {
            return DEFAULT_GIF_DELAY_MS;
        };
        let centiseconds = read_meta_u32(&reader, w!("/grctlext/Delay")).unwrap_or(0);
        if centiseconds == 0 {
            DEFAULT_GIF_DELAY_MS
        } else {
            (centiseconds.saturating_mul(10)).max(MIN_GIF_DELAY_MS)
        }
    }

    unsafe fn read_frame_gif_placement(frame: &IWICBitmapFrameDecode) -> (u32, u32, u32) {
        let Ok(reader) = frame.GetMetadataQueryReader() else {
            return (0, 0, 0);
        };
        let left = read_meta_u32(&reader, w!("/imgdesc/Left")).unwrap_or(0);
        let top = read_meta_u32(&reader, w!("/imgdesc/Top")).unwrap_or(0);
        let disposal = read_meta_u32(&reader, w!("/grctlext/Disposal")).unwrap_or(0);
        (left, top, disposal)
    }

    unsafe fn read_meta_u32(
        reader: &windows::Win32::Graphics::Imaging::IWICMetadataQueryReader,
        query: PCWSTR,
    ) -> Option<u32> {
        let mut prop = windows_core::PROPVARIANT::default();
        reader.GetMetadataByName(query, &mut prop).ok()?;
        u32::try_from(&prop)
            .ok()
            .or_else(|| u16::try_from(&prop).ok().map(u32::from))
            .or_else(|| {
                // VT_UI1 (17) is used by WIC GIF decoder for /grctlext/Disposal
                let raw = prop.as_raw();
                if raw.Anonymous.Anonymous.vt == 17 {
                    Some(raw.Anonymous.Anonymous.Anonymous.bVal as u32)
                } else {
                    None
                }
            })
    }

    fn composite_pbgra_over(
        canvas: &mut [u8],
        cw: u32,
        ch: u32,
        src: &[u8],
        sw: u32,
        sh: u32,
        left: u32,
        top: u32,
    ) {
        for sy in 0..sh {
            let dy = top.saturating_add(sy);
            if dy >= ch {
                break;
            }
            for sx in 0..sw {
                let dx = left.saturating_add(sx);
                if dx >= cw {
                    break;
                }
                let si = ((sy * sw + sx) * 4) as usize;
                let di = ((dy * cw + dx) * 4) as usize;
                let sa = src[si + 3] as u32;
                if sa == 0 {
                    continue;
                }
                if sa == 255 {
                    canvas[di..di + 4].copy_from_slice(&src[si..si + 4]);
                } else {
                    let inv = 255 - sa;
                    for c in 0..4 {
                        let out = src[si + c] as u32 + ((canvas[di + c] as u32 * inv + 127) / 255);
                        canvas[di + c] = out.min(255) as u8;
                    }
                }
            }
        }
    }

    fn clear_rect_bgra(
        canvas: &mut [u8],
        cw: u32,
        ch: u32,
        left: u32,
        top: u32,
        rw: u32,
        rh: u32,
    ) {
        for sy in 0..rh {
            let dy = top.saturating_add(sy);
            if dy >= ch {
                break;
            }
            for sx in 0..rw {
                let dx = left.saturating_add(sx);
                if dx >= cw {
                    break;
                }
                let di = ((dy * cw + dx) * 4) as usize;
                canvas[di..di + 4].fill(0);
            }
        }
    }

    fn downscale_bgra_if_needed(
        w: u32,
        h: u32,
        src: &[u8],
        max_dim: u32,
    ) -> (u32, u32, Vec<u8>) {
        if w <= max_dim && h <= max_dim {
            return (w, h, src.to_vec());
        }
        let scale = max_dim as f32 / w.max(h) as f32;
        let dw = ((w as f32 * scale).round() as u32).max(1);
        let dh = ((h as f32 * scale).round() as u32).max(1);
        let mut out = vec![0u8; (dw as usize) * (dh as usize) * 4];
        for y in 0..dh {
            let sy = ((y as u64 * h as u64) / dh as u64).min((h - 1) as u64) as u32;
            for x in 0..dw {
                let sx = ((x as u64 * w as u64) / dw as u64).min((w - 1) as u64) as u32;
                let si = ((sy * w + sx) * 4) as usize;
                let di = ((y * dw + x) * 4) as usize;
                out[di..di + 4].copy_from_slice(&src[si..si + 4]);
            }
        }
        (dw, dh, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn animated_gif_tick_advances_frames_smoothly_and_exposes_bgra() {
        let mut widget = PhotoGifWidget::default();
        assert!(widget.current_frame_bgra().is_none());
        assert!(!widget.tick(0.05));

        widget.set_frames(
            Some(r"C:\Media\nyan.gif".into()),
            vec![
                PhotoGifFrame {
                    width: 2,
                    height: 2,
                    delay_ms: 50,
                    pixels_bgra: vec![255; 16],
                },
                PhotoGifFrame {
                    width: 2,
                    height: 2,
                    delay_ms: 100,
                    pixels_bgra: vec![128; 16],
                },
            ],
        );

        let (tex0, w0, h0, px0) = widget.current_frame_bgra().expect("frame 0");
        assert_eq!((w0, h0, px0[0]), (2, 2, 255));
        assert_eq!(tex0 & 0xFFFF_FFFF_0000_0000, PHOTO_GIF_TEX_NAMESPACE);

        // 30ms < 50ms -> stays on frame 0
        assert!(!widget.tick(0.03));
        assert_eq!(widget.current_frame, 0);

        // +30ms -> 60ms >= 50ms -> advances to frame 1
        assert!(widget.tick(0.03));
        assert_eq!(widget.current_frame, 1);
        let (tex1, _, _, px1) = widget.current_frame_bgra().expect("frame 1");
        assert_ne!(tex0, tex1);
        assert_eq!(px1[0], 128);

        // Clear resets everything
        assert_eq!(
            widget.handle_action(&WidgetAction::Trigger("clear_photo_gif".into())),
            WidgetCommand::SavePhotoGif(String::new())
        );
        assert!(widget.current_frame_bgra().is_none());
        assert!(widget.media_path.is_none());
    }

    #[cfg(windows)]
    #[test]
    fn decodes_real_png_via_wic() {
        let tmp = std::env::temp_dir().join(format!("neux_photo_gif_test_{}.png", std::process::id()));
        // Reuse an embedded iOS icon PNG so we don't hardcode raw PNG bytes.
        std::fs::write(&tmp, crate::ios_icons::IosIconKind::Games.png_bytes())
            .expect("write temp png");

        let mut widget = PhotoGifWidget::default();
        widget.load_file(&tmp).expect("WIC decode PNG");
        let (_, w, h, px) = widget.current_frame_bgra().expect("decoded frame");
        assert_eq!((w, h), (128, 128));
        assert_eq!(px.len(), 128 * 128 * 4);
        assert!(!widget.is_animated());

        // A picture the user gives must be saved; one that comes from the settings must not.
        let path = tmp.to_string_lossy().into_owned();
        assert_eq!(
            PhotoGifWidget::default().handle_action(&WidgetAction::DropFiles(vec![tmp.clone()])),
            WidgetCommand::SavePhotoGif(path.clone())
        );
        assert_eq!(
            PhotoGifWidget::default().handle_action(&WidgetAction::Custom {
                name: "set_media_path".into(),
                payload: path,
            }),
            WidgetCommand::Redraw
        );

        let _ = std::fs::remove_file(&tmp);
    }
}
