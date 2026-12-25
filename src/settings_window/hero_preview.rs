//! Sticky Live Hero Preview Cards for every Settings tab (macOS Sequoia / iOS 26 style).
//!
//! Each section gets a unique vibrant mesh-gradient wallpaper, live reactive preview bound to
//! `SettingsState`, a bottom-left frosted status pill, and a bottom-right clickable mode switcher.

use std::mem::ManuallyDrop;

use serde_json::Value;
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_GRADIENT_STOP, D2D_POINT_2F};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap, ID2D1Geometry, ID2D1RenderTarget, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_INTERPOLATION_MODE_LINEAR,
    D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
};

use super::controls::{preview_shell, seg_index_at, Painter, Rect};
use super::sections::{self, PreviewMode, Section, DOCK_THEMES, PREVIEW_MODES};
use crate::render::icons::Icon;
use crate::render::tokens::settings_d4 as D4;
use crate::render::tokens::{GlassStyle, Rgba};

pub const GENERAL_MODES: [&str; 3] = ["Normal", "Work", "Gaming"];
pub const DOCK_MODES: [&str; 4] = ["Bar", "Hover", "Control", "Start"];
pub const MENU_BAR_MODES: [&str; 3] = ["Bar", "Menu", "Control"];
pub const MEDIA_MODES: [&str; 3] = ["Expanded", "Compact", "Lyrics"];
pub const PRODUCTIVITY_MODES: [&str; 5] = ["Shortcuts", "Pomodoro", "To-Do", "Water", "Shelf"];
pub const WIDGETS_MODES: [&str; 3] = ["Widgets", "Prayer", "Ask Neux"];
pub const ABOUT_MODES: [&str; 1] = ["Check Updates"];

/// Interactive bottom-right switcher labels for each Settings section.
pub fn switcher_labels(section: Section) -> &'static [&'static str] {
    match section {
        Section::General => &GENERAL_MODES,
        Section::Dock => &DOCK_MODES,
        Section::MenuBar => &MENU_BAR_MODES,
        Section::Notch => &["Idle", "Mascot", "Music", "HUD", "Popup", "Activity"],
        Section::Media => &MEDIA_MODES,
        Section::Productivity => &PRODUCTIVITY_MODES,
        Section::Widgets => &WIDGETS_MODES,
        Section::About => &ABOUT_MODES,
    }
}

/// Switcher pill bounding rect anchored at the bottom-right of the sticky hero card.
pub fn switcher_rect(area: Rect, section: Section) -> Rect {
    let labels = switcher_labels(section);
    let desired_w = match section {
        Section::About => 116.0,
        Section::General | Section::MenuBar | Section::Media | Section::Widgets => 214.0,
        Section::Dock => 242.0,
        Section::Notch => sections::PREVIEW_SWITCHER_W,
        Section::Productivity => 296.0,
    };
    let w = desired_w.min((area.w - 24.0).max(100.0)).max(labels.len() as f32 * 40.0);
    Rect::new(
        area.right() - 12.0 - w,
        area.bottom() - 10.0 - sections::PREVIEW_SWITCHER_H,
        w,
        sections::PREVIEW_SWITCHER_H,
    )
}

/// Pure hit-test for the interactive bottom-right switcher inside the sticky hero card.
pub fn hit_test_switcher(section: Section, lx: f32, ly: f32) -> Option<usize> {
    let area = sections::hero_rect();
    if !area.contains(lx, ly) {
        return None;
    }
    let sw = switcher_rect(area, section);
    seg_index_at(sw, switcher_labels(section).len(), lx, ly)
}

/// Parse `#RRGGBB` into an opaque `Rgba`, returning `None` on invalid input.
pub fn parse_hex_rgb(s: &str) -> Option<Rgba> {
    let hex = s.trim().strip_prefix('#')?;
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let v = u32::from_str_radix(hex, 16).ok()?;
    Some(Rgba::hex(v, 1.0))
}

/// Live data snapshot passed from `Win` into `draw_hero_card`.
pub struct HeroCtx<'a> {
    pub json: &'a Value,
    pub mode_idx: usize,
    pub mode_pos: f32,
    pub hover_seg: Option<usize>,
    pub notch_t: f32,
    pub notch_w: f32,
    pub notch_h: f32,
    pub monitors_count: usize,
    pub win_light: Option<bool>,
    pub logo: Option<&'a ID2D1Bitmap>,
    pub update_status_label: &'a str,
    pub anim_secs: f32,
}

fn str_at<'a>(json: &'a Value, path: &str, default: &'a str) -> &'a str {
    sections::json_at(json, path)
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(default)
}

fn bool_at(json: &Value, path: &str, default: bool) -> bool {
    sections::json_at(json, path)
        .and_then(|v| v.as_bool())
        .unwrap_or(default)
}

fn f32_at(json: &Value, path: &str, default: f32) -> f32 {
    sections::json_at(json, path)
        .and_then(|v| v.as_f64())
        .map(|v| v as f32)
        .unwrap_or(default)
}

