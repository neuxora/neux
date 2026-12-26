//! Compact island (design-spec §6): `[leading visual] ........ [trailing indicator]`, 12 px insets,
//! vertically centered; HUD / popup variants; cross-dissolve between states. No strokes, no gray
//! cards, text only in the three opacities. All numbers live in `tokens::compact_layout`.
//!
//! Animation values come from [`CompactFx::compute`] (keyed springs in `Motion`), computed once per
//! frame by the frame loop and passed in via [`CompactViewModel::fx`].

use std::cell::RefCell;

use crate::platform::media::MediaState;
use crate::platform::system_hud::{BatteryStatus, HudEventPayload, PopupEventPayload};
use crate::render::compositor::PillRect;
use crate::render::motion::{Motion, MotionPreset};
use crate::render::tokens::{compact_layout as cl, Rgba};
use crate::services::store::SettingsState;

/// Which compact layout is the "current" one (drives the cross-dissolve).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CState {
    Idle,
    Minimal,
    Music,
    Hud,
    Popup,
}

/// Precedence: HUD > popup > live music > minimal > idle.
pub fn choose_state(hud: bool, popup: bool, music: bool, minimal: bool) -> CState {
    if hud {
        CState::Hud
    } else if popup {
        CState::Popup
    } else if music {
        CState::Music
    } else if minimal {
        CState::Minimal
    } else {
        CState::Idle
    }
}

/// Instrumental gap placeholder shown in compact lyric mode when synced lyrics have a silent gap.
pub const INSTRUMENTAL_GAP: &str = "\u{266A}";

/// Horizontal chrome in compact lyric mode: art + insets + gaps + equalizer + overhang padding.
pub const COMPACT_LYRIC_CHROME_W: f32 = 80.0;

/// Line shown next to the album art: synced lyric when enabled & present, else the title.
pub fn display_line<'a>(show_lyrics: bool, lyric: Option<&'a str>, title: &'a str) -> &'a str {
    if show_lyrics {
        lyric.unwrap_or(title)
    } else {
        title
    }
}

/// Line rendered in compact lyric mode:
/// - `show_lyrics && has_synced`: current non-empty lyric line, or `"♪ · · ·"` during an instrumental gap.
/// - otherwise: falls back to the track title.
pub fn compact_lyric_display<'a>(
    show_lyrics: bool,
    has_synced: bool,
    current_line: Option<&'a str>,
    title: &'a str,
) -> &'a str {
    if show_lyrics && has_synced {
        match current_line.map(str::trim).filter(|s| !s.is_empty()) {
            Some(line) => line,
            None => INSTRUMENTAL_GAP,
        }
    } else {
        title
    }
}

/// Compact lyric text for the selected display mode: the primary line alone, or
/// `"primary · secondary"` when the mode shows both (romanization line present).
pub fn compact_lyric_text(primary: &str, secondary: Option<&str>) -> String {
    match secondary {
        Some(sec) => format!("{primary} \u{00B7} {sec}"),
        None => primary.to_string(),
    }
}

/// Pseudo-random equalizer target in `EQ_MIN_LEVEL..=1` for time slot `slot` and bar `bar`.
pub fn eq_target(slot: u32, bar: usize) -> f32 {
    let mut x = slot.wrapping_mul(0x9E37_79B1) ^ (bar as u32 + 1).wrapping_mul(0x85EB_CA6B);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    let f = (x & 0xFFFF) as f32 / 65535.0;
    cl::EQ_MIN_LEVEL + (1.0 - cl::EQ_MIN_LEVEL) * f
}

fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d <= 1e-6 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h, if max <= 1e-6 { 0.0 } else { d / max }, max)
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (f32, f32, f32) {
    let c = v * s;
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (r + m, g + m, b + m)
}

/// Accent from a 4x4 premultiplied-BGRA downsample: average, boost saturation, clamp brightness
/// so it reads on black (design-spec §3).
pub fn accent_from_4x4(px: &[u8]) -> Option<Rgba> {
    if px.len() < 64 {
        return None;
    }
    let (mut r, mut g, mut b, mut n) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for p in px.chunks_exact(4).take(16) {
        let a = p[3] as f32 / 255.0;
        if a < 0.1 {
            continue;
        }
        b += (p[0] as f32 / 255.0 / a).min(1.0);
        g += (p[1] as f32 / 255.0 / a).min(1.0);
        r += (p[2] as f32 / 255.0 / a).min(1.0);
        n += 1.0;
    }
    if n == 0.0 {
        return None;
    }
    let (h, s, v) = rgb_to_hsv(r / n, g / n, b / n);
    let s = (s * cl::ACCENT_SAT_BOOST).clamp(0.0, 1.0);
    let v = v.max(cl::ACCENT_VAL_MIN);
    let (r, g, b) = hsv_to_rgb(h, s, v);
    Some(Rgba::new(r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0), 1.0))
}

thread_local! {
    /// `(art_hash, accent)` of the last album art (computed once per hash).
    static ART_ACCENT: RefCell<Option<(String, Option<Rgba>)>> = const { RefCell::new(None) };
    /// `(current, previous)` display line for the lyric slide.
    static LYRIC: RefCell<(String, String)> = const { RefCell::new((String::new(), String::new())) };
    /// Last HUD / popup payloads so they can fade out after the event is gone.
    static LAST_HUD: RefCell<Option<HudEventPayload>> = const { RefCell::new(None) };
    static LAST_POPUP: RefCell<Option<ShownPopup>> = const { RefCell::new(None) };
}

/// The popup on screen with the animation clock of its first and latest frame.
#[derive(Clone)]
struct ShownPopup {
    payload: PopupEventPayload,
    since: f32,
    seen: f32,
}

impl ShownPopup {
    /// Note that `p` is visible at `now`; a new card, or one that comes back, restarts its clock.
    fn show(slot: &mut Option<Self>, p: &PopupEventPayload, now: f32) {
        match slot {
            Some(s) if s.payload == *p && now - s.seen < 0.5 => s.seen = now,
            _ => *slot = Some(Self { payload: p.clone(), since: now, seen: now }),
        }
    }
}

/// Dominant accent of the current album art; decoded once per art hash and cached.
#[cfg(windows)]
pub fn album_accent(
    comp: &crate::render::compositor::NativeCompositor,
    art_hash: Option<&str>,
    bytes: Option<&[u8]>,
) -> Option<Rgba> {
    let hash = art_hash?;
    if let Some(hit) = ART_ACCENT.with(|c| {
        c.borrow().as_ref().filter(|(h, _)| h == hash).map(|(_, a)| *a)
    }) {
        return hit;
    }
    let acc = comp.downsample_4x4(bytes?).and_then(|px| accent_from_4x4(&px));
    ART_ACCENT.with(|c| *c.borrow_mut() = Some((hash.to_string(), acc)));
    acc
}

/// Inputs of [`CompactFx::compute`].
pub struct FxInput<'a> {
    pub hud: bool,
    pub popup: bool,
    pub music: bool,
    pub minimal: bool,
    pub playing: bool,
    /// Line shown beside the art (see [`display_line`]).
    pub display: &'a str,
    pub t: f32,
    pub art_accent: Option<Rgba>,
    /// F4: smoothed real audio level 0..1 (None = synthetic equalizer only).
    pub pulse: Option<f32>,
}

/// Per-frame animated values of the compact island.
#[derive(Debug, Clone)]
pub struct CompactFx {
    /// Cross-dissolve weights (0..1) per layout.
    pub w_idle: f32,
    pub w_minimal: f32,
    pub w_music: f32,
    pub w_hud: f32,
    pub w_popup: f32,
    /// Icon pop scale (POP_FROM -> 1 with overshoot).
    pub hud_pop: f32,
    pub popup_pop: f32,
    /// Equalizer bar levels (spring-chased, may under/overshoot slightly).
    pub eq: [f32; 4],
    /// Lyric slide progress 0 -> 1 and the previous line.
    pub lyric_t: f32,
    pub lyric_prev: String,
    pub accent: Rgba,
}

impl Default for CompactFx {
    fn default() -> Self {
        Self {
            w_idle: 1.0,
            w_minimal: 0.0,
            w_music: 0.0,
            w_hud: 0.0,
            w_popup: 0.0,
            hud_pop: 1.0,
            popup_pop: 1.0,
            eq: [0.0; 4],
            lyric_t: 1.0,
            lyric_prev: String::new(),
            accent: crate::render::tokens::colors::PINK,
        }
    }
}

impl CompactFx {
    /// Read/advance every keyed spring the compact island needs (call once per frame).
    pub fn compute(m: &mut Motion, i: &FxInput<'_>) -> Self {
        let st = choose_state(i.hud, i.popup, i.music, i.minimal);
        let mut w = |key: &str, s: CState| {
            m.spring(key, (st == s) as u8 as f32, MotionPreset::Content).clamp(0.0, 1.0)
        };
        let (w_idle, w_minimal, w_music, w_hud, w_popup) = (
            w("c.idle", CState::Idle),
            w("c.minimal", CState::Minimal),
            w("c.music", CState::Music),
            w("c.hud", CState::Hud),
            w("c.popup", CState::Popup),
        );
        // Icon pop: rests at POP_FROM while hidden, so showing springs POP_FROM -> 1 (Bump overshoots).
        let hud_pop = m.spring("c.hud_pop", if i.hud { 1.0 } else { cl::POP_FROM }, MotionPreset::Bump);
        let popup_pop =
            m.spring("c.popup_pop", if i.popup { 1.0 } else { cl::POP_FROM }, MotionPreset::Bump);

        let slot = (i.t.max(0.0) / cl::EQ_STEP_SECS) as u32;
        let mut eq = [0.0; 4];
        for (b, e) in eq.iter_mut().enumerate() {
            let target = match (i.playing, i.pulse) {
                (false, _) => 0.0,
                (true, None) => eq_target(slot, b),
                // Keep the pseudo-random look, scale its amplitude by the real level.
                (true, Some(l)) => {
                    (eq_target(slot, b) * (0.25 + 0.75 * l.clamp(0.0, 1.0))).max(cl::EQ_MIN_LEVEL)
                }
            };
            *e = m.spring(&format!("c.eq{b}"), target, MotionPreset::Press);
        }

        let lyric_prev = LYRIC.with(|l| {
            let mut l = l.borrow_mut();
            if l.0 != i.display {
                l.1 = std::mem::take(&mut l.0);
                l.0 = i.display.to_string();
                m.snap("c.lyric", 0.0);
            }
            l.1.clone()
        });
        let lyric_t = m.spring("c.lyric", 1.0, MotionPreset::Content).clamp(0.0, 1.0);

        Self {
            w_idle,
            w_minimal,
            w_music,
            w_hud,
            w_popup,
            hud_pop,
            popup_pop,
            eq,
            lyric_t,
            lyric_prev,
            accent: i.art_accent.unwrap_or(crate::render::tokens::colors::PINK),
        }
    }
}

