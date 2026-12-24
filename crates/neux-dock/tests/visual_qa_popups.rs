//! Automated GPU visual QA renderer for all Neux Dock popups.
//!
//! Renders every redesigned popup through the real `wgpu` DX12 `GlassRenderer` + `UiRenderer`
//! + DirectWrite `TextRasterizer` + `SfIconRasterizer` + `IosIconCache` pipeline into PNGs
//! over a realistic dark desktop backdrop (`[24, 28, 38, 255]`) with zero live windows and
//! zero mouse hijacking.
//!
//! Run manually with:
//! `cargo test -p neux-dock --test visual_qa_popups -- --ignored --nocapture`
//!
//! PNGs are written to `NEUX_VISUAL_QA_DIR` when set, otherwise to
//! `<workspace>/target/visual-qa/popups`.

use std::collections::hash_map::DefaultHasher;
use std::ffi::OsStr;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use neux_dock::icons::{self, IconCache};
use neux_dock::ios_icons::{IosIconCache, IosIconKind};
use neux_dock::popups::{NotificationItem, NotificationsState, 
    build_detached_media_layout, build_widget_bento_layout, AudioOutputDevice, CalendarEvent,
    CalendarState, ContextMenuState, ContextMenuTarget, ControlCenterState, LaunchpadApp,
    LaunchpadState, PopupDrawList, PopupTheme, Rect as PopupRect, SpotlightItem, SpotlightState,
    SystemTelemetry, TextAlign as PopupTextAlign, TextWeight as PopupTextWeight,
};
use neux_dock::sf_icons::{SfIconKind, SfIconRasterizer};
use neux_dock::text::{FontWeight, TextAlign, TextRasterizer, TextStyle};
use neux_dock::themes;
use neux_dock::widgets::{extract_ambient_palette, AmbientPalette, WeatherCondition, WidgetRegistry};
use neux_dock::{
    DailyForecastSlot, DockGlassConfig, DockLiveData, DockLiveMedia, DockLiveSysStats,
    DockLiveWeather, HourlyForecastSlot,
};
use neux_glass_wgpu::{
    render_frame_to_rgba, write_rgba_png, GlassRenderer,
    GpuContext, SnapshotOptions, UiDrawBatch, UiQuad, UiRenderer,
};

const POPUP_SHADOW_PAD: f32 = 18.0;

fn resolve_output_dir(override_dir: Option<&OsStr>) -> PathBuf {
    match override_dir {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .map(|root| root.join("target").join("visual-qa").join("popups"))
            .unwrap_or_else(|| std::env::temp_dir().join("neux-visual-qa")),
    }
}

fn output_dir() -> PathBuf {
    resolve_output_dir(std::env::var_os("NEUX_VISUAL_QA_DIR").as_deref())
}

const MEDIA_ART_TEX_ID: u64 = 0x4D45_4441_0000_0001;

struct QaRenderer {
    gpu: GpuContext,
    glass: GlassRenderer,
    ui: UiRenderer,
    text: TextRasterizer,
    sf_icons: SfIconRasterizer,
    ios_icons: IosIconCache,
    app_icons: IconCache,
    glass_cfg: DockGlassConfig,
    popup_theme: PopupTheme,
}

impl QaRenderer {
    fn new() -> Self {
        let gpu = GpuContext::new().expect("GpuContext::new() failed");
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let glass = GlassRenderer::new(&gpu, format);
        let ui = UiRenderer::new(&gpu, format);
        let text = TextRasterizer::new().expect("TextRasterizer::new() failed");
        let sf_icons = SfIconRasterizer::new().expect("SfIconRasterizer::new() failed");
        let ios_icons = IosIconCache::new();
        let app_icons = IconCache::new(128);
        // NEUX_VISUAL_QA_THEME=snow_solid renders another Dock theme, NEUX_VISUAL_QA_BRIGHT=1
        // puts a bright desktop behind it.
        let mut glass_cfg = DockGlassConfig::default();
        if let Ok(id) = std::env::var("NEUX_VISUAL_QA_THEME") {
            glass_cfg.theme = themes::preset_from_id(&id).expect("unknown Dock theme id");
        }
        glass_cfg.over_light = bright_desktop();
        let popup_theme = PopupTheme::from_glass_config(&glass_cfg);
        Self {
            gpu,
            glass,
            ui,
            text,
            sf_icons,
            ios_icons,
            app_icons,
            glass_cfg,
            popup_theme,
        }
    }

