//! Icons (design-spec §5): system icon font glyphs ("Segoe Fluent Icons" on Win11, automatic fallback
//! to "Segoe MDL2 Assets" on Win10; detected once at compositor creation) plus a few original
//! Direct2D path icons for animated spots (play/pause morph, equalizer, check draw-on, chevron).
//!
//! ```ignore
//! icons::draw(comp, Icon::Play, (cx, cy), icon_size::BUTTON, colors::TEXT_PRIMARY, 1.0);
//! icons::draw(comp, Icon::battery(72, false), (cx, cy), 17.0, color, 1.0);
//! icons::play_pause_morph(comp, (cx, cy), 20.0, morph_t, color, 1.0); // morph_t 0 = play, 1 = pause
//! ```

use crate::render::tokens::Rgba;

pub const FONT_FLUENT: &str = "Segoe Fluent Icons";
pub const FONT_MDL2: &str = "Segoe MDL2 Assets";

/// Stroke width of the custom path icons (design-spec §5).
pub const STROKE_W: f32 = 1.75;

/// Every glyph icon. `Battery`/`BatteryCharging` carry a level 0..=10 (use [`Icon::battery`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Play,
    Pause,
    Previous,
    Next,
    Volume,
    VolumeMute,
    Brightness,
    Wifi,
    WifiOff,
    Bluetooth,
    Battery(u8),
    BatteryCharging(u8),
    CapsLock,
    /// Keyboard / input language.
    Keyboard,
    MusicNote,
    Folder,
    Document,
    Clipboard,
    Pin,
    Unpin,
    Timer,
    Check,
    CheckboxEmpty,
    CheckboxChecked,
    Add,
    Delete,
    Close,
    Calendar,
    Clock,
    WaterDrop,
    /// Prayer / night.
    Moon,
    Sun,
    Cloud,
    Rain,
    Snow,
    Storm,
    Fog,
    Night,
    Bell,
    /// Ask Xarr.
    Sparkle,
    Search,
    Settings,
    ChevronLeft,
    ChevronRight,
    ChevronDown,
    ChevronUp,
    /// Translate.
    Globe,
    /// OCR / scan.
    Camera,
    Scan,
    Copy,
    /// Open in new window.
    External,
    /// Widgets page (GridView).
    Grid,
    /// Lyrics quote-bubble toggle.
    Lyrics,
    /// Quick Notes page (Edit/Note glyph).
    Notes,
}

impl Icon {
    /// Battery glyph for a charge percentage (0..=100).
    pub fn battery(percent: u8, charging: bool) -> Icon {
        let level = ((percent.min(100) as u32 * 10 + 50) / 100) as u8;
        if charging {
            Icon::BatteryCharging(level.min(10))
        } else {
            Icon::Battery(level.min(10))
        }
    }

    /// One of every variant (batteries at a few levels) - used by tests and icon galleries.
    pub const SAMPLES: [Icon; 59] = [
        Icon::Play, Icon::Pause, Icon::Previous, Icon::Next, Icon::Volume, Icon::VolumeMute,
        Icon::Brightness, Icon::Wifi, Icon::WifiOff, Icon::Bluetooth, Icon::Battery(0),
        Icon::Battery(5), Icon::Battery(10), Icon::BatteryCharging(0), Icon::BatteryCharging(4),
        Icon::BatteryCharging(10), Icon::CapsLock, Icon::Keyboard, Icon::MusicNote, Icon::Folder,
        Icon::Document, Icon::Clipboard, Icon::Pin, Icon::Unpin, Icon::Timer, Icon::Check,
        Icon::CheckboxEmpty, Icon::CheckboxChecked, Icon::Add, Icon::Delete, Icon::Close,
        Icon::Calendar, Icon::Clock, Icon::WaterDrop, Icon::Moon, Icon::Sun, Icon::Cloud,
        Icon::Rain, Icon::Snow, Icon::Storm, Icon::Fog, Icon::Night, Icon::Bell, Icon::Sparkle,
        Icon::Search, Icon::Settings, Icon::ChevronLeft, Icon::ChevronRight, Icon::ChevronDown,
        Icon::ChevronUp, Icon::Globe, Icon::Camera, Icon::Scan, Icon::Copy, Icon::External,
        Icon::Battery(7), Icon::Grid, Icon::Lyrics, Icon::Notes,
    ];

