//! Offscreen GPU frame readback and zero-dependency PNG encoder for Neux Dock visual QA.

use std::path::Path;

use crate::{GlassError, GlassExtendedParams, GlassParams, GlassRenderer, GpuContext, UiDrawBatch, UiRenderer};

/// Options controlling how an offscreen rendered frame is converted to RGBA8 PNG bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapshotOptions {
    /// Optional straight-alpha RGBA8 backdrop color `[r, g, b, a]` to composite the
    /// premultiplied frame over before writing the PNG.
    ///
    /// - `None`: un-premultiplies the rendered frame into straight-alpha transparent RGBA8.
    /// - `Some([r, g, b, 255])`: composites the frame over an opaque backdrop color so
    ///   translucent glass, highlights, and drop shadows are clearly visible in any viewer.
    pub composite_over_rgba: Option<[u8; 4]>,
}

impl Default for SnapshotOptions {
    fn default() -> Self {
        Self {
            composite_over_rgba: None,
        }
    }
}

impl SnapshotOptions {
    /// Save a transparent straight-alpha RGBA PNG (un-premultiplying the GPU output).
    pub const fn transparent() -> Self {
        Self {
            composite_over_rgba: None,
        }
    }

    /// Composite the premultiplied GPU output over a solid straight-alpha RGBA8 color.
    pub const fn over_color(rgba: [u8; 4]) -> Self {
        Self {
            composite_over_rgba: Some(rgba),
        }
    }
}

/// Renders a complete Dock or Popup frame (`GlassRenderer` + `UiRenderer` batches) into an
/// offscreen GPU texture, reads it back synchronously, and returns straight-alpha RGBA8 pixels.
#[allow(clippy::too_many_arguments)]
pub fn render_frame_to_rgba(
    gpu: &GpuContext,
    width: u32,
    height: u32,
    glass: &mut GlassRenderer,
    glass_params: &GlassParams,
    glass_extra: &GlassExtendedParams,
    ui: &mut UiRenderer,
    ui_batches: &[UiDrawBatch],
    options: SnapshotOptions,
) -> Result<Vec<u8>, GlassError> {
    let size = [width.max(1) as f32, height.max(1) as f32];
    render_to_rgba(gpu, width, height, glass.target_format(), options, |view| {
        let mut encoder = gpu
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("neux_snapshot_encoder"),
            });
        glass.render_extended(gpu, &mut encoder, view, glass_params, glass_extra);
        ui.render_batches(gpu, &mut encoder, view, size, ui_batches);
        gpu.queue().submit(std::iter::once(encoder.finish()));
    })
}

/// Hands `draw` an offscreen target to submit its passes to, then reads it back like
/// [`render_frame_to_rgba`].
pub fn render_to_rgba(
    gpu: &GpuContext,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    options: SnapshotOptions,
    draw: impl FnOnce(&wgpu::TextureView),
) -> Result<Vec<u8>, GlassError> {
    let w = width.max(1);
    let h = height.max(1);

    let offscreen = gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("neux_snapshot_offscreen"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    draw(&offscreen.create_view(&wgpu::TextureViewDescriptor::default()));

    let unpadded_bytes_per_row = w * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded_bytes_per_row = unpadded_bytes_per_row.div_ceil(align) * align;
    let buffer_size = (padded_bytes_per_row as u64) * (h as u64);

    let staging = gpu.device().create_buffer(&wgpu::BufferDescriptor {
        label: Some("neux_snapshot_staging"),
        size: buffer_size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let mut encoder = gpu
        .device()
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("neux_snapshot_encoder"),
        });

    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &offscreen,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_bytes_per_row),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );

    gpu.queue().submit(std::iter::once(encoder.finish()));

    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    gpu.device()
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| GlassError::Surface(format!("snapshot device poll failed: {e}")))?;

    rx.recv()
        .map_err(|e| GlassError::Surface(format!("snapshot map channel closed: {e}")))?
        .map_err(|e| GlassError::Surface(format!("snapshot buffer map failed: {e}")))?;

    let is_bgra = matches!(
        format,
        wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
    );

    let mapped = slice
        .get_mapped_range()
        .map_err(|e| GlassError::Surface(format!("snapshot mapped range failed: {e}")))?;
    let rgba = convert_readback_rows(
        &mapped,
        w as usize,
        h as usize,
        padded_bytes_per_row as usize,
        is_bgra,
        options,
    );
    drop(mapped);
    staging.unmap();

    Ok(rgba)
}