    fn render_draw_list_to_png(
        &mut self,
        path: &Path,
        dl: &PopupDrawList,
        hero_icon: Option<(PopupRect, IosIconKind)>,
        album_art: Option<(PopupRect, u32, u32, &[u8])>,
        ambient: Option<AmbientPalette>,
    ) {
        let mut dl = dl.clone();
        dl.add_glass_rims(&self.popup_theme);
        let pad = POPUP_SHADOW_PAD;
        let panel_w = dl.size[0].max(64.0);
        let panel_h = dl.size[1].max(64.0);
        let win_w = (panel_w + pad * 2.0).round() as u32;
        let win_h = (panel_h + pad * 2.0).round() as u32;
        let res_px = [win_w as f32, win_h as f32];

        let mut wallpaper = wallpaper_rgba(win_w, win_h);
        if bright_desktop() {
            for c in wallpaper.chunks_mut(4).flat_map(|p| p[..3].iter_mut()) {
                *c = 150 + (*c as u32 * 105 / 255) as u8;
            }
        }
        // Shrunk like the real desktop backdrop.
        let s = themes::backdrop_shrink(self.glass_cfg.theme) as u32;
        let (sw, sh) = (win_w / s, win_h / s);
        let mut small = Vec::with_capacity((sw * sh * 4) as usize);
        for i in 0..sw * sh {
            let (x, y) = (i % sw * s, i / sw * s);
            for c in [2, 1, 0, 3] {
                let sum: u32 = (0..s * s)
                    .map(|k| wallpaper[(((y + k / s) * win_w + x + k % s) * 4 + c) as usize] as u32)
                    .sum();
                small.push((sum / (s * s)) as u8);
            }
        }
        self.glass.upload_backdrop_bgra(&self.gpu, sw, sh, &small);
        let (glass_params, extra) = themes::popup_material(
            &self.glass_cfg,
            res_px,
            [pad, pad],
            [panel_w, panel_h],
            self.popup_theme.corner_radius,
            1.0,
            true,
            ambient,
        );

        let mut solid_quads: Vec<UiQuad> = Vec::with_capacity(dl.quads.len());
        for (idx, q) in dl.quads.iter().enumerate() {
            if idx == 0 {
                continue;
            }
            let mut sq = *q;
            sq.pos = [q.pos[0] + pad, q.pos[1] + pad];
            solid_quads.push(sq);
        }

        let mut batches: Vec<UiDrawBatch> =
            Vec::with_capacity(dl.texts.len() + dl.icons.len() + dl.app_icons.len() + 4);
        if !solid_quads.is_empty() {
            batches.push(UiDrawBatch::solid(solid_quads));
        }

        if let Some((rect, ios_kind)) = hero_icon {
            if let Some(bmp) = self.ios_icons.get(ios_kind) {
                if !self.ui.has_texture(bmp.tex_id) {
                    self.ui.upload_texture_bgra(
                        &self.gpu,
                        bmp.tex_id,
                        bmp.width,
                        bmp.height,
                        &bmp.pixels_bgra,
                    );
                }
                let q = UiQuad::textured(
                    [rect.x + pad, rect.y + pad],
                    [rect.width.max(16.0), rect.height.max(16.0)],
                    [0.0, 0.0],
                    [1.0, 1.0],
                    0.0,
                );
                batches.push(UiDrawBatch::textured(bmp.tex_id, vec![q]));
            }
        }

        if let Some((rect, aw, ah, bgra)) = album_art {
            self.ui
                .upload_texture_bgra(&self.gpu, MEDIA_ART_TEX_ID, aw, ah, bgra);
            let q = UiQuad::textured(
                [rect.x + pad, rect.y + pad],
                [rect.width.max(20.0), rect.height.max(20.0)],
                [0.0, 0.0],
                [1.0, 1.0],
                12.0,
            );
            batches.push(UiDrawBatch::textured(MEDIA_ART_TEX_ID, vec![q]));
        }

        if !dl.app_icons.is_empty() {
            let fallback_palette: [[u8; 4]; 6] = [
                [250, 200, 90, 255],
                [140, 210, 80, 255],
                [95, 130, 255, 255],
                [245, 115, 175, 255],
                [90, 190, 255, 255],
                [255, 165, 85, 255],
            ];
            for (i, app_icon) in dl.app_icons.iter().enumerate() {
                let tex_id = hash_str_u64(&app_icon.app_key);
                let icon = if let Some(cached) = self.app_icons.get(&app_icon.app_key) {
                    cached
                } else {
                    let extracted = icons::extract_app_icon_64(&app_icon.exe_path, None)
                        .unwrap_or_else(|| {
                            icons::generate_fallback_icon(
                                64,
                                fallback_palette[i % fallback_palette.len()],
                            )
                        });
                    self.app_icons
                        .insert(app_icon.app_key.clone(), extracted.clone());
                    extracted
                };
                if !self.ui.has_texture(tex_id) {
                    self.ui.upload_texture_bgra(
                        &self.gpu,
                        tex_id,
                        icon.width,
                        icon.height,
                        &icon.pixels,
                    );
                }
                let q = UiQuad::textured(
                    [app_icon.rect.x + pad, app_icon.rect.y + pad],
                    [app_icon.rect.width.max(8.0), app_icon.rect.height.max(8.0)],
                    [0.0, 0.0],
                    [1.0, 1.0],
                    app_icon.corner_radius,
                );
                batches.push(UiDrawBatch::textured(tex_id, vec![q]));
            }
        }

        for icon in &dl.icons {
            let rw = icon.rect.width.max(12.0);
            let rh = icon.rect.height.max(12.0);
            let icon_px = rw.min(rh).round().clamp(12.0, 64.0) as u32;
            push_sf_icon_centered(
                &self.gpu,
                &mut self.ui,
                &mut self.sf_icons,
                icon.kind,
                icon_px,
                icon.color,
                [icon.rect.x + pad, icon.rect.y + pad, rw, rh],
                &mut batches,
            );
        }

        for item in &dl.texts {
            let align = match item.align {
                PopupTextAlign::Left => TextAlign::Left,
                PopupTextAlign::Center => TextAlign::Center,
                PopupTextAlign::Right => TextAlign::Right,
            };
            let weight = match item.weight {
                PopupTextWeight::Regular => FontWeight::Regular,
                PopupTextWeight::Medium => FontWeight::Medium,
                PopupTextWeight::SemiBold => FontWeight::SemiBold,
                PopupTextWeight::Bold => FontWeight::Bold,
            };
            let rw = item.rect.width.max(16.0);
            let rh = item.rect.height.max(14.0);
            let style = TextStyle::new(item.font_size)
                .weight(weight)
                .align(align)
                .color(item.color)
                .max_size(rw, rh)
                .ellipsis(item.ellipsis);
            push_rasterized_text(
                &self.gpu,
                &mut self.ui,
                &mut self.text,
                &item.text,
                &style,
                [item.rect.x + pad, item.rect.y + pad, rw, rh],
                align,
                &mut batches,
            );
        }

        let fg_rgba = render_frame_to_rgba(
            &self.gpu,
            win_w,
            win_h,
            &mut self.glass,
            &glass_params,
            &extra,
            &mut self.ui,
            &batches,
            SnapshotOptions::transparent(),
        )
        .unwrap_or_else(|e| panic!("render_frame_to_rgba({}) failed: {e}", path.display()));
        let composited = composite_over(&fg_rgba, &wallpaper);
        write_rgba_png(path, win_w, win_h, &composited)
            .unwrap_or_else(|e| panic!("write_rgba_png({}) failed: {e}", path.display()));
    }
}