    /// `(Segoe Fluent Icons, Segoe MDL2 Assets)` code points. Both fonts are private-use glyphs;
    /// where MDL2 lacks the Fluent-only glyph a close MDL2 glyph is used.
    /// NOTE: neither font has dedicated rain/snow/fog glyphs; weather pages may want custom art.
    pub const fn codepoints(self) -> (u16, u16) {
        match self {
            Icon::Play => (0xE768, 0xE768),
            Icon::Pause => (0xE769, 0xE769),
            Icon::Previous => (0xE892, 0xE892),
            Icon::Next => (0xE893, 0xE893),
            Icon::Volume => (0xE767, 0xE767),
            Icon::VolumeMute => (0xE74F, 0xE74F),
            Icon::Brightness | Icon::Sun => (0xE706, 0xE706),
            Icon::Wifi => (0xE701, 0xE701),
            Icon::WifiOff => (0xEB5A, 0xE701),
            Icon::Bluetooth => (0xE702, 0xE702),
            Icon::Battery(l) => {
                let l = if l > 10 { 10 } else { l } as u16;
                let c = if l == 10 { 0xE83F } else { 0xE850 + l };
                (c, c)
            }
            Icon::BatteryCharging(l) => {
                let l = if l > 10 { 10 } else { l } as u16;
                // Charging0..8 = E85A..E862, Charging9 = E83E, Charging10 = EA93 (Fluent only).
                let c = if l == 10 { 0xEA93 } else if l == 9 { 0xE83E } else { 0xE85A + l };
                (c, if l == 10 { 0xE83E } else { c })
            }
            Icon::CapsLock => (0xE84B, 0xE84B),
            Icon::Keyboard => (0xE765, 0xE765),
            Icon::MusicNote => (0xEC4F, 0xEC4F),
            Icon::Folder => (0xE8B7, 0xE8B7),
            Icon::Document => (0xE8A5, 0xE8A5),
            Icon::Clipboard => (0xF0E3, 0xE77F),
            Icon::Pin => (0xE718, 0xE718),
            Icon::Unpin => (0xE77A, 0xE77A),
            Icon::Timer => (0xE916, 0xE916),
            Icon::Check => (0xE73E, 0xE73E),
            Icon::CheckboxEmpty => (0xE739, 0xE739),
            Icon::CheckboxChecked => (0xE73A, 0xE73A),
            Icon::Add => (0xE710, 0xE710),
            Icon::Delete => (0xE74D, 0xE74D),
            Icon::Close => (0xE711, 0xE711),
            Icon::Calendar => (0xE787, 0xE787),
            Icon::Clock => (0xE917, 0xE917),
            Icon::WaterDrop | Icon::Rain => (0xEB42, 0xEB42),
            Icon::Moon | Icon::Night => (0xE708, 0xE708),
            Icon::Cloud | Icon::Fog | Icon::Snow => (0xE753, 0xE753),
            Icon::Storm => (0xE945, 0xE945),
            Icon::Bell => (0xEA8F, 0xEA8F),
            Icon::Sparkle => (0xF1BA, 0xE734),
            Icon::Search => (0xE721, 0xE721),
            Icon::Settings => (0xE713, 0xE713),
            Icon::ChevronLeft => (0xE76B, 0xE76B),
            Icon::ChevronRight => (0xE76C, 0xE76C),
            Icon::ChevronDown => (0xE70D, 0xE70D),
            Icon::ChevronUp => (0xE70E, 0xE70E),
            Icon::Globe => (0xE774, 0xE774),
            Icon::Camera => (0xE722, 0xE722),
            Icon::Scan => (0xE8FE, 0xE8FE),
            Icon::Copy => (0xE8C8, 0xE8C8),
            Icon::External => (0xE8A7, 0xE8A7),
            Icon::Grid => (0xE80A, 0xE80A),
            Icon::Lyrics => (0xE90A, 0xE90A),
            Icon::Notes => (0xE70B, 0xE70B),
        }
    }