/// Paint the sticky 118 px Live Hero Preview card for `section`.
pub fn draw_hero_card(p: &Painter, area: Rect, section: Section, ctx: &HeroCtx<'_>) {
    let rr = D2D1_ROUNDED_RECT {
        rect: area.to_d2d(),
        radiusX: sections::CARD_RADIUS,
        radiusY: sections::CARD_RADIUS,
    };

    let mut clipped = false;
    unsafe {
        if let Ok(clip_geom) = p.factory.CreateRoundedRectangleGeometry(&rr) {
            let geom: ID2D1Geometry = clip_geom.into();
            let params = D2D1_LAYER_PARAMETERS1 {
                contentBounds: area.to_d2d(),
                geometricMask: ManuallyDrop::new(Some(geom)),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            p.ctx.PushLayer(&params, None);
            let _ = ManuallyDrop::into_inner(params.geometricMask);
            let _ = ManuallyDrop::into_inner(params.opacityBrush);
            clipped = true;
        }
    }

    draw_mesh_wallpaper(p, area, section);

    let caption = match section {
        Section::General => draw_general_hero(p, area, ctx),
        Section::Dock => draw_dock_hero(p, area, ctx),
        Section::MenuBar => draw_menu_bar_hero(p, area, ctx),
        Section::Notch => draw_notch_hero(p, area, ctx),
        Section::Media => draw_media_hero(p, area, ctx),
        Section::Productivity => draw_productivity_hero(p, area, ctx),
        Section::Widgets => draw_widgets_hero(p, area, ctx),
        Section::About => draw_about_hero(p, area, ctx),
    };

    let sw_rect = switcher_rect(area, section);
    let pill_w = (sw_rect.x - area.x - 20.0).clamp(112.0, 230.0);
    let pill_badge = Rect::new(area.x + 12.0, sw_rect.y, pill_w, sw_rect.h);
    p.text(
        &caption,
        Rect::new(pill_badge.x + 4.0, pill_badge.y, pill_badge.w - 18.0, pill_badge.h),
        &p.f.small,
        Rgba::hex(0xFFFFFF, 0.94),
    );

    let labels = switcher_labels(section);
    if section == Section::About {
        let hov = ctx.hover_seg == Some(0);
        let bg = if hov {
            Rgba::hex(0xFFFFFF, 0.28)
        } else {
            Rgba::hex(0x000000, 0.44)
        };
        p.fill_rr(sw_rect, sw_rect.h * 0.5, bg);
        p.text(labels[0], sw_rect, &p.f.small_center, Rgba::hex(0xFFFFFF, 0.98));
    } else {
        p.preview_mode_switcher(
            sw_rect,
            labels,
            ctx.mode_idx.min(labels.len().saturating_sub(1)),
            ctx.mode_pos,
            ctx.hover_seg,
        );
    }

    if clipped {
        unsafe { p.ctx.PopLayer() };
    }
}

fn draw_mesh_wallpaper(p: &Painter, area: Rect, section: Section) {
    let (c0, c1, c2, c3, orb1, orb2) = match section {
        Section::General => (0x0F172A, 0x1D4ED8, 0x0284C7, 0x0D9488, 0x38BDF8, 0x818CF8),
        Section::Dock => (0x0B253A, 0x0F766E, 0x2563EB, 0x4F46E5, 0x2DD4BF, 0x60A5FA),
        Section::MenuBar => (0x172554, 0x4338CA, 0x7C3AED, 0xDB2777, 0x818CF8, 0xF472B6),
        Section::Notch => (0x1E1B4B, 0x6D28D9, 0xDB2777, 0xF97316, 0x22D3EE, 0x38BDF8),
        Section::Media => (0x2A0F2E, 0x9D174D, 0x7E22CE, 0xEC4899, 0xFB7185, 0xC084FC),
        Section::Productivity => (0x062C27, 0x047857, 0x0891B2, 0x0284C7, 0x34D399, 0x22D3EE),
        Section::Widgets => (0x311847, 0x7C2D12, 0xB45309, 0x6D28D9, 0xFBBF24, 0xA78BFA),
        Section::About => (0x0F172A, 0x1E293B, 0x312E81, 0x1D4ED8, 0x60A5FA, 0x818CF8),
    };
    unsafe {
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: Rgba::hex(c0, 1.0).to_d2d() },
            D2D1_GRADIENT_STOP { position: 0.38, color: Rgba::hex(c1, 1.0).to_d2d() },
            D2D1_GRADIENT_STOP { position: 0.72, color: Rgba::hex(c2, 1.0).to_d2d() },
            D2D1_GRADIENT_STOP { position: 1.0, color: Rgba::hex(c3, 1.0).to_d2d() },
        ];
        if let Ok(coll) = ID2D1RenderTarget::CreateGradientStopCollection(
            p.ctx,
            &stops,
            D2D1_GAMMA_2_2,
            D2D1_EXTEND_MODE_CLAMP,
        ) {
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: area.x, y: area.y },
                endPoint: D2D_POINT_2F { x: area.right(), y: area.bottom() },
            };
            if let Ok(grad) = p.ctx.CreateLinearGradientBrush(&props, None, &coll) {
                p.ctx.FillRectangle(&area.to_d2d(), &grad);
            }
        } else {
            p.fill_rr(area, sections::CARD_RADIUS, D4::PREVIEW_BACKDROP);
        }

        let draw_orb = |cx: f32, cy: f32, rx: f32, ry: f32, col: u32, alpha: f32| {
            let os = [
                D2D1_GRADIENT_STOP { position: 0.0, color: Rgba::hex(col, alpha).to_d2d() },
                D2D1_GRADIENT_STOP { position: 1.0, color: Rgba::hex(col, 0.0).to_d2d() },
            ];
            if let Ok(coll) = ID2D1RenderTarget::CreateGradientStopCollection(
                p.ctx,
                &os,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            ) {
                let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: D2D_POINT_2F { x: cx, y: cy },
                    gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                    radiusX: rx,
                    radiusY: ry,
                };
                if let Ok(rad) = p.ctx.CreateRadialGradientBrush(&props, None, &coll) {
                    p.ctx.FillRectangle(&area.to_d2d(), &rad);
                }
            }
        };
        draw_orb(area.x + area.w * 0.22, area.y + area.h * 0.24, area.w * 0.36, area.h * 0.85, orb1, 0.62);
        draw_orb(area.x + area.w * 0.78, area.y + area.h * 0.74, area.w * 0.34, area.h * 0.80, orb2, 0.50);
    }
}

fn draw_general_hero(p: &Painter, area: Rect, ctx: &HeroCtx<'_>) -> String {
    let name = str_at(ctx.json, "/general/profileName", "Neux User");
    let profile = str_at(ctx.json, "/general/scenarioProfile", "normal");
    let follow = bool_at(ctx.json, "/general/followWindowsTheme", false);
    let win_theme = match (follow, ctx.win_light) {
        (true, Some(true)) => "Windows Light",
        (true, Some(false)) => "Windows Dark",
        (true, None) => "Follow Windows",
        (false, _) => "Manual Theme",
    };

    // Frosted profile card floating in the upper-left.
    let card = Rect::new(area.x + 14.0, area.y + 14.0, area.w - 28.0, 58.0);
    p.fill_rr(card, 13.0, Rgba::hex(0x0B1020, 0.42));

    // Avatar badge (logo or crisp initial circle).
    let av = Rect::new(card.x + 10.0, card.y + 9.0, 40.0, 40.0);
    if let Some(bmp) = ctx.logo {
        unsafe {
            p.ctx.DrawBitmap(
                bmp,
                Some(&av.to_d2d()),
                1.0,
                D2D1_INTERPOLATION_MODE_LINEAR,
                None,
                None,
            );
        }
    } else {
        p.fill_circle(av.x + 20.0, av.y + 20.0, 20.0, Rgba::hex(0x0A84FF, 0.90));
        let initial = name.chars().next().unwrap_or('N').to_ascii_uppercase().to_string();
        p.text(&initial, av, &p.f.label_bold, Rgba::hex(0xFFFFFF, 1.0));
    }

    p.text(
        name,
        Rect::new(av.right() + 12.0, card.y + 10.0, card.w - 190.0, 20.0),
        &p.f.label_bold,
        Rgba::hex(0xFFFFFF, 0.98),
    );
    let sub = format!(
        "{} {} \u{00B7} {}",
        ctx.monitors_count.max(1),
        if ctx.monitors_count == 1 { "Display" } else { "Displays" },
        win_theme
    );
    p.text(
        &sub,
        Rect::new(av.right() + 12.0, card.y + 30.0, card.w - 190.0, 18.0),
        &p.f.small,
        Rgba::hex(0xFFFFFF, 0.72),
    );

    // Right status pill showing active scenario behavior.
    let (badge_txt, badge_col) = match profile {
        "work" => ("Work \u{00B7} Awake", Rgba::hex(0x30D158, 0.88)),
        "gaming" => ("Gaming \u{00B7} DND", Rgba::hex(0xFF9F0A, 0.92)),
        _ => ("Normal", Rgba::hex(0x0A84FF, 0.88)),
    };
    let st = Rect::new(card.right() - 114.0, card.y + 17.0, 102.0, 24.0);
    p.fill_rr(st, 12.0, badge_col.with_alpha(0.45));
    p.text(badge_txt, st, &p.f.small_center, Rgba::hex(0xFFFFFF, 0.96));

    format!("Profile \u{00B7} {}", match profile { "work" => "Work", "gaming" => "Gaming", _ => "Normal" })
}