fn bright_desktop() -> bool {
    std::env::var_os("NEUX_VISUAL_QA_BRIGHT").is_some()
}

/// Colorful aurora gradient standing in for the desktop behind a popup.
fn wallpaper_rgba(w: u32, h: u32) -> Vec<u8> {
    let mut out = vec![0u8; (w * h * 4) as usize];
    let wf = w.max(1) as f32;
    let hf = h.max(1) as f32;
    let showcase = std::env::var_os("NEUX_VISUAL_QA_SHOWCASE").is_some();
    for y in 0..h {
        let fy = y as f32 / hf;
        for x in 0..w {
            let fx = x as f32 / wf;
            // Base deep twilight gradient (indigo -> slate teal -> plum)
            let mut br = 24.0 + 46.0 * fx + 22.0 * (1.0 - fy);
            let mut bg = 30.0 + 52.0 * (1.0 - fx) * (1.0 - fy * 0.5) + 28.0 * fy;
            let mut bb = 68.0 + 78.0 * (1.0 - fy * 0.4) + 34.0 * fx;

            // Soft aurora orb 1 (cyan-teal upper-left)
            let d1 = ((fx - 0.22).powi(2) + (fy - 0.26).powi(2)).sqrt();
            let g1 = (-d1 * d1 * 6.5).exp();
            br += 24.0 * g1;
            bg += 128.0 * g1;
            bb += 142.0 * g1;

            // Soft aurora orb 2 (warm coral-magenta lower-right)
            let d2 = ((fx - 0.78).powi(2) + (fy - 0.72).powi(2)).sqrt();
            let g2 = (-d2 * d2 * 5.8).exp();
            br += 155.0 * g2;
            bg += 58.0 * g2;
            bb += 118.0 * g2;

            // Soft aurora orb 3 (amber-gold mid-right)
            let d3 = ((fx - 0.65).powi(2) + (fy - 0.28).powi(2)).sqrt();
            let g3 = (-d3 * d3 * 8.0).exp();
            br += 112.0 * g3;
            bg += 86.0 * g3;
            bb += 42.0 * g3;

            // README images: just the wallpaper.
            if showcase {
                let i = ((y * w + x) * 4) as usize;
                out[i..i + 4].copy_from_slice(&[br as u8, bg as u8, bb as u8, 255]);
                continue;
            }

            // Hard edges, so refraction and blur are visible: ribbons and a white window with text.
            let ribbon = ((x as f32 + y as f32 * 0.6) / 46.0) as u32 % 4;
            if ribbon == 0 {
                (br, bg, bb) = (br * 1.35 + 24.0, bg * 1.35 + 18.0, bb * 1.2 + 20.0);
            }
            let (wx, wy) = (x as i32 - w as i32 / 2, y as i32 - h as i32 * 2 / 3);
            if wx >= 0 && wy >= 0 {
                let line = wy % 18 > 5 && wy % 18 < 12 && wx % 90 < 70 && wx > 14;
                (br, bg, bb) = if wy < 24 {
                    (58.0, 120.0, 216.0)
                } else if line {
                    (70.0, 74.0, 84.0)
                } else {
                    (244.0, 245.0, 248.0)
                };
            }

            let idx = ((y * w + x) * 4) as usize;
            out[idx] = br.clamp(0.0, 255.0) as u8;
            out[idx + 1] = bg.clamp(0.0, 255.0) as u8;
            out[idx + 2] = bb.clamp(0.0, 255.0) as u8;
            out[idx + 3] = 255;
        }
    }
    out
}