    /// Glyph code point for the font actually installed.
    pub const fn glyph(self, fluent: bool) -> u16 {
        let (f, m) = self.codepoints();
        if fluent {
            f
        } else {
            m
        }
    }
}

/// Draw `icon` centered on `center` (logical px) at `size` px with `color` (its alpha times `alpha`).
#[cfg(windows)]
pub fn draw(
    comp: &crate::render::compositor::NativeCompositor,
    icon: Icon,
    center: (f32, f32),
    size: f32,
    color: Rgba,
    alpha: f32,
) {
    let g = [icon.glyph(comp.icon_fluent)];
    comp.draw_glyph(&g, center.0, center.1, size, color.fade(alpha));
}

// ---------------------------------------------------------------- custom path icons

/// Vertices (unit space, y down, -1..1) of the two quads of the play <-> pause morph.
/// `t = 0` is a right-pointing triangle (split in two quads), `t = 1` two bars.
pub fn play_pause_vertices(t: f32) -> [[(f32, f32); 4]; 2] {
    let t = t.clamp(0.0, 1.0);
    const PLAY: [[(f32, f32); 4]; 2] = [
        [(-0.55, -0.8), (0.1, -0.4), (0.1, 0.4), (-0.55, 0.8)],
        [(0.1, -0.4), (0.8, 0.0), (0.8, 0.0), (0.1, 0.4)],
    ];
    const PAUSE: [[(f32, f32); 4]; 2] = [
        [(-0.6, -0.8), (-0.15, -0.8), (-0.15, 0.8), (-0.6, 0.8)],
        [(0.15, -0.8), (0.6, -0.8), (0.6, 0.8), (0.15, 0.8)],
    ];
    let mut out = PLAY;
    for q in 0..2 {
        for v in 0..4 {
            out[q][v] = (
                PLAY[q][v].0 + (PAUSE[q][v].0 - PLAY[q][v].0) * t,
                PLAY[q][v].1 + (PAUSE[q][v].1 - PLAY[q][v].1) * t,
            );
        }
    }
    out
}

/// Play/pause morph icon. `t`: 0 = play, 1 = pause (animate with `Motion`).
#[cfg(windows)]
pub fn play_pause_morph(
    comp: &crate::render::compositor::NativeCompositor,
    center: (f32, f32),
    size: f32,
    t: f32,
    color: Rgba,
    alpha: f32,
) {
    let h = size * 0.5;
    let col = color.fade(alpha);
    for quad in play_pause_vertices(t) {
        let pts: Vec<(f32, f32)> = quad
            .iter()
            .map(|&(x, y)| (center.0 + x * h, center.1 + y * h))
            .collect();
        comp.fill_polygon(&pts, col, 1.5);
    }
}

/// Bar heights (px) of the 4-bar equalizer for `levels` (0..1), minimum 3 px.
pub fn equalizer_heights(levels: [f32; 4], max_h: f32) -> [f32; 4] {
    levels.map(|l| (l.clamp(0.0, 1.0) * max_h).max(3.0).min(max_h.max(3.0)))
}