fn draw_dock_hero(p: &Painter, area: Rect, ctx: &HeroCtx<'_>) -> String {
    let theme_id = str_at(ctx.json, "/dock/glass/theme", "tahoe_clear");
    let swatch = DOCK_THEMES
        .iter()
        .find(|t| t.id == theme_id)
        .unwrap_or(&DOCK_THEMES[0]);
    let opacity = f32_at(ctx.json, "/dock/glass/opacity", 0.86).clamp(0.2, 1.0);
    let frost = f32_at(ctx.json, "/dock/glass/frost", 0.65).clamp(0.0, 1.0);
    let bar_size = f32_at(ctx.json, "/dock/bar_size", 52.0).clamp(36.0, 80.0);
    let edge_label = match str_at(ctx.json, "/dock/edge", "bottom") {
        "top" => "Top",
        "left" => "Left",
        "right" => "Right",
        _ => "Bottom",
    };
    let accent = parse_hex_rgb(str_at(ctx.json, "/dock/glass/accent_hex", ""))
        .unwrap_or_else(|| Rgba::hex(swatch.accent_hex, 1.0));

    let popup_open = ctx.mode_idx == 2 || ctx.mode_idx == 3;
    let bar_h = if popup_open {
        26.0
    } else {
        (26.0 + (bar_size - 36.0) * 0.22).clamp(26.0, 35.0)
    };
    let bar_w = (area.w * 0.78).clamp(278.0, 372.0);
    let bar_x = area.x + (area.w - bar_w) * 0.5;
    let bar_y = if popup_open {
        area.y + 56.0
    } else if ctx.mode_idx == 1 {
        area.y + 44.0
    } else {
        area.y + 38.0
    };
    let bar = Rect::new(bar_x, bar_y, bar_w, bar_h);
    let rad = bar.h * 0.44;
    let popup_bg = Rgba::hex(swatch.bg_hex, (opacity * 0.94).clamp(0.58, 0.96));

    // Miniature Control Center (2) or Launchpad Start (3) popup above the Dock bar.
    if ctx.mode_idx == 2 {
        let cc = Rect::new(bar.right() - 160.0, area.y + 6.0, 154.0, 46.0);
        p.fill_rr(Rect::new(cc.x, cc.y + 2.0, cc.w, cc.h), 11.0, Rgba::hex(0x000000, 0.28));
        p.fill_rr(cc, 11.0, popup_bg);
        p.fill_rr(cc, 11.0, Rgba::hex(0xFFFFFF, frost * 0.10));

        // Left 2x2 connectivity circles (Wi-Fi, Bluetooth, Focus, Caffeine).
        let tiles = [
            (0.0, 0.0, 0x0A84FF, Icon::Wifi),
            (1.0, 0.0, 0x5E5CE6, Icon::Bluetooth),
            (0.0, 1.0, 0xBF5AF2, Icon::Moon),
            (1.0, 1.0, 0xFF9F0A, Icon::Sun),
        ];
        for (gx, gy, col, ic) in tiles {
            let cx = cc.x + 17.0 + gx * 22.0;
            let cy = cc.y + 13.0 + gy * 20.0;
            p.fill_circle(cx, cy, 8.0, Rgba::hex(col, 0.92));
            p.icon(ic, (cx, cy), 8.5, Rgba::hex(0xFFFFFF, 1.0), 1.0);
        }

        // Right 2 capsule sliders (Display Brightness + Sound Volume).
        let sx = cc.x + 56.0;
        let sw = cc.right() - sx - 8.0;
        for (row, (ic, frac)) in [(Icon::Brightness, 0.78f32), (Icon::Volume, 0.62f32)].iter().enumerate() {
            let sy = cc.y + 8.0 + row as f32 * 19.0;
            let sr = Rect::new(sx, sy, sw, 12.0);
            p.fill_rr(sr, 6.0, Rgba::hex(0x000000, 0.30));
            p.fill_rr(Rect::new(sr.x, sr.y, (sr.w * *frac).max(12.0), sr.h), 6.0, Rgba::hex(0xFFFFFF, 0.92));
            p.icon(
                *ic,
                (sr.x + 6.5, sr.y + 6.0),
                7.5,
                Rgba::hex(0x1C1C1E, 0.92),
                1.0,
            );
        }
    } else if ctx.mode_idx == 3 {
        let lp = Rect::new(bar.x + 4.0, area.y + 6.0, 198.0, 47.0);
        p.fill_rr(Rect::new(lp.x, lp.y + 2.0, lp.w, lp.h), 11.0, Rgba::hex(0x000000, 0.28));
        p.fill_rr(lp, 11.0, popup_bg);
        p.fill_rr(lp, 11.0, Rgba::hex(0xFFFFFF, frost * 0.10));

        // Tiny dark search pill at top.
        let sp = Rect::new(lp.x + 28.0, lp.y + 4.0, lp.w - 56.0, 10.0);
        p.fill_rr(sp, 5.0, Rgba::hex(0x000000, 0.36));
        p.icon(Icon::Search, (sp.x + 6.5, sp.y + 5.0), 6.2, Rgba::hex(0xFFFFFF, 0.78), 1.0);
        p.fill_rr(Rect::new(sp.x + 13.0, sp.y + 4.0, 44.0, 2.0), 1.0, Rgba::hex(0xFFFFFF, 0.32));

        // 2x5 miniature app icon grid with crisp glyphs.
        let apps: [(u32, Icon); 10] = [
            (0xFF375F, Icon::MusicNote),
            (0x0A84FF, Icon::Folder),
            (0x30D158, Icon::Globe),
            (0xFF9F0A, Icon::Camera),
            (0xBF5AF2, Icon::Sparkle),
            (0x64D2FF, Icon::Cloud),
            (0x5E5CE6, Icon::Calendar),
            (0xFFD60A, Icon::Document),
            (0xFF453A, Icon::Timer),
            (0x8E8E93, Icon::Settings),
        ];
        for (idx, (col, ic)) in apps.iter().enumerate() {
            let col_i = (idx % 5) as f32;
            let row_i = (idx / 5) as f32;
            let ix = lp.x + 22.0 + col_i * 33.0;
            let iy = lp.y + 16.5 + row_i * 11.5;
            let ar = Rect::new(ix, iy, 10.0, 10.0);
            p.fill_rr(ar, 3.0, Rgba::hex(*col, 0.94));
            p.icon(*ic, (ar.x + 5.0, ar.y + 5.0), 6.2, Rgba::hex(0xFFFFFF, 1.0), 1.0);
        }

        // Tiny footer bar with avatar dot left + power dots right.
        let fy = lp.bottom() - 5.5;
        p.fill_circle(lp.x + 11.0, fy, 2.4, accent);
        p.fill_rr(Rect::new(lp.x + 17.0, fy - 1.0, 24.0, 2.0), 1.0, Rgba::hex(0xFFFFFF, 0.35));
        p.fill_circle(lp.right() - 24.0, fy, 1.8, Rgba::hex(0xFF9F0A, 0.90));
        p.fill_circle(lp.right() - 17.0, fy, 1.8, Rgba::hex(0x0A84FF, 0.90));
        p.fill_circle(lp.right() - 10.0, fy, 1.8, Rgba::hex(0xFF453A, 0.92));
    }

    // Mini Liquid Glass Dock shell.
    p.fill_rr(Rect::new(bar.x, bar.y + 3.0, bar.w, bar.h), rad, Rgba::hex(0x000000, 0.32));
    p.fill_rr(bar, rad, Rgba::hex(swatch.bg_hex, opacity));
    p.fill_rr(bar, rad, Rgba::hex(0xFFFFFF, frost * 0.15));

    // 7 crisp squircle Dock icons (Left Launchpad/Spotlight | Center Apps | Right Control) + Clock pill.
    let dock_items: [(u32, Icon, bool); 7] = [
        (0x0A84FF, Icon::Grid, false),
        (0x5E5CE6, Icon::Search, false),
        (0x30D158, Icon::Folder, true),
        (0xFF375F, Icon::MusicNote, true),
        (0xFF9F0A, Icon::Sparkle, true),
        (0x64D2FF, Icon::Globe, false),
        (0x636366, Icon::Settings, false),
    ];
    let clock_w = 40.0;
    let icons_span = bar.w - clock_w - 22.0;
    let step = icons_span / dock_items.len() as f32;
    let base_sz = (bar.h - 10.0).clamp(15.0, 21.0);
    let mut peak_pos: Option<(f32, f32)> = None;

    for (i, (col, ic, running)) in dock_items.iter().enumerate() {
        let (scale, lift) = if ctx.mode_idx == 1 {
            let d = i as f32 - 3.0;
            let w = (-d * d * 0.72).exp();
            (1.0 + 0.48 * w, 8.5 * w)
        } else {
            (1.0, 0.0)
        };
        let sz = base_sz * scale;
        let cx = bar.x + 12.0 + step * (i as f32 + 0.5);
        let cy = bar.y + bar.h * 0.5 - lift - if *running { 1.0 } else { 0.0 };
        let ir = Rect::new(cx - sz * 0.5, cy - sz * 0.5, sz, sz);
        p.fill_rr(Rect::new(ir.x, ir.y + 1.5, ir.w, ir.h), sz * 0.28, Rgba::hex(0x000000, 0.26));
        p.fill_rr(ir, sz * 0.28, Rgba::hex(*col, 0.96));
        p.icon(*ic, (cx, cy), sz * 0.54, Rgba::hex(0xFFFFFF, 1.0), 1.0);
        if *running {
            let dot_col = if swatch.light_surface {
                Rgba::hex(0x1C1C1E, 0.72)
            } else {
                Rgba::hex(0xFFFFFF, 0.90)
            };
            p.fill_circle(cx, bar.bottom() - 2.6, 1.35, dot_col);
        }
        if ctx.mode_idx == 1 && i == 3 {
            peak_pos = Some((cx, ir.y));
        }
    }

    // Floating macOS app tooltip pill above the magnified icon in Hover mode.
    if let Some((px, py)) = peak_pos {
        let tip = Rect::new(px - 26.0, (py - 18.0).max(area.y + 5.0), 52.0, 15.0);
        p.fill_rr(tip, 7.5, Rgba::hex(0x0B0C12, 0.78));
        p.text("Music", tip, &p.f.small_center, Rgba::hex(0xFFFFFF, 0.96));
    }

    // Compact 9:41 clock pill on the right end of the mini Dock.
    let clk = Rect::new(bar.right() - clock_w - 6.0, bar.y + (bar.h - 15.0) * 0.5, clock_w, 15.0);
    let clk_bg = if swatch.light_surface {
        Rgba::hex(0x000000, 0.08)
    } else {
        Rgba::hex(0xFFFFFF, 0.12)
    };
    let clk_fg = if swatch.light_surface {
        Rgba::hex(0x1C1C1E, 0.92)
    } else {
        Rgba::hex(0xFFFFFF, 0.94)
    };
    p.fill_rr(clk, 7.5, clk_bg);
    p.text("9:41", clk, &p.f.small_center, clk_fg);

    format!("{} \u{00B7} {} \u{00B7} {}px", swatch.label, edge_label, bar_size.round() as i32)
}