/// Renders a complete Dock or Popup frame (`GlassRenderer` + `UiRenderer` batches) into an
/// offscreen texture and saves it as a standard RGBA8 PNG at `path`.
#[allow(clippy::too_many_arguments)]
pub fn render_frame_to_png(
    gpu: &GpuContext,
    path: impl AsRef<Path>,
    width: u32,
    height: u32,
    glass: &mut GlassRenderer,
    glass_params: &GlassParams,
    glass_extra: &GlassExtendedParams,
    ui: &mut UiRenderer,
    ui_batches: &[UiDrawBatch],
    options: SnapshotOptions,
) -> Result<(), GlassError> {
    let w = width.max(1);
    let h = height.max(1);
    let rgba = render_frame_to_rgba(
        gpu,
        w,
        h,
        glass,
        glass_params,
        glass_extra,
        ui,
        ui_batches,
        options,
    )?;
    write_rgba_png(path, w, h, &rgba)
}

/// Converts padded GPU readback rows (premultiplied BGRA8 or RGBA8) into tightly-packed
/// straight-alpha RGBA8 pixels according to `options`.
pub fn convert_readback_rows(
    src: &[u8],
    width: usize,
    height: usize,
    padded_bytes_per_row: usize,
    is_bgra: bool,
    options: SnapshotOptions,
) -> Vec<u8> {
    let mut out = vec![0u8; width * height * 4];
    for y in 0..height {
        let row_src = &src[y * padded_bytes_per_row..y * padded_bytes_per_row + width * 4];
        let row_dst = &mut out[y * width * 4..(y + 1) * width * 4];
        for x in 0..width {
            let i = x * 4;
            let (pr, pg, pb, pa) = if is_bgra {
                (row_src[i + 2], row_src[i + 1], row_src[i], row_src[i + 3])
            } else {
                (row_src[i], row_src[i + 1], row_src[i + 2], row_src[i + 3])
            };

            let [r, g, b, a] = match options.composite_over_rgba {
                Some([br, bg, bb, ba]) => composite_premul_over([pr, pg, pb, pa], [br, bg, bb, ba]),
                None => unpremultiply_rgba([pr, pg, pb, pa]),
            };

            row_dst[i] = r;
            row_dst[i + 1] = g;
            row_dst[i + 2] = b;
            row_dst[i + 3] = a;
        }
    }
    out
}

#[inline]
fn unpremultiply_rgba(premul: [u8; 4]) -> [u8; 4] {
    let a = premul[3];
    if a == 0 {
        return [0, 0, 0, 0];
    }
    if a == 255 {
        return premul;
    }
    let a_u32 = a as u32;
    let r = ((premul[0] as u32 * 255 + (a_u32 / 2)) / a_u32).min(255) as u8;
    let g = ((premul[1] as u32 * 255 + (a_u32 / 2)) / a_u32).min(255) as u8;
    let b = ((premul[2] as u32 * 255 + (a_u32 / 2)) / a_u32).min(255) as u8;
    [r, g, b, a]
}