/// 4-bar equalizer centered on `center`; `size` = overall height. Bars are 3 px wide, 2.5 px apart.
#[cfg(windows)]
pub fn equalizer(
    comp: &crate::render::compositor::NativeCompositor,
    center: (f32, f32),
    size: f32,
    levels: [f32; 4],
    color: Rgba,
    alpha: f32,
) {
    let (bw, gap) = (3.0, 2.5);
    let total = 4.0 * bw + 3.0 * gap;
    let x0 = center.0 - total * 0.5;
    for (i, h) in equalizer_heights(levels, size).iter().enumerate() {
        let l = x0 + i as f32 * (bw + gap);
        comp.fill_squircle((l, center.1 - h * 0.5, l + bw, center.1 + h * 0.5), 1.5, color.fade(alpha));
    }
}

/// Solid-filled double-triangle skip glyph (`<<` when `!is_next`, `>>` when `is_next`), matching
/// `play_pause_morph`'s crisp solid Apple/Nusa transport style.
#[cfg(windows)]
pub fn skip_glyph(
    comp: &crate::render::compositor::NativeCompositor,
    center: (f32, f32),
    size: f32,
    is_next: bool,
    color: Rgba,
    alpha: f32,
) {
    let dir = if is_next { 1.0f32 } else { -1.0f32 };
    let hw = size * 0.50;
    let hh = size * 0.36;
    let col = color.fade(alpha);
    // Two adjacent solid triangles pointing in `dir`.
    let t1 = [
        (center.0 - dir * hw, center.1 - hh),
        (center.0, center.1),
        (center.0 - dir * hw, center.1 + hh),
    ];
    let t2 = [
        (center.0, center.1 - hh),
        (center.0 + dir * hw, center.1),
        (center.0, center.1 + hh),
    ];
    comp.fill_polygon(&t1, col, 1.0);
    comp.fill_polygon(&t2, col, 1.0);
}

/// 5-bar mini waveform centered on `center`; `size` = max bar height (used in the D6 status bar).
#[cfg(windows)]
pub fn waveform(
    comp: &crate::render::compositor::NativeCompositor,
    center: (f32, f32),
    size: f32,
    levels: [f32; 5],
    color: Rgba,
    alpha: f32,
) {
    let (bw, gap) = (2.0, 2.0);
    let total = 5.0 * bw + 4.0 * gap;
    let x0 = center.0 - total * 0.5;
    let max = size.max(3.0);
    for (i, &lvl) in levels.iter().enumerate() {
        let h = 3.0 + (max - 3.0) * lvl.clamp(0.0, 1.0);
        let l = x0 + i as f32 * (bw + gap);
        comp.fill_squircle((l, center.1 - h * 0.5, l + bw, center.1 + h * 0.5), 1.0, color.fade(alpha));
    }
}

/// Polyline (unit space -1..1) of a check mark drawn on up to `progress` (0..1) of its length.
pub fn check_points(progress: f32) -> Vec<(f32, f32)> {
    let p = progress.clamp(0.0, 1.0);
    let pts = [(-0.6f32, 0.05f32), (-0.2, 0.45), (0.6, -0.4)];
    let l1 = ((pts[1].0 - pts[0].0).powi(2) + (pts[1].1 - pts[0].1).powi(2)).sqrt();
    let l2 = ((pts[2].0 - pts[1].0).powi(2) + (pts[2].1 - pts[1].1).powi(2)).sqrt();
    let mut left = p * (l1 + l2);
    let mut out = vec![pts[0]];
    for (a, b, l) in [(pts[0], pts[1], l1), (pts[1], pts[2], l2)] {
        if left <= 0.0 {
            break;
        }
        let f = (left / l).min(1.0);
        out.push((a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f));
        left -= l;
    }
    out
}