/// The menu bar along the top of the card, with the Notch in it. The popups wear the Dock's theme,
/// as the real ones do.
fn draw_menu_bar_hero(p: &Painter, area: Rect, ctx: &HeroCtx<'_>) -> String {
    use neux_dock::themes;
    let swatch = |path: &str| {
        let id = sections::active_theme(ctx.json, path);
        DOCK_THEMES.iter().find(|t| t.id == id).unwrap_or(&DOCK_THEMES[0])
    };
    let fill = |s: &sections::DockThemeSwatch| {
        let preset = themes::preset_from_id(s.id).unwrap_or_default();
        if preset.is_lens() {
            Rgba::hex(0xFFFFFF, 0.16)
        } else {
            Rgba::hex(s.bg_hex, if themes::popup_uses_backdrop(preset) { 0.66 } else { 0.95 })
        }
    };
    let ink = |s: &sections::DockThemeSwatch| {
        Rgba::hex(if s.light_surface { 0x1C1C1E } else { 0xFFFFFF }, 0.95)
    };
    let shown = |key: &str| bool_at(ctx.json, key, true);

    let theme = swatch(sections::MENU_BAR_THEME);
    let bar = Rect::new(area.x, area.y, area.w, 26.0);
    let cy = bar.y + bar.h * 0.5;
    let fg = ink(theme);
    p.fill_rr(bar, 0.0, fill(theme));

    // Lit capsule behind the item whose popup is open.
    let lit = |x: f32, w: f32| p.fill_rr(Rect::new(x, bar.y + 3.0, w, bar.h - 6.0), 5.0, fg.with_alpha(0.18));

    let files = Rect::new(bar.x + 32.0, bar.y, 34.0, bar.h);
    if ctx.mode_idx == 1 {
        lit(files.x - 6.0, files.w + 10.0);
    }
    p.icon(Icon::Folder, (bar.x + 18.0, cy), 12.0, fg, 1.0);
    p.text("Files", files, &p.f.small, fg);
    p.text("Window", Rect::new(files.right() + 10.0, bar.y, 54.0, bar.h), &p.f.small, fg);

    if shown("/general/islandEnabled") {
        let cx = area.x + area.w * 0.5;
        p.squircle(
            (cx - 46.0, bar.y, cx + 46.0, bar.bottom() - 3.0),
            [0.0, 0.0, 9.0, 9.0],
            0.0,
            Rgba::hex(0x000000, 1.0),
        );
    }

    // From right to left: the clock and Control Center always show.
    let clock = if bool_at(ctx.json, "/dock/widgets/clock_24h", false) { "09:41" } else { "9:41 AM" };
    let clock_w = 50.0;
    p.text(clock, Rect::new(bar.right() - 12.0 - clock_w, bar.y, clock_w, bar.h), &p.f.small_right, fg);
    let mut x = bar.right() - 12.0 - clock_w - 14.0;
    let control_x = x;
    if ctx.mode_idx == 2 {
        lit(x - 10.0, 20.0);
    }
    for dy in [-2.8f32, 2.8] {
        p.stroke_rr(Rect::new(x - 5.5, cy + dy - 2.2, 11.0, 4.4), 2.2, fg, 1.0);
        p.fill_circle(x + dy.signum() * 3.3, cy + dy, 1.4, fg);
    }
    for (key, icon) in [
        ("/dock/menu_bar/show_spotlight", Icon::Search),
        ("/dock/menu_bar/show_wifi", Icon::Wifi),
        ("/dock/menu_bar/show_battery", Icon::battery(80, false)),
        ("/dock/menu_bar/show_tray", Icon::ChevronUp),
    ] {
        if shown(key) {
            x -= 22.0;
            p.icon(icon, (x, cy), 12.0, fg, 1.0);
        }
    }

    let dock = swatch(sections::DOCK_THEME);
    let popup = |r: Rect| {
        p.fill_rr(Rect::new(r.x, r.y + 2.0, r.w, r.h), 9.0, Rgba::hex(0x000000, 0.28));
        p.fill_rr(r, 9.0, fill(dock));
    };
    let popup_fg = ink(dock);
    match ctx.mode_idx {
        1 => {
            let menu = Rect::new(files.x - 6.0, bar.bottom() + 4.0, 116.0, 50.0);
            popup(menu);
            for (i, label) in ["New Window", "Hide", "Quit"].iter().enumerate() {
                let row = Rect::new(menu.x + 10.0, menu.y + 3.0 + i as f32 * 15.0, menu.w - 20.0, 14.0);
                p.text(label, row, &p.f.small, popup_fg);
            }
        }
        2 => {
            let cc = Rect::new(control_x - 76.0, bar.bottom() + 4.0, 130.0, 50.0);
            popup(cc);
            for (i, (color, icon)) in
                [(0x0A84FF, Icon::Wifi), (0x5E5CE6, Icon::Bluetooth), (0xBF5AF2, Icon::Moon)].iter().enumerate()
            {
                let c = (cc.x + 24.0 + i as f32 * 41.0, cc.y + 16.0);
                p.fill_circle(c.0, c.1, 9.0, Rgba::hex(*color, 0.95));
                p.icon(*icon, c, 9.5, Rgba::hex(0xFFFFFF, 1.0), 1.0);
            }
            let track = Rect::new(cc.x + 12.0, cc.y + 33.0, cc.w - 24.0, 8.0);
            p.fill_rr(track, 4.0, popup_fg.with_alpha(0.22));
            p.fill_rr(Rect::new(track.x, track.y, track.w * 0.64, track.h), 4.0, popup_fg);
        }
        _ => {}
    }

    let state = if !bool_at(ctx.json, "/dock/menu_bar/enabled", false) {
        " \u{00B7} Off"
    } else if bool_at(ctx.json, sections::MENU_BAR_FOLLOWS_DOCK, true) {
        " \u{00B7} Dock theme"
    } else {
        ""
    };
    format!("{}{state}", theme.label)
}