/// Transient high-energy mascot reactions triggered by system events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MascotReaction {
    /// Wide sparkling eyes (charger connected, notification, Bluetooth connected).
    Sparkle,
    /// Wide cute asymmetrical surprised eyes (volume/brightness hit 0% or 100%).
    Surprised,
}

/// Snapshot of state needed to render the compact pill.
pub struct CompactViewModel<'a> {
    pub settings: &'a SettingsState,
    pub media: &'a MediaState,
    pub battery: &'a BatteryStatus,
    pub active_hud: Option<&'a HudEventPayload>,
    pub active_popup: Option<&'a PopupEventPayload>,
    pub hud_level_anim: f32,
    pub synced_lyric_line: Option<&'a str>,
    pub clock_text: &'a str,
    pub date_text: &'a str,
    pub anim_time_secs: f32,
    pub opacity: f32,
    /// Water / tasks status-ring progress `(0..=1, color)`; None draws the battery ring.
    pub ring_progress: Option<(f32, crate::render::tokens::Rgba)>,
    /// Remaining Pomodoro time shown in place of the date while the timer runs.
    pub focus_label: Option<&'a str>,
    /// Adaptive 2 px micro-progress strip `(fraction 0..=1, color)` along the bottom of minimal idle.
    pub idle_progress: Option<(f32, crate::render::tokens::Rgba)>,
    /// Compact system telemetry text (e.g. `"CPU 18% · ↓1.2M"`) when `general.compact_sys_pulse` is on.
    pub sys_pulse_text: Option<&'a str>,
    /// Crossfade weight per `Mood::ALL` entry (sums ~1); None = classic mascot (moods off).
    pub mood_w: Option<[f32; 6]>,
    /// True when Caffeine keep-awake mode is active (draws subtle amber indicator dot on idle).
    pub caffeine_active: bool,
    /// True when Full Mascot Idle mode is active (pure glowing Cozmo/Emo face filling the capsule).
    pub mascot_idle: bool,
    /// True when cursor is hovering over the compact island (triggers Happy `^ ^` eyes).
    pub pointer_inside: bool,
    /// Normalized cursor gaze `(-1..=1, -1..=1)` when cursor is near the Notch.
    pub mascot_gaze: (f32, f32),
    /// Active transient mascot reaction and its normalized intensity `0..=1`.
    pub mascot_reaction: Option<(MascotReaction, f32)>,
    pub fx: &'a CompactFx,
}

/// Parse a `#RRGGBB` (or `RRGGBB`) hex color string into an opaque [`Rgba`].
pub fn parse_hex_rgba(hex: &str) -> Option<Rgba> {
    let s = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some(Rgba::new(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0))
}

/// Live Activity (F2) draw input.
pub struct ActivityView<'a> {
    pub label: &'a str,
    pub value: Option<u8>,
    /// Countdown seconds left (G6); shown as `m:ss` instead of `NN%`.
    pub remaining: Option<u64>,
    pub state: crate::services::activities::ActState,
    /// Other concurrent activities (`+N` badge).
    pub extra: usize,
    /// Done/Failed icon pop scale (0.8 -> 1 with overshoot).
    pub pop: f32,
    pub anim_time_secs: f32,
    pub reduced_motion: bool,
    pub opacity: f32,
}

#[cfg(windows)]
pub use win::{idle_face_rests, control_button, draw_activity, draw_art, draw_compact_pill, put};

#[cfg(windows)]
mod win {
    use super::*;
    use crate::render::compositor::{rect, squircle_path, Align, LayerFx, NativeCompositor};
    use crate::render::icons::{self, Icon, SymbolEffect};
    use crate::render::motion::{enter, spring_in, swell, CARD_SETTLED};
    use crate::render::tokens::{colors, icon_size, NotchTheme, NotchThemeId, TextStyle};
    use crate::render::ui_expanded::HitRect;
    use windows::core::Interface;
    use windows::Foundation::Numerics::Matrix3x2;
    use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
    use windows::Win32::Graphics::Direct2D::{
        ID2D1Bitmap, ID2D1Geometry, ID2D1Layer, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        D2D1_INTERPOLATION_MODE_LINEAR, D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};

    /// The icon for a symbol that would otherwise be drawn as a letter.
    fn symbol_icon(c: char) -> Option<Icon> {
        match c {
            '\u{2191}' => Some(Icon::ArrowUp),
            '\u{2193}' => Some(Icon::ArrowDown),
            '\u{2192}' => Some(Icon::ArrowRight),
            '\u{266A}' => Some(Icon::MusicNote),
            _ => None,
        }
    }

    /// One line of text centered on `cy`. Arrows and notes in it are drawn as icons.
    #[allow(clippy::too_many_arguments)]
    pub fn put(
        comp: &NativeCompositor,
        s: &str,
        style: TextStyle,
        (l, r): (f32, f32),
        cy: f32,
        color: Rgba,
        alpha: f32,
        align: Align,
        tnum: bool,
    ) {
        let rc = rect(l, cy - 12.0, r.max(l + 2.0), cy + 12.0);
        let c = color.fade(alpha);
        if s.contains(|ch| symbol_icon(ch).is_some()) {
            let size = style.token().size;
            // Each run is text, or one symbol. Spaces at its ends are not measured, so add them back.
            let space = size * 0.28;
            let mut runs: Vec<(&str, f32, Option<Icon>)> = Vec::new();
            for part in s.split_inclusive(|ch| symbol_icon(ch).is_some()) {
                let symbol = part.char_indices().next_back().and_then(|(i, ch)| symbol_icon(ch).map(|ic| (i, ic)));
                let text = &part[..symbol.map_or(part.len(), |(i, _)| i)];
                if !text.is_empty() {
                    let spaces = text.len() - text.trim_matches(' ').len();
                    let w = comp.measure_text(text.trim_matches(' '), style, tnum).ceil() + spaces as f32 * space;
                    runs.push((text, w, None));
                }
                if let Some((_, ic)) = symbol {
                    runs.push(("", size, Some(ic)));
                }
            }
            let total: f32 = runs.iter().map(|(_, w, _)| w).sum();
            // Too long: the plain text below ends in an ellipsis.
            if total <= r - l {
                let mut x = match align {
                    Align::Leading => l,
                    Align::Center => (l + r - total) * 0.5,
                    Align::Trailing => r - total,
                };
                for (text, w, icon) in runs {
                    if let Some(ic) = icon {
                        icons::draw(comp, ic, (x + w * 0.5, cy), size * 0.9, color, alpha);
                    } else {
                        let lead = (text.len() - text.trim_start_matches(' ').len()) as f32 * space;
                        put(comp, text.trim_matches(' '), style, (x + lead, x + w + 2.0), cy, color, alpha, Align::Leading, tnum);
                    }
                    x += w;
                }
                return;
            }
        }
        if tnum {
            comp.text_tnum(s, style, rc, c, align);
        } else {
            comp.text(s, style, rc, c, align);
        }
    }

    pub fn draw_compact_pill(
        comp: &NativeCompositor,
        pill: &PillRect,
        vm: &CompactViewModel<'_>,
        album_art: Option<&ID2D1Bitmap>,
    ) {
        if vm.opacity <= 0.02 {
            return;
        }
        let alpha = vm.opacity.clamp(0.0, 1.0);
        let theme = comp.notch_theme(&vm.settings.appearance);
        let fx = vm.fx;
        let center = (pill.left + pill.width * 0.5, pill.top + pill.height * 0.5);
        // Cross-dissolve: opacity + scale 0.9 -> 1 about the shell center.
        let layer = |w: f32| {
            LayerFx::new(w, cl::DISSOLVE_SCALE + (1.0 - cl::DISSOLVE_SCALE) * w, (0.0, 0.0), 0.0, center)
        };

        if let Some(h) = vm.active_hud {
            LAST_HUD.with(|c| *c.borrow_mut() = Some(h.clone()));
        }
        if let Some(p) = vm.active_popup {
            LAST_POPUP.with(|c| ShownPopup::show(&mut c.borrow_mut(), p, vm.anim_time_secs));
        }

        if fx.w_hud > 0.02 {
            if let Some(h) = LAST_HUD.with(|c| c.borrow().clone()) {
                comp.with_layer(layer(fx.w_hud), |c| draw_hud(c, pill, vm, &theme, &h, alpha));
            }
        }
        if fx.w_popup > 0.02 {
            if let Some(p) = LAST_POPUP.with(|c| c.borrow().clone()) {
                let t = if comp.reduced_motion.get() { CARD_SETTLED } else { vm.anim_time_secs - p.since };
                comp.with_layer(layer(fx.w_popup), |c| draw_popup(c, pill, vm, &theme, &p.payload, alpha, t));
            }
        }
        if fx.w_music > 0.02 {
            comp.with_layer(layer(fx.w_music), |c| draw_music(c, pill, vm, &theme, album_art, alpha));
        }
        if fx.w_minimal > 0.02 {
            comp.with_layer(layer(fx.w_minimal), |c| draw_minimal(c, pill, vm, &theme, alpha));
        }
        if fx.w_idle > 0.02 {
            comp.with_layer(layer(fx.w_idle), |c| draw_idle(c, pill, vm, &theme, alpha));
        }
    }