/// Check mark with stroke draw-on (`progress` 0 -> 1, e.g. a toggle/checkbox spring).
#[cfg(windows)]
pub fn check(
    comp: &crate::render::compositor::NativeCompositor,
    center: (f32, f32),
    size: f32,
    progress: f32,
    color: Rgba,
    alpha: f32,
) {
    if progress <= 0.001 {
        return;
    }
    let h = size * 0.5;
    let pts: Vec<(f32, f32)> = check_points(progress)
        .into_iter()
        .map(|(x, y)| (center.0 + x * h, center.1 + y * h))
        .collect();
    comp.stroke_polyline(&pts, STROKE_W, color.fade(alpha), false);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// Chevron vertices (unit space -1..1, tip first-mid-last).
pub fn chevron_points(dir: Dir) -> [(f32, f32); 3] {
    match dir {
        Dir::Right => [(-0.3, -0.6), (0.3, 0.0), (-0.3, 0.6)],
        Dir::Left => [(0.3, -0.6), (-0.3, 0.0), (0.3, 0.6)],
        Dir::Down => [(-0.6, -0.3), (0.0, 0.3), (0.6, -0.3)],
        Dir::Up => [(-0.6, 0.3), (0.0, -0.3), (0.6, 0.3)],
    }
}

/// Stroked chevron (1.75 px, round caps/joins).
#[cfg(windows)]
pub fn chevron(
    comp: &crate::render::compositor::NativeCompositor,
    center: (f32, f32),
    size: f32,
    dir: Dir,
    color: Rgba,
    alpha: f32,
) {
    let h = size * 0.5;
    let pts: Vec<(f32, f32)> = chevron_points(dir)
        .iter()
        .map(|&(x, y)| (center.0 + x * h, center.1 + y * h))
        .collect();
    comp.stroke_polyline(&pts, STROKE_W, color.fade(alpha), false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_has_fluent_and_mdl2_private_use_glyphs() {
        for ic in Icon::SAMPLES {
            let (f, m) = ic.codepoints();
            assert!((0xE000..=0xF8FF).contains(&f), "{ic:?} fluent {f:#x}");
            assert!((0xE000..=0xF8FF).contains(&m), "{ic:?} mdl2 {m:#x}");
            assert_eq!(ic.glyph(true), f);
            assert_eq!(ic.glyph(false), m);
        }
    }

    #[test]
    fn battery_levels_map_and_clamp() {
        assert_eq!(Icon::battery(0, false), Icon::Battery(0));
        assert_eq!(Icon::battery(100, false), Icon::Battery(10));
        assert_eq!(Icon::battery(55, true), Icon::BatteryCharging(6));
        assert_eq!(Icon::Battery(10).glyph(true), 0xE83F);
        assert_eq!(Icon::Battery(3).glyph(true), 0xE853);
        assert_eq!(Icon::BatteryCharging(0).glyph(true), 0xE85A);
        // Out-of-range levels never leave the battery glyph block.
        assert_eq!(Icon::Battery(200).glyph(true), 0xE83F);
    }

    #[test]
    fn play_pause_morph_endpoints() {
        let play = play_pause_vertices(0.0);
        let pause = play_pause_vertices(1.0);
        assert_eq!(play[1][1], play[1][2], "play: right quad collapses to the triangle tip");
        assert_ne!(pause[1][1], pause[1][2]);
        // Pause bars are mirror images about x = 0.
        assert!((pause[0][0].0 + pause[1][1].0).abs() < 1e-6);
        let mid = play_pause_vertices(0.5);
        assert!(mid[0][0].0 > play[0][0].0.min(pause[0][0].0) - 1e-6);
    }

    #[test]
    fn check_draws_on_progressively() {
        assert_eq!(check_points(0.0).len(), 1);
        let half = check_points(0.5);
        let full = check_points(1.0);
        assert_eq!(full.len(), 3);
        assert!(half.len() >= 2 && half.last() != full.last());
        let e = *full.last().unwrap();
        assert!((e.0 - 0.6).abs() < 1e-5 && (e.1 + 0.4).abs() < 1e-5);
    }

    #[test]
    fn equalizer_has_3px_floor_and_cap() {
        assert_eq!(equalizer_heights([0.0, 0.5, 1.0, 2.0], 12.0), [3.0, 6.0, 12.0, 12.0]);
    }
}