fn draw_notch_hero(p: &Painter, area: Rect, ctx: &HeroCtx<'_>) -> String {
    let glass = bool_at(ctx.json, "/appearance/glass", true);
    let glass_style = GlassStyle::parse(str_at(ctx.json, "/appearance/glassStyle", "regular"));
    let tint_u8 = f32_at(ctx.json, "/appearance/glassTint", 85.0).round().clamp(0.0, 100.0) as u8;
    let theme_id = str_at(ctx.json, "/appearance/themeId", "obsidian");
    let radius_scale = f32_at(ctx.json, "/appearance/cornerRadiusScale", 1.0).clamp(0.5, 2.0);
    let custom_accent = parse_hex_rgb(str_at(ctx.json, "/appearance/accentColor", ""))
        .unwrap_or_else(|| Rgba::hex(0x0A84FF, 1.0));

    let cx = area.x + area.w * 0.5;
    let (rect, mut radii, ears) = preview_shell(
        ctx.notch_t,
        cx,
        area.y,
        ctx.notch_w,
        ctx.notch_h,
        12.0,
    );
    let max_r = (rect.3 - rect.1) * 0.5;
    for r in &mut radii {
        if *r > 0.0 {
            *r = (*r * radius_scale).clamp(4.0, max_r);
        }
    }

    if ctx.notch_t > 0.1 {
        let shadow = (rect.0, rect.1 + 3.0, rect.2, rect.3 + 4.0);
        p.squircle(shadow, radii, ears, Rgba::hex(0x000000, 0.32 * ctx.notch_t));
    }

    // Like the real Notch: neutral glass takes its ink from what is behind it, and this wallpaper is
    // dark, so Frost only looks light with the glass off.
    let alpha = |solid: f32| if glass { glass_style.base_alpha(tint_u8) } else { solid };
    let white = (Rgba::hex(0xFFFFFF, 0.96), Rgba::hex(0xFFFFFF, 0.66));
    let (base_col, (fg_col, fg_dim), accent_col) = match theme_id {
        "frost" if !glass => (
            Rgba::hex(0xF2F4F8, 0.96),
            (Rgba::hex(0x111318, 0.96), Rgba::hex(0x111318, 0.62)),
            Rgba::hex(0x0A84FF, 1.0),
        ),
        "midnight" => (Rgba::hex(0x0B1530, alpha(1.0)), white, Rgba::hex(0x60A5FA, 1.0)),
        "custom" => (
            Rgba::new(
                0.04 + custom_accent.r * 0.16,
                0.04 + custom_accent.g * 0.16,
                0.06 + custom_accent.b * 0.16,
                alpha(1.0),
            ),
            white,
            custom_accent,
        ),
        _ => (Rgba::hex(0x0A0A0D, alpha(1.0)), white, Rgba::hex(0xFF375F, 1.0)),
    };

    p.squircle(rect, radii, ears, base_col);
    let mode = PreviewMode::from_index(ctx.mode_idx).unwrap_or(PreviewMode::Idle);
    let cy = (rect.1 + rect.3) * 0.5;
    let sh = rect.3 - rect.1;
    let mascot_idle_on = bool_at(ctx.json, "/general/mascotIdle", true);
    let mascot_base = if theme_id == "custom" {
        custom_accent
    } else {
        Rgba::hex(0x38BDF8, 1.0)
    };
    let mut mascot_expr_tag: Option<&'static str> = None;

    match mode {
        PreviewMode::Idle => {
            if mascot_idle_on {
                draw_hero_mascot_eyes(p, rect, mascot_base, ctx.anim_secs, false);
            } else {
                p.text("9:41", Rect::new(rect.0 + 13.0, rect.1, 48.0, sh), &p.f.small, fg_col);
                p.fill_circle(rect.2 - 30.0, cy, 3.0, D4::TOGGLE_ON);
                for (idx, h) in [6.0f32, 10.0, 7.0].iter().enumerate() {
                    let bx = rect.2 - 20.0 + idx as f32 * 4.0;
                    p.fill_rr(Rect::new(bx, cy - h * 0.5, 2.0, *h), 1.0, fg_col.with_alpha(0.82));
                }
            }
        }
        PreviewMode::Mascot => {
            mascot_expr_tag = Some(draw_hero_mascot_eyes(p, rect, mascot_base, ctx.anim_secs, true));
        }
        PreviewMode::Music => {
            let art = Rect::new(rect.0 + 10.0, cy - 9.0, 18.0, 18.0);
            p.fill_rr(art, 5.0, accent_col);
            p.icon(
                Icon::MusicNote,
                (art.x + art.w * 0.5, art.y + art.h * 0.5),
                9.5,
                Rgba::hex(0xFFFFFF, 1.0),
                1.0,
            );
            p.text(
                "Midnight City",
                Rect::new(art.right() + 7.0, rect.1, (rect.2 - art.right() - 40.0).max(20.0), sh),
                &p.f.small,
                fg_col,
            );
            for (idx, h) in [6.0f32, 12.0, 9.0, 5.0].iter().enumerate() {
                let bx = rect.2 - 26.0 + idx as f32 * 4.0;
                p.fill_rr(Rect::new(bx, cy - h * 0.5, 2.2, *h), 1.1, accent_col);
            }
        }
        PreviewMode::Hud => {
            p.icon(Icon::Volume, (rect.0 + 18.0, cy), 12.0, fg_col, 1.0);
            let bar_l = rect.0 + 32.0;
            let bar_r = rect.2 - 42.0;
            let bar_w = (bar_r - bar_l).max(24.0);
            p.fill_rr(Rect::new(bar_l, cy - 2.0, bar_w, 4.0), 2.0, fg_col.with_alpha(0.22));
            p.fill_rr(Rect::new(bar_l, cy - 2.0, bar_w * 0.68, 4.0), 2.0, accent_col);
            p.text("68%", Rect::new(bar_r + 4.0, rect.1, 30.0, sh), &p.f.small_right, fg_col);
        }
        PreviewMode::Popup => {
            let badge_cx = rect.0 + 21.0;
            p.fill_circle(badge_cx, cy, 11.0, Rgba::hex(0x0A84FF, 0.92));
            p.icon(Icon::Bluetooth, (badge_cx, cy), 11.0, Rgba::hex(0xFFFFFF, 1.0), 1.0);
            let tx = rect.0 + 38.0;
            let tw = (rect.2 - tx - 38.0).max(40.0);
            p.text("AirPods Pro", Rect::new(tx, rect.1 + 4.0, tw, 15.0), &p.f.small, fg_col);
            p.text("Connected \u{00B7} 92%", Rect::new(tx, rect.1 + 18.0, tw, 14.0), &p.f.small, fg_dim);
            p.icon(Icon::Battery(92), (rect.2 - 19.0, cy), 13.0, D4::TOGGLE_ON, 1.0);
        }
        PreviewMode::Activity => {
            let badge_cx = rect.0 + 18.0;
            p.fill_circle(badge_cx, cy, 8.5, accent_col.with_alpha(0.28));
            p.icon(Icon::Folder, (badge_cx, cy), 10.0, accent_col, 1.0);
            let tx = rect.0 + 32.0;
            let bar_w = (rect.2 - tx - 44.0).max(40.0);
            p.text("neux-setup.exe", Rect::new(tx, rect.1 + 3.0, bar_w, 13.0), &p.f.small, fg_col);
            p.fill_rr(Rect::new(tx, rect.3 - 8.0, bar_w, 3.0), 1.5, fg_col.with_alpha(0.18));
            p.fill_rr(Rect::new(tx, rect.3 - 8.0, bar_w * 0.74, 3.0), 1.5, accent_col);
            p.text("74%", Rect::new(rect.2 - 38.0, rect.1, 28.0, sh), &p.f.small_right, accent_col);
        }
    }

    let shape_name = if ctx.notch_t > 0.5 { "Pill" } else { "Notch" };
    let theme_name = match theme_id {
        "frost" => "Frost",
        "midnight" => "Midnight",
        "custom" => "Custom",
        _ => "Obsidian",
    };
    let _ = PREVIEW_MODES;
    if let Some(expr) = mascot_expr_tag {
        format!("{shape_name} \u{00B7} {expr}")
    } else if glass {
        format!("{shape_name} \u{00B7} {theme_name} {tint_u8}%")
    } else {
        format!("{shape_name} \u{00B7} {theme_name}")
    }
}