/// Composites a straight-alpha RGBA8 popup frame over an opaque one of the same size.
fn composite_over(fg: &[u8], bg: &[u8]) -> Vec<u8> {
    fg.chunks_exact(4)
        .zip(bg.chunks_exact(4))
        .flat_map(|(f, b)| {
            let a = f[3] as f32 / 255.0;
            let mix = |c: usize| (f[c] as f32 * a + b[c] as f32 * (1.0 - a)).round() as u8;
            [mix(0), mix(1), mix(2), 255]
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn push_rasterized_text(
    gpu: &GpuContext,
    ui: &mut UiRenderer,
    rasterizer: &mut TextRasterizer,
    text: &str,
    style: &TextStyle,
    rect_px: [f32; 4],
    align: TextAlign,
    batches: &mut Vec<UiDrawBatch>,
) {
    let Some(bmp) = rasterizer.rasterize(text, style) else {
        return;
    };
    if bmp.width == 0 || bmp.height == 0 {
        return;
    }
    if !ui.has_texture(bmp.tex_id) {
        ui.upload_texture_bgra(gpu, bmp.tex_id, bmp.width, bmp.height, &bmp.pixels_bgra);
    }
    let bw = bmp.width as f32;
    let bh = bmp.height as f32;
    let x = match align {
        TextAlign::Left => rect_px[0],
        TextAlign::Center => rect_px[0] + (rect_px[2] - bw) * 0.5,
        TextAlign::Right => rect_px[0] + rect_px[2] - bw,
    };
    let y = rect_px[1] + (rect_px[3] - bh) * 0.5;
    let quad = UiQuad::textured([x.round(), y.round()], [bw, bh], [0.0, 0.0], [1.0, 1.0], 0.0);
    batches.push(UiDrawBatch::textured(bmp.tex_id, vec![quad]));
}

#[allow(clippy::too_many_arguments)]
fn push_sf_icon_centered(
    gpu: &GpuContext,
    ui: &mut UiRenderer,
    rasterizer: &mut SfIconRasterizer,
    kind: SfIconKind,
    size_px: u32,
    color_rgba: [f32; 4],
    bounds_px: [f32; 4],
    batches: &mut Vec<UiDrawBatch>,
) {
    let Some(bmp) = rasterizer.rasterize_f32(kind, size_px, color_rgba) else {
        return;
    };
    if !ui.has_texture(bmp.tex_id) {
        ui.upload_texture_bgra(gpu, bmp.tex_id, bmp.width, bmp.height, &bmp.pixels_bgra);
    }
    let bw = bmp.width as f32;
    let bh = bmp.height as f32;
    let x = bounds_px[0] + (bounds_px[2] - bw) * 0.5;
    let y = bounds_px[1] + (bounds_px[3] - bh) * 0.5;
    let quad = UiQuad::textured([x.round(), y.round()], [bw, bh], [0.0, 0.0], [1.0, 1.0], 0.0);
    batches.push(UiDrawBatch::textured(bmp.tex_id, vec![quad]));
}

fn hash_str_u64(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

fn make_sample_album_art_rgba(w: u32, h: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let fx = x as f32 / w.max(1) as f32;
            let fy = y as f32 / h.max(1) as f32;
            let r = (28.0 + 195.0 * fx * (1.0 - fy * 0.4)).clamp(0.0, 255.0) as u8;
            let g = (38.0 + 95.0 * (1.0 - fx) + 70.0 * fy).clamp(0.0, 255.0) as u8;
            let b = (110.0 + 135.0 * (1.0 - fy * 0.6)).clamp(0.0, 255.0) as u8;
            let idx = ((y * w + x) * 4) as usize;
            rgba[idx] = r;
            rgba[idx + 1] = g;
            rgba[idx + 2] = b;
            rgba[idx + 3] = 255;
        }
    }
    rgba
}

fn rgba_to_bgra(rgba: &[u8]) -> Vec<u8> {
    let mut bgra = vec![0u8; rgba.len()];
    for (src, dst) in rgba.chunks_exact(4).zip(bgra.chunks_exact_mut(4)) {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
        dst[3] = src[3];
    }
    bgra
}

fn build_sample_widgets() -> WidgetRegistry {
    let mut reg = WidgetRegistry::with_defaults();
    let sample_lrc = "\
[01:30.00]Waiting in a car
[01:38.00]Waiting for a ride in the dark
[01:41.00]The night city grows
[01:46.00]Look and see her eyes, they glow
[01:52.00]Waiting in a car
[01:58.00]Waiting for the right time";

    reg.apply_live_data(&DockLiveData {
        media: Some(DockLiveMedia {
            title: "Midnight City".to_string(),
            artist: "M83".to_string(),
            album: "Hurry Up, We're Dreaming".to_string(),
            playing: true,
            position_ms: 102_000,
            duration_ms: 235_000,
            audio_level: 0.72,
            album_art_rgba: None,
            lrc_lyrics: Some(sample_lrc.to_string()),
        }),
        weather: Some(DockLiveWeather {
            location: "Kuala Lumpur".to_string(),
            temp_c: 29.0,
            feels_like_c: 31.0,
            humidity_pct: 64,
            wind_kph: 14.0,
            condition: WeatherCondition::PartlyCloudy,
            use_fahrenheit: false,
            hourly: vec![
                HourlyForecastSlot {
                    hour_label: "19:00".to_string(),
                    temp_c: 29.0,
                    condition: WeatherCondition::PartlyCloudy,
                },
                HourlyForecastSlot {
                    hour_label: "20:00".to_string(),
                    temp_c: 28.0,
                    condition: WeatherCondition::PartlyCloudy,
                },
                HourlyForecastSlot {
                    hour_label: "21:00".to_string(),
                    temp_c: 27.0,
                    condition: WeatherCondition::Cloudy,
                },
                HourlyForecastSlot {
                    hour_label: "22:00".to_string(),
                    temp_c: 26.0,
                    condition: WeatherCondition::Rain,
                },
                HourlyForecastSlot {
                    hour_label: "23:00".to_string(),
                    temp_c: 25.0,
                    condition: WeatherCondition::Rain,
                },
                HourlyForecastSlot {
                    hour_label: "00:00".to_string(),
                    temp_c: 25.0,
                    condition: WeatherCondition::Cloudy,
                },
            ],
            daily: vec![
                DailyForecastSlot {
                    day_label: "Thu".to_string(),
                    condition: WeatherCondition::PartlyCloudy,
                    high_c: 32.0,
                    low_c: 24.0,
                    precip_pct: 20,
                },
                DailyForecastSlot {
                    day_label: "Fri".to_string(),
                    condition: WeatherCondition::Rain,
                    high_c: 30.0,
                    low_c: 23.0,
                    precip_pct: 75,
                },
                DailyForecastSlot {
                    day_label: "Sat".to_string(),
                    condition: WeatherCondition::Storm,
                    high_c: 29.0,
                    low_c: 23.0,
                    precip_pct: 85,
                },
                DailyForecastSlot {
                    day_label: "Sun".to_string(),
                    condition: WeatherCondition::Clear,
                    high_c: 33.0,
                    low_c: 24.0,
                    precip_pct: 10,
                },
                DailyForecastSlot {
                    day_label: "Mon".to_string(),
                    condition: WeatherCondition::PartlyCloudy,
                    high_c: 31.0,
                    low_c: 24.0,
                    precip_pct: 30,
                },
            ],
        }),
        shelf_paths: Some(vec![
            PathBuf::from(r"C:\Users\Vaii\Documents\Q4_Roadmap.pdf"),
            PathBuf::from(r"C:\Users\Vaii\Desktop\Neux_Release_Notes.md"),
            PathBuf::from(r"C:\Users\Vaii\Pictures\Hero_Banner.png"),
            PathBuf::from(r"C:\Users\Vaii\Music\Synth_Demo.wav"),
        ]),
        sys_stats: Some(DockLiveSysStats {
            cpu_pct: 22.4,
            ram_pct: 57.5,
            ram_used_gb: 9.2,
            ram_total_gb: 16.0,
            net_down_mbps: 1.2,
            net_up_mbps: 0.4,
            battery_percent: Some(88),
            on_ac_power: true,
        }),
        clipboard_items: Some(vec![
            "cargo test --workspace && cargo build --release".to_string(),
            "https://github.com/neuxora/neux/releases".to_string(),
            "rgba(15, 18, 26, 0.92)".to_string(),
            "Meet at 3:30 PM — Liquid Glass Design Review".to_string(),
        ]),
        prayer_schedule: Some(vec![
            ("Fajr".to_string(), "05:48 AM".to_string(), false),
            ("Dhuhr".to_string(), "01:08 PM".to_string(), false),
            ("Asr".to_string(), "04:29 PM".to_string(), true),
            ("Maghrib".to_string(), "07:09 PM".to_string(), false),
            ("Isha".to_string(), "08:23 PM".to_string(), false),
        ]),
        ..DockLiveData::default()
    });
    reg
}

#[test]
fn output_dir_resolves_env_override_or_workspace_default() {
    let custom = resolve_output_dir(Some(OsStr::new(r"D:\qa\popups")));
    assert_eq!(custom, PathBuf::from(r"D:\qa\popups"));
    let empty = resolve_output_dir(Some(OsStr::new("")));
    assert_eq!(empty, resolve_output_dir(None));
    let default = resolve_output_dir(None);
    assert!(default.is_absolute());
    assert!(default.ends_with(Path::new("target").join("visual-qa").join("popups")));
}

#[test]
#[ignore = "GPU visual QA renderer: run explicitly with --ignored --nocapture"]
fn render_all_9_popups_visual_qa() {
    let out_dir = output_dir();
    std::fs::create_dir_all(&out_dir).expect("create popup_qa output directory");
    println!("Rendering popup QA PNGs to {}", out_dir.display());

    let mut qa = QaRenderer::new();
    let theme = qa.popup_theme.clone();

    // 1. Launchpad (600x540 with 18 sample apps)
    let mut launchpad = LaunchpadState::default();
    let sample_apps = vec![
        LaunchpadApp::new("Explorer", r"C:\Windows\explorer.exe"),
        LaunchpadApp::new("Notepad", r"C:\Windows\System32\notepad.exe"),
        LaunchpadApp::new("Terminal", r"C:\Windows\System32\cmd.exe"),
        LaunchpadApp::new("PowerShell", r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"),
        LaunchpadApp::new("Paint", r"C:\Windows\System32\mspaint.exe"),
        LaunchpadApp::new("Calculator", r"C:\Windows\System32\calc.exe"),
        LaunchpadApp::new("Task Manager", r"C:\Windows\System32\Taskmgr.exe"),
        LaunchpadApp::new("Snipping Tool", r"C:\Windows\System32\SnippingTool.exe"),
        LaunchpadApp::new("Control Panel", r"C:\Windows\System32\control.exe"),
        LaunchpadApp::new("VS Code", "vscode.exe"),
        LaunchpadApp::new("Spotify", "spotify.exe"),
        LaunchpadApp::new("Discord", "discord.exe"),
        LaunchpadApp::new("Chrome", "chrome.exe"),
        LaunchpadApp::new("Figma", "figma.exe"),
        LaunchpadApp::new("Notion", "notion.exe"),
        LaunchpadApp::new("Slack", "slack.exe"),
        LaunchpadApp::new("Obsidian", "obsidian.exe"),
        LaunchpadApp::new("Blender", "blender.exe"),
    ];
    launchpad.pinned_apps = sample_apps.clone();
    launchpad.all_apps = sample_apps;
    let dl = launchpad.build_draw_list(&theme);
    qa.render_draw_list_to_png(&out_dir.join("01_launchpad.png"), &dl, None, None, None);

    // 2. Control Center (400px wide with Wi-Fi / BT / Audio outputs / Telemetry)
    let cc = ControlCenterState {
        wifi_enabled: true,
        wifi_ssid: "Neux-5G".to_string(),
        bluetooth_enabled: true,
        caffeine_enabled: false,
        dnd_enabled: false,
        brightness: 0.82,
        master_volume: 0.68,
        master_muted: false,
        app_sessions: Vec::new(),
        audio_outputs: vec![
            AudioOutputDevice {
                id: "speakers".to_string(),
                name: "Speakers (Realtek High Definition Audio)".to_string(),
                detail: Some("Realtek High Definition Audio".to_string()),
                is_default: true,
            },
            AudioOutputDevice {
                id: "headphones".to_string(),
                name: "Headphones (May)".to_string(),
                detail: Some("May · Stereo".to_string()),
                is_default: false,
            },
        ],
        telemetry: SystemTelemetry {
            battery_percent: Some(88),
            on_ac_power: true,
            cpu_percent: 22.4,
            ram_used_gb: 9.2,
            ram_total_gb: 16.0,
            net_down_mbps: 1.2,
            net_up_mbps: 0.4,
        },
        ..ControlCenterState::default()
    };
    let dl = cc.build_draw_list(&theme);
    qa.render_draw_list_to_png(&out_dir.join("02_control_center.png"), &dl, None, None, None);
    let mut cc = cc;
    cc.page = neux_dock::popups::control_center::ControlCenterPage::Wifi;
    cc.wifi_needs_location_permission = true;
    let dl = cc.build_draw_list(&theme);
    qa.render_draw_list_to_png(&out_dir.join("02b_wifi.png"), &dl, None, None, None);

    // 3. Calendar (640x430 2-column month grid + agenda + quick add)
    let today = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
    let mut cal = CalendarState::default();
    cal.display_year = 2026;
    cal.display_month = 12;
    cal.today = today;
    cal.selected_date = today;
    cal.events = vec![
        CalendarEvent {
            id: "ev-1".to_string(),
            title: "Neux Dock v1.1 Visual Polish".to_string(),
            date: today,
            start_time: "10:00".to_string(),
            end_time: "11:00".to_string(),
            location: Some("Design Studio".to_string()),
            color_rgba: [0.35, 0.78, 0.98, 1.0],
        },
        CalendarEvent {
            id: "ev-2".to_string(),
            title: "Lunch with Engineering".to_string(),
            date: today,
            start_time: "13:00".to_string(),
            end_time: "14:00".to_string(),
            location: Some("Bistro 42".to_string()),
            color_rgba: [0.40, 0.86, 0.56, 1.0],
        },
        CalendarEvent {
            id: "ev-3".to_string(),
            title: "Release Candidate Sign-off".to_string(),
            date: today,
            start_time: "16:30".to_string(),
            end_time: "17:15".to_string(),
            location: Some("Zoom".to_string()),
            color_rgba: [0.98, 0.65, 0.30, 1.0],
        },
        CalendarEvent {
            id: "ev-4".to_string(),
            title: "Team Retrospective".to_string(),
            date: NaiveDate::from_ymd_opt(2026, 12, 18).unwrap(),
            start_time: "15:00".to_string(),
            end_time: "15:45".to_string(),
            location: None,
            color_rgba: [0.68, 0.55, 0.98, 1.0],
        },
        CalendarEvent {
            id: "ev-5".to_string(),
            title: "Holiday Freeze".to_string(),
            date: NaiveDate::from_ymd_opt(2026, 12, 22).unwrap(),
            start_time: "All day".to_string(),
            end_time: String::new(),
            location: None,
            color_rgba: [0.95, 0.42, 0.52, 1.0],
        },
    ];
    let dl = cal.build_draw_list(&theme);
    qa.render_draw_list_to_png(&out_dir.join("03_calendar.png"), &dl, None, None, None);

    // 4-11. Widget Bento Popups + Detached Floating Media via WidgetRegistry
    let widgets = build_sample_widgets();

    // 4. System Monitor (440px wide)
    let sys_model = widgets.build_popup("sys_pulse").expect("sys_pulse popup");
    let sys_layout = build_widget_bento_layout(&sys_model, &theme, None);
    qa.render_draw_list_to_png(
        &out_dir.join("04_sys_pulse.png"),
        &sys_layout.draw_list,
        sys_layout.hero_icon,
        None,
        None,
    );

    // 5. Weather (420px wide)
    let weather_model = widgets.build_popup("weather").expect("weather popup");
    let weather_layout = build_widget_bento_layout(&weather_model, &theme, None);
    let weather_hero = weather_layout
        .hero_icon
        .map(|(r, _)| (r, IosIconKind::WeatherPartly));
    qa.render_draw_list_to_png(
        &out_dir.join("05_weather.png"),
        &weather_layout.draw_list,
        weather_hero,
        None,
        None,
    );

    // 6. Media (460px horizontal Lucent player with album art + ambient wash + synced lyrics)
    let media_model = widgets.build_popup("media").expect("media popup");
    let media_layout = build_widget_bento_layout(&media_model, &theme, None);
    let art_rgba = make_sample_album_art_rgba(128, 128);
    let art_bgra = rgba_to_bgra(&art_rgba);
    let media_ambient = extract_ambient_palette(&art_rgba, 128, 128);
    let album_art = media_layout
        .use_media_album_art_rect
        .map(|r| (r, 128u32, 128u32, art_bgra.as_slice()));
    qa.render_draw_list_to_png(
        &out_dir.join("06_media.png"),
        &media_layout.draw_list,
        media_layout.hero_icon,
        album_art,
        Some(media_ambient),
    );

    // A long lyric wraps instead of being cut off.
    let mut long = media_model.clone();
    long.sections[1].items[2].title =
        "But I still remember every single word you whispered to me when we were young".into();
    long.title = "Can't Stop the Feeling! (Original Song)".into();
    long.subtitle = Some("Justin Timberlake, Anna Kendrick — TROLLS (Original Motion Picture Soundtrack)".into());
    let long_layout = build_detached_media_layout(&long, &theme, None);
    long.sections.truncate(1);
    let no_lyrics = build_detached_media_layout(&long, &theme, None);
    qa.render_draw_list_to_png(&out_dir.join("06c_media_no_lyrics.png"), &no_lyrics.draw_list, None, None, Some(media_ambient));
    qa.render_draw_list_to_png(&out_dir.join("06b_media_long.png"), &long_layout.draw_list, None, None, Some(media_ambient));

    // 7. Prayer Times (380px wide)
    let prayer_model = widgets.build_popup("prayer").expect("prayer popup");
    let prayer_layout = build_widget_bento_layout(&prayer_model, &theme, None);
    qa.render_draw_list_to_png(
        &out_dir.join("07_prayer.png"),
        &prayer_layout.draw_list,
        prayer_layout.hero_icon,
        None,
        None,
    );

    // 8. File Shelf (380px wide)
    let shelf_model = widgets.build_popup("shelf").expect("shelf popup");
    let shelf_layout = build_widget_bento_layout(&shelf_model, &theme, None);
    qa.render_draw_list_to_png(
        &out_dir.join("08_shelf.png"),
        &shelf_layout.draw_list,
        shelf_layout.hero_icon,
        None,
        None,
    );

    // 9. Workspaces (380px wide)
    let ws_model = widgets.build_popup("workspace").expect("workspace popup");
    let ws_layout = build_widget_bento_layout(&ws_model, &theme, None);
    qa.render_draw_list_to_png(
        &out_dir.join("09_workspaces.png"),
        &ws_layout.draw_list,
        ws_layout.hero_icon,
        None,
        None,
    );

    // 10. Clipboard (380px wide)
    let clip_model = widgets.build_popup("clipboard").expect("clipboard popup");
    let clip_layout = build_widget_bento_layout(&clip_model, &theme, None);
    qa.render_draw_list_to_png(
        &out_dir.join("10_clipboard.png"),
        &clip_layout.draw_list,
        clip_layout.hero_icon,
        None,
        None,
    );

    // 11. Floating Detached Media + Synced Lyrics Player (460px horizontal Lucent player)
    let detached_layout = build_detached_media_layout(&media_model, &theme, None);
    let detached_art = detached_layout
        .use_media_album_art_rect
        .map(|r| (r, 128u32, 128u32, art_bgra.as_slice()));
    qa.render_draw_list_to_png(
        &out_dir.join("11_detached_media.png"),
        &detached_layout.draw_list,
        detached_layout.hero_icon,
        detached_art,
        Some(media_ambient),
    );

    // 12. macOS Sequoia Spotlight Search (620px wide, centered below Dynamic Island)
    let mut spotlight = SpotlightState::default();
    spotlight.indexed_apps = vec![
        SpotlightItem::app("Visual Studio Code", r"C:\Windows\System32\notepad.exe"),
        SpotlightItem::app("Google Chrome", r"C:\Windows\explorer.exe"),
        SpotlightItem::app("Windows Terminal", r"C:\Windows\System32\cmd.exe"),
        SpotlightItem::app("Calculator", r"C:\Windows\System32\calc.exe"),
    ];
    spotlight.set_query("c");
    let spot_dl = spotlight.build_draw_list(&theme);
    qa.render_draw_list_to_png(&out_dir.join("12_spotlight.png"), &spot_dl, None, None, None);
    let mut dev_model = sys_model.clone();
    dev_model.widget_id = "dev".into();
    dev_model.sections[0].items[0].subtitle = Some("3 modified · ↑2 ↓1".into());
    dev_model.sections[0].items[1].subtitle = Some("At 09:00 → Open Mail".into());
    let dev_layout = build_widget_bento_layout(&dev_model, &theme, None);
    qa.render_draw_list_to_png(&out_dir.join("12b_arrows.png"), &dev_layout.draw_list, None, None, None);

    // 13. Gaming Hub 4-column visual icon grid (380px wide)
    let games_model = widgets.build_popup("games").expect("games popup");
    let games_layout = build_widget_bento_layout(&games_model, &theme, None);
    qa.render_draw_list_to_png(
        &out_dir.join("13_games.png"),
        &games_layout.draw_list,
        games_layout.hero_icon,
        None,
        None,
    );

    // 14. Photo / GIF Widget (340px wide)
    let photo_model = widgets.build_popup("photo_gif").expect("photo_gif popup");
    let photo_layout = build_widget_bento_layout(&photo_model, &theme, None);
    qa.render_draw_list_to_png(
        &out_dir.join("14_photo_gif.png"),
        &photo_layout.draw_list,
        photo_layout.hero_icon,
        None,
        None,
    );

    // 15. System Tray Apps Widget (360px wide)
    let tray_model = widgets.build_popup("tray_apps").expect("tray_apps popup");
    let tray_layout = build_widget_bento_layout(&tray_model, &theme, None);
    qa.render_draw_list_to_png(
        &out_dir.join("15_tray_apps.png"),
        &tray_layout.draw_list,
        tray_layout.hero_icon,
        None,
        None,
    );

    // 16. Lucent Right-Click Context Menu (App target)
    let mut ctx_menu = ContextMenuState::default();
    ctx_menu.open_for_target(ContextMenuTarget::App {
        app_id: "chrome".to_string(),
        exe_path: r"C:\Program Files\Google\Chrome\Application\chrome.exe".to_string(),
        pinned: true,
        running: true,
        hwnd: Some(12345),
        pid: Some(4242),
    });
    let ctx_dl = ctx_menu.build_draw_list(&theme);
    qa.render_draw_list_to_png(&out_dir.join("16_context_menu.png"), &ctx_dl, None, None, None);

    // 17. Notifications
    let mut notes = NotificationsState::default();
    for (id, app, title, body) in [
        ("1", "Mail", "Tim Desain", "Rapat dipindah ke jam empat sore, ruangannya tetap sama seperti minggu lalu"),
        ("2", "Mail", "Tagihan Desember", "Pembayaran berhasil"),
        ("3", "Discord", "Rani", "Sudah sampai?"),
    ] {
        notes.push(NotificationItem {
            id: id.into(),
            app_name: app.into(),
            title: title.into(),
            body: body.into(),
            timestamp_label: "5m".into(),
            unread: id == "3",
        });
    }
    let notes_dl = notes.build_draw_list(&theme);
    qa.render_draw_list_to_png(&out_dir.join("17_notifications.png"), &notes_dl, None, None, None);

    for name in [
        "01_launchpad.png",
        "02_control_center.png",
        "03_calendar.png",
        "04_sys_pulse.png",
        "05_weather.png",
        "06_media.png",
        "07_prayer.png",
        "08_shelf.png",
        "09_workspaces.png",
        "10_clipboard.png",
        "11_detached_media.png",
        "12_spotlight.png",
        "13_games.png",
        "14_photo_gif.png",
        "15_tray_apps.png",
        "16_context_menu.png",
        "17_notifications.png",
    ] {
        let p = out_dir.join(name);
        let meta = std::fs::metadata(&p)
            .unwrap_or_else(|e| panic!("expected rendered PNG {}: {e}", p.display()));
        assert!(meta.len() > 1024, "PNG {} looks empty ({} bytes)", name, meta.len());
    }
}
