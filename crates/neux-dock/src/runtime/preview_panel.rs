//! The window preview that opens above a hovered Dock icon.
//!
//! Drawn inside the Dock window as a second glass panel, so it bends and blurs the same live
//! backdrop as the bar below it.

use super::overlays::system_animations_enabled;
use super::*;
use crate::popups::type_scale;
use crate::preview::PreviewCardLayout;

const CLOSE_SECS: f32 = 0.14;
const FLYOUT_RADIUS: f32 = 26.0;
/// Concentric with the flyout: 10 px in from its edge, then 6 px more to the thumbnail.
const CARD_RADIUS: f32 = 16.0;
const THUMB_RADIUS: f32 = 10.0;

/// Active in-dock `PrintWindow` hover preview rendered directly inside the unified tall Dock window.
pub(super) struct ActiveInDockPreview {
    pub app_id: String,
    pub app_name: String,
    pub monitor_hwnd: isize,
    pub anchor_rect: PreviewRect,
    pub layout: PreviewFlyoutLayout,
    /// Captured `PrintWindow` thumbnails keyed by source HWND: `(tex_id, w, h, bgra, needs_upload)`.
    pub thumbs: HashMap<isize, (u64, u32, u32, Vec<u8>, bool)>,
    pub last_refresh: Instant,
    /// Ink in use over the current backdrop.
    pub over_light: Option<bool>,
    /// Where the panel grows from: a smaller copy of itself near the Dock icon, or the panel of
    /// the previously hovered app.
    from: PreviewRect,
    /// `from` is another app's panel: slide and reshape it instead of fading a new one in.
    morph: bool,
    anim: f32,
    vel: f32,
    closing_since: Option<Instant>,
}

/// The flyout shrunk toward the Dock icon it belongs to.
fn collapsed_rect(target: PreviewRect, anchor: PreviewRect, k: f32) -> PreviewRect {
    let px = (anchor.x + anchor.w * 0.5).clamp(target.x, target.right());
    let py = (anchor.y + anchor.h * 0.5).clamp(target.y, target.bottom());
    PreviewRect::new(
        px + (target.x - px) * k,
        py + (target.y - py) * k,
        target.w * k,
        target.h * k,
    )
}

fn lerp_rect(a: PreviewRect, b: PreviewRect, t: f32) -> PreviewRect {
    let l = |a: f32, b: f32| a + (b - a) * t;
    PreviewRect::new(l(a.x, b.x), l(a.y, b.y), l(a.w, b.w), l(a.h, b.h))
}

/// Windows titles usually end in the app's name, which the header already shows.
fn short_title<'a>(title: &'a str, app_name: &str) -> &'a str {
    let title = title.trim();
    let cut = title
        .rfind(" - ")
        .or_else(|| title.rfind(" \u{2014} "))
        .or_else(|| title.rfind(" \u{2013} "));
    match cut {
        Some(i) if i > 0 => {
            let tail = title[i..].trim_matches([' ', '-', '\u{2014}', '\u{2013}']);
            if !tail.is_empty() && app_name.to_lowercase().contains(&tail.to_lowercase())
                || tail.to_lowercase().contains(&app_name.to_lowercase()) && !app_name.is_empty()
            {
                title[..i].trim_end()
            } else {
                title
            }
        }
        _ => title,
    }
}

/// The part of a `tw` x `th` texture that fills `rect` without bars or stretching.
fn cover_uv(rect: [f32; 2], tw: f32, th: f32) -> ([f32; 2], [f32; 2]) {
    let k = (rect[0] / tw.max(1.0)).max(rect[1] / th.max(1.0)).max(1e-4);
    let (u, v) = ((rect[0] / k / tw).min(1.0), (rect[1] / k / th).min(1.0));
    // Anchored to the top: title bars say more than the last rows of a window.
    ([(1.0 - u) * 0.5, 0.0], [(1.0 + u) * 0.5, v])
}