fn draw_hero_glow_eye(p: &Painter, cx: f32, cy: f32, w: f32, h: f32, col: Rgba) {
    let r = (w.min(h) * 0.42).max(1.2);
    for (pad, ga) in [(6.0_f32, 0.08_f32), (3.2, 0.16), (1.4, 0.26)] {
        p.fill_rr(
            Rect::new(cx - w * 0.5 - pad, cy - h * 0.5 - pad * 0.8, w + pad * 2.0, h + pad * 1.6),
            (r + pad * 0.6).min(w * 0.5 + pad).min(h * 0.5 + pad * 0.8),
            col.with_alpha(ga),
        );
    }
    p.fill_rr(Rect::new(cx - w * 0.5, cy - h * 0.5, w, h), r, col.with_alpha(0.96));
    if h >= 5.0 && w >= 8.0 {
        let iw = (w - 5.0).max(3.0);
        let ih = (h * 0.34).clamp(1.8, 4.5);
        p.fill_rr(
            Rect::new(cx - iw * 0.5, cy - h * 0.5 + 1.8, iw, ih),
            ih * 0.5,
            Rgba::hex(0xFFFFFF, 0.30),
        );
    }
}

/// Draw animated Emo/Cozmo-style glowing mascot eyes inside the Notch Hero Preview pill.
/// When `cycle_expressions` is true, cycles smoothly every 2.0s through all 6 expressions
/// and returns the active expression label for the caption badge.
fn draw_hero_mascot_eyes(
    p: &Painter,
    rect: (f32, f32, f32, f32),
    base_col: Rgba,
    t: f32,
    cycle_expressions: bool,
) -> &'static str {
    let cx = (rect.0 + rect.2) * 0.5;
    let cy = (rect.1 + rect.3) * 0.5;
    let eye_sep = 20.0_f32;
    let phase = if cycle_expressions {
        ((t / 2.2) as usize) % 6
    } else {
        0
    };

    let blink = {
        let b = t % 3.5;
        if b < 0.16 {
            1.0 - 0.88 * ((b / 0.16) * std::f32::consts::PI).sin()
        } else {
            1.0
        }
    };

    match phase {
        1 => {
            // Happy (Hover): glowing curved arcs (^ ^).
            let col = Rgba::hex(0x67E8F9, 1.0);
            let bounce = -(t * 7.0).sin().abs() * 1.1;
            for side in [-1.0_f32, 1.0] {
                let ex = cx + side * eye_sep;
                let yb = cy + 2.0 + bounce;
                for i in 0..7 {
                    let u = (i as f32 / 6.0) * 2.0 - 1.0;
                    let px = ex + u * 8.2;
                    let py = yb - (1.0 - u * u) * 5.8;
                    p.fill_circle(px, py, 3.6, col.with_alpha(0.14));
                    p.fill_circle(px, py, 1.8, col.with_alpha(0.95));
                }
            }
            "Happy"
        }
        2 => {
            // Focus (Pomodoro): violet-blue narrowed eyes.
            let col = Rgba::hex(0x818CF8, 1.0);
            for side in [-1.0_f32, 1.0] {
                draw_hero_glow_eye(p, cx + side * eye_sep, cy, 19.0, 9.5, col);
            }
            "Focus"
        }
        3 => {
            // Sparkle (Charger / Alert): emerald-cyan wide eyes with bright star dots.
            let col = Rgba::hex(0x34D399, 1.0);
            let pulse = 1.0 + (t * 9.0).sin() * 0.05;
            for side in [-1.0_f32, 1.0] {
                let ex = cx + side * eye_sep;
                draw_hero_glow_eye(p, ex, cy, 19.0 * pulse, 15.0 * pulse, col);
                let sr = 2.4 + (t * 11.0 + side).sin() * 0.6;
                p.fill_circle(ex - 2.2, cy - 1.8, sr, Rgba::hex(0xFFFFFF, 0.92));
                p.fill_circle(ex + 3.8, cy + 2.6, sr * 0.5, Rgba::hex(0xFFFFFF, 0.85));
            }
            "Sparkle"
        }
        4 => {
            // Surprised (Max Volume): asymmetrical wide sky-cyan eyes.
            let col = Rgba::hex(0x7DD3FC, 1.0);
            let pop = 1.0 + (t * 13.0).sin() * 0.04;
            draw_hero_glow_eye(p, cx - eye_sep, cy - 0.3, 19.0 * pop, 16.0 * pop, col);
            draw_hero_glow_eye(p, cx + eye_sep, cy + 0.5, 14.5 * pop, 12.0 * pop, col);
            "Surprised"
        }
        5 => {
            // Sleepy: half-closed drooping eyes + tiny "z".
            let bob = (t * 1.4).sin() * 0.6;
            for side in [-1.0_f32, 1.0] {
                draw_hero_glow_eye(p, cx + side * eye_sep, cy + 1.5 + bob, 18.5, 5.2, base_col.with_alpha(0.82));
            }
            p.text(
                "z",
                Rect::new(cx + eye_sep + 11.0, rect.1 + 1.0, 14.0, 14.0),
                &p.f.small,
                base_col.with_alpha(0.82),
            );
            "Sleepy"
        }
        _ => {
            // Idle & Glance: blinking glowing squircle eyes with gentle autonomous glance.
            let gx = (t * 1.1).sin() * 5.0;
            let gy = (t * 2.1).sin() * 0.6;
            for side in [-1.0_f32, 1.0] {
                let persp = 1.0 + (gx / 5.0) * side * 0.05;
                let w = 18.0 * persp;
                let h = (14.0 * persp * blink).max(2.0);
                draw_hero_glow_eye(p, cx + side * eye_sep + gx, cy + gy, w, h, base_col);
            }
            "Idle"
        }
    }
}