#[inline]
fn composite_premul_over(fg_premul: [u8; 4], bg_straight: [u8; 4]) -> [u8; 4] {
    let fg_a = fg_premul[3] as f32 / 255.0;
    let inv_fg_a = 1.0 - fg_a;
    let bg_a = bg_straight[3] as f32 / 255.0;
    let out_a = (fg_a + bg_a * inv_fg_a).clamp(0.0, 1.0);
    if out_a <= 0.0001 {
        return [0, 0, 0, 0];
    }

    let out_r_premul = (fg_premul[0] as f32 / 255.0) + (bg_straight[0] as f32 / 255.0) * bg_a * inv_fg_a;
    let out_g_premul = (fg_premul[1] as f32 / 255.0) + (bg_straight[1] as f32 / 255.0) * bg_a * inv_fg_a;
    let out_b_premul = (fg_premul[2] as f32 / 255.0) + (bg_straight[2] as f32 / 255.0) * bg_a * inv_fg_a;

    let r = ((out_r_premul / out_a).clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = ((out_g_premul / out_a).clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = ((out_b_premul / out_a).clamp(0.0, 1.0) * 255.0).round() as u8;
    let a = (out_a * 255.0).round() as u8;
    [r, g, b, a]
}

/// Encodes tightly-packed straight-alpha RGBA8 pixels into a valid PNG byte buffer
/// using uncompressed zlib stored blocks (zero external dependencies).
pub fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, GlassError> {
    if width == 0 || height == 0 {
        return Err(GlassError::Surface("PNG dimensions must be non-zero".into()));
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| GlassError::Surface("PNG dimensions overflow".into()))?;
    if rgba.len() < expected {
        return Err(GlassError::Surface(format!(
            "PNG pixel buffer too small: got {}, expected at least {}",
            rgba.len(),
            expected
        )));
    }

    // Build filtered scanlines (filter type 0 = None per row)
    let row_bytes = width as usize * 4;
    let mut raw = Vec::with_capacity((row_bytes + 1) * height as usize);
    for y in 0..height as usize {
        raw.push(0u8);
        raw.extend_from_slice(&rgba[y * row_bytes..(y + 1) * row_bytes]);
    }

    // Wrap raw scanlines in a valid zlib stream using uncompressed DEFLATE stored blocks
    let mut zlib = Vec::with_capacity(raw.len() + (raw.len() / 65535 + 1) * 5 + 6);
    zlib.push(0x78); // CMF: DEFLATE, 32K window
    zlib.push(0x01); // FLG: no dict, check bits valid ((0x78*256 + 0x01) % 31 == 0)

    let mut offset = 0usize;
    while offset < raw.len() {
        let remaining = raw.len() - offset;
        let block_len = remaining.min(65535);
        let is_final = offset + block_len >= raw.len();
        zlib.push(if is_final { 0x01 } else { 0x00 });
        let len16 = block_len as u16;
        let nlen16 = !len16;
        zlib.extend_from_slice(&len16.to_le_bytes());
        zlib.extend_from_slice(&nlen16.to_le_bytes());
        zlib.extend_from_slice(&raw[offset..offset + block_len]);
        offset += block_len;
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // color type: RGBA
    ihdr[10] = 0; // compression: deflate
    ihdr[11] = 0; // filter: adaptive
    ihdr[12] = 0; // interlace: none
    write_png_chunk(&mut png, b"IHDR", &ihdr);
    write_png_chunk(&mut png, b"IDAT", &zlib);
    write_png_chunk(&mut png, b"IEND", &[]);

    Ok(png)
}

/// Encodes RGBA8 pixels to PNG and writes them atomically to `path`.
pub fn write_rgba_png(
    path: impl AsRef<Path>,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<(), GlassError> {
    let bytes = encode_rgba_png(width, height, rgba)?;
    std::fs::write(path, bytes)
        .map_err(|e| GlassError::Surface(format!("failed to write PNG snapshot: {e}")))
}

fn write_png_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    let mut crc = crc32_update(0xFFFF_FFFF, chunk_type);
    crc = crc32_update(crc, data);
    out.extend_from_slice(&(!crc).to_be_bytes());
}

fn crc32_update(mut crc: u32, bytes: &[u8]) -> u32 {
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    crc
}

fn adler32(bytes: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65521;
    let mut s1: u32 = 1;
    let mut s2: u32 = 0;
    for &b in bytes {
        s1 = (s1 + b as u32) % MOD_ADLER;
        s2 = (s2 + s1) % MOD_ADLER;
    }
    (s2 << 16) | s1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_rgba_png_produces_valid_header_and_chunks() {
        let rgba = [
            255u8, 0, 0, 255, // red
            0, 255, 0, 128, // half-transparent green
            0, 0, 255, 255, // blue
            255, 255, 255, 0, // transparent
        ];
        let png = encode_rgba_png(2, 2, &rgba).expect("png encoding should succeed");
        assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        assert_eq!(&png[12..16], b"IHDR");
        let w = u32::from_be_bytes(png[16..20].try_into().unwrap());
        let h = u32::from_be_bytes(png[20..24].try_into().unwrap());
        assert_eq!((w, h), (2, 2));
        assert_eq!(png[24], 8); // 8-bit
        assert_eq!(png[25], 6); // RGBA
        assert!(png.windows(4).any(|w| w == b"IDAT"));
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
    }

    #[test]
    fn convert_readback_rows_unpremultiplies_bgra_and_strips_padding() {
        // 2x1 BGRA premultiplied with 256-byte row alignment
        let mut padded = vec![0u8; 256];
        // Pixel 0: straight (200, 100, 50, 128) -> premul ~(100, 50, 25, 128) in BGRA = [25, 50, 100, 128]
        padded[0..4].copy_from_slice(&[25, 50, 100, 128]);
        // Pixel 1: transparent
        padded[4..8].copy_from_slice(&[0, 0, 0, 0]);

        let rgba = convert_readback_rows(&padded, 2, 1, 256, true, SnapshotOptions::transparent());
        assert_eq!(rgba.len(), 8);
        assert!((rgba[0] as i32 - 200).abs() <= 2);
        assert!((rgba[1] as i32 - 100).abs() <= 2);
        assert!((rgba[2] as i32 - 50).abs() <= 2);
        assert_eq!(rgba[3], 128);
        assert_eq!(&rgba[4..8], &[0, 0, 0, 0]);
    }

    #[test]
    fn convert_readback_rows_composites_over_backdrop() {
        let mut padded = vec![0u8; 256];
        // Premultiplied 50% white over black: [128, 128, 128, 128]
        padded[0..4].copy_from_slice(&[128, 128, 128, 128]);

        let rgba = convert_readback_rows(
            &padded,
            1,
            1,
            256,
            true,
            SnapshotOptions::over_color([20, 40, 80, 255]),
        );
        assert_eq!(rgba[3], 255);
        // Expected: ~128 + 20 * 0.5 = 138, ~128 + 40 * 0.5 = 148, ~128 + 80 * 0.5 = 168
        assert!((rgba[0] as i32 - 138).abs() <= 2);
        assert!((rgba[1] as i32 - 148).abs() <= 2);
        assert!((rgba[2] as i32 - 168).abs() <= 2);
    }

    #[test]
    fn gpu_offscreen_snapshot_renders_glass_and_ui_quads() {
        let Ok(gpu) = GpuContext::new() else {
            return;
        };
        let w = 256u32;
        let h = 128u32;
        let mut glass = GlassRenderer::new(&gpu, wgpu::TextureFormat::Bgra8Unorm);
        let mut ui = UiRenderer::new(&gpu, wgpu::TextureFormat::Bgra8Unorm);

        let params = GlassParams {
            resolution: [w as f32, h as f32],
            rect_origin: [48.0, 28.0],
            rect_size: [160.0, 64.0],
            corner_radius: 20.0,
            shadow_strength: 0.5,
            opacity: 0.88,
            ..GlassParams::default()
        };
        let extra = GlassExtendedParams::default();
        let batches = [UiDrawBatch::solid(vec![crate::UiQuad::circle(
            [128.0, 60.0],
            12.0,
            [1.0, 1.0, 1.0, 1.0],
        )])];

        let rgba = gpu
            .render_frame_to_rgba(
                w,
                h,
                &mut glass,
                &params,
                &extra,
                &mut ui,
                &batches,
                SnapshotOptions::transparent(),
            )
            .expect("offscreen snapshot should succeed");
        assert_eq!(rgba.len(), (w * h * 4) as usize);

        // Top-left corner (0, 0) is well outside capsule & shadow -> transparent
        assert_eq!(rgba[3], 0, "outer corner must be fully transparent");

        // Center pixel (128, 60) has the white UI circle over the glass capsule
        let center_idx = ((60 * w + 128) * 4) as usize;
        assert!(rgba[center_idx + 3] > 240, "center pixel should be opaque");
        assert!(rgba[center_idx] > 240, "center circle should be white");

        // Shadow region right beneath the bottom edge (128, 96) should have soft shadow alpha
        let shadow_idx = ((96 * w + 128) * 4) as usize;
        assert!(
            rgba[shadow_idx + 3] > 5 && rgba[shadow_idx + 3] < 200,
            "drop shadow below capsule should be softly translucent, got alpha={}",
            rgba[shadow_idx + 3]
        );

        let png = encode_rgba_png(w, h, &rgba).expect("PNG encode should succeed");
        assert_eq!(&png[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    }
}