impl ActiveInDockPreview {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        app_id: String,
        app_name: String,
        monitor_hwnd: isize,
        anchor_rect: PreviewRect,
        layout: PreviewFlyoutLayout,
        thumbs: HashMap<isize, (u64, u32, u32, Vec<u8>, bool)>,
        previous: Option<&Self>,
    ) -> Self {
        let previous = previous.filter(|p| p.monitor_hwnd == monitor_hwnd);
        Self {
            from: previous.map_or_else(
                || collapsed_rect(layout.flyout_rect, anchor_rect, 0.86),
                Self::panel_rect,
            ),
            morph: previous.is_some(),
            over_light: previous.and_then(|p| p.over_light),
            app_id,
            app_name,
            monitor_hwnd,
            anchor_rect,
            layout,
            thumbs,
            last_refresh: Instant::now(),
            anim: if system_animations_enabled() { 0.0 } else { 1.0 },
            vel: 0.0,
            closing_since: None,
        }
    }

    /// Fade the preview out, or drop it at once when Windows animations are off.
    pub fn dismiss(slot: &mut Option<Self>) {
        if !system_animations_enabled() {
            *slot = None;
        } else if let Some(ap) = slot.as_mut().filter(|ap| ap.closing_since.is_none()) {
            ap.closing_since = Some(Instant::now());
        }
    }

    pub fn is_closing(&self) -> bool {
        self.closing_since.is_some()
    }

    pub fn is_gone(&self) -> bool {
        self.closing_since.is_some_and(|t| t.elapsed().as_secs_f32() >= CLOSE_SECS)
    }

    /// The pointer came back before the fade finished.
    pub fn reopen(&mut self) {
        self.closing_since = None;
    }

    pub fn step(&mut self, dt: f32) {
        step_open_spring(&mut self.anim, &mut self.vel, dt);
    }

    fn fade_out(&self) -> f32 {
        self.closing_since.map_or(1.0, |t| {
            (1.0 - t.elapsed().as_secs_f32() / CLOSE_SECS).clamp(0.0, 1.0)
        })
    }

    /// Where the glass is right now, in monitor-logical pixels.
    pub fn panel_rect(&self) -> PreviewRect {
        let open = lerp_rect(self.from, self.layout.flyout_rect, self.anim);
        collapsed_rect(open, self.anchor_rect, 0.95 + 0.05 * self.fade_out())
    }

    pub fn panel_alpha(&self) -> f32 {
        let opened = if self.morph { 1.0 } else { (self.anim * 1.8).clamp(0.0, 1.0) };
        opened * self.fade_out()
    }

    /// Glass for the panel, matching every other popup of the theme.
    pub fn glass(
        &self,
        config: &crate::DockGlassConfig,
        resolution: [f32; 2],
        origin: [f32; 2],
        scale: f32,
        frosted: bool,
    ) -> (neux_glass_wgpu::GlassParams, GlassExtendedParams) {
        let r = self.panel_rect();
        let (mut params, extra) = themes::popup_material(
            config,
            resolution,
            [(r.x - origin[0]) * scale, (r.y - origin[1]) * scale],
            [r.w * scale, r.h * scale],
            FLYOUT_RADIUS * scale,
            scale,
            frosted,
            None,
        );
        let alpha = self.panel_alpha();
        params.opacity *= alpha;
        params.shadow_strength *= alpha;
        (params, extra)
    }

    /// Everything on top of the glass.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        gpu: &GpuContext,
        ui: &mut UiRenderer,
        mut text: Option<&mut TextRasterizer>,
        mut icons: Option<&mut SfIconRasterizer>,
        app_icon: Option<&icons::IconRgba>,
        theme: &PopupTheme,
        origin: [f32; 2],
        scale: f32,
        cursor: Option<[f32; 2]>,
    ) -> Vec<UiDrawBatch> {
        let px = |r: PreviewRect| {
            [
                (r.x - origin[0]) * scale,
                (r.y - origin[1]) * scale,
                r.w * scale,
                r.h * scale,
            ]
        };
        let hit = cursor
            .filter(|_| !self.is_closing())
            .and_then(|[x, y]| crate::preview::hit_test(&self.layout, x, y));
        let icon_tex = hash_str_u64(&self.app_id);
        if let Some(icon) = app_icon.filter(|_| !ui.has_texture(icon_tex)) {
            ui.upload_texture_bgra(gpu, icon_tex, icon.width, icon.height, &icon.pixels);
        }
        for (tex_id, w, h, bgra, needs_upload) in self.thumbs.values_mut() {
            if *needs_upload || !ui.has_texture(*tex_id) {
                ui.upload_texture_bgra(gpu, *tex_id, *w, *h, bgra);
                *needs_upload = false;
            }
        }
        let icon_quad = |x: f32, y: f32, size: f32| {
            UiDrawBatch::textured(
                icon_tex,
                vec![UiQuad::textured([x, y], [size, size], [0.0; 2], [1.0; 2], 0.0)],
            )
        };

        let mut back = Vec::new();
        let mut content = Vec::new();
        let mut front = Vec::new();

        // Header: which app this is, and how many windows when there is a choice.
        let [hx, hy, hw, hh] = px(self.layout.header_rect);
        let icon_sz = 18.0 * scale;
        if app_icon.is_some() {
            content.push(icon_quad(hx, hy + (hh - icon_sz) * 0.5, icon_sz));
        }
        let name_x = hx + icon_sz + 7.0 * scale;
        let count = self.layout.cards.len();
        let count_w = if count > 1 { 72.0 * scale } else { 0.0 };
        let mut label = |s: &str, size: f32, weight, align, color, rect: [f32; 4], out: &mut Vec<_>| {
            let style = TextStyle::new(size * scale)
                .weight(weight)
                .align(align)
                .color(color)
                .max_size(rect[2].max(16.0), rect[3])
                .ellipsis(true);
            push_rasterized_text(gpu, ui, text.as_deref_mut(), s, &style, rect, align, out);
        };
        label(
            &self.app_name,
            type_scale::LABEL,
            FontWeight::SemiBold,
            TextAlign::Left,
            theme.text_primary,
            [name_x, hy, hx + hw - count_w - name_x, hh],
            &mut content,
        );
        if count > 1 {
            label(
                &format!("{count} windows"),
                type_scale::CAPTION,
                FontWeight::Medium,
                TextAlign::Right,
                theme.text_secondary,
                [hx + hw - count_w, hy, count_w, hh],
                &mut content,
            );
        }

        for (idx, card) in self.layout.cards.iter().enumerate() {
            let PreviewCardLayout { card_rect, title_rect, thumb_rect, close_rect, .. } = *card;
            let hovered = matches!(hit, Some(PreviewHit::Card(i) | PreviewHit::Close(i)) if i == idx);
            let [cx, cy, cw, ch] = px(card_rect);
            if hovered {
                back.push(UiQuad::solid([cx, cy], [cw, ch], theme.card_hover_bg, CARD_RADIUS * scale));
            }

            let [rx, ry, rw, rh] = px(thumb_rect);
            let radius = THUMB_RADIUS * scale;
            if let Some((tex_id, tw, th, ..)) = self.thumbs.get(&card.hwnd) {
                let (uv_min, uv_max) = cover_uv([rw, rh], *tw as f32, *th as f32);
                content.push(UiDrawBatch::textured(
                    *tex_id,
                    vec![UiQuad::textured([rx, ry], [rw, rh], uv_min, uv_max, radius)],
                ));
                // A hairline keeps white windows from melting into bright glass.
                front.push(
                    UiQuad::solid([rx, ry], [rw, rh], [0.0; 4], radius)
                        .with_border(scale.max(1.0), theme.fill(0.16)),
                );
            } else {
                back.push(UiQuad::solid([rx, ry], [rw, rh], theme.fill(0.10), radius));
                if app_icon.is_some() {
                    let size = (rw.min(rh) * 0.42).min(52.0 * scale);
                    content.push(icon_quad(rx + (rw - size) * 0.5, ry + (rh - size) * 0.42, size));
                }
                if card.minimized {
                    label(
                        "Minimized",
                        type_scale::CAPTION,
                        FontWeight::Medium,
                        TextAlign::Center,
                        theme.text_secondary,
                        [rx, ry + rh - 24.0 * scale, rw, 18.0 * scale],
                        &mut content,
                    );
                }
            }

            label(
                short_title(&card.title, &self.app_name),
                type_scale::BODY,
                FontWeight::Medium,
                TextAlign::Center,
                if hovered { theme.text_primary } else { theme.text_secondary },
                px(title_rect),
                &mut content,
            );

            // Like Mission Control, the close button shows up only on the window under the pointer.
            if hovered {
                let [x, y, w, h] = px(close_rect);
                let over = matches!(hit, Some(PreviewHit::Close(_)));
                front.push(
                    UiQuad::solid(
                        [x, y],
                        [w, h],
                        if over { [0.98, 0.98, 1.0, 1.0] } else { [0.92, 0.92, 0.94, 0.92] },
                        w * 0.5,
                    )
                    .with_border(scale.max(1.0), [0.0, 0.0, 0.0, 0.14]),
                );
            }
        }

        let mut batches = vec![UiDrawBatch::solid(back)];
        batches.append(&mut content);
        batches.push(UiDrawBatch::solid(front));
        if let Some(PreviewHit::Card(i) | PreviewHit::Close(i)) = hit {
            let rect = px(self.layout.cards[i].close_rect);
            push_sf_icon_centered(
                gpu,
                ui,
                icons.as_deref_mut(),
                SfIconKind::CloseX,
                (rect[2] * 0.6).round().max(10.0) as u32,
                [0.10, 0.10, 0.12, 1.0],
                rect,
                &mut batches,
            );
        }
        batches.retain(|b| !b.quads.is_empty());

        // Follow the glass on the GPU: animated text colors would thrash the rasterizer cache.
        let target = px(self.layout.flyout_rect);
        let now = px(self.panel_rect());
        let k = if self.morph { 1.0 } else { now[2] / target[2].max(1.0) };
        let shift = [
            now[0] + now[2] * 0.5 - (target[0] + target[2] * 0.5) * k,
            now[1] + now[3] * 0.5 - (target[1] + target[3] * 0.5) * k,
        ];
        // While reshaping, content waits until the glass is nearly large enough to hold it.
        let start = if self.morph { 0.55 } else { 0.25 };
        let alpha = ((self.anim - start) / (1.0 - start)).clamp(0.0, 1.0) * self.fade_out();
        if alpha < 1.0 || (k - 1.0).abs() > 1e-3 {
            for q in batches.iter_mut().flat_map(|b| b.quads.iter_mut()) {
                q.pos = [q.pos[0] * k + shift[0], q.pos[1] * k + shift[1]];
                q.size = [q.size[0] * k, q.size[1] * k];
                q.corner_radius *= k;
                q.color[3] *= alpha;
                q.border_color[3] *= alpha;
            }
        }
        batches
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DockGlassConfig, DockThemePreset};

    #[test]
    fn titles_drop_the_app_name_the_header_already_shows() {
        assert_eq!(short_title("main.rs - neux - Visual Studio Code", "Visual Studio Code"), "main.rs - neux");
        assert_eq!(short_title("Inbox \u{2014} Mozilla Firefox", "Firefox"), "Inbox");
        assert_eq!(short_title("Report - Q3", "Word"), "Report - Q3");
        assert_eq!(short_title("Settings", "Settings"), "Settings");
    }

    #[test]
    fn thumbnails_fill_their_card_without_stretching() {
        for (tw, th) in [(1920.0, 1080.0), (600.0, 1200.0), (3000.0, 700.0)] {
            let (min, max) = cover_uv([226.0, 128.0], tw, th);
            let (sw, sh) = ((max[0] - min[0]) * tw, (max[1] - min[1]) * th);
            assert!((sw / sh - 226.0 / 128.0).abs() < 0.01, "{tw}x{th}");
            assert!(min[0] >= 0.0 && max[0] <= 1.0 && max[1] <= 1.0);
        }
    }

    /// Renders the preview over a dark and a bright desktop to `NEUX_VISUAL_QA_DIR`.
    #[test]
    #[ignore = "writes PNGs for a human to look at"]
    fn visual_qa_window_preview() {
        let dir = PathBuf::from(std::env::var("NEUX_VISUAL_QA_DIR").expect("NEUX_VISUAL_QA_DIR"));
        std::fs::create_dir_all(&dir).unwrap();
        let gpu = GpuContext::new().unwrap();
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let mut glass = GlassRenderer::new(&gpu, format);
        let mut ui = UiRenderer::new(&gpu, format);
        let mut text = TextRasterizer::new().unwrap();
        let mut sf = SfIconRasterizer::new().unwrap();
        let icon = icons::generate_fallback_icon(64, [250, 150, 60, 255]);
        let (w, h, scale) = (1200u32, 480u32, 1.5f32);
        let bounds = PreviewRect::new(0.0, 0.0, w as f32 / scale, h as f32 / scale);
        let anchor = PreviewRect::new(372.0, 250.0, 56.0, 56.0);

        for (name, base) in [("dark", [70.0f32, 50.0, 40.0]), ("light", [240.0, 228.0, 214.0])] {
            // Diagonal color bands stand in for a detailed desktop.
            let bgra: Vec<u8> = (0..w * h)
                .flat_map(|i| {
                    let (x, y) = ((i % w) as f32, (i / w) as f32);
                    let k = ((x + y * 0.7) * 0.012).sin() * 0.5 + 0.5;
                    let hue = [60.0 * k, 20.0 * (1.0 - k), 90.0 * (1.0 - k)];
                    let sign = if name == "dark" { 1.0 } else { -0.6 };
                    let c = [0, 1, 2].map(|c| (base[c] + sign * hue[c]).clamp(0.0, 255.0) as u8);
                    [c[0], c[1], c[2], 255]
                })
                .collect();
            glass.upload_backdrop_bgra(&gpu, w, h, &bgra);
            let backdrop: Vec<u8> = bgra.chunks(4).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
            for (count, anim) in [(3usize, 1.0f32), (1, 1.0), (3, 0.5)] {
                let infos: Vec<_> = (0..count)
                    .map(|i| PreviewWindowInfo {
                        hwnd: i as isize + 1,
                        title: ["main.rs - neux - Visual Studio Code", "README.md - docs - Visual Studio Code", "settings.json - Visual Studio Code"][i].into(),
                        minimized: i == 2,
                        aspect_ratio: [16.0 / 9.0, 0.8, 1.6][i],
                    })
                    .collect();
                let layout = compute_flyout_layout(anchor, bounds, DockEdge::Bottom, &infos);
                let thumbs = infos
                    .iter()
                    .filter(|i| !i.minimized)
                    .map(|i| {
                        let (tw, th) = ((260.0 * i.aspect_ratio) as u32, 260u32);
                        let img = (0..tw * th)
                            .flat_map(|p| {
                                let (x, y) = (p % tw, p / tw);
                                if y < 22 { [58, 46, 44, 255] }
                                else if y % 16 < 5 && x > 60 && x < 60 + (y * 7) % 200 { [210, 170, 120, 255] }
                                else if x < 44 { [46, 38, 36, 255] }
                                else { [36, 30, 28, 255] }
                            })
                            .collect();
                        (i.hwnd, (0x9000 + i.hwnd as u64 + count as u64 * 16, tw, th, img, true))
                    })
                    .collect();
                let mut ap = ActiveInDockPreview::new(
                    "code".into(), "Visual Studio Code".into(), 1, anchor, layout, thumbs, None,
                );
                ap.anim = anim;
                let cfg = DockGlassConfig {
                    theme: DockThemePreset::LiquidGlass,
                    ..Default::default()
                }
                .over(themes::backdrop_is_light(&bgra, w, h, [0.0, 0.0, 1.0, 1.0], None));
                let theme = PopupTheme::from_glass_config(&cfg);
                let res = [w as f32, h as f32];
                let (mut params, extra) = ap.glass(&cfg, res, [0.0; 2], scale, true);
                // In the Dock the blur is the bar's, not the panel's.
                params.frost = themes::build_glass_params(&cfg, res, [0.0; 2], res, 0.0).frost;
                let c = ap.layout.cards[0].card_rect;
                let batches = ap.draw(
                    &gpu, &mut ui, Some(&mut text), Some(&mut sf), Some(&icon), &theme, [0.0; 2],
                    scale, Some([c.x + 60.0, c.y + 60.0]),
                );
                let fg = neux_glass_wgpu::render_frame_to_rgba(
                    &gpu, w, h, &mut glass, &params, &extra, &mut ui, &batches,
                    SnapshotOptions::transparent(),
                )
                .unwrap();
                let out: Vec<u8> = fg
                    .chunks(4)
                    .zip(backdrop.chunks(4))
                    .flat_map(|(f, b)| {
                        let k = 1.0 - f[3] as f32 / 255.0;
                        let c = [0, 1, 2].map(|i| (f[i] as f32 + b[i] as f32 * k).min(255.0) as u8);
                        [c[0], c[1], c[2], 255]
                    })
                    .collect();
                let file = dir.join(format!("preview_{name}_{count}_{}.png", (anim * 10.0) as u32));
                neux_glass_wgpu::write_rgba_png(&file, w, h, &out).unwrap();
            }
        }
    }

    /// Raw RGBA frames into numbered PNGs through ffmpeg, starting at the film's frame number.
    fn png_sequence(dir: PathBuf, w: u32, h: u32, first: usize) -> std::process::Child {
        std::fs::create_dir_all(&dir).unwrap();
        std::process::Command::new("ffmpeg")
            .args(["-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgba", "-framerate", "60"])
            .args(["-s", &format!("{w}x{h}"), "-i", "-", "-start_number", &first.to_string()])
            .arg(dir.join("%04d.png"))
            .stdin(std::process::Stdio::piped())
            .spawn()
            .expect("ffmpeg on PATH")
    }

    /// The Dock, window preview and Alt+Tab for the promo video, drawn by the recipes of `frame.rs`
    /// and `overlays.rs` on a fixed clock. `NEUX_PROMO_DIR` holds the coded desktop as raw backdrops,
    /// the window and icon stills, and `cursor.txt` with one pointer position per frame.
    #[test]
    #[ignore = "writes the promo video's Dock frames"]
    fn promo_dock_frames() {
        use crate::layout::compute_dock_layout;
        use crate::preview::fit_thumbnail_rect;
        use crate::switcher::{compute_grid_layout, SwitcherItem, SwitcherRect};
        use std::io::Write;

        let Some(io) = std::env::var_os("NEUX_PROMO_DIR").map(PathBuf::from) else { return };
        let read = |name: String| std::fs::read(io.join(&name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        let image = |name: String| icons::load_image_wic(&io.join(&name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        let cursor: Vec<[f32; 2]> = String::from_utf8(read("cursor.txt".into()))
            .unwrap()
            .lines()
            .map(|l| {
                let mut n = l.split(' ').map(|v| v.parse::<f32>().unwrap());
                [n.next().unwrap(), n.next().unwrap()]
            })
            .collect();

        let gpu = GpuContext::new().unwrap();
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let mut text = TextRasterizer::new().unwrap();
        let mut sf = SfIconRasterizer::new().unwrap();
        let mut ios = IosIconCache::new();
        const DT: f32 = 1.0 / 60.0;
        let scale = 3.0f32;
        let config = DockConfig::default();
        let base_cfg = DockGlassConfig { theme: DockThemePreset::LiquidGlass, ..Default::default() };
        let accent = themes::parse_hex_rgba(&base_cfg.accent_hex, 0.92);
        let apps = [
            ("files", "Berkas", "Dokumen", 480.0f32, 268.0f32),
            ("notes", "Catatan", "Daftar kerja", 400.0, 290.0),
            ("photo", "Foto", "Pantai sore.jpg", 560.0, 360.0),
            ("sheet", "Lembar", "Penjualan Mei", 480.0, 310.0),
        ];
        let app_icons: HashMap<&str, icons::IconRgba> =
            apps.iter().map(|a| (a.0, image(format!("icon-{}.png", a.0)))).collect();
        let cover = image("cover.png".into());
        let shown = |t: f32| if t < 20.1 { "dark" } else if t < 22.1 { "photo" } else if t < 22.9 { "notes" } else { "dark" };

        // --- Bar and preview: the bottom 320 logical pixels of the desktop ---
        let (w, h) = (3840u32, 960u32);
        let (ox, oy) = (0.0f32, 400.0f32);
        let res = [w as f32, h as f32];
        for (dir, first, last) in [("dark", 1.4f32, 2.7f32), ("dark", 16.0, 24.8), ("light", 23.4, 27.6)] {
            let mut glass = GlassRenderer::new(&gpu, format);
            let mut ui = UiRenderer::new(&gpu, format);
            let (f0, f1) = ((first * 60.0).round() as usize, (last * 60.0).round() as usize);
            let mut out = png_sequence(io.join(format!("dock-{dir}")), w, h, f0);
            let mut sink = out.stdin.take().unwrap();
            let mut preview_out = None;
            let mut preview: Option<ActiveInDockPreview> = None;
            let mut backdrop = String::new();
            let mut cfg = base_cfg.clone();
            let mut velocity = [0.0f32; 2];
            for f in f0..f1 {
                let t = f as f32 * DT;
                let want = if dir == "light" { "light" } else { shown(t) };
                if backdrop != want {
                    backdrop = want.into();
                    let bgra = read(format!("dock-{want}.bgra"));
                    glass.upload_backdrop_bgra(&gpu, w, h, &bgra);
                    let bar = [0.28, 0.78, 0.44, 0.19];
                    cfg = base_cfg.over(themes::backdrop_is_light(&bgra, w, h, bar, None));
                    println!("dock over {want}: light ink {}", cfg.is_light());
                }
                let contrast = themes::contrast_tokens(&cfg);
                let ease = |a: f32, b: f32| 1.0 - (1.0 - ((t - a) / (b - a)).clamp(0.0, 1.0)).powi(4);
                let hide = if t < 10.0 { 1.0 - ease(1.5, 2.4) } else { ((t - 26.7) / 0.4).clamp(0.0, 1.0).powi(3) };
                // The Dock window ends above its previews, so it sees the pointer only near the bar.
                let at = cursor[f];
                let near = at[1] > 640.0 && at[1] < 720.0;
                let grow = ((at[1] - 640.0) / 12.0).clamp(0.0, 1.0);
                let prev = cursor[f - 1];
                velocity = [0, 1].map(|i| {
                    let v = ((at[i] - prev[i]) / DT).clamp(-1200.0, 1200.0);
                    if near { velocity[i] * 0.7 + v * 0.3 } else { velocity[i] * 0.85 }
                });
                let input = |id: &str, kind| DockItemInput {
                    id: id.into(), label: id.into(), kind, base_main_span: 0.0, magnifiable: true,
                };
                let running = (16.15..22.9).contains(&t);
                let focus = if t < 20.0 { "" } else if t < 22.1 { "photo" } else { "notes" };
                let widget = |id: &str| input(id, DockItemKind::Widget { widget_id: id.into() });
                let mut items = vec![input("launchpad", DockItemKind::Launchpad), input("spotlight", DockItemKind::Spotlight)];
                items.extend(apps.iter().map(|a| input(a.0, DockItemKind::App {
                    app_id: a.0.into(), pinned: true, running, focused: running && a.0 == focus, window_count: running as _,
                })));
                items.extend([input("media", DockItemKind::MediaPill), widget("weather"),
                    input("control", DockItemKind::ControlCenter), input("clock", DockItemKind::Clock)]);
                let layout = compute_dock_layout(&DockLayoutParams {
                    edge: DockEdge::Bottom,
                    monitor_size_logical: [1280.0, 720.0],
                    bar_size_logical: config.bar_size,
                    floating_margin_logical: config.floating_margin,
                    hide_progress: hide,
                    hover_magnification: config.hover_magnification,
                    magnification_scale: 1.0 + (config.magnification_scale - 1.0) * grow,
                    cursor_logical: near.then_some(at),
                    drag_insertion_index: None,
                }, &items, None);
                if f == f0 {
                    let xs: Vec<_> = layout.items.iter().map(|i| (i.id.as_str(), i.base_rect.x + i.base_rect.w * 0.5)).collect();
                    println!("bar {:?}, icons {xs:?}", layout.tray_rect);
                }

                let tray = layout.tray_rect;
                let mut params = themes::build_glass_params(&cfg, res, [(tray.x - ox) * scale, (tray.y - oy) * scale],
                    [tray.w * scale, tray.h * scale], layout.corner_radius * scale);
                params.time = t;
                params.cursor_pos = if near { [(at[0] - ox) * scale, (at[1] - oy) * scale] } else { [-1000.0; 2] };
                let extra = GlassExtendedParams {
                    cursor_velocity: velocity.map(|v| v * scale),
                    ambient_strength: 0.14,
                    ..themes::glass_extra(&cfg, scale, false)
                };

                let (mut base, mut content, mut over) = (Vec::new(), Vec::new(), Vec::new());
                for item in &layout.items {
                    let r = item.visual_rect;
                    let (vx, vy, vw, vh) = ((r.x - ox) * scale, (r.y - oy) * scale, r.w * scale, r.h * scale);
                    let pad = (vw * 0.07).max(2.0);
                    let isz = (vw.min(vh) - pad * 2.0).max(20.0);
                    let kind = match &item.kind {
                        DockItemKind::App { app_id, .. } => {
                            let (tex, icon) = (hash_str_u64(app_id), &app_icons[app_id.as_str()]);
                            if !ui.has_texture(tex) {
                                ui.upload_texture_bgra(&gpu, tex, icon.width, icon.height, &icon.pixels);
                            }
                            content.push(UiDrawBatch::textured(tex, vec![UiQuad::textured([vx, vy], [vw, vh], [0.0; 2], [1.0; 2], 0.0)]));
                            None
                        }
                        DockItemKind::MediaPill => {
                            let tex = hash_str_u64("cover");
                            if !ui.has_texture(tex) {
                                ui.upload_texture_bgra(&gpu, tex, cover.width, cover.height, &cover.pixels);
                            }
                            let q = UiQuad::textured([vx + pad, vy + pad], [isz; 2], [0.0; 2], [1.0; 2], (isz * 0.22).clamp(6.0 * scale, 16.0 * scale));
                            content.push(UiDrawBatch::textured(tex, vec![q]));
                            None
                        }
                        DockItemKind::Clock => {
                            let (ix, iy, rad, head) = (vx + pad, vy + pad, (isz * 0.22).clamp(6.0 * scale, 16.0 * scale), (isz * 0.30).round());
                            base.push(UiQuad::solid([ix, iy], [isz; 2], [0.97, 0.97, 0.98, 0.98], rad));
                            base.push(UiQuad::solid([ix, iy], [isz, head], [0.92, 0.24, 0.22, 1.0], rad * 0.65));
                            for (s, size, color, y, hh) in [
                                ("DEC", (isz * 0.19).clamp(7.5 * scale, 13.0 * scale), [1.0, 1.0, 1.0, 0.98], iy + 0.5, head),
                                ("26", (isz * 0.44).clamp(13.0 * scale, 28.0 * scale), [0.11, 0.12, 0.14, 0.98], iy + head - 1.0, isz - head),
                            ] {
                                let style = TextStyle::new(size).weight(FontWeight::Bold).align(TextAlign::Center)
                                    .color(color).max_size(isz, hh).tabular(s == "26").ellipsis(false);
                                push_rasterized_text(&gpu, &mut ui, Some(&mut text), s, &style, [ix, y, isz, hh], TextAlign::Center, &mut content);
                            }
                            None
                        }
                        DockItemKind::Launchpad => Some(IosIconKind::Launchpad),
                        DockItemKind::Spotlight => Some(IosIconKind::Spotlight),
                        DockItemKind::ControlCenter => Some(IosIconKind::ControlCenter),
                        DockItemKind::FileShelf => Some(IosIconKind::Shelf),
                        DockItemKind::Widget { .. } => Some(IosIconKind::WeatherPartly),
                    };
                    if let Some(bmp) = kind.and_then(|k| ios.get(k)) {
                        if !ui.has_texture(bmp.tex_id) {
                            ui.upload_texture_bgra(&gpu, bmp.tex_id, bmp.width, bmp.height, &bmp.pixels_bgra);
                        }
                        content.push(UiDrawBatch::textured(bmp.tex_id, vec![UiQuad::textured([vx, vy], [vw, vh], [0.0; 2], [1.0; 2], 0.0)]));
                    }
                    if let Some(dot) = &item.running_dot {
                        over.push(UiQuad::circle([(dot.center[0] - ox) * scale, (dot.center[1] - oy) * scale],
                            (dot.radius * 2.0 * scale).max(3.5), if dot.focused { accent } else { contrast.indicator_dot })
                            .with_glow(dot.glow_strength));
                    }
                }
                let mut batches = vec![UiDrawBatch::solid(base)];
                batches.append(&mut content);
                batches.push(UiDrawBatch::solid(over));
                batches.retain(|b| !b.quads.is_empty());
                let px = neux_glass_wgpu::render_frame_to_rgba(&gpu, w, h, &mut glass, &params, &extra, &mut ui, &batches,
                    SnapshotOptions::transparent()).unwrap();
                sink.write_all(&px).unwrap();

                if (18.72..20.25).contains(&t) {
                    let ap = preview.get_or_insert_with(|| {
                        let b = layout.items.iter().find(|i| i.id == "photo").unwrap().base_rect;
                        let anchor = PreviewRect::new(b.x, b.y, b.w, b.h);
                        let info = PreviewWindowInfo { hwnd: 1, title: apps[2].2.into(), minimized: false, aspect_ratio: 560.0 / 360.0 };
                        let l = compute_flyout_layout(anchor, PreviewRect::new(0.0, 0.0, 1280.0, 720.0), DockEdge::Bottom, &[info]);
                        println!("preview {:?}, card {:?}", l.flyout_rect, l.cards[0].card_rect);
                        let i = image("win-photo.png".into());
                        let thumbs = HashMap::from([(1isize, (0x9001u64, i.width, i.height, i.pixels.to_vec(), true))]);
                        let mut ap = ActiveInDockPreview::new("photo".into(), "Foto".into(), 1, anchor, l, thumbs, None);
                        ap.anim = 0.0;
                        ap
                    });
                    ap.step(DT);
                    if t >= 20.05 {
                        ap.closing_since = Instant::now().checked_sub(Duration::from_secs_f32(t - 20.05));
                    }
                    let theme = PopupTheme::from_glass_config(&cfg);
                    let (mut gp, ge) = ap.glass(&cfg, res, [ox, oy], scale, true);
                    gp.frost = params.frost;
                    let b = ap.draw(&gpu, &mut ui, Some(&mut text), Some(&mut sf), Some(&app_icons["photo"]), &theme,
                        [ox, oy], scale, Some(at));
                    let px = neux_glass_wgpu::render_frame_to_rgba(&gpu, w, h, &mut glass, &gp, &ge, &mut ui, &b,
                        SnapshotOptions::transparent()).unwrap();
                    let child = preview_out.get_or_insert_with(|| png_sequence(io.join("preview"), w, h, f));
                    child.stdin.as_mut().unwrap().write_all(&px).unwrap();
                }
            }
            drop(sink);
            assert!(out.wait().unwrap().success());
            if let Some(mut c) = preview_out {
                drop(c.stdin.take());
                assert!(c.wait().unwrap().success());
            }
        }

        // --- Alt+Tab: 1120x320 logical pixels in the middle of the desktop ---
        let (w, h) = (3360u32, 960u32);
        let (ox, oy) = (80.0f32, 200.0f32);
        let res = [w as f32, h as f32];
        let mut glass = GlassRenderer::new(&gpu, format);
        let mut ui = UiRenderer::new(&gpu, format);
        let bgra = read("tabs-photo.bgra".into());
        glass.upload_backdrop_bgra(&gpu, w, h, &bgra);
        let cfg = base_cfg.over(themes::backdrop_is_light(&bgra, w, h, [0.0, 0.0, 1.0, 1.0], None));
        let contrast = themes::contrast_tokens(&cfg);
        let recent = [apps[2], apps[3], apps[1], apps[0]];
        let items: Vec<SwitcherItem> = recent.iter().enumerate().map(|(i, a)| SwitcherItem {
            hwnd: i as isize + 1, pid: 0, title: a.2.into(), app_name: a.1.into(), app_id: a.0.into(),
            exe_path: String::new(), minimized: false, mru_rank: i,
        }).collect();
        let layout = compute_grid_layout(&items, SwitcherRect::new(0.0, 0.0, 1280.0, 720.0));
        println!("switcher {:?}, light ink {}", layout.panel_rect, cfg.is_light());
        for a in &recent {
            let (icon, win) = (&app_icons[a.0], image(format!("win-{}.png", a.0)));
            ui.upload_texture_bgra(&gpu, hash_str_u64(a.0), icon.width, icon.height, &icon.pixels);
            ui.upload_texture_bgra(&gpu, hash_str_u64(a.2), win.width, win.height, &win.pixels);
        }
        let f0 = (20.6f32 * 60.0).round() as usize;
        let mut out = png_sequence(io.join("tabs"), w, h, f0);
        let mut sink = out.stdin.take().unwrap();
        for f in f0..(22.1f32 * 60.0).round() as usize {
            let t = f as f32 * DT;
            let anim = 1.0 - (1.0 - ((t - 20.6) / 0.12).clamp(0.0, 1.0)).powi(3);
            let selected = if t < 21.2 { 1 } else { 2 };
            let p = layout.panel_rect;
            let mut params = themes::build_panel_glass_params(&cfg, res, [(p.x - ox) * scale, (p.y - oy) * scale],
                [p.w * scale, p.h * scale], 22.0 * scale);
            params.time = t;
            params.opacity *= anim;
            params.shadow_strength *= anim;
            let extra = GlassExtendedParams {
                ambient_strength: 0.14,
                sheen_strength: themes::palette_for(cfg.theme).sheen,
                ..themes::glass_extra(&cfg, scale, true)
            };
            let (mut quads, mut content) = (Vec::new(), Vec::new());
            for (tile, a) in layout.tiles.iter().zip(&recent) {
                let px = |r: SwitcherRect| [(r.x - ox) * scale, (r.y - oy) * scale, r.w * scale, r.h * scale];
                let on = tile.index == selected;
                if on {
                    let [x, y, tw, th] = px(tile.tile_rect);
                    quads.push(UiQuad::solid([x, y], [tw, th], contrast.tile_hover, 12.0 * scale)
                        .with_border(tile.selection_ring_px * scale, accent));
                }
                // Windows itself composes the live thumbnail here; the still stands in for it.
                let r = tile.thumb_rect;
                let r = fit_thumbnail_rect(PreviewRect::new(r.x, r.y, r.w, r.h), a.3, a.4);
                content.push(UiDrawBatch::textured(hash_str_u64(a.2), vec![UiQuad::textured(
                    [(r.x - ox) * scale, (r.y - oy) * scale], [r.w * scale, r.h * scale], [0.0; 2], [1.0; 2], 0.0)]));
                let [lx, ly, lw, lh] = px(tile.label_rect);
                let icon = lh * 0.78;
                content.push(UiDrawBatch::textured(hash_str_u64(a.0), vec![UiQuad::textured(
                    [lx, ly + (lh - icon) * 0.5], [icon; 2], [0.0; 2], [1.0; 2], 0.0)]));
                let tx = lx + icon + 6.0 * scale;
                let tw = lw - icon - 6.0 * scale;
                let style = TextStyle::new(12.0 * scale)
                    .weight(if on { FontWeight::SemiBold } else { FontWeight::Medium })
                    .align(TextAlign::Left).color(contrast.text_primary).max_size(tw, lh).ellipsis(true);
                push_rasterized_text(&gpu, &mut ui, Some(&mut text), a.2, &style, [tx, ly, tw, lh], TextAlign::Left, &mut content);
            }
            let mut batches = vec![UiDrawBatch::solid(quads)];
            batches.append(&mut content);
            for q in batches.iter_mut().flat_map(|b| b.quads.iter_mut()) {
                q.color[3] *= anim;
                q.border_color[3] *= anim;
            }
            let px = neux_glass_wgpu::render_frame_to_rgba(&gpu, w, h, &mut glass, &params, &extra, &mut ui, &batches,
                SnapshotOptions::transparent()).unwrap();
            sink.write_all(&px).unwrap();
        }
        drop(sink);
        assert!(out.wait().unwrap().success());
    }
}