fn draw_media_hero(p: &Painter, area: Rect, ctx: &HeroCtx<'_>) -> String {
    let show_lyrics = bool_at(ctx.json, "/music/showLyrics", true);
    let compact_lyrics = bool_at(ctx.json, "/music/compactLyrics", true);
    let lead = f32_at(ctx.json, "/music/lyricsEarlier", 0.3);

    let card = Rect::new(area.x + 14.0, area.y + 14.0, area.w - 28.0, 58.0);
    p.fill_rr(card, 14.0, Rgba::hex(0x0C0914, 0.54));

    match ctx.mode_idx {
        1 => {
            // Compact pill preview.
            let pill = Rect::new(area.x + (area.w - 250.0) * 0.5, area.y + 28.0, 250.0, 30.0);
            p.fill_rr(pill, 15.0, Rgba::hex(0x0A0A0E, 0.90));
            p.fill_rr(Rect::new(pill.x + 8.0, pill.y + 6.0, 18.0, 18.0), 5.0, Rgba::hex(0xFF375F, 0.95));
            let line = if show_lyrics && compact_lyrics {
                "Waiting in a car, waiting for a ride..."
            } else {
                "Midnight City \u{00B7} M83"
            };
            p.text(line, Rect::new(pill.x + 32.0, pill.y, 178.0, pill.h), &p.f.small, Rgba::hex(0xFFFFFF, 0.96));
            for (idx, h) in [5.0f32, 11.0, 8.0, 6.0].iter().enumerate() {
                let bx = pill.right() - 26.0 + idx as f32 * 4.0;
                p.fill_rr(Rect::new(bx, pill.y + 15.0 - h * 0.5, 2.2, *h), 1.1, Rgba::hex(0xFF375F, 0.95));
            }
        }
        2 => {
            // Synced Lyrics focus preview.
            let lyr = if show_lyrics {
                "Waiting in a car, waiting for a ride in the dark"
            } else {
                "Lyrics hidden (enable Show lyrics below)"
            };
            p.text("Now playing", Rect::new(card.x + 14.0, card.y + 8.0, card.w - 28.0, 14.0), &p.f.small, Rgba::hex(0xFFFFFF, 0.72));
            p.text(lyr, Rect::new(card.x + 14.0, card.y + 24.0, card.w - 28.0, 24.0), &p.f.label_bold, Rgba::hex(0xFFFFFF, 0.96));
        }
        _ => {
            // Expanded Music + Equalizer card.
            let art = Rect::new(card.x + 10.0, card.y + 9.0, 40.0, 40.0);
            p.fill_rr(art, 9.0, Rgba::hex(0xFF375F, 0.92));
            p.icon(Icon::MusicNote, (art.x + 20.0, art.y + 20.0), 18.0, Rgba::hex(0xFFFFFF, 1.0), 1.0);
            p.text("Midnight City", Rect::new(art.right() + 12.0, card.y + 10.0, 170.0, 18.0), &p.f.label_bold, Rgba::hex(0xFFFFFF, 0.98));
            let sub = if show_lyrics { "M83 \u{00B7} Synced lyrics active" } else { "M83 \u{00B7} Hurry Up, We're Dreaming" };
            p.text(sub, Rect::new(art.right() + 12.0, card.y + 29.0, 190.0, 16.0), &p.f.small, Rgba::hex(0xFFFFFF, 0.68));
            for (idx, h) in [8.0f32, 18.0, 14.0, 22.0, 11.0].iter().enumerate() {
                let bx = card.right() - 42.0 + idx as f32 * 6.0;
                p.fill_rr(Rect::new(bx, card.y + 29.0 - h * 0.5, 3.0, *h), 1.5, Rgba::hex(0xFF375F, 0.95));
            }
        }
    }

    format!("Lyrics {} \u{00B7} +{:.1}s", if show_lyrics { "On" } else { "Off" }, lead)
}

fn draw_productivity_hero(p: &Painter, area: Rect, ctx: &HeroCtx<'_>) -> String {
    let card = Rect::new(area.x + 14.0, area.y + 14.0, area.w - 28.0, 58.0);
    p.fill_rr(card, 14.0, Rgba::hex(0x09161D, 0.50));

    match ctx.mode_idx {
        1 => {
            let mins = f32_at(ctx.json, "/pomodoro/focusMin", 25.0).round() as i32;
            p.fill_circle(card.x + 30.0, card.y + 29.0, 16.0, Rgba::hex(0xFF453A, 0.28));
            p.stroke_rr(Rect::new(card.x + 14.0, card.y + 13.0, 32.0, 32.0), 16.0, Rgba::hex(0xFF453A, 0.95), 2.0);
            p.text(&format!("{mins}:00"), Rect::new(card.x + 56.0, card.y + 10.0, 120.0, 20.0), &p.f.label_bold, Rgba::hex(0xFFFFFF, 0.98));
            p.text("Focus Timer \u{00B7} Smart Flow", Rect::new(card.x + 56.0, card.y + 30.0, 200.0, 16.0), &p.f.small, Rgba::hex(0xFFFFFF, 0.72));
            format!("Pomodoro \u{00B7} {mins} min")
        }
        2 => {
            for (i, txt) in ["Ship v1.2 polish", "Design review 14:00"].iter().enumerate() {
                let y = card.y + 10.0 + i as f32 * 20.0;
                p.fill_circle(card.x + 20.0, y + 8.0, 5.0, if i == 0 { Rgba::hex(0x30D158, 0.95) } else { Rgba::hex(0xFF9F0A, 0.95) });
                p.text(txt, Rect::new(card.x + 34.0, y, card.w - 50.0, 16.0), &p.f.small, Rgba::hex(0xFFFFFF, 0.94));
            }
            "To-Do & Calendar".to_string()
        }
        3 => {
            let goal = f32_at(ctx.json, "/water/goalMl", 2000.0).round() as i32;
            p.icon(Icon::WaterDrop, (card.x + 26.0, card.y + 29.0), 18.0, Rgba::hex(0x64D2FF, 1.0), 1.0);
            p.text(&format!("1,250 / {goal} ml"), Rect::new(card.x + 48.0, card.y + 10.0, 180.0, 18.0), &p.f.label_bold, Rgba::hex(0xFFFFFF, 0.98));
            let bw = card.w - 70.0;
            p.fill_rr(Rect::new(card.x + 48.0, card.y + 34.0, bw, 6.0), 3.0, Rgba::hex(0xFFFFFF, 0.18));
            p.fill_rr(Rect::new(card.x + 48.0, card.y + 34.0, bw * 0.62, 6.0), 3.0, Rgba::hex(0x64D2FF, 0.95));
            format!("Hydration \u{00B7} {goal} ml")
        }
        4 => {
            for i in 0..3 {
                let tr = Rect::new(card.x + 12.0 + i as f32 * 62.0, card.y + 10.0, 54.0, 38.0);
                p.fill_rr(tr, 8.0, Rgba::hex(0xFFFFFF, 0.14));
                p.icon(Icon::Document, (tr.x + 27.0, tr.y + 19.0), 14.0, Rgba::hex(0xFFFFFF, 0.92), 1.0);
            }
            let qr = Rect::new(card.right() - 84.0, card.y + 17.0, 72.0, 24.0);
            p.fill_rr(qr, 12.0, Rgba::hex(0x0A84FF, 0.92));
            p.text("QR Share", qr, &p.f.small_center, Rgba::hex(0xFFFFFF, 0.98));
            "File Shelf \u{00B7} QR Share".to_string()
        }
        _ => {
            let tiles: [(u32, Icon); 8] = [
                (0x5E5CE6, Icon::Sparkle),
                (0x0A84FF, Icon::Scan),
                (0xFF375F, Icon::WaterDrop),
                (0x30D158, Icon::Camera),
                (0xFF9F0A, Icon::Sun),
                (0x64D2FF, Icon::Timer),
                (0xBF5AF2, Icon::Volume),
                (0x8E8E93, Icon::Settings),
            ];
            let step = (card.w - 24.0) / 8.0;
            for (i, (c, ic)) in tiles.iter().enumerate() {
                let r = Rect::new(card.x + 12.0 + i as f32 * step + 4.0, card.y + 13.0, (step - 8.0).max(20.0), 32.0);
                p.fill_rr(r, 8.0, Rgba::hex(*c, 0.88));
                p.icon(*ic, (r.x + r.w * 0.5, r.y + r.h * 0.5), 14.0, Rgba::hex(0xFFFFFF, 1.0), 1.0);
            }
            "8 Quick Shortcuts".to_string()
        }
    }
}