    /// Live Activity: leading ring (spinner when no value) + label + `NN%` + `+N` badge.
    pub fn draw_activity(comp: &NativeCompositor, pill: &PillRect, v: &ActivityView<'_>) {
        use crate::services::activities::ActState;
        let alpha = v.opacity.clamp(0.0, 1.0);
        if alpha <= 0.02 {
            return;
        }
        let cy = cy_of(pill);
        let right = pill.right() - cl::INSET;
        let mut x = pill.left + cl::INSET;
        let (rcx, r) = (x + cl::RING_R, cl::RING_R - cl::RING_W * 0.5);
        let done = v.state == ActState::Done;
        let failed = v.state == ActState::Failed;
        let frac = if done || failed {
            1.0
        } else if let Some(p) = v.value {
            p as f32 / 100.0
        } else if v.reduced_motion {
            0.3
        } else {
            // Indeterminate: the arc sweeps 0 -> full on an ease-in-out loop.
            let ph = (v.anim_time_secs / 1.4).fract();
            0.5 - 0.5 * (ph * std::f32::consts::TAU).cos()
        };
        let col = if done {
            colors::GREEN
        } else if failed {
            colors::RED
        } else {
            colors::CYAN
        };
        unsafe {
            crate::render::pages::common::draw_arc_ring(comp, rcx, cy, r, cl::RING_W, frac, col, alpha);
        }
        if done {
            icons::draw_animated(
                comp,
                Icon::Check,
                (rcx, cy),
                cl::RING_R * 1.5,
                col,
                alpha,
                SymbolEffect::DrawOn(v.pop.clamp(0.0, 1.0)),
                0.0,
                v.reduced_motion,
            );
        } else if failed {
            let d = r * 0.42 * v.pop;
            comp.stroke_polyline(&[(rcx - d, cy - d), (rcx + d, cy + d)], 1.6, col.fade(alpha), false);
            comp.stroke_polyline(&[(rcx - d, cy + d), (rcx + d, cy - d)], 1.6, col.fade(alpha), false);
        }
        x += cl::RING_R * 2.0 + cl::GAP;

        let mut r_edge = right;
        if v.extra > 0 {
            let badge = format!("+{}", v.extra);
            let w = comp.measure_text(&badge, TextStyle::Caption, true).ceil() + 2.0;
            put(comp, &badge, TextStyle::Caption, (r_edge - w, r_edge), cy, colors::TEXT_SECONDARY, alpha, Align::Trailing, true);
            r_edge -= w + cl::GAP;
        }
        let trailing = match (v.state, v.value) {
            (ActState::Running, _) if v.remaining.is_some() => {
                let s = v.remaining.unwrap_or(0);
                Some(if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) })
            }
            // Done / Failed show only their icon: a stale "40%" next to a check reads wrong.
            (ActState::Running, Some(p)) => Some(format!("{p}%")),
            _ => None,
        };
        if let Some(t) = trailing {
            let w = comp.measure_text(&t, TextStyle::Compact, true).ceil() + 2.0;
            put(comp, &t, TextStyle::Compact, (r_edge - w, r_edge), cy, colors::TEXT_SECONDARY, alpha, Align::Trailing, true);
            r_edge -= w + cl::GAP;
        }
        put(comp, v.label, TextStyle::Compact, (x, r_edge), cy, colors::TEXT_PRIMARY, alpha, Align::Leading, false);
    }

    fn cy_of(pill: &PillRect) -> f32 {
        pill.top + pill.height * 0.5
    }

    // ------------------------------------------------------------------ idle / minimal

    fn draw_caffeine_dot(comp: &NativeCompositor, pill: &PillRect, alpha: f32) {
        let cx = pill.right() - 9.0;
        let cy = pill.top + 8.5;
        comp.fill_squircle((cx - 4.0, cy - 4.0, cx + 4.0, cy + 4.0), 4.0, colors::ORANGE.with_alpha(0.28).fade(alpha));
        comp.fill_squircle((cx - 2.0, cy - 2.0, cx + 2.0, cy + 2.0), 2.0, colors::ORANGE.fade(alpha));
    }

    fn draw_idle(comp: &NativeCompositor, pill: &PillRect, vm: &CompactViewModel<'_>, theme: &NotchTheme, alpha: f32) {
        if vm.mascot_idle {
            draw_full_mascot_idle(comp, pill, vm, theme, alpha);
            return;
        }
        let cy = cy_of(pill);
        let right = pill.right() - cl::INSET;
        let g = &vm.settings.general;
        let mut x = pill.left + cl::INSET;

        if vm.caffeine_active {
            draw_caffeine_dot(comp, pill, alpha);
        }

        if let Some(label) = vm.focus_label {
            // Live activity: activity icon leading, timer trailing, both in the accent color.
            icons::draw(comp, Icon::Timer, (x + icon_size::COMPACT * 0.5, cy), icon_size::COMPACT, colors::ORANGE, alpha);
            x += icon_size::COMPACT + cl::GAP;
            if g.show_clock {
                put(comp, vm.clock_text, TextStyle::Compact, (x, x + 56.0), cy, theme.text_secondary, alpha, Align::Leading, true);
            }
            put(comp, label, TextStyle::Compact, (x, right), cy, colors::ORANGE, alpha, Align::Trailing, true);
            return;
        }

        if g.status_ring != "none" {
            let d = cl::RING_R * 2.0;
            let (frac, col) = vm.ring_progress.unwrap_or_else(|| battery_ring(vm.battery));
            unsafe {
                crate::render::pages::common::draw_arc_ring(
                    comp,
                    x + cl::RING_R,
                    cy,
                    cl::RING_R - cl::RING_W * 0.5,
                    cl::RING_W,
                    frac,
                    col,
                    alpha,
                );
            }
            x += d + cl::GAP;
        }
        if g.compact_sys_pulse {
            if let Some(tp) = vm.sys_pulse_text {
                put(comp, tp, TextStyle::Caption, (x, right), cy, theme.text_primary, alpha, Align::Center, true);
                return;
            }
        }
        if g.show_clock && g.mascot {
            // Symmetrical Dynamic Island layout: battery ring left, clock dead-center, mascot right.
            let pad = (x - pill.left).max(26.0);
            put(
                comp,
                vm.clock_text,
                TextStyle::Compact,
                (pill.left + pad, pill.right() - pad),
                cy,
                theme.text_primary,
                alpha,
                Align::Center,
                true,
            );
            match vm.mood_w {
                Some(w) => draw_mascot_moods(comp, right - 8.0, cy, vm.anim_time_secs, theme, alpha, &w),
                None => draw_mascot(comp, right - 8.0, cy, vm.anim_time_secs, theme, alpha),
            }
        } else {
            let mut clock_end = x;
            if g.show_clock {
                let w = comp.measure_text(vm.clock_text, TextStyle::Compact, true).ceil() + 2.0;
                put(comp, vm.clock_text, TextStyle::Compact, (x, x + w), cy, theme.text_primary, alpha, Align::Leading, true);
                clock_end = x + w + cl::GAP;
            }
            if g.mascot {
                match vm.mood_w {
                    Some(w) => draw_mascot_moods(comp, right - 8.0, cy, vm.anim_time_secs, theme, alpha, &w),
                    None => draw_mascot(comp, right - 8.0, cy, vm.anim_time_secs, theme, alpha),
                }
            } else if g.show_clock {
                put(comp, vm.date_text, TextStyle::Compact, (clock_end, right), cy, theme.text_secondary, alpha, Align::Trailing, false);
            }
        }
    }

    /// `(fraction, color)` of the battery status ring.
    fn battery_ring(b: &BatteryStatus) -> (f32, Rgba) {
        let col = if b.charging {
            colors::GREEN
        } else if b.percent <= 20 {
            colors::RED
        } else if b.percent <= 45 {
            colors::ORANGE
        } else {
            colors::GREEN
        };
        ((b.percent as f32 / 100.0).clamp(0.0, 1.0), col)
    }

    fn draw_minimal(comp: &NativeCompositor, pill: &PillRect, vm: &CompactViewModel<'_>, theme: &NotchTheme, alpha: f32) {
        let has_strip = vm.settings.appearance.idle_progress_strip && vm.idle_progress.is_some();
        let cy = cy_of(pill) - if has_strip { 1.0 } else { 0.0 };
        if vm.settings.general.compact_sys_pulse {
            if let Some(tp) = vm.sys_pulse_text {
                put(
                    comp,
                    tp,
                    TextStyle::Caption,
                    (pill.left + 8.0, pill.right() - 8.0),
                    cy,
                    theme.text_primary,
                    alpha,
                    Align::Center,
                    true,
                );
            }
        } else {
            let tw = comp.measure_text(vm.clock_text, TextStyle::Compact, true).ceil() + 2.0;
            let total = icon_size::INLINE + cl::GAP * 0.75 + tw;
            let x0 = pill.left + (pill.width - total) * 0.5;
            let clock_ic_col = if theme.id == NotchThemeId::Custom {
                theme.accent.with_alpha(0.92)
            } else {
                theme.text_tertiary
            };
            icons::draw(comp, Icon::Clock, (x0 + icon_size::INLINE * 0.5, cy), icon_size::INLINE, clock_ic_col, alpha);
            let tx = x0 + icon_size::INLINE + cl::GAP * 0.75;
            put(comp, vm.clock_text, TextStyle::Compact, (tx, tx + tw), cy, theme.text_primary, alpha, Align::Leading, true);
        }
        if let Some((frac, col)) = vm.idle_progress.filter(|_| vm.settings.appearance.idle_progress_strip) {
            let bar_l = pill.left + 10.0;
            let bar_r = pill.right() - 10.0;
            let bar_t = pill.bottom() - 3.0;
            if bar_r > bar_l + 4.0 {
                comp.fill_squircle((bar_l, bar_t, bar_r, bar_t + 2.0), 1.0, theme.track_bg.fade(alpha * 0.65));
                let fw = ((bar_r - bar_l) * frac.clamp(0.0, 1.0)).max(2.0);
                let strip_col = if theme.id == NotchThemeId::Custom { theme.accent } else { col };
                comp.fill_squircle((bar_l, bar_t, bar_l + fw, bar_t + 2.0), 1.0, strip_col.fade(alpha));
            }
        }
        if vm.caffeine_active {
            draw_caffeine_dot(comp, pill, alpha);
        }
    }

    /// Smooth cubic step for autonomous eye glances.
    fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
        let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// Autonomous organic glance `(gx, gy)` in `-1..=1` when cursor is not nearby.
    fn auto_glance(t: f32) -> (f32, f32) {
        let cycle = t % 12.0;
        let gx = if cycle < 2.4 {
            0.0
        } else if cycle < 3.0 {
            smoothstep(2.4, 3.0, cycle) * 0.78
        } else if cycle < 4.6 {
            0.78
        } else if cycle < 5.2 {
            (1.0 - smoothstep(4.6, 5.2, cycle)) * 0.78
        } else if cycle < 7.6 {
            0.0
        } else if cycle < 8.2 {
            -smoothstep(7.6, 8.2, cycle) * 0.72
        } else if cycle < 9.6 {
            -0.72
        } else if cycle < 10.2 {
            -(1.0 - smoothstep(9.6, 10.2, cycle)) * 0.72
        } else {
            0.0
        };
        let gy = (t * 0.55).sin() * 0.14;
        (gx, gy)
    }

    /// Natural non-robotic blink openness in `0.10..=1.0` (periodic blink + occasional double-blink).
    fn natural_blink(t: f32) -> f32 {
        let pulse = |phase: f32, dur: f32| -> f32 {
            if phase < dur {
                let u = phase / dur;
                1.0 - 0.90 * (u * std::f32::consts::PI).sin()
            } else {
                1.0
            }
        };
        let b1 = pulse(t % 3.7, 0.16);
        let b2 = pulse((t + 0.24) % 11.1, 0.14);
        b1.min(b2)
    }

    /// Whether the idle face only breathes from just before `t` until `ahead` seconds after it, with
    /// no blink or glance.
    pub fn idle_face_rests(t: f32, ahead: f32) -> bool {
        // Closer together than the shortest blink, so none falls in between.
        let mut around = [-0.05, 0.0, ahead * 0.5, ahead].map(|d| (t + d).max(0.0)).into_iter();
        let gaze = auto_glance(t).0;
        around.all(|t| natural_blink(t) > 0.999 && (auto_glance(t).0 - gaze).abs() < 0.001)
    }

    /// Draw a luminous glowing squircle eye with layered ambient halo and crisp specular inner core.
    fn draw_glow_eye(
        comp: &NativeCompositor,
        cx: f32,
        cy: f32,
        w: f32,
        h: f32,
        radius: f32,
        col: Rgba,
        alpha: f32,
    ) {
        let hw = w * 0.5;
        let hh = h * 0.5;
        let r = radius.min(hw).min(hh).max(1.0);
        // 3-pass soft ambient glow (no heavy shader needed, pure D2D vector bloom).
        for (pad, ga) in [(9.0_f32, 0.06_f32), (5.0, 0.13), (2.2, 0.24)] {
            comp.fill_squircle(
                (cx - hw - pad, cy - hh - pad * 0.8, cx + hw + pad, cy + hh + pad * 0.8),
                (r + pad * 0.7).min(hw + pad).min(hh + pad * 0.8),
                col.fade(alpha * ga),
            );
        }
        // Main luminous eye body.
        comp.fill_squircle((cx - hw, cy - hh, cx + hw, cy + hh), r, col.fade(alpha * 0.96));
        // Subtle bright inner core highlight near the top for OLED/Liquid Glass depth.
        if h >= 6.0 && w >= 10.0 {
            let iw = (w - 6.0).max(4.0);
            let ih = (h * 0.36).clamp(2.0, 6.0);
            let iy = cy - hh + 2.2 + ih * 0.5;
            comp.fill_squircle(
                (cx - iw * 0.5, iy - ih * 0.5, cx + iw * 0.5, iy + ih * 0.5),
                (ih * 0.5).min(iw * 0.5),
                Rgba::new(1.0, 1.0, 1.0, 0.30 * alpha),
            );
        }
    }

    /// Draw a 4-point twinkling star sparkle inside an excited eye.
    fn draw_star_sparkle(comp: &NativeCompositor, cx: f32, cy: f32, r: f32, alpha: f32) {
        if r <= 0.8 || alpha <= 0.02 {
            return;
        }
        let inner = r * 0.28;
        let pts = [
            (cx, cy - r),
            (cx + inner, cy - inner),
            (cx + r, cy),
            (cx + inner, cy + inner),
            (cx, cy + r),
            (cx - inner, cy + inner),
            (cx - r, cy),
            (cx - inner, cy - inner),
        ];
        comp.fill_polygon(&pts, Rgba::new(1.0, 1.0, 1.0, 0.92 * alpha), 1.0);
    }

    /// Full Mascot Idle Dynamic Island: pure glowing Emo/Cozmo-style expressive eyes filling
    /// the normal Dynamic Island capsule with natural blinking, gaze tracking, hover joy,
    /// focus/sleepy moods, and sparkle/surprised reactions.
    fn draw_full_mascot_idle(
        comp: &NativeCompositor,
        pill: &PillRect,
        vm: &CompactViewModel<'_>,
        theme: &NotchTheme,
        alpha: f32,
    ) {
        let calm = comp.reduced_motion.get();
        let t = if calm { 0.0 } else { vm.anim_time_secs };
        let cx = pill.left + pill.width * 0.5;
        let cy = cy_of(pill);

        // Resolve mood weights (Idle, Sleepy, Focus, Happy, Thirsty, Music).
        let (w_sleepy, w_focus, w_happy_mood) = match vm.mood_w {
            Some(w) => (w[1], w[2], w[3]),
            None => (0.0, 0.0, 0.0),
        };
        let reaction = vm.mascot_reaction;
        let is_sparkle = matches!(reaction, Some((MascotReaction::Sparkle, s)) if s > 0.05);
        let is_surprised = matches!(reaction, Some((MascotReaction::Surprised, s)) if s > 0.05);
        let is_happy = !is_sparkle && !is_surprised && (vm.pointer_inside || w_happy_mood > 0.55);
        let is_sleepy = !is_sparkle && !is_surprised && !is_happy && w_sleepy > 0.45;
        let is_focus = !is_sparkle && !is_surprised && !is_happy && !is_sleepy && w_focus > 0.45;

        // Luminous eye accent color per expression.
        let base_col = if theme.id == NotchThemeId::Custom {
            theme.accent
        } else {
            Rgba::hex(0x38BDF8, 1.0)
        };
        let col = if is_sparkle {
            Rgba::hex(0x34D399, 1.0)
        } else if is_surprised {
            Rgba::hex(0x7DD3FC, 1.0)
        } else if is_happy {
            Rgba::hex(0x67E8F9, 1.0)
        } else if is_focus {
            Rgba::hex(0x818CF8, 1.0)
        } else {
            base_col
        };

        // Cursor gaze takes priority when cursor is near; otherwise gentle autonomous glances.
        let (auto_gx, auto_gy) = if calm || is_sleepy { (0.0, 0.0) } else { auto_glance(t) };
        let cursor_mag = (vm.mascot_gaze.0 * vm.mascot_gaze.0 + vm.mascot_gaze.1 * vm.mascot_gaze.1).sqrt();
        let (gx, gy) = if cursor_mag > 0.04 && !is_sleepy {
            vm.mascot_gaze
        } else {
            (auto_gx, auto_gy)
        };
        let ox = gx * 8.5;
        let oy = gy * 2.4;
        let breathe = if calm { 0.0 } else { (t * 2.1).sin() * 0.65 };
        let eye_sep = 23.0;

        // 1. Happy (Hover) -> joyful glowing upward arcs (^ ^) with soft bounce.
        if is_happy {
            let bounce = if calm { 0.0 } else { -(t * 7.2).sin().abs() * 1.4 };
            let y_base = cy + bounce + 2.5;
            for side in [-1.0_f32, 1.0] {
                let ex = cx + side * eye_sep + ox * 0.35;
                let mut pts = [(0.0_f32, 0.0_f32); 9];
                for (i, p) in pts.iter_mut().enumerate() {
                    let u = (i as f32 / 8.0) * 2.0 - 1.0; // -1..1
                    let px = ex + u * 10.5;
                    let py = y_base - (1.0 - u * u) * 7.5;
                    *p = (px, py);
                }
                // Soft ambient glow behind the arc.
                comp.stroke_polyline(&pts, 11.0, col.fade(alpha * 0.14), false);
                comp.stroke_polyline(&pts, 6.5, col.fade(alpha * 0.28), false);
                comp.stroke_polyline(&pts, 3.6, col.fade(alpha * 0.96), false);
                comp.stroke_polyline(&pts, 1.4, Rgba::new(1.0, 1.0, 1.0, 0.45 * alpha), false);
            }
            return;
        }

        // 2. Sleepy -> half-closed drooping glowing eyes + floating soft "z".
        if is_sleepy {
            let slow_bob = if calm { 0.0 } else { (t * 1.2).sin() * 0.7 };
            let ey = cy + 1.8 + slow_bob;
            for side in [-1.0_f32, 1.0] {
                let ex = cx + side * eye_sep;
                draw_glow_eye(comp, ex, ey, 21.5, 6.2, 3.1, col, alpha * 0.80);
            }
            // Soft floating "z" drifting up-right.
            let p = if calm { 0.45 } else { (t * 0.42) % 1.0 };
            let za = alpha * (p * std::f32::consts::PI).sin() * 0.85;
            let zx = cx + eye_sep + 15.0 + p * 5.0;
            let zy = cy - 4.0 - p * 6.5;
            let s = 2.0 + p * 1.1;
            comp.stroke_polyline(
                &[(zx - s, zy - s), (zx + s, zy - s), (zx - s, zy + s), (zx + s, zy + s)],
                1.2,
                col.fade(za),
                false,
            );
            return;
        }

        // 3. Sparkle (Charger / Notification / BT Connect) -> wide bright eyes with twinkling stars.
        if is_sparkle {
            let pulse = if calm { 1.0 } else { 1.0 + (t * 9.0).sin() * 0.05 };
            let ey = cy + oy * 0.4;
            for side in [-1.0_f32, 1.0] {
                let ex = cx + side * eye_sep + ox * 0.5;
                draw_glow_eye(comp, ex, ey, 22.5 * pulse, 18.0 * pulse, 6.5, col, alpha);
                let star_r = 4.2 + if calm { 0.0 } else { (t * 11.0 + side).sin() * 0.9 };
                draw_star_sparkle(comp, ex - 2.5, ey - 2.0, star_r, alpha);
                draw_star_sparkle(comp, ex + 4.5, ey + 3.2, star_r * 0.48, alpha * 0.85);
            }
            return;
        }

        // 4. Surprised (Volume / Brightness bound) -> cute asymmetrical wide eyes.
        if is_surprised {
            let pop = if calm { 1.0 } else { 1.0 + (t * 14.0).sin() * 0.04 };
            let ey = cy - 0.5;
            draw_glow_eye(comp, cx - eye_sep + ox * 0.3, ey, 22.0 * pop, 19.0 * pop, 7.0, col, alpha);
            draw_glow_eye(comp, cx + eye_sep + ox * 0.3, ey + 0.6, 17.5 * pop, 14.5 * pop, 5.8, col, alpha);
            return;
        }

        // 5. Focus (Pomodoro) & Default Idle/Glance -> expressive blinking squircle eyes.
        let blink = if calm { 1.0 } else { natural_blink(t) };
        let base_w = if is_focus { 22.5 } else { 21.0 };
        let base_h = if is_focus { 11.0 } else { 16.5 };
        let base_r = if is_focus { 4.2 } else { 6.2 };

        for side in [-1.0_f32, 1.0] {
            // Subtle perspective scale: the eye toward the gaze direction grows slightly.
            let persp = 1.0 + (gx * side) * 0.06;
            let w = base_w * persp;
            let h = (base_h * persp * blink).max(2.2);
            let ex = cx + side * eye_sep + ox;
            let ey = cy + oy + breathe;
            draw_glow_eye(comp, ex, ey, w, h, base_r, col, alpha);
        }
    }

    /// Flat vector buddy: solid accent capsule with contrast eyes (no outline), gentle bob + blink.
    fn draw_mascot(comp: &NativeCompositor, cx: f32, cy: f32, t: f32, theme: &NotchTheme, alpha: f32) {
        let y = cy + (t * 2.4).sin() * 0.9;
        comp.fill_squircle((cx - 8.0, y - 6.5, cx + 8.0, y + 6.5), 6.0, theme.accent.fade(0.95 * alpha));
        let eye_ry = if t % 4.5 > 4.35 { 0.45 } else { 1.5 };
        for dx in [-2.8_f32, 2.8] {
            comp.fill_squircle(
                (cx + dx - 1.3, y - 0.5 - eye_ry, cx + dx + 1.3, y - 0.5 + eye_ry),
                1.3,
                theme.on_accent.fade(alpha),
            );
        }
    }

    /// Mascot with per-mood expressions crossfaded by `w` (indexed like `Mood::ALL`).
    fn draw_mascot_moods(comp: &NativeCompositor, cx: f32, cy: f32, t: f32, theme: &NotchTheme, alpha: f32, w: &[f32; 6]) {
        let calm = comp.reduced_motion.get();
        let (w_idle, w_sleepy, w_focus, w_happy, w_thirsty, w_music) = (w[0], w[1], w[2], w[3], w[4], w[5]);
        let mut y = cy + (t * 2.4).sin() * 0.9;
        if !calm {
            y -= w_happy * (t * 9.0).sin().abs() * 2.4;
            y += w_music * (t * 6.0).sin() * 1.2;
        }
        comp.fill_squircle((cx - 8.0, y - 6.5, cx + 8.0, y + 6.5), 6.0, theme.accent.fade(0.95 * alpha));
        let ink = theme.on_accent;
        let eye = |ry: f32, rx: f32, dy: f32, a: f32, dx: f32| {
            if a > 0.01 {
                comp.fill_squircle(
                    (cx + dx - rx, y + dy - ry, cx + dx + rx, y + dy + ry),
                    rx.min(ry),
                    ink.fade(alpha * a),
                );
            }
        };
        let line = |pts: &[(f32, f32)], a: f32| {
            if a > 0.01 {
                comp.stroke_polyline(pts, 1.1, ink.fade(alpha * a), false);
            }
        };
        let open = w_idle + w_music;
        let blink = if t % 4.5 > 4.35 { 0.45 } else { 1.5 };
        for dx in [-2.8_f32, 2.8] {
            let out = dx.signum(); // outer side of this eye
            eye(blink, 1.3, -0.5, open, dx); // idle / music
            eye(0.7, 1.5, -0.5, w_focus, dx); // narrowed
            eye(1.0, 1.3, 0.2, w_thirsty, dx); // droopy
            line(&[(cx + dx - 1.6, y - 0.4), (cx + dx + 1.6, y - 0.4)], w_sleepy); // closed
            line(&[(cx + dx - 1.6, y + 0.2), (cx + dx, y - 1.5), (cx + dx + 1.6, y + 0.2)], w_happy); // ^
            // Droopy brow: outer end lower.
            line(&[(cx + dx - out * 0.2, y - 2.6), (cx + dx + out * 2.0, y - 1.6)], w_thirsty * 0.8);
        }
        // Sleepy: "z" drifts up-right and fades.
        if w_sleepy > 0.01 {
            let p = if calm { 0.4 } else { (t * 0.5) % 1.0 };
            let a = w_sleepy * (p * std::f32::consts::PI).sin();
            let (zx, zy, s) = (cx + 3.0 + p * 3.0, y - 7.0 - p * 4.0, 1.4 + p * 0.8);
            comp.stroke_polyline(
                &[(zx - s, zy - s), (zx + s, zy - s), (zx - s, zy + s), (zx + s, zy + s)],
                0.9,
                theme.text_primary.fade(alpha * a),
                false,
            );
        }
        // Thirsty: tiny water drop.
        if w_thirsty > 0.01 {
            let (dx, dy) = (cx + 7.5, y - 6.0 + if calm { 0.0 } else { (t * 3.0).sin() * 0.6 });
            comp.fill_polygon(
                &[(dx, dy - 3.0), (dx + 1.7, dy), (dx + 1.5, dy + 1.4), (dx, dy + 2.0), (dx - 1.5, dy + 1.4), (dx - 1.7, dy)],
                colors::CYAN.fade(alpha * w_thirsty),
                1.0,
            );
        }
    }

    // ------------------------------------------------------------------ music

    fn draw_music(
        comp: &NativeCompositor,
        pill: &PillRect,
        vm: &CompactViewModel<'_>,
        theme: &NotchTheme,
        art: Option<&ID2D1Bitmap>,
        alpha: f32,
    ) {
        let fx = vm.fx;
        let cy = cy_of(pill);
        let left = pill.left + cl::INSET;
        let right = pill.right() - cl::INSET;
        let box_ = (left, cy - cl::LEADING * 0.5, left + cl::LEADING, cy + cl::LEADING * 0.5);
        match art {
            Some(bmp) => unsafe { draw_art(comp, bmp, box_, cl::ART_RADIUS, alpha) },
            None => {
                comp.fill_squircle(box_, cl::ART_RADIUS, theme.fill.fade(alpha));
                let eff = if vm.media.playing {
                    SymbolEffect::VariableWave
                } else {
                    SymbolEffect::None
                };
                icons::draw_animated(
                    comp,
                    Icon::MusicNote,
                    (left + cl::LEADING * 0.5, cy),
                    icon_size::INLINE,
                    theme.text_tertiary,
                    alpha,
                    eff,
                    vm.anim_time_secs,
                    comp.reduced_motion.get(),
                );
            }
        }

        // Trailing equalizer tinted by the Custom accent or album accent (dimmed while paused).
        let eq_w = 4.0 * 3.0 + 3.0 * 2.5;
        let eq_a = if vm.media.playing { 1.0 } else { 0.55 };
        let eq_col = if theme.id == NotchThemeId::Custom { theme.accent } else { fx.accent };
        icons::equalizer(comp, (right - eq_w * 0.5, cy), cl::EQ_MAX_H, fx.eq, eq_col, alpha * eq_a);

        // Normal compact music mode: album art + equalizer only.
        if !vm.settings.music.compact_lyrics {
            return;
        }

        // Lyric mode: current synced lyric / instrumental gap / title with 10 px slide-up + crossfade.
        let span = (left + cl::LEADING + cl::GAP, right - eq_w - cl::GAP);
        let cur = vm.synced_lyric_line.unwrap_or(&vm.media.title);
        let t = fx.lyric_t;
        if t >= 0.999 || fx.lyric_prev.is_empty() {
            put(comp, cur, TextStyle::Compact, span, cy, theme.text_primary, alpha, Align::Center, false);
        } else {
            let clip = rect(span.0, pill.top, span.1.max(span.0 + 2.0), pill.bottom());
            unsafe {
                comp.d2d_ctx.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            }
            let prev = LayerFx::new(cl::LYRIC_PREV_ALPHA * (1.0 - t), 1.0, (0.0, -cl::LYRIC_SLIDE * t), 0.0, (0.0, 0.0));
            comp.with_layer(prev, |c| {
                put(c, &fx.lyric_prev, TextStyle::Compact, span, cy, theme.text_primary, alpha, Align::Center, false)
            });
            let next = LayerFx::new(t, 1.0, (0.0, cl::LYRIC_SLIDE * (1.0 - t)), 0.0, (0.0, 0.0));
            comp.with_layer(next, |c| {
                put(c, cur, TextStyle::Compact, span, cy, theme.text_primary, alpha, Align::Center, false)
            });
            unsafe {
                comp.d2d_ctx.PopAxisAlignedClip();
            }
        }
    }

    /// Album art clipped to a squircle (geometric-mask layer + DrawBitmap).
    pub unsafe fn draw_art(
        comp: &NativeCompositor,
        bmp: &ID2D1Bitmap,
        r: (f32, f32, f32, f32),
        radius: f32,
        alpha: f32,
    ) {
        let dest = D2D_RECT_F { left: r.0, top: r.1, right: r.2, bottom: r.3 };
        with_clip(comp, r, radius, |c| {
            c.d2d_ctx.DrawBitmap(bmp, Some(&dest), alpha, D2D1_INTERPOLATION_MODE_LINEAR, None, None)
        });
    }

    /// Run `f` clipped to the squircle `r`.
    fn with_clip(comp: &NativeCompositor, r: (f32, f32, f32, f32), radius: f32, f: impl FnOnce(&NativeCompositor)) {
        let mask = comp
            .path_geometry(&squircle_path(r, [radius; 4], 0.0))
            .ok()
            .and_then(|g| g.cast::<ID2D1Geometry>().ok());
        let Some(mask) = mask else {
            return f(comp);
        };
        let params = D2D1_LAYER_PARAMETERS1 {
            contentBounds: D2D_RECT_F { left: -1.0e6, top: -1.0e6, right: 1.0e6, bottom: 1.0e6 },
            geometricMask: std::mem::ManuallyDrop::new(Some(mask)),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: 1.0,
            opacityBrush: std::mem::ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
        };
        unsafe {
            comp.d2d_ctx.PushLayer(&params, None::<&ID2D1Layer>);
            f(comp);
            comp.d2d_ctx.PopLayer();
        }
        drop(std::mem::ManuallyDrop::into_inner(params.geometricMask));
    }

    // ------------------------------------------------------------------ HUD / popup

    /// Draw `icon` popped to `scale` about its own center with an optional [`SymbolEffect`].
    #[allow(clippy::too_many_arguments)]
    fn pop_icon(
        comp: &NativeCompositor,
        icon: Icon,
        c: (f32, f32),
        scale: f32,
        color: Rgba,
        alpha: f32,
        effect: SymbolEffect,
        t: f32,
    ) {
        let reduced = comp.reduced_motion.get();
        comp.with_layer(LayerFx::new(1.0, scale, (0.0, 0.0), 0.0, c), |cc| {
            icons::draw_animated(cc, icon, c, icon_size::COMPACT, color, alpha, effect, t, reduced)
        });
    }

    fn draw_hud(
        comp: &NativeCompositor,
        pill: &PillRect,
        vm: &CompactViewModel<'_>,
        theme: &NotchTheme,
        hud: &HudEventPayload,
        alpha: f32,
    ) {
        let cy = cy_of(pill);
        let left = pill.left + cl::INSET;
        let right = pill.right() - cl::INSET;
        let muted = hud.kind == "volume" && (hud.muted == Some(true));
        let (icon, tint, fill) = match hud.kind.as_str() {
            "volume" if muted || hud.value <= 0.001 => (Icon::VolumeMute, colors::RED, theme.track_fill),
            "volume" => (Icon::Volume, theme.text_primary, theme.track_fill),
            "brightness" => (Icon::Brightness, colors::YELLOW, colors::YELLOW),
            "caps_lock" if hud.active == Some(true) => (Icon::CapsLock, colors::GREEN, colors::GREEN),
            "caps_lock" => (Icon::CapsLock, theme.text_tertiary, theme.text_tertiary),
            _ => (Icon::Keyboard, theme.text_primary, theme.text_primary),
        };
        let (hud_effect, hud_t) = match icon {
            Icon::Volume => (SymbolEffect::VariableWave, vm.anim_time_secs),
            Icon::Brightness => (SymbolEffect::Rotate, vm.anim_time_secs * 0.35),
            _ => (SymbolEffect::None, 0.0),
        };
        pop_icon(comp, icon, (left + cl::LEADING * 0.5, cy), vm.fx.hud_pop, tint, alpha, hud_effect, hud_t);

        let x = left + cl::LEADING + cl::GAP;
        if hud.kind == "volume" || hud.kind == "brightness" {
            let label = if muted { "Muted".to_string() } else { hud.label.clone().unwrap_or_else(|| format!("{:.0}%", hud.value * 100.0)) };
            let lw = comp.measure_text(&label, TextStyle::Compact, true).ceil().max(30.0) + 2.0;
            put(comp, &label, TextStyle::Compact, (right - lw, right), cy, theme.text_primary, alpha, Align::Trailing, true);
            let (bl, br) = (x, (right - lw - cl::GAP).max(x + 20.0));
            let h = cl::HUD_BAR_H;
            comp.fill_squircle((bl, cy - h * 0.5, br, cy + h * 0.5), h * 0.5, theme.track_bg.fade(alpha));
            let frac = if muted { 0.0 } else { (vm.hud_level_anim / 100.0).clamp(0.0, 1.0) };
            if frac > 0.01 {
                let w = ((br - bl) * frac).max(h);
                comp.fill_squircle((bl, cy - h * 0.5, bl + w, cy + h * 0.5), h * 0.5, fill.fade(alpha));
            }
        } else {
            let label = hud.label.clone().unwrap_or_else(|| {
                if hud.kind == "caps_lock" {
                    if hud.active == Some(true) { "Caps Lock On" } else { "Caps Lock Off" }.to_string()
                } else {
                    String::new()
                }
            });
            put(comp, &label, TextStyle::Compact, (x, right), cy, theme.text_primary, alpha, Align::Leading, false);
        }
    }

    fn draw_popup(
        comp: &NativeCompositor,
        pill: &PillRect,
        vm: &CompactViewModel<'_>,
        theme: &NotchTheme,
        p: &PopupEventPayload,
        alpha: f32,
        t: f32,
    ) {
        let fx = vm.fx;
        let cy = cy_of(pill);
        let left = pill.left + cl::INSET;
        let right = pill.right() - cl::INSET;
        let accent = match p.state.as_str() {
            "low" | "limited" | "caffeine_on" => colors::ORANGE,
            "critical" | "disconnected" => colors::RED,
            "charging" | "full" | "connected" | "cam" => colors::GREEN,
            "mic" => colors::ORANGE,
            "caffeine_off" => theme.text_secondary,
            _ => theme.accent,
        };
        let icon = match p.kind.as_str() {
            "battery" => Icon::battery(p.level.unwrap_or(0), p.state == "charging"),
            "wifi" if p.state == "disconnected" => Icon::WifiOff,
            "wifi" => Icon::Wifi,
            "bluetooth" => Icon::Bluetooth,
            "privacy" if p.state == "cam" => Icon::Camera,
            "privacy" if p.state == "mic" => Icon::Mic,
            "caffeine" => Icon::Sun,
            _ => Icon::Bell,
        };
        if crate::platform::system_hud::is_prayer_card(p) {
            // Prayer time card: the sky color of that hour, sun or moon, and the time.
            let (pkey, time_hhmm) = p
                .state
                .split_once('|')
                .unwrap_or((p.state.as_str(), ""));
            let (sky, prayer_ic) = match pkey {
                "subuh" => (Rgba::hex(0x3B4CCA, 1.0), Icon::Moon),
                "dzuhur" => (Rgba::hex(0x0A84FF, 1.0), Icon::Sun),
                "ashar" => (Rgba::hex(0xFF9F0A, 1.0), Icon::Sun),
                "maghrib" => (Rgba::hex(0xFF5E3A, 1.0), Icon::Moon),
                _ => (Rgba::hex(0x5E5CE6, 1.0), Icon::Moon),
            };
            // The sky lights up from the bottom of the card, then the sun or moon rises into its disc.
            comp.draw_pill_ambient_glow(pill, sky, (0.28 * enter(t, 0.0, 1.2) + 0.14 * swell(t)) * alpha);

            let gc = (left + 18.0, cy);
            comp.draw_soft_glow(gc, 40.0, sky.with_alpha((0.20 * enter(t, 0.3, 0.9) + 0.45 * swell(t)) * alpha));
            comp.with_layer(LayerFx::new(1.0, fx.popup_pop, (0.0, 0.0), 0.0, gc), |cc| {
                let disc = (gc.0 - 18.0, cy - 18.0, gc.0 + 18.0, cy + 18.0);
                cc.fill_squircle(disc, 18.0, sky.with_alpha(if theme.is_light { 0.85 } else { 0.55 } * alpha));
                // Turns: the sun rolls up half a turn, the moon rocks to rest.
                let turn = if prayer_ic == Icon::Sun {
                    0.5 * (1.0 - (-0.9 * t).exp())
                } else {
                    -0.14 * (-1.6 * t).exp() * (5.0 * t).cos()
                };
                let c = (gc.0, cy + 34.0 * (1.0 - spring_in(t, 0.15)));
                with_clip(cc, disc, 18.0, |cc| {
                    // White on the coloured disc in every theme.
                    cc.with_light_ink_remap(false, || {
                        icons::draw_animated(cc, prayer_ic, c, 22.0, Rgba::hex(0xFFFFFF, 1.0), alpha, SymbolEffect::Rotate, turn.rem_euclid(1.0), false)
                    })
                });
            });
            let mut r_edge = right;
            if !time_hhmm.is_empty() {
                let tw = comp.measure_text(time_hhmm, TextStyle::Compact, true).ceil() + 2.0;
                put(comp, time_hhmm, TextStyle::Compact, (right - tw, right), cy, theme.text_primary, alpha * enter(t, 0.35, 0.5), Align::Trailing, true);
                r_edge = right - tw - cl::GAP;
            }
            card_text(comp, p, &p.title, (gc.0 + 18.0 + cl::GAP + 2.0, r_edge), cy, theme, alpha, t);
            return;
        }
        if crate::platform::system_hud::is_charging_card(p) {
            // Charging card: battery glyph, Charging / Fully Charged title + subtitle, level ring + NN%.
            let gc = (left + 18.0, cy);
            comp.draw_pill_ambient_glow(pill, colors::GREEN, 0.22 * swell(t) * alpha);
            comp.draw_soft_glow(gc, 38.0, colors::GREEN.with_alpha(0.50 * swell(t) * alpha));
            let (effect, et) = draw_then_bounce(t, 1.1);
            comp.with_layer(LayerFx::new(1.0, fx.popup_pop, (0.0, 0.0), 0.0, gc), |cc| {
                cc.fill_squircle((gc.0 - 18.0, cy - 18.0, gc.0 + 18.0, cy + 18.0), 18.0, colors::GREEN.with_alpha(0.18 * alpha));
                icons::draw_animated(cc, Icon::battery(p.level.unwrap_or(100), true), gc, 22.0, colors::GREEN, alpha, effect, et, false);
            });
            let r_edge = p.level.map_or(right, |b| level_ring(comp, b, right, cy, colors::GREEN, theme, alpha, t));
            let title = if p.state == "full" { "Fully Charged" } else { &p.title };
            card_text(comp, p, title, (gc.0 + 18.0 + cl::GAP + 2.0, r_edge), cy, theme, alpha, t);
            return;
        }
        if p.kind == "color" {
            // Color Picker swatch pill: color swatch, HEX and the copied RGB.
            let swatch = parse_hex_rgba(&p.state).unwrap_or(theme.accent);
            let sc = (left + 11.0, cy);
            comp.with_layer(LayerFx::new(1.0, fx.popup_pop, (0.0, 0.0), 0.0, sc), |cc| {
                let box_rc = (sc.0 - 11.0, cy - 11.0, sc.0 + 11.0, cy + 11.0);
                cc.fill_squircle(box_rc, 6.0, swatch.fade(alpha));
                cc.stroke_squircle(box_rc, 6.0, 1.0, theme.text_primary.with_alpha(0.30 * alpha));
            });
            let x = sc.0 + 11.0 + cl::GAP + 2.0;
            let split = pill.left + pill.width * 0.48;
            put(comp, &p.title, TextStyle::Compact, (x, split), cy, theme.text_primary, alpha, Align::Leading, true);
            put(comp, &p.subtitle, TextStyle::Caption, (split + 4.0, right), cy, theme.text_secondary, alpha, Align::Trailing, true);
            return;
        }
        if crate::platform::system_hud::is_bluetooth_card(p) {
            // G1 device card: large glyph (spring pop, overshoot unless reduced motion), name +
            // "Connected", optional battery ring with NN%.
            let gc = (left + 18.0, cy);
            comp.draw_soft_glow(gc, 38.0, accent.with_alpha(0.50 * swell(t) * alpha));
            let (effect, et) = draw_then_bounce(t, 0.8);
            comp.with_layer(LayerFx::new(1.0, fx.popup_pop, (0.0, 0.0), 0.0, gc), |cc| {
                cc.fill_squircle((gc.0 - 18.0, cy - 18.0, gc.0 + 18.0, cy + 18.0), 18.0, accent.with_alpha(0.16).fade(alpha));
                icons::draw_animated(cc, icon, gc, 22.0, accent, alpha, effect, et, false)
            });
            let r_edge = p.level.map_or(right, |b| {
                let col = if b <= 10 { colors::RED } else if b <= 20 { colors::ORANGE } else { colors::GREEN };
                level_ring(comp, b, right, cy, col, theme, alpha, t)
            });
            card_text(comp, p, &p.title, (gc.0 + 18.0 + cl::GAP + 2.0, r_edge), cy, theme, alpha, t);
            return;
        }
        let icon_center = (left + cl::LEADING * 0.5, cy);
        let (effect, et) = match icon {
            // Rings twice, like the reminder peek.
            Icon::Bell | Icon::WifiOff => (SymbolEffect::Wiggle, if t > 1.4 { t - 1.4 } else { t - 0.15 }),
            Icon::Sun if p.state == "caffeine_on" => (SymbolEffect::Rotate, 0.5 * enter(t, 0.0, 1.6)),
            Icon::Camera | Icon::Mic => (SymbolEffect::Bounce, t - 0.15),
            _ => draw_then_bounce(t, 0.8),
        };
        if p.kind == "notification" {
            if let Some(bmp) = comp.resolve_notif_icon(&p.state) {
                let half = 10.0;
                comp.with_layer(LayerFx::new(1.0, fx.popup_pop, (0.0, 0.0), 0.0, icon_center), |cc| {
                    cc.draw_bitmap_rounded(
                        &bmp,
                        (icon_center.0 - half, cy - half, icon_center.0 + half, cy + half),
                        5.5,
                        alpha,
                    );
                });
            } else {
                let badge = (icon_center.0 - 10.0, cy - 10.0, icon_center.0 + 10.0, cy + 10.0);
                comp.fill_squircle(badge, 6.0, accent.with_alpha(0.22).fade(alpha));
                pop_icon(comp, icon, icon_center, fx.popup_pop, accent, alpha, effect, et);
            }
        } else {
            comp.draw_soft_glow(icon_center, 22.0, accent.with_alpha(0.40 * swell(t) * alpha));
            pop_icon(comp, icon, icon_center, fx.popup_pop, accent, alpha, effect, et);
        }
        let x = left + cl::LEADING + cl::GAP;
        let split = if p.subtitle.is_empty() { right } else { pill.left + pill.width * 0.58 };
        slide_in(comp, enter(t, 0.08, 0.45), |c| {
            put(c, &p.title, TextStyle::Compact, (x, split), cy, theme.text_primary, alpha, Align::Leading, false)
        });
        if !p.subtitle.is_empty() {
            slide_in(comp, enter(t, 0.18, 0.45), |c| {
                put(c, &p.subtitle, TextStyle::Caption, (split + cl::GAP, right), cy, theme.text_secondary, alpha, Align::Trailing, false)
            });
        }
    }

    /// The symbol draws itself during `dur` seconds, then gives one bounce.
    fn draw_then_bounce(t: f32, dur: f32) -> (SymbolEffect, f32) {
        if t < dur {
            (SymbolEffect::DrawOn(enter(t, 0.1, dur - 0.1)), 0.0)
        } else {
            (SymbolEffect::Bounce, t - dur)
        }
    }

    /// Fade in from 10 px to the right, for entrance progress `p`.
    fn slide_in(comp: &NativeCompositor, p: f32, f: impl FnOnce(&NativeCompositor)) {
        comp.with_layer(LayerFx::new(p, 1.0, (10.0 * (1.0 - p), 0.0), 0.0, (0.0, 0.0)), f);
    }

    /// Title over subtitle of an alert card, sliding in one after the other.
    #[allow(clippy::too_many_arguments)]
    fn card_text(
        comp: &NativeCompositor,
        p: &PopupEventPayload,
        title: &str,
        span: (f32, f32),
        cy: f32,
        theme: &NotchTheme,
        alpha: f32,
        t: f32,
    ) {
        slide_in(comp, enter(t, 0.10, 0.5), |c| {
            put(c, title, TextStyle::Compact, span, cy - 9.0, theme.text_primary, alpha, Align::Leading, false)
        });
        slide_in(comp, enter(t, 0.20, 0.5), |c| {
            put(c, &p.subtitle, TextStyle::Caption, span, cy + 10.0, theme.text_secondary, alpha, Align::Leading, false)
        });
    }

    /// Level ring at the right edge that sweeps up while `NN%` counts along. Returns where text must end.
    #[allow(clippy::too_many_arguments)]
    fn level_ring(
        comp: &NativeCompositor,
        level: u8,
        right: f32,
        cy: f32,
        color: Rgba,
        theme: &NotchTheme,
        alpha: f32,
        t: f32,
    ) -> f32 {
        let rr = 11.0;
        let shown = level as f32 * enter(t, 0.2, 1.1);
        comp.with_light_ink_remap(theme.is_light, || unsafe {
            crate::render::pages::common::draw_arc_ring(comp, right - rr, cy, rr - 1.5, 3.0, shown / 100.0, color, alpha)
        });
        let w = comp.measure_text(&format!("{level}%"), TextStyle::Compact, true).ceil() + 2.0;
        let edge = right - rr * 2.0 - cl::GAP;
        put(comp, &format!("{shown:.0}%"), TextStyle::Compact, (edge - w, edge), cy, theme.text_primary, alpha, Align::Trailing, true);
        edge - w - cl::GAP
    }

    // ------------------------------------------------------------------ round controls

    fn lbutton_down() -> bool {
        unsafe { (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 }
    }

    /// Round (or capsule, by `r` size) control: FILL that springs to FILL_HOVER on hover, press scale
    /// 0.90 on mouse-down, springing back. `primary` = solid accent with black face.
    /// `key` must be unique per button (it names the hover/press springs in `motion`). `t` is the
    /// seconds since the button appeared: it pops in while its icon draws itself.
    #[allow(clippy::too_many_arguments)]
    pub fn control_button(
        comp: &NativeCompositor,
        motion: &mut Motion,
        key: &str,
        r: HitRect,
        icon: Icon,
        t: f32,
        hover: Option<(f32, f32)>,
        alpha: f32,
        primary: Option<Rgba>,
    ) {
        let hovered = hover.is_some_and(|(x, y)| r.contains(x, y));
        let down = hovered && lbutton_down();
        let h = motion.spring(&format!("{key}.h"), hovered as u8 as f32, MotionPreset::Content).clamp(0.0, 1.0);
        let s = motion.spring(&format!("{key}.p"), if down { cl::PRESS_SCALE } else { 1.0 }, MotionPreset::Press);
        let c = ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5);
        let press_t = ((1.0 - s) / (1.0 - cl::PRESS_SCALE)).clamp(0.0, 1.0);
        let (fill, ink) = match primary {
            Some(a) => (a.fade(0.88 + 0.12 * h), colors::OBSIDIAN_SOLID),
            None => {
                let a = colors::FILL.a
                    + (colors::FILL_HOVER.a - colors::FILL.a) * h
                    + (colors::FILL_PRESSED.a - colors::FILL_HOVER.a) * press_t;
                (colors::TEXT_PRIMARY.with_alpha(a), colors::TEXT_PRIMARY)
            }
        };
        let reduced = comp.reduced_motion.get();
        let t = if reduced { CARD_SETTLED } else { t };
        let bounce_t = if press_t > 0.02 {
            press_t * 0.14
        } else if h > 0.02 && h < 0.98 {
            h * 0.22
        } else {
            0.0
        };
        let (effect, et) = if t < 0.7 {
            (SymbolEffect::DrawOn(enter(t, 0.15, 0.5)), 0.0)
        } else if bounce_t > 0.0 {
            (SymbolEffect::Bounce, bounce_t)
        } else {
            (SymbolEffect::None, 0.0)
        };
        let scale = s * (0.5 + 0.5 * spring_in(t, 0.0));
        comp.with_layer(LayerFx::new(alpha * enter(t, 0.0, 0.25), scale, (0.0, 0.0), 0.0, c), |cc| {
            let rad = (r.bottom - r.top) * 0.5;
            cc.fill_squircle((r.left, r.top, r.right, r.bottom), rad, fill);
            icons::draw_animated(cc, icon, c, icon_size::COMPACT, ink, 1.0, effect, et, reduced);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn idle_face_rests_between_blinks_and_glances() {
        // Blink at 3.7 s: announced before it starts, and over only after its last frame.
        for (t, rests) in [(1.0, true), (3.55, true), (3.65, false), (3.78, false), (3.88, false), (3.95, true)] {
            assert_eq!(idle_face_rests(t, 0.1), rests, "t={t}");
        }
        // Glance from 2.4 to 3.0 s, then a steady look to the side.
        assert!(!idle_face_rests(2.7, 0.1) && idle_face_rests(3.3, 0.1));
        let resting = (0..12000).filter(|i| idle_face_rests(*i as f32 / 100.0, 0.1)).count();
        assert!(resting > 7000, "rests {resting} of 12000");
    }

    #[test]
    fn state_precedence() {
        assert_eq!(choose_state(true, true, true, true), CState::Hud);
        assert_eq!(choose_state(false, true, true, true), CState::Popup);
        assert_eq!(choose_state(false, false, true, true), CState::Music);
        assert_eq!(choose_state(false, false, false, true), CState::Minimal);
        assert_eq!(choose_state(false, false, false, false), CState::Idle);
    }

    #[test]
    fn display_line_prefers_lyric_only_when_enabled() {
        assert_eq!(display_line(true, Some("la"), "Title"), "la");
        assert_eq!(display_line(true, None, "Title"), "Title");
        assert_eq!(display_line(false, Some("la"), "Title"), "Title");
    }

    #[test]
    fn eq_targets_are_bounded_and_vary() {
        let mut seen = std::collections::HashSet::new();
        for slot in 0..200 {
            for bar in 0..4 {
                let v = eq_target(slot, bar);
                assert!((cl::EQ_MIN_LEVEL..=1.0).contains(&v), "{v}");
                seen.insert((v * 1000.0) as i32);
            }
        }
        assert!(seen.len() > 100, "targets should look random");
        assert_eq!(eq_target(7, 2), eq_target(7, 2));
    }

    fn solid(b: u8, g: u8, r: u8) -> Vec<u8> {
        (0..16).flat_map(|_| [b, g, r, 255]).collect()
    }

    #[test]
    fn accent_boosts_saturation_and_clamps_brightness() {
        // Dark muted red -> brighter, more saturated red.
        let a = accent_from_4x4(&solid(20, 20, 90)).unwrap();
        assert!(a.r >= cl::ACCENT_VAL_MIN - 1e-4 && a.r > a.g && a.r > a.b);
        // Black art is lifted to the minimum brightness.
        let k = accent_from_4x4(&solid(0, 0, 0)).unwrap();
        assert!(k.r.max(k.g).max(k.b) >= cl::ACCENT_VAL_MIN - 1e-4);
        // Fully transparent / short input has no accent.
        assert!(accent_from_4x4(&vec![0u8; 64]).is_none());
        assert!(accent_from_4x4(&[0u8; 10]).is_none());
    }

    #[test]
    fn popup_clock_restarts_for_a_new_or_returning_card() {
        let card = crate::platform::system_hud::preview_charging_card;
        let mut slot = None;
        let mut since = |p: &PopupEventPayload, now: f32| {
            ShownPopup::show(&mut slot, p, now);
            slot.as_ref().unwrap().since
        };
        assert_eq!(since(&card(80), 10.0), 10.0);
        assert_eq!(since(&card(80), 10.1), 10.0, "same card keeps its clock");
        assert_eq!(since(&card(81), 10.2), 10.2, "another card starts over");
        assert_eq!(since(&card(81), 20.0), 20.0, "the same card shown again starts over");
    }

    #[test]
    fn cross_dissolve_and_icon_pop_springs() {
        let mut m = Motion::new();
        let inp = |hud: bool| FxInput {
            hud,
            popup: false,
            music: false,
            minimal: false,
            playing: false,
            display: "",
            t: 0.0,
            art_accent: None,
            pulse: None,
        };
        let a = CompactFx::compute(&mut m, &inp(false));
        assert_eq!((a.w_idle, a.w_hud), (1.0, 0.0));
        assert!((a.hud_pop - cl::POP_FROM).abs() < 1e-4);
        CompactFx::compute(&mut m, &inp(true));
        assert!(m.is_animating());
        let mut peak = 0.0f32;
        let mut last = a;
        for _ in 0..240 {
            m.step(1.0 / 120.0);
            last = CompactFx::compute(&mut m, &inp(true));
            peak = peak.max(last.hud_pop);
        }
        assert!(peak > 1.01, "icon pop overshoots, peak={peak}");
        assert!(last.w_hud > 0.99 && last.w_idle < 0.01);
        assert!((last.hud_pop - 1.0).abs() < 0.01);
    }

    #[test]
    fn equalizer_chases_targets_when_playing_and_settles_to_floor_when_paused() {
        let mut m = Motion::new();
        let inp = |playing: bool, t: f32| FxInput {
            hud: false,
            popup: false,
            music: true,
            minimal: false,
            playing,
            display: "x",
            t,
            art_accent: None,
            pulse: None,
        };
        CompactFx::compute(&mut m, &inp(true, 0.0));
        for s in 1..60 {
            m.step(1.0 / 60.0);
            CompactFx::compute(&mut m, &inp(true, s as f32 / 60.0));
        }
        let live = CompactFx::compute(&mut m, &inp(true, 1.0));
        assert!(live.eq.iter().any(|v| *v > 0.1));
        for s in 0..180 {
            m.step(1.0 / 60.0);
            CompactFx::compute(&mut m, &inp(false, 1.0 + s as f32 / 60.0));
        }
        let paused = CompactFx::compute(&mut m, &inp(false, 5.0));
        let h = crate::render::icons::equalizer_heights(paused.eq, cl::EQ_MAX_H);
        assert!(h.iter().all(|v| (*v - 3.0).abs() < 1e-3), "{h:?}");
    }

    #[test]
    fn lyric_change_restarts_slide() {
        let mut m = Motion::new();
        let inp = |d: &'static str| FxInput {
            hud: false,
            popup: false,
            music: true,
            minimal: false,
            playing: true,
            display: d,
            t: 0.0,
            art_accent: None,
            pulse: None,
        };
        CompactFx::compute(&mut m, &inp("one"));
        let f = CompactFx::compute(&mut m, &inp("two"));
        assert_eq!(f.lyric_prev, "one");
        assert!(f.lyric_t < 0.01);
    }

    #[test]
    fn compact_lyric_display_handles_gap_and_title_fallback() {
        assert_eq!(compact_lyric_display(true, true, Some("Hello"), "Song"), "Hello");
        assert_eq!(compact_lyric_display(true, true, Some("   "), "Song"), INSTRUMENTAL_GAP);
        assert_eq!(compact_lyric_display(true, true, None, "Song"), INSTRUMENTAL_GAP);
        assert_eq!(compact_lyric_display(true, false, None, "Song"), "Song");
        assert_eq!(compact_lyric_display(false, true, Some("Hello"), "Song"), "Song");
    }

    #[test]
    fn compact_lyric_text_shows_secondary_only_when_present() {
        assert_eq!(compact_lyric_text("夜に駆ける", None), "夜に駆ける");
        assert_eq!(
            compact_lyric_text("夜に駆ける", Some("yonikeru")),
            "夜に駆ける \u{00B7} yonikeru"
        );
        assert_eq!(
            compact_lyric_text("yonikeru", Some("夜に駆ける")),
            "yonikeru \u{00B7} 夜に駆ける"
        );
    }

    #[test]
    fn parse_hex_rgba_decodes_valid_and_rejects_invalid() {
        let c = parse_hex_rgba("#0A7FFF").unwrap();
        assert!((c.r - 10.0 / 255.0).abs() < 1e-4);
        assert!((c.g - 127.0 / 255.0).abs() < 1e-4);
        assert!((c.b - 1.0).abs() < 1e-4);
        assert!((c.a - 1.0).abs() < 1e-4);
        assert!(parse_hex_rgba("FF00AA").is_some());
        assert!(parse_hex_rgba("#12345").is_none());
        assert!(parse_hex_rgba("nothex").is_none());
    }
}