fn draw_widgets_hero(p: &Painter, area: Rect, ctx: &HeroCtx<'_>) -> String {
    let left_w = str_at(ctx.json, "/widgets/left", "this_week");
    let right_w = str_at(ctx.json, "/widgets/right", "weather");
    let city = str_at(ctx.json, "/prayer/city", "Jakarta");
    let prayer_on = bool_at(ctx.json, "/prayer/enabled", true);

    let card = Rect::new(area.x + 14.0, area.y + 14.0, area.w - 28.0, 58.0);
    match ctx.mode_idx {
        1 => {
            p.fill_rr(card, 14.0, Rgba::hex(0x140E24, 0.56));
            p.icon(Icon::Moon, (card.x + 28.0, card.y + 29.0), 18.0, Rgba::hex(0xFFD60A, 1.0), 1.0);
            p.text(&format!("Prayer Times \u{00B7} {city}"), Rect::new(card.x + 50.0, card.y + 10.0, card.w - 70.0, 18.0), &p.f.label_bold, Rgba::hex(0xFFFFFF, 0.98));
            let st = if prayer_on { "Next: Maghrib 17:58" } else { "Prayer schedule paused" };
            p.text(st, Rect::new(card.x + 50.0, card.y + 30.0, card.w - 70.0, 16.0), &p.f.small, Rgba::hex(0xFFD60A, 0.90));
            format!("Prayer \u{00B7} {city}")
        }
        2 => {
            p.fill_rr(card, 14.0, Rgba::hex(0x130E24, 0.56));
            p.icon(Icon::Sparkle, (card.x + 26.0, card.y + 29.0), 16.0, Rgba::hex(0xBF5AF2, 1.0), 1.0);
            p.text("Ask Neux anything...", Rect::new(card.x + 48.0, card.y + 11.0, card.w - 130.0, 18.0), &p.f.label_bold, Rgba::hex(0xFFFFFF, 0.94));
            p.text("Ctrl + Alt + Space \u{00B7} DPAPI Encrypted", Rect::new(card.x + 48.0, card.y + 31.0, card.w - 130.0, 16.0), &p.f.small, Rgba::hex(0xFFFFFF, 0.66));
            "Ask Neux AI".to_string()
        }
        _ => {
            let half = (card.w - 10.0) * 0.5;
            let lbox = Rect::new(card.x, card.y, half, card.h);
            let rbox = Rect::new(card.x + half + 10.0, card.y, half, card.h);
            for (b, title, sub, ic, col) in [
                (lbox, "Left widget", left_w.replace('_', " "), Icon::Calendar, 0xFBBF24u32),
                (rbox, "Right widget", right_w.replace('_', " "), Icon::Cloud, 0x60A5FAu32),
            ] {
                p.fill_rr(b, 12.0, Rgba::hex(0x120E20, 0.50));
                let ib = Rect::new(b.x + 10.0, b.y + 15.0, 28.0, 28.0);
                p.fill_rr(ib, 8.0, Rgba::hex(col, 0.24));
                p.icon(ic, (ib.x + 14.0, ib.y + 14.0), 13.5, Rgba::hex(col, 1.0), 1.0);
                p.text(title, Rect::new(ib.right() + 10.0, b.y + 11.0, b.w - 56.0, 14.0), &p.f.small, Rgba::hex(0xFFFFFF, 0.72));
                p.text(&sub, Rect::new(ib.right() + 10.0, b.y + 26.0, b.w - 56.0, 20.0), &p.f.label_bold, Rgba::hex(0xFFFFFF, 0.96));
            }
            format!("Bento \u{00B7} {left_w} + {right_w}").replace('_', " ")
        }
    }
}

fn draw_about_hero(p: &Painter, area: Rect, ctx: &HeroCtx<'_>) -> String {
    let card = Rect::new(area.x + 14.0, area.y + 14.0, area.w - 28.0, 58.0);
    p.fill_rr(card, 14.0, Rgba::hex(0x0B1020, 0.44));

    let logo_r = Rect::new(card.x + 12.0, card.y + 9.0, 40.0, 40.0);
    if let Some(bmp) = ctx.logo {
        unsafe {
            p.ctx.DrawBitmap(
                bmp,
                Some(&logo_r.to_d2d()),
                1.0,
                D2D1_INTERPOLATION_MODE_LINEAR,
                None,
                None,
            );
        }
    } else {
        p.fill_rr(logo_r, 10.0, Rgba::hex(0x1D4ED8, 0.90));
    }

    let ver = format!("Neux v{}", env!("CARGO_PKG_VERSION"));
    p.text(&ver, Rect::new(logo_r.right() + 12.0, card.y + 10.0, 200.0, 20.0), &p.f.label_bold, Rgba::hex(0xFFFFFF, 0.98));
    p.text(
        "Pure Native Rust \u{00B7} Dynamic Island & Liquid Glass Dock",
        Rect::new(logo_r.right() + 12.0, card.y + 30.0, card.w - 76.0, 16.0),
        &p.f.small,
        Rgba::hex(0xFFFFFF, 0.72),
    );

    if ctx.update_status_label.is_empty() {
        format!("Neux v{} \u{00B7} Ready", env!("CARGO_PKG_VERSION"))
    } else {
        ctx.update_status_label.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings_window::sections::SECTIONS;

    #[test]
    fn every_section_has_hero_switcher_and_hit_testing() {
        let area = sections::hero_rect();
        for s in SECTIONS {
            let labels = switcher_labels(s);
            assert!(!labels.is_empty(), "{s:?} should have hero switcher labels");
            let sw = switcher_rect(area, s);
            assert!(sw.right() <= area.right());
            assert!(sw.bottom() <= area.bottom());
            let seg_w = sw.w / labels.len() as f32;
            for idx in 0..labels.len() {
                let cx = sw.x + seg_w * (idx as f32 + 0.5);
                let cy = sw.y + sw.h * 0.5;
                assert_eq!(hit_test_switcher(s, cx, cy), Some(idx), "hit failed for {s:?}[{idx}]");
            }
            // Clicking above the switcher inside the wallpaper returns None.
            assert_eq!(hit_test_switcher(s, area.x + 20.0, area.y + 12.0), None);
        }
    }

    #[test]
    fn parse_hex_rgb_validates_strictly() {
        let c = parse_hex_rgb("#5AC8FA").expect("valid hex");
        assert!((c.r - 0x5A as f32 / 255.0).abs() < 1e-3);
        assert!(parse_hex_rgb("5AC8FA").is_none());
        assert!(parse_hex_rgb("#12345").is_none());
        assert!(parse_hex_rgb("#GGGGGG").is_none());
    }
}
