//! SF Symbols-inspired Direct2D Vector Icons & Symbol Animation Renderer.
//!
//! All 59 `Icon` samples render as crisp, original Direct2D vector paths with rounded
//! stroke caps and joins, proportional stroke widths (`~size * 0.095`), filled active
//! silhouettes, and multi-part animated subpaths — with zero font-glyph dependency.
//!
//! ```ignore
//! icons::draw(comp, Icon::Play, (cx, cy), icon_size::BUTTON, colors::TEXT_PRIMARY, 1.0);
//! icons::draw_animated(comp, Icon::Wifi, (cx, cy), 18.0, color, 1.0, SymbolEffect::VariableWave, t, false);
//! icons::draw_icon_on_ctx(ctx, factory, Icon::Settings, (cx, cy), 14.0, color, 1.0);
//! ```

use std::f32::consts::PI;

pub use crate::render::icon_anim::{eval_effect, subpath_progress, EffectFrame, SymbolEffect};
use crate::render::tokens::Rgba;

/// Legacy font family constants retained for backward compatibility with existing callers.
pub const FONT_FLUENT: &str = "Segoe Fluent Icons";
pub const FONT_MDL2: &str = "Segoe MDL2 Assets";

/// Stroke width of standalone legacy path helpers (`check`, `chevron`).
pub const STROKE_W: f32 = 1.75;

/// Proportional stroke width for SF Symbols-style vector icons (`~size * 0.095`).
pub fn stroke_width_for(size: f32) -> f32 {
    (size * 0.095).clamp(1.1, 4.5)
}

/// Every icon in XarrIsland. `Battery`/`BatteryCharging` carry a level `0..=10` (use [`Icon::battery`]).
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
    /// Microphone privacy indicator.
    Mic,
    MicOff,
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
    /// Remind me later: a clock face with this many minutes filled in.
    Snooze(u8),
    /// Join a call.
    Video,
    ArrowUp,
    ArrowDown,
    ArrowRight,
}

impl Icon {
    /// Battery icon for a charge percentage (`0..=100`).
    pub fn battery(percent: u8, charging: bool) -> Icon {
        let level = ((percent.min(100) as u32 * 10 + 50) / 100) as u8;
        if charging {
            Icon::BatteryCharging(level.min(10))
        } else {
            Icon::Battery(level.min(10))
        }
    }

    /// One of every variant (batteries at a few levels) - used by tests and icon galleries.
    pub const SAMPLES: [Icon; 66] = [
        Icon::Play, Icon::Pause, Icon::Previous, Icon::Next, Icon::Volume, Icon::VolumeMute,
        Icon::Brightness, Icon::Wifi, Icon::WifiOff, Icon::Bluetooth, Icon::Battery(0),
        Icon::Battery(5), Icon::Battery(10), Icon::BatteryCharging(0), Icon::BatteryCharging(4),
        Icon::BatteryCharging(10), Icon::CapsLock, Icon::Keyboard, Icon::MusicNote, Icon::Folder,
        Icon::Document, Icon::Clipboard, Icon::Pin, Icon::Unpin, Icon::Timer, Icon::Check,
        Icon::CheckboxEmpty, Icon::CheckboxChecked, Icon::Add, Icon::Delete, Icon::Close,
        Icon::Calendar, Icon::Clock, Icon::WaterDrop, Icon::Moon, Icon::Sun, Icon::Cloud,
        Icon::Rain, Icon::Snow, Icon::Storm, Icon::Fog, Icon::Night, Icon::Bell, Icon::Sparkle,
        Icon::Search, Icon::Settings, Icon::ChevronLeft, Icon::ChevronRight, Icon::ChevronDown,
        Icon::ChevronUp, Icon::Globe, Icon::Camera, Icon::Mic, Icon::MicOff, Icon::Scan, Icon::Copy, Icon::External,
        Icon::Battery(7), Icon::Grid, Icon::Lyrics, Icon::Notes, Icon::Snooze(10), Icon::Video,
        Icon::ArrowUp, Icon::ArrowDown, Icon::ArrowRight,
    ];

    /// Legacy `(Segoe Fluent Icons, Segoe MDL2 Assets)` code points retained for API compatibility.
    /// Vector rendering in [`draw`], [`draw_animated`], and [`draw_icon_on_ctx`] does not use fonts.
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
            Icon::Mic => (0xE720, 0xE720),
            Icon::MicOff => (0xEC54, 0xEC54),
            Icon::Scan => (0xE8FE, 0xE8FE),
            Icon::Copy => (0xE8C8, 0xE8C8),
            Icon::External => (0xE8A7, 0xE8A7),
            Icon::Grid => (0xE80A, 0xE80A),
            Icon::Lyrics => (0xE90A, 0xE90A),
            Icon::Notes => (0xE70B, 0xE70B),
            Icon::Snooze(_) => (0xE917, 0xE917),
            Icon::Video => (0xE714, 0xE714),
            Icon::ArrowUp => (0xE74A, 0xE74A),
            Icon::ArrowDown => (0xE74B, 0xE74B),
            Icon::ArrowRight => (0xE72A, 0xE72A),
        }
    }

    /// Legacy glyph code point retained for compatibility with callers not yet migrated to vectors.
    pub const fn glyph(self, fluent: bool) -> u16 {
        let (f, m) = self.codepoints();
        if fluent { f } else { m }
    }
}

// ---------------------------------------------------------------- pure-data vector geometry

/// Cubic-bezier path command in normalized `[-1.0, 1.0]` icon coordinates (y down).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathCmd {
    Move((f32, f32)),
    Line((f32, f32)),
    Cubic((f32, f32), (f32, f32), (f32, f32)),
    Close,
}

/// Platform-independent vector drawing primitive in normalized `[-1.0, 1.0]` icon space.
#[derive(Debug, Clone, PartialEq)]
pub enum VectorOp {
    StrokePolyline {
        pts: Vec<(f32, f32)>,
        closed: bool,
        width_mul: f32,
        alpha_mul: f32,
    },
    FillPolygon {
        pts: Vec<(f32, f32)>,
        /// Extra rounded stroke multiplier around polygon edges for SF-style soft corners.
        round_mul: f32,
        alpha_mul: f32,
    },
    Path {
        cmds: Vec<PathCmd>,
        fill: bool,
        stroke: bool,
        width_mul: f32,
        alpha_mul: f32,
    },
    Circle {
        cx: f32,
        cy: f32,
        r: f32,
        fill: bool,
        stroke: bool,
        width_mul: f32,
        alpha_mul: f32,
    },
    RoundRect {
        rect: (f32, f32, f32, f32),
        radius: f32,
        fill: bool,
        stroke: bool,
        width_mul: f32,
        alpha_mul: f32,
    },
    Arc {
        cx: f32,
        cy: f32,
        r: f32,
        /// Start angle in degrees (0 = +x right, 90 = +y down).
        start_deg: f32,
        /// End angle in degrees (`end_deg > start_deg` sweeps clockwise).
        end_deg: f32,
        width_mul: f32,
        alpha_mul: f32,
    },
}

fn line_op(a: (f32, f32), b: (f32, f32), width_mul: f32, alpha_mul: f32) -> VectorOp {
    VectorOp::StrokePolyline {
        pts: vec![a, b],
        closed: false,
        width_mul,
        alpha_mul,
    }
}

fn poly_stroke(pts: &[(f32, f32)], closed: bool, width_mul: f32, alpha_mul: f32) -> VectorOp {
    VectorOp::StrokePolyline {
        pts: pts.to_vec(),
        closed,
        width_mul,
        alpha_mul,
    }
}

fn poly_fill(pts: &[(f32, f32)], round_mul: f32, alpha_mul: f32) -> VectorOp {
    VectorOp::FillPolygon {
        pts: pts.to_vec(),
        round_mul,
        alpha_mul,
    }
}

/// Convert a circular arc into smooth cubic Bezier `PathCmd`s (max 90° per segment).
pub fn arc_to_path_cmds(cx: f32, cy: f32, r: f32, start_deg: f32, end_deg: f32) -> Vec<PathCmd> {
    let sweep = end_deg - start_deg;
    if sweep.abs() < 1e-4 || r <= 1e-5 {
        return Vec::new();
    }
    let segs = (sweep.abs() / 90.0).ceil().max(1.0) as usize;
    let step = sweep.to_radians() / segs as f32;
    let a0 = start_deg.to_radians();
    let mut cmds = Vec::with_capacity(segs + 1);
    cmds.push(PathCmd::Move((cx + r * a0.cos(), cy + r * a0.sin())));
    for i in 0..segs {
        let t0 = a0 + i as f32 * step;
        let t1 = t0 + step;
        let k = (4.0 / 3.0) * ((t1 - t0) * 0.25).tan();
        let (c0, s0) = (t0.cos(), t0.sin());
        let (c1, s1) = (t1.cos(), t1.sin());
        let p1 = (cx + r * (c0 - k * s0), cy + r * (s0 + k * c0));
        let p2 = (cx + r * (c1 + k * s1), cy + r * (s1 - k * c1));
        let p3 = (cx + r * c1, cy + r * s1);
        cmds.push(PathCmd::Cubic(p1, p2, p3));
    }
    cmds
}

fn speaker_body_ops(ops: &mut Vec<VectorOp>, x_shift: f32) {
    // SF Symbols speaker cone silhouette (filled with soft rounded corners).
    ops.push(poly_fill(
        &[
            (-0.82 + x_shift, -0.26),
            (-0.46 + x_shift, -0.26),
            (-0.04 + x_shift, -0.62),
            (-0.04 + x_shift, 0.62),
            (-0.46 + x_shift, 0.26),
            (-0.82 + x_shift, 0.26),
        ],
        0.55,
        1.0,
    ));
}

fn cloud_path_cmds(y_shift: f32, scale: f32) -> Vec<PathCmd> {
    let s = |x: f32, y: f32| (x * scale, y * scale + y_shift);
    vec![
        PathCmd::Move(s(-0.52, 0.44)),
        PathCmd::Cubic(s(-0.88, 0.44), s(-0.92, -0.08), s(-0.56, -0.14)),
        PathCmd::Cubic(s(-0.54, -0.58), s(0.06, -0.70), s(0.24, -0.26)),
        PathCmd::Cubic(s(0.46, -0.34), s(0.72, -0.16), s(0.68, 0.08)),
        PathCmd::Cubic(s(0.92, 0.14), s(0.86, 0.44), s(0.56, 0.44)),
        PathCmd::Line(s(-0.52, 0.44)),
        PathCmd::Close,
    ]
}

fn moon_crescent_cmds(cx: f32, cy: f32, scale: f32) -> Vec<PathCmd> {
    let p = |x: f32, y: f32| (cx + x * scale, cy + y * scale);
    // Smooth SF Symbols crescent moon (outer C-arc + inner concave bite).
    vec![
        PathCmd::Move(p(0.16, -0.76)),
        PathCmd::Cubic(p(-0.46, -0.76), p(-0.82, -0.22), p(-0.74, 0.28)),
        PathCmd::Cubic(p(-0.64, 0.78), p(-0.06, 0.94), p(0.46, 0.70)),
        PathCmd::Cubic(p(0.60, 0.64), p(0.70, 0.52), p(0.76, 0.40)),
        PathCmd::Cubic(p(0.32, 0.48), p(-0.08, 0.22), p(-0.14, -0.18)),
        PathCmd::Cubic(p(-0.18, -0.44), p(-0.04, -0.66), p(0.16, -0.76)),
        PathCmd::Close,
    ]
}

fn sparkle_star_cmds(cx: f32, cy: f32, r: f32) -> Vec<PathCmd> {
    let k = r * 0.24;
    vec![
        PathCmd::Move((cx, cy - r)),
        PathCmd::Cubic((cx + k * 0.3, cy - k), (cx + k, cy - k * 0.3), (cx + r, cy)),
        PathCmd::Cubic((cx + k, cy + k * 0.3), (cx + k * 0.3, cy + k), (cx, cy + r)),
        PathCmd::Cubic((cx - k * 0.3, cy + k), (cx - k, cy + k * 0.3), (cx - r, cy)),
        PathCmd::Cubic((cx - k, cy - k * 0.3), (cx - k * 0.3, cy - k), (cx, cy - r)),
        PathCmd::Close,
    ]
}

fn push_battery_ops(ops: &mut Vec<VectorOp>, level: u8, charging: bool, draw: f32) {
    let lvl = level.min(10) as f32 / 10.0;
    // Outer rounded battery shell.
    ops.push(VectorOp::RoundRect {
        rect: (-0.88, -0.48, 0.68, 0.48),
        radius: 0.20,
        fill: false,
        stroke: true,
        width_mul: 0.95,
        alpha_mul: 1.0,
    });
    // Positive terminal nub on the right.
    ops.push(VectorOp::RoundRect {
        rect: (0.76, -0.20, 0.92, 0.20),
        radius: 0.08,
        fill: true,
        stroke: false,
        width_mul: 1.0,
        alpha_mul: 0.85,
    });
    // Proportional inner charge bar.
    if lvl * draw > 0.01 {
        let max_w = 1.24;
        let fill_w = (max_w * lvl * draw).max(0.14);
        let fill_alpha = if charging { 0.45 } else { 1.0 };
        ops.push(VectorOp::RoundRect {
            rect: (-0.72, -0.30, -0.72 + fill_w, 0.30),
            radius: 0.10,
            fill: true,
            stroke: false,
            width_mul: 1.0,
            alpha_mul: fill_alpha,
        });
    }
    // Charging lightning bolt overlay.
    if charging {
        ops.push(poly_fill(
            &[
                (0.04, -0.66),
                (-0.34, 0.04),
                (-0.04, 0.04),
                (-0.22, 0.66),
                (0.24, -0.06),
                (-0.06, -0.06),
            ],
            0.25,
            1.0,
        ));
    }
}

fn push_morph_play_pause(ops: &mut Vec<VectorOp>, morph_t: f32) {
    for quad in play_pause_vertices(morph_t) {
        ops.push(poly_fill(&quad, 0.55, 1.0));
    }
}

/// Build the complete list of normalized `[-1.0, 1.0]` SF Symbols-inspired vector primitives
/// for `icon` evaluated with `frame`.
pub fn build_icon_ops(icon: Icon, frame: &EffectFrame) -> Vec<VectorOp> {
    let mut ops = Vec::with_capacity(8);
    let wa = frame.wave_alphas;

    match icon {
        Icon::Play => {
            if frame.morph_t > 0.001 {
                push_morph_play_pause(&mut ops, frame.morph_t);
            } else {
                // Optically centered filled rounded triangle (SF Symbols `play.fill`).
                ops.push(poly_fill(&[(-0.52, -0.74), (0.76, 0.0), (-0.52, 0.74)], 0.75, 1.0));
            }
        }

        Icon::Pause => {
            if frame.morph_t > 0.001 {
                push_morph_play_pause(&mut ops, 1.0 - frame.morph_t);
            } else {
                ops.push(VectorOp::RoundRect {
                    rect: (-0.60, -0.76, -0.16, 0.76),
                    radius: 0.14,
                    fill: true,
                    stroke: false,
                    width_mul: 1.0,
                    alpha_mul: 1.0,
                });
                ops.push(VectorOp::RoundRect {
                    rect: (0.16, -0.76, 0.60, 0.76),
                    radius: 0.14,
                    fill: true,
                    stroke: false,
                    width_mul: 1.0,
                    alpha_mul: 1.0,
                });
            }
        }

        Icon::Previous => {
            ops.push(poly_fill(&[(0.02, -0.58), (-0.78, 0.0), (0.02, 0.58)], 0.55, 1.0));
            ops.push(poly_fill(&[(0.78, -0.58), (0.02, 0.0), (0.78, 0.58)], 0.55, 1.0));
        }

        Icon::Next => {
            ops.push(poly_fill(&[(-0.78, -0.58), (-0.02, 0.0), (-0.78, 0.58)], 0.55, 1.0));
            ops.push(poly_fill(&[(-0.02, -0.58), (0.78, 0.0), (-0.02, 0.58)], 0.55, 1.0));
        }

        Icon::Volume => {
            speaker_body_ops(&mut ops, 0.0);
            let wave_fade = (1.0 - frame.morph_t).clamp(0.0, 1.0);
            if wave_fade > 0.01 {
                for (i, r) in [0.34f32, 0.60, 0.86].iter().enumerate() {
                    ops.push(VectorOp::Arc {
                        cx: -0.02,
                        cy: 0.0,
                        r: *r,
                        start_deg: -46.0,
                        end_deg: 46.0,
                        width_mul: 0.92,
                        alpha_mul: wa[i] * wave_fade,
                    });
                }
            }
            if frame.morph_t > 0.01 {
                let p = frame.morph_t;
                ops.push(line_op(
                    (-0.74, -0.74),
                    (-0.74 + 1.48 * p, -0.74 + 1.48 * p),
                    1.05,
                    p,
                ));
            }
        }

        Icon::VolumeMute => {
            speaker_body_ops(&mut ops, 0.0);
            let slash_fade = (1.0 - frame.morph_t).clamp(0.0, 1.0);
            if slash_fade > 0.01 {
                // Crisp X beside speaker (SF Symbols `speaker.slash` / `speaker.zzz` clarity).
                ops.push(line_op((0.26, -0.28), (0.78, 0.28), 1.0, slash_fade));
                ops.push(line_op((0.78, -0.28), (0.26, 0.28), 1.0, slash_fade));
            }
            if frame.morph_t > 0.01 {
                for (i, r) in [0.34f32, 0.60, 0.86].iter().enumerate() {
                    ops.push(VectorOp::Arc {
                        cx: -0.02,
                        cy: 0.0,
                        r: *r,
                        start_deg: -46.0,
                        end_deg: 46.0,
                        width_mul: 0.92,
                        alpha_mul: wa[i] * frame.morph_t,
                    });
                }
            }
        }

        Icon::Brightness => {
            ops.push(VectorOp::Circle {
                cx: 0.0,
                cy: 0.0,
                r: 0.34,
                fill: false,
                stroke: true,
                width_mul: 1.0,
                alpha_mul: 1.0,
            });
            for i in 0..8 {
                let a = (i as f32) * (PI / 4.0);
                let (c, s) = (a.cos(), a.sin());
                ops.push(line_op((c * 0.56, s * 0.56), (c * 0.84, s * 0.84), 0.95, 1.0));
            }
        }

        Icon::Sun => {
            ops.push(VectorOp::Circle {
                cx: 0.0,
                cy: 0.0,
                r: 0.36,
                fill: true,
                stroke: false,
                width_mul: 1.0,
                alpha_mul: 1.0,
            });
            for i in 0..8 {
                let a = (i as f32) * (PI / 4.0);
                let (c, s) = (a.cos(), a.sin());
                ops.push(line_op((c * 0.58, s * 0.58), (c * 0.84, s * 0.84), 1.0, 1.0));
            }
        }

        Icon::Wifi => {
            // Bottom signal dot + 3 concentric upward arcs (multi-part VariableWave).
            ops.push(VectorOp::Circle {
                cx: 0.0,
                cy: 0.58,
                r: 0.11,
                fill: true,
                stroke: false,
                width_mul: 1.0,
                alpha_mul: wa[0],
            });
            // `DrawOn` opens the arcs one after another, from the dot outwards.
            for (i, r) in [0.42f32, 0.74, 1.06].iter().enumerate() {
                let start = 0.1 + 0.25 * i as f32;
                let p = subpath_progress(frame.draw_progress, start, start + 0.4);
                if p <= 0.0 {
                    break;
                }
                ops.push(VectorOp::Arc {
                    cx: 0.0,
                    cy: 0.58,
                    r: *r,
                    start_deg: 270.0 - 46.0 * p,
                    end_deg: 270.0 + 46.0 * p,
                    width_mul: 1.0,
                    alpha_mul: wa[i] * p,
                });
            }
        }

        Icon::WifiOff => {
            ops.push(VectorOp::Circle {
                cx: 0.0,
                cy: 0.58,
                r: 0.11,
                fill: true,
                stroke: false,
                width_mul: 1.0,
                alpha_mul: 0.55,
            });
            for r in [0.42f32, 0.74, 1.06] {
                ops.push(VectorOp::Arc {
                    cx: 0.0,
                    cy: 0.58,
                    r,
                    start_deg: 224.0,
                    end_deg: 316.0,
                    width_mul: 0.95,
                    alpha_mul: 0.50,
                });
            }
            ops.push(line_op((-0.72, -0.72), (0.72, 0.72), 1.05, 1.0));
        }

        Icon::Bluetooth => {
            // Classic B-rune polyline with rounded joins.
            let rune = [
                (-0.44, -0.34),
                (0.42, 0.34),
                (0.0, 0.76),
                (0.0, -0.76),
                (0.42, -0.34),
                (-0.44, 0.34),
            ];
            ops.push(poly_stroke(&trim_polyline(&rune, frame.draw_progress), false, 1.0, wa[0]));
            // Subtle side pulse wave when VariableWave is active.
            if (wa[1] - 1.0).abs() > 0.01 || (wa[2] - 1.0).abs() > 0.01 {
                ops.push(VectorOp::Arc {
                    cx: 0.42,
                    cy: 0.0,
                    r: 0.32,
                    start_deg: -45.0,
                    end_deg: 45.0,
                    width_mul: 0.8,
                    alpha_mul: wa[1],
                });
                ops.push(VectorOp::Arc {
                    cx: 0.42,
                    cy: 0.0,
                    r: 0.52,
                    start_deg: -45.0,
                    end_deg: 45.0,
                    width_mul: 0.8,
                    alpha_mul: wa[2],
                });
            }
        }

        Icon::Battery(level) => push_battery_ops(&mut ops, level, false, frame.draw_progress),
        Icon::BatteryCharging(level) => push_battery_ops(&mut ops, level, true, frame.draw_progress),

        Icon::CapsLock => {
            // Upward arrow outline + bottom indicator bar (SF Symbols `capslock`).
            ops.push(poly_stroke(
                &[
                    (0.0, -0.78),
                    (0.68, -0.06),
                    (0.32, -0.06),
                    (0.32, 0.34),
                    (-0.32, 0.34),
                    (-0.32, -0.06),
                    (-0.68, -0.06),
                ],
                true,
                1.0,
                1.0,
            ));
            ops.push(VectorOp::RoundRect {
                rect: (-0.34, 0.58, 0.34, 0.76),
                radius: 0.08,
                fill: true,
                stroke: false,
                width_mul: 1.0,
                alpha_mul: 1.0,
            });
        }

        Icon::Keyboard => {
            ops.push(VectorOp::RoundRect {
                rect: (-0.86, -0.56, 0.86, 0.56),
                radius: 0.18,
                fill: false,
                stroke: true,
                width_mul: 0.95,
                alpha_mul: 1.0,
            });
            for x in [-0.52f32, -0.18, 0.18, 0.52] {
                ops.push(VectorOp::Circle {
                    cx: x,
                    cy: -0.22,
                    r: 0.075,
                    fill: true,
                    stroke: false,
                    width_mul: 1.0,
                    alpha_mul: 1.0,
                });
            }
            for x in [-0.36f32, 0.0, 0.36] {
                ops.push(VectorOp::Circle {
                    cx: x,
                    cy: 0.04,
                    r: 0.075,
                    fill: true,
                    stroke: false,
                    width_mul: 1.0,
                    alpha_mul: 1.0,
                });
            }
            ops.push(line_op((-0.40, 0.30), (0.40, 0.30), 0.95, 1.0));
        }

        Icon::MusicNote => {
            // Beamed eighth notes (SF Symbols `music.note.list` / `music.quarternote.3` feel).
            ops.push(line_op((-0.26, 0.44), (-0.26, -0.54), 1.0, wa[0]));
            ops.push(line_op((0.64, 0.28), (0.64, -0.72), 1.0, wa[2]));
            ops.push(poly_fill(
                &[(-0.26, -0.58), (0.66, -0.78), (0.66, -0.56), (-0.26, -0.36)],
                0.25,
                wa[1],
            ));
            ops.push(VectorOp::Circle {
                cx: -0.46,
                cy: 0.50,
                r: 0.24,
                fill: true,
                stroke: false,
                width_mul: 1.0,
                alpha_mul: wa[0],
            });
            ops.push(VectorOp::Circle {
                cx: 0.44,
                cy: 0.34,
                r: 0.24,
                fill: true,
                stroke: false,
                width_mul: 1.0,
                alpha_mul: wa[2],
            });
        }

        Icon::Folder => {
            ops.push(VectorOp::Path {
                cmds: vec![
                    PathCmd::Move((-0.80, -0.48)),
                    PathCmd::Cubic((-0.80, -0.62), (-0.70, -0.68), (-0.56, -0.68)),
                    PathCmd::Line((-0.18, -0.68)),
                    PathCmd::Line((0.0, -0.46)),
                    PathCmd::Line((0.62, -0.46)),
                    PathCmd::Cubic((0.76, -0.46), (0.82, -0.38), (0.82, -0.24)),
                    PathCmd::Line((0.82, 0.48)),
                    PathCmd::Cubic((0.82, 0.62), (0.74, 0.68), (0.60, 0.68)),
                    PathCmd::Line((-0.60, 0.68)),
                    PathCmd::Cubic((-0.74, 0.68), (-0.80, 0.60), (-0.80, 0.46)),
                    PathCmd::Close,
                ],
                fill: false,
                stroke: true,
                width_mul: 1.0,
                alpha_mul: 1.0,
            });
        }

        Icon::Document => {
            ops.push(VectorOp::Path {
                cmds: vec![
                    PathCmd::Move((-0.56, -0.78)),
                    PathCmd::Line((0.14, -0.78)),
                    PathCmd::Line((0.58, -0.34)),
                    PathCmd::Line((0.58, 0.64)),
                    PathCmd::Cubic((0.58, 0.74), (0.50, 0.80), (0.40, 0.80)),
                    PathCmd::Line((-0.40, 0.80)),
                    PathCmd::Cubic((-0.50, 0.80), (-0.56, 0.74), (-0.56, 0.64)),
                    PathCmd::Close,
                ],
                fill: false,
                stroke: true,
                width_mul: 0.95,
                alpha_mul: 1.0,
            });
            // Folded corner dog-ear.
            ops.push(poly_stroke(&[(0.14, -0.78), (0.14, -0.34), (0.58, -0.34)], false, 0.85, 1.0));
            // Subtle text lines.
            ops.push(line_op((-0.28, 0.06), (0.28, 0.06), 0.82, 0.85));
            ops.push(line_op((-0.28, 0.36), (0.18, 0.36), 0.82, 0.85));
        }

        Icon::Clipboard => {
            ops.push(VectorOp::RoundRect {
                rect: (-0.60, -0.58, 0.60, 0.82),
                radius: 0.16,
                fill: false,
                stroke: true,
                width_mul: 0.95,
                alpha_mul: 1.0,
            });
            ops.push(VectorOp::RoundRect {
                rect: (-0.28, -0.80, 0.28, -0.44),
                radius: 0.12,
                fill: true,
                stroke: false,
                width_mul: 1.0,
                alpha_mul: 1.0,
            });
            ops.push(line_op((-0.28, 0.0), (0.28, 0.0), 0.82, 0.85));
            ops.push(line_op((-0.28, 0.32), (0.16, 0.32), 0.82, 0.85));
        }

        Icon::Pin => {
            // Angled SF Symbols pushpin (`pin.fill`).
            ops.push(poly_fill(
                &[
                    (-0.08, -0.74),
                    (0.74, 0.08),
                    (0.54, 0.28),
                    (0.34, 0.16),
                    (-0.04, 0.44),
                    (-0.44, 0.04),
                    (-0.16, -0.34),
                    (-0.28, -0.54),
                ],
                0.30,
                1.0,
            ));
            ops.push(line_op((-0.24, 0.24), (-0.72, 0.72), 1.05, 1.0));
        }

        Icon::Unpin => {
            ops.push(poly_fill(
                &[
                    (-0.08, -0.74),
                    (0.74, 0.08),
                    (0.54, 0.28),
                    (0.34, 0.16),
                    (-0.04, 0.44),
                    (-0.44, 0.04),
                    (-0.16, -0.34),
                    (-0.28, -0.54),
                ],
                0.30,
                0.55,
            ));
            ops.push(line_op((-0.24, 0.24), (-0.72, 0.72), 1.0, 0.55));
            ops.push(line_op((-0.74, -0.74), (0.74, 0.74), 1.05, 1.0));
        }

        Icon::Timer => {
            // Stopwatch body + top crown + angled hand.
            ops.push(VectorOp::Circle {
                cx: 0.0,
                cy: 0.10,
                r: 0.68,
                fill: false,
                stroke: true,
                width_mul: 1.0,
                alpha_mul: 1.0,
            });
            ops.push(line_op((-0.22, -0.82), (0.22, -0.82), 1.05, 1.0));
            ops.push(line_op((0.0, -0.82), (0.0, -0.58), 1.0, 1.0));
            ops.push(line_op((0.50, -0.44), (0.64, -0.58), 0.95, 1.0));
            ops.push(line_op((0.0, 0.10), (0.34, -0.22), 1.0, 1.0));
            ops.push(VectorOp::Circle {
                cx: 0.0,
                cy: 0.10,
                r: 0.09,
                fill: true,
                stroke: false,
                width_mul: 1.0,
                alpha_mul: 1.0,
            });
        }

        Icon::Check => {
            if frame.draw_progress > 0.001 {
                let pts = check_points(frame.draw_progress);
                if pts.len() >= 2 {
                    ops.push(VectorOp::StrokePolyline {
                        pts,
                        closed: false,
                        width_mul: 1.15,
                        alpha_mul: 1.0,
                    });
                }
            }
        }

        Icon::CheckboxEmpty => {
            ops.push(VectorOp::RoundRect {
                rect: (-0.74, -0.74, 0.74, 0.74),
                radius: 0.26,
                fill: false,
                stroke: true,
                width_mul: 1.0,
                alpha_mul: 1.0,
            });
        }

        Icon::CheckboxChecked => {
            ops.push(VectorOp::RoundRect {
                rect: (-0.74, -0.74, 0.74, 0.74),
                radius: 0.26,
                fill: false,
                stroke: true,
                width_mul: 1.0,
                alpha_mul: 1.0,
            });
            if frame.draw_progress > 0.001 {
                let pts: Vec<(f32, f32)> = check_points(frame.draw_progress)
                    .into_iter()
                    .map(|(x, y)| (x * 0.68, y * 0.68))
                    .collect();
                if pts.len() >= 2 {
                    ops.push(VectorOp::StrokePolyline {
                        pts,
                        closed: false,
                        width_mul: 1.10,
                        alpha_mul: 1.0,
                    });
                }
            }
        }

        Icon::Add => {
            ops.push(line_op((0.0, -0.66), (0.0, 0.66), 1.1, 1.0));
            ops.push(line_op((-0.66, 0.0), (0.66, 0.0), 1.1, 1.0));
        }

        Icon::Delete => {
            // Lid + handle.
            ops.push(line_op((-0.68, -0.48), (0.68, -0.48), 1.0, 1.0));
            ops.push(poly_stroke(
                &[(-0.24, -0.48), (-0.24, -0.74), (0.24, -0.74), (0.24, -0.48)],
                false,
                0.95,
                1.0,
            ));
            // Tapered bin body.
            ops.push(poly_stroke(
                &[(-0.52, -0.48), (-0.44, 0.74), (0.44, 0.74), (0.52, -0.48)],
                false,
                0.95,
                1.0,
            ));
            // Inner vertical ribs.
            ops.push(line_op((-0.18, -0.20), (-0.15, 0.48), 0.85, 0.9));
            ops.push(line_op((0.18, -0.20), (0.15, 0.48), 0.85, 0.9));
        }

        Icon::Close => {
            ops.push(line_op((-0.56, -0.56), (0.56, 0.56), 1.15, 1.0));
            ops.push(line_op((0.56, -0.56), (-0.56, 0.56), 1.15, 1.0));
        }

        Icon::Calendar => {
            ops.push(VectorOp::RoundRect {
                rect: (-0.74, -0.56, 0.74, 0.76),
                radius: 0.20,
                fill: false,
                stroke: true,
                width_mul: 0.95,
                alpha_mul: 1.0,
            });
            // Top binding rings.
            ops.push(line_op((-0.36, -0.78), (-0.36, -0.42), 1.05, 1.0));
            ops.push(line_op((0.36, -0.78), (0.36, -0.42), 1.05, 1.0));
            // Header divider.
            ops.push(line_op((-0.72, -0.16), (0.72, -0.16), 0.88, 1.0));
            // Calendar date dots.
            for &y in &[0.14f32, 0.44] {
                for &x in &[-0.36f32, 0.0, 0.36] {
                    ops.push(VectorOp::Circle {
                        cx: x,
                        cy: y,
                        r: 0.075,
                        fill: true,
                        stroke: false,
                        width_mul: 1.0,
                        alpha_mul: 0.95,
                    });
                }
            }
        }

        Icon::Clock => {
            ops.push(VectorOp::Circle {
                cx: 0.0,
                cy: 0.0,
                r: 0.76,
                fill: false,
                stroke: true,
                width_mul: 1.0,
                alpha_mul: 1.0,
            });
            ops.push(poly_stroke(&[(0.0, -0.44), (0.0, 0.0), (0.36, 0.20)], false, 1.0, 1.0));
        }

        Icon::Snooze(minutes) => {
            ops.push(VectorOp::Circle {
                cx: 0.0,
                cy: 0.0,
                r: 0.80,
                fill: false,
                stroke: true,
                width_mul: 1.0,
                alpha_mul: 1.0,
            });
            // The minutes sweep in from 12 o'clock.
            let sweep = minutes.min(59) as f32 * 6.0 * frame.draw_progress;
            if sweep > 0.5 {
                let mut cmds = vec![PathCmd::Move((0.0, 0.0))];
                cmds.extend(arc_to_path_cmds(0.0, 0.0, 0.56, -90.0, sweep - 90.0).into_iter().map(|c| match c {
                    PathCmd::Move(p) => PathCmd::Line(p),
                    c => c,
                }));
                cmds.push(PathCmd::Close);
                ops.push(VectorOp::Path { cmds, fill: true, stroke: false, width_mul: 1.0, alpha_mul: 1.0 });
            }
        }

        Icon::Video => {
            ops.push(VectorOp::RoundRect {
                rect: (-0.86, -0.50, 0.32, 0.50),
                radius: 0.20,
                fill: true,
                stroke: false,
                width_mul: 1.0,
                alpha_mul: 1.0,
            });
            ops.push(poly_fill(&[(0.46, -0.06), (0.82, -0.36), (0.82, 0.36), (0.46, 0.06)], 0.55, 1.0));
        }

        Icon::ArrowUp | Icon::ArrowDown | Icon::ArrowRight => {
            let turn = |(x, y): (f32, f32)| match icon {
                Icon::ArrowUp => (y, -x),
                Icon::ArrowDown => (y, x),
                _ => (x, y),
            };
            ops.push(line_op(turn((-0.70, 0.0)), turn((0.70, 0.0)), 1.1, 1.0));
            ops.push(poly_stroke(&[(0.14, -0.56), (0.70, 0.0), (0.14, 0.56)].map(turn), false, 1.1, 1.0));
        }

        Icon::WaterDrop => {
            // Smooth SF Symbols teardrop (`drop.fill`).
            ops.push(VectorOp::Path {
                cmds: vec![
                    PathCmd::Move((0.0, -0.82)),
                    PathCmd::Cubic((0.18, -0.48), (0.64, -0.02), (0.64, 0.28)),
                    PathCmd::Cubic((0.64, 0.62), (0.36, 0.84), (0.0, 0.84)),
                    PathCmd::Cubic((-0.36, 0.84), (-0.64, 0.62), (-0.64, 0.28)),
                    PathCmd::Cubic((-0.64, -0.02), (-0.18, -0.48), (0.0, -0.82)),
                    PathCmd::Close,
                ],
                fill: true,
                stroke: false,
                width_mul: 1.0,
                alpha_mul: 1.0,
            });
        }

        Icon::Moon => {
            ops.push(VectorOp::Path {
                cmds: moon_crescent_cmds(0.0, 0.0, 0.94),
                fill: true,
                stroke: false,
                width_mul: 1.0,
                alpha_mul: 1.0,
            });
        }

        Icon::Night => {
            ops.push(VectorOp::Path {
                cmds: moon_crescent_cmds(-0.10, 0.08, 0.80),
                fill: true,
                stroke: false,
                width_mul: 1.0,
                alpha_mul: 1.0,
            });
            ops.push(VectorOp::Path {
                cmds: sparkle_star_cmds(0.54, -0.46, 0.24),
                fill: true,
                stroke: false,
                width_mul: 1.0,
                alpha_mul: 1.0,
            });
            ops.push(VectorOp::Path {
                cmds: sparkle_star_cmds(0.24, -0.72, 0.14),
                fill: true,
                stroke: false,
                width_mul: 1.0,
                alpha_mul: 0.9,
            });
        }

        Icon::Cloud => {
            ops.push(VectorOp::Path {
                cmds: cloud_path_cmds(0.08, 0.94),
                fill: true,
                stroke: false,
                width_mul: 1.0,
                alpha_mul: 1.0,
            });
        }

        Icon::Rain => {
            ops.push(VectorOp::Path {
                cmds: cloud_path_cmds(-0.22, 0.82),
                fill: true,
                stroke: false,
                width_mul: 1.0,
                alpha_mul: 1.0,
            });
            for (i, x) in [-0.36f32, 0.0, 0.36].iter().enumerate() {
                ops.push(line_op((*x, 0.34), (*x - 0.14, 0.76), 1.0, wa[i]));
            }
        }

        Icon::Snow => {
            // 6-pointed snowflake (3 axes + tiny chevron branches).
            for i in 0..3 {
                let a = (i as f32) * (PI / 3.0);
                let (c, s) = (a.cos(), a.sin());
                ops.push(line_op((-c * 0.78, -s * 0.78), (c * 0.78, s * 0.78), 0.92, 1.0));
                for dir in [-1.0f32, 1.0] {
                    let bx = dir * c * 0.50;
                    let by = dir * s * 0.50;
                    let a1 = a + 0.55;
                    let a2 = a - 0.55;
                    ops.push(line_op((bx, by), (bx + dir * a1.cos() * 0.24, by + dir * a1.sin() * 0.24), 0.82, 1.0));
                    ops.push(line_op((bx, by), (bx + dir * a2.cos() * 0.24, by + dir * a2.sin() * 0.24), 0.82, 1.0));
                }
            }
        }

        Icon::Storm => {
            ops.push(VectorOp::Path {
                cmds: cloud_path_cmds(-0.24, 0.80),
                fill: true,
                stroke: false,
                width_mul: 1.0,
                alpha_mul: 1.0,
            });
            ops.push(poly_fill(
                &[
                    (0.06, 0.18),
                    (-0.26, 0.56),
                    (0.02, 0.56),
                    (-0.14, 0.92),
                    (0.28, 0.44),
                    (0.0, 0.44),
                ],
                0.20,
                1.0,
            ));
        }

        Icon::Fog => {
            ops.push(VectorOp::Path {
                cmds: cloud_path_cmds(-0.26, 0.76),
                fill: true,
                stroke: false,
                width_mul: 1.0,
                alpha_mul: 0.95,
            });
            ops.push(line_op((-0.66, 0.34), (0.66, 0.34), 0.95, wa[0]));
            ops.push(line_op((-0.52, 0.58), (0.58, 0.58), 0.95, wa[1]));
            ops.push(line_op((-0.62, 0.82), (0.44, 0.82), 0.95, wa[2]));
        }

        Icon::Bell => {
            // Filled SF Symbols bell dome + flared rim + separate bottom clapper arc.
            ops.push(VectorOp::Path {
                cmds: vec![
                    PathCmd::Move((0.0, -0.78)),
                    PathCmd::Cubic((0.40, -0.78), (0.54, -0.44), (0.54, -0.06)),
                    PathCmd::Cubic((0.54, 0.16), (0.66, 0.30), (0.76, 0.40)),
                    PathCmd::Line((0.76, 0.48)),
                    PathCmd::Line((-0.76, 0.48)),
                    PathCmd::Line((-0.76, 0.40)),
                    PathCmd::Cubic((-0.66, 0.30), (-0.54, 0.16), (-0.54, -0.06)),
                    PathCmd::Cubic((-0.54, -0.44), (-0.40, -0.78), (0.0, -0.78)),
                    PathCmd::Close,
                ],
                fill: true,
                stroke: false,
                width_mul: 1.0,
                alpha_mul: 1.0,
            });
            // Clapper arc beneath the rim.
            ops.push(VectorOp::Arc {
                cx: 0.0,
                cy: 0.54,
                r: 0.24,
                start_deg: 15.0,
                end_deg: 165.0,
                width_mul: 1.05,
                alpha_mul: 1.0,
            });
        }

        Icon::Sparkle => {
            // Primary 4-point SF Symbols sparkle + companion upper-right sparkle.
            ops.push(VectorOp::Path {
                cmds: sparkle_star_cmds(-0.12, 0.08, 0.72),
                fill: true,
                stroke: false,
                width_mul: 1.0,
                alpha_mul: 1.0,
            });
            ops.push(VectorOp::Path {
                cmds: sparkle_star_cmds(0.56, -0.54, 0.30),
                fill: true,
                stroke: false,
                width_mul: 1.0,
                alpha_mul: 0.92,
            });
        }

        Icon::Search => {
            ops.push(VectorOp::Circle {
                cx: -0.14,
                cy: -0.14,
                r: 0.52,
                fill: false,
                stroke: true,
                width_mul: 1.05,
                alpha_mul: 1.0,
            });
            ops.push(line_op((0.24, 0.24), (0.74, 0.74), 1.15, 1.0));
        }

        Icon::Settings => {
            // Multi-part 8-tooth SF Symbols gear: outer ring + 8 rounded teeth + center hub.
            ops.push(VectorOp::Circle {
                cx: 0.0,
                cy: 0.0,
                r: 0.56,
                fill: false,
                stroke: true,
                width_mul: 1.15,
                alpha_mul: 1.0,
            });
            for i in 0..8 {
                let a = (i as f32) * (PI / 4.0);
                let (c, s) = (a.cos(), a.sin());
                ops.push(line_op((c * 0.58, s * 0.58), (c * 0.80, s * 0.80), 1.45, 1.0));
            }
            ops.push(VectorOp::Circle {
                cx: 0.0,
                cy: 0.0,
                r: 0.22,
                fill: false,
                stroke: true,
                width_mul: 0.95,
                alpha_mul: 1.0,
            });
        }

        Icon::ChevronLeft => ops.push(poly_stroke(&chevron_points(Dir::Left), false, 1.1, 1.0)),
        Icon::ChevronRight => ops.push(poly_stroke(&chevron_points(Dir::Right), false, 1.1, 1.0)),
        Icon::ChevronDown => ops.push(poly_stroke(&chevron_points(Dir::Down), false, 1.1, 1.0)),
        Icon::ChevronUp => ops.push(poly_stroke(&chevron_points(Dir::Up), false, 1.1, 1.0)),

        Icon::Globe => {
            ops.push(VectorOp::Circle {
                cx: 0.0,
                cy: 0.0,
                r: 0.76,
                fill: false,
                stroke: true,
                width_mul: 0.95,
                alpha_mul: 1.0,
            });
            // Equator.
            ops.push(line_op((-0.76, 0.0), (0.76, 0.0), 0.85, 1.0));
            // Vertical meridian curves (left and right ellipses).
            ops.push(VectorOp::Path {
                cmds: vec![
                    PathCmd::Move((0.0, -0.76)),
                    PathCmd::Cubic((0.44, -0.44), (0.44, 0.44), (0.0, 0.76)),
                    PathCmd::Cubic((-0.44, 0.44), (-0.44, -0.44), (0.0, -0.76)),
                    PathCmd::Close,
                ],
                fill: false,
                stroke: true,
                width_mul: 0.85,
                alpha_mul: 1.0,
            });
        }

        Icon::Camera => {
            // Rounded camera body + top viewfinder hump + lens circle.
            ops.push(VectorOp::RoundRect {
                rect: (-0.82, -0.44, 0.82, 0.66),
                radius: 0.20,
                fill: false,
                stroke: true,
                width_mul: 0.95,
                alpha_mul: 1.0,
            });
            ops.push(poly_stroke(
                &[(-0.36, -0.44), (-0.22, -0.72), (0.22, -0.72), (0.36, -0.44)],
                false,
                0.95,
                1.0,
            ));
            ops.push(VectorOp::Circle {
                cx: 0.0,
                cy: 0.12,
                r: 0.28,
                fill: false,
                stroke: true,
                width_mul: 0.95,
                alpha_mul: 1.0,
            });
        }

        Icon::Mic | Icon::MicOff => {
            // Apple SF-style microphone capsule + U-cradle arc + vertical stem + base.
            ops.push(VectorOp::RoundRect {
                rect: (-0.26, -0.82, 0.26, 0.14),
                radius: 0.26,
                fill: false,
                stroke: true,
                width_mul: 0.95,
                alpha_mul: 1.0,
            });
            ops.push(VectorOp::Arc {
                cx: 0.0,
                cy: -0.04,
                r: 0.50,
                start_deg: 0.0,
                end_deg: 180.0,
                width_mul: 0.95,
                alpha_mul: 1.0,
            });
            ops.push(line_op((0.0, 0.46), (0.0, 0.82), 0.95, 1.0));
            ops.push(line_op((-0.30, 0.82), (0.30, 0.82), 0.95, 1.0));
            if icon == Icon::MicOff {
                ops.push(line_op((-0.72, -0.72), (0.72, 0.72), 1.05, 1.0));
            }
        }

        Icon::Scan => {
            // 4 corner viewfinder brackets + center scan line.
            ops.push(poly_stroke(&[(-0.76, -0.34), (-0.76, -0.76), (-0.34, -0.76)], false, 1.0, 1.0));
            ops.push(poly_stroke(&[(0.34, -0.76), (0.76, -0.76), (0.76, -0.34)], false, 1.0, 1.0));
            ops.push(poly_stroke(&[(0.76, 0.34), (0.76, 0.76), (0.34, 0.76)], false, 1.0, 1.0));
            ops.push(poly_stroke(&[(-0.34, 0.76), (-0.76, 0.76), (-0.76, 0.34)], false, 1.0, 1.0));
            ops.push(line_op((-0.56, 0.0), (0.56, 0.0), 0.95, 1.0));
        }

        Icon::Copy => {
            // Front rounded page.
            ops.push(VectorOp::RoundRect {
                rect: (-0.22, -0.22, 0.74, 0.78),
                radius: 0.16,
                fill: false,
                stroke: true,
                width_mul: 0.95,
                alpha_mul: 1.0,
            });
            // Back offset page (open L-bracket so it does not cross through front).
            ops.push(VectorOp::Path {
                cmds: vec![
                    PathCmd::Move((-0.38, 0.32)),
                    PathCmd::Line((-0.58, 0.32)),
                    PathCmd::Cubic((-0.70, 0.32), (-0.76, 0.24), (-0.76, 0.12)),
                    PathCmd::Line((-0.76, -0.58)),
                    PathCmd::Cubic((-0.76, -0.70), (-0.68, -0.78), (-0.56, -0.78)),
                    PathCmd::Line((0.12, -0.78)),
                    PathCmd::Cubic((0.24, -0.78), (0.30, -0.70), (0.30, -0.58)),
                    PathCmd::Line((0.30, -0.38)),
                ],
                fill: false,
                stroke: true,
                width_mul: 0.95,
                alpha_mul: 0.9,
            });
        }

        Icon::External => {
            // Open square box + top-right diagonal arrow.
            ops.push(poly_stroke(
                &[
                    (0.06, -0.66),
                    (-0.66, -0.66),
                    (-0.66, 0.66),
                    (0.66, 0.66),
                    (0.66, -0.06),
                ],
                false,
                0.95,
                1.0,
            ));
            ops.push(line_op((-0.08, 0.08), (0.72, -0.72), 1.0, 1.0));
            ops.push(poly_stroke(&[(0.22, -0.72), (0.72, -0.72), (0.72, -0.22)], false, 1.0, 1.0));
        }

        Icon::Grid => {
            // 2x2 SF Symbols rounded grid (`square.grid.2x2`).
            for &(l, t, r, b) in &[
                (-0.74f32, -0.74f32, -0.10f32, -0.10f32),
                (0.10, -0.74, 0.74, -0.10),
                (-0.74, 0.10, -0.10, 0.74),
                (0.10, 0.10, 0.74, 0.74),
            ] {
                ops.push(VectorOp::RoundRect {
                    rect: (l, t, r, b),
                    radius: 0.16,
                    fill: false,
                    stroke: true,
                    width_mul: 0.95,
                    alpha_mul: 1.0,
                });
            }
        }

        Icon::Lyrics => {
            // Rounded speech/quote bubble + tail + two lyric lines.
            ops.push(VectorOp::Path {
                cmds: vec![
                    PathCmd::Move((-0.56, -0.72)),
                    PathCmd::Line((0.56, -0.72)),
                    PathCmd::Cubic((0.72, -0.72), (0.80, -0.62), (0.80, -0.46)),
                    PathCmd::Line((0.80, 0.22)),
                    PathCmd::Cubic((0.80, 0.38), (0.72, 0.46), (0.56, 0.46)),
                    PathCmd::Line((-0.14, 0.46)),
                    PathCmd::Line((-0.52, 0.78)),
                    PathCmd::Line((-0.44, 0.46)),
                    PathCmd::Line((-0.56, 0.46)),
                    PathCmd::Cubic((-0.72, 0.46), (-0.80, 0.38), (-0.80, 0.22)),
                    PathCmd::Line((-0.80, -0.46)),
                    PathCmd::Cubic((-0.80, -0.62), (-0.72, -0.72), (-0.56, -0.72)),
                    PathCmd::Close,
                ],
                fill: false,
                stroke: true,
                width_mul: 0.95,
                alpha_mul: 1.0,
            });
            ops.push(line_op((-0.42, -0.26), (0.42, -0.26), 0.88, 0.9));
            ops.push(line_op((-0.42, 0.08), (0.18, 0.08), 0.88, 0.9));
        }

        Icon::Notes => {
            // SF Symbols `square.and.pencil`: open rounded box + diagonal pencil.
            ops.push(poly_stroke(
                &[
                    (0.14, -0.64),
                    (-0.68, -0.64),
                    (-0.68, 0.72),
                    (0.68, 0.72),
                    (0.68, -0.10),
                ],
                false,
                0.95,
                1.0,
            ));
            // Diagonal pencil body + tip.
            ops.push(poly_stroke(
                &[
                    (0.54, -0.78),
                    (0.80, -0.52),
                    (0.06, 0.22),
                    (-0.24, 0.28),
                    (-0.18, -0.02),
                ],
                true,
                0.95,
                1.0,
            ));
        }
    }

    ops
}

// ---------------------------------------------------------------- Direct2D vector renderer

#[cfg(windows)]
mod win_render {
    use super::*;
    use windows::Foundation::Numerics::Matrix3x2;
    use windows::Win32::Graphics::Direct2D::Common::{
        D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW,
        D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D_POINT_2F, D2D_RECT_F,
    };
    use windows::Win32::Graphics::Direct2D::{
        ID2D1DeviceContext, ID2D1Factory1, ID2D1SolidColorBrush, ID2D1StrokeStyle,
        D2D1_CAP_STYLE_ROUND, D2D1_DASH_STYLE_SOLID, D2D1_ELLIPSE, D2D1_LINE_JOIN_ROUND,
        D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES1,
    };

    const MATRIX_IDENTITY: Matrix3x2 = Matrix3x2 {
        M11: 1.0,
        M12: 0.0,
        M21: 0.0,
        M22: 1.0,
        M31: 0.0,
        M32: 0.0,
    };

    fn mat_mul(a: [f32; 6], b: Matrix3x2) -> Matrix3x2 {
        Matrix3x2 {
            M11: a[0] * b.M11 + a[1] * b.M21,
            M12: a[0] * b.M12 + a[1] * b.M22,
            M21: a[2] * b.M11 + a[3] * b.M21,
            M22: a[2] * b.M12 + a[3] * b.M22,
            M31: a[4] * b.M11 + a[5] * b.M21 + b.M31,
            M32: a[4] * b.M12 + a[5] * b.M22 + b.M32,
        }
    }

    fn make_round_stroke(factory: &ID2D1Factory1) -> Option<ID2D1StrokeStyle> {
        let props = D2D1_STROKE_STYLE_PROPERTIES1 {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            dashCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            dashStyle: D2D1_DASH_STYLE_SOLID,
            ..Default::default()
        };
        unsafe { factory.CreateStrokeStyle(&props, None).ok().map(Into::into) }
    }

    unsafe fn draw_path_cmds(
        ctx: &ID2D1DeviceContext,
        factory: &ID2D1Factory1,
        brush: &ID2D1SolidColorBrush,
        stroke_style: Option<&ID2D1StrokeStyle>,
        cmds: &[PathCmd],
        center: (f32, f32),
        half: f32,
        fill: bool,
        stroke: bool,
        sw: f32,
    ) {
        if cmds.is_empty() {
            return;
        }
        let Ok(geom) = factory.CreatePathGeometry() else { return };
        let Ok(sink) = geom.Open() else { return };
        let pt = |p: (f32, f32)| D2D_POINT_2F {
            x: center.0 + p.0 * half,
            y: center.1 + p.1 * half,
        };
        let fig_begin = if fill { D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW };
        let mut open = false;
        for &cmd in cmds {
            match cmd {
                PathCmd::Move(p) => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    }
                    sink.BeginFigure(pt(p), fig_begin);
                    open = true;
                }
                PathCmd::Line(p) => {
                    if open {
                        sink.AddLine(pt(p));
                    }
                }
                PathCmd::Cubic(c1, c2, p3) => {
                    if open {
                        sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                            point1: pt(c1),
                            point2: pt(c2),
                            point3: pt(p3),
                        });
                    }
                }
                PathCmd::Close => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        open = false;
                    }
                }
            }
        }
        if open {
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
        if sink.Close().is_err() {
            return;
        }
        if fill {
            ctx.FillGeometry(&geom, brush, None);
        }
        if stroke && sw > 0.01 {
            ctx.DrawGeometry(&geom, brush, sw, stroke_style);
        }
    }

    /// Pure Direct2D SF Symbols-style vector icon renderer usable on any `ID2D1DeviceContext`
    /// (including `settings_window` and `NativeCompositor`).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_icon_on_ctx_animated(
        ctx: &ID2D1DeviceContext,
        factory: &ID2D1Factory1,
        brush: Option<&ID2D1SolidColorBrush>,
        round_stroke: Option<&ID2D1StrokeStyle>,
        icon: Icon,
        center: (f32, f32),
        size: f32,
        color: Rgba,
        alpha: f32,
        effect: SymbolEffect,
        t: f32,
        reduced_motion: bool,
    ) {
        let base_col = color.fade(alpha);
        if base_col.a <= 0.003 || size <= 0.5 {
            return;
        }

        let frame = eval_effect(effect, t, reduced_motion);
        let ops = build_icon_ops(icon, &frame);
        if ops.is_empty() {
            return;
        }

        let owned_brush;
        let brush = match brush {
            Some(b) => b,
            None => {
                let Ok(b) = (unsafe { ctx.CreateSolidColorBrush(&base_col.to_d2d(), None) }) else {
                    return;
                };
                owned_brush = b;
                &owned_brush
            }
        };

        let owned_stroke;
        let stroke_ref: Option<&ID2D1StrokeStyle> = match round_stroke {
            Some(s) => Some(s),
            None => {
                owned_stroke = make_round_stroke(factory);
                owned_stroke.as_ref()
            }
        };

        let half = size * 0.5;
        let base_sw = stroke_width_for(size);
        let need_xform = !frame.is_identity_transform();

        unsafe {
            let mut prev_xform = MATRIX_IDENTITY;
            if need_xform {
                ctx.GetTransform(&mut prev_xform);
                let m = mat_mul(frame.transform_matrix(center, size), prev_xform);
                ctx.SetTransform(&m);
            }

            for op in &ops {
                match op {
                    VectorOp::StrokePolyline { pts, closed, width_mul, alpha_mul } => {
                        let col = base_col.fade(*alpha_mul);
                        if pts.len() < 2 || col.a <= 0.003 {
                            continue;
                        }
                        let mut cmds = Vec::with_capacity(pts.len() + 1);
                        cmds.push(PathCmd::Move(pts[0]));
                        for &p in &pts[1..] {
                            cmds.push(PathCmd::Line(p));
                        }
                        if *closed {
                            cmds.push(PathCmd::Close);
                        }
                        brush.SetColor(&col.to_d2d());
                        draw_path_cmds(
                            ctx,
                            factory,
                            brush,
                            stroke_ref,
                            &cmds,
                            center,
                            half,
                            false,
                            true,
                            base_sw * width_mul,
                        );
                    }

                    VectorOp::FillPolygon { pts, round_mul, alpha_mul } => {
                        let col = base_col.fade(*alpha_mul);
                        if pts.len() < 3 || col.a <= 0.003 {
                            continue;
                        }
                        let mut cmds = Vec::with_capacity(pts.len() + 1);
                        cmds.push(PathCmd::Move(pts[0]));
                        for &p in &pts[1..] {
                            cmds.push(PathCmd::Line(p));
                        }
                        cmds.push(PathCmd::Close);
                        brush.SetColor(&col.to_d2d());
                        draw_path_cmds(
                            ctx,
                            factory,
                            brush,
                            stroke_ref,
                            &cmds,
                            center,
                            half,
                            true,
                            *round_mul > 0.01,
                            base_sw * round_mul,
                        );
                    }

                    VectorOp::Path { cmds, fill, stroke, width_mul, alpha_mul } => {
                        let col = base_col.fade(*alpha_mul);
                        if cmds.is_empty() || col.a <= 0.003 {
                            continue;
                        }
                        brush.SetColor(&col.to_d2d());
                        draw_path_cmds(
                            ctx,
                            factory,
                            brush,
                            stroke_ref,
                            cmds,
                            center,
                            half,
                            *fill,
                            *stroke,
                            base_sw * width_mul,
                        );
                    }

                    VectorOp::Circle { cx, cy, r, fill, stroke, width_mul, alpha_mul } => {
                        let col = base_col.fade(*alpha_mul);
                        if col.a <= 0.003 || *r <= 0.0 {
                            continue;
                        }
                        brush.SetColor(&col.to_d2d());
                        let ell = D2D1_ELLIPSE {
                            point: D2D_POINT_2F {
                                x: center.0 + cx * half,
                                y: center.1 + cy * half,
                            },
                            radiusX: r * half,
                            radiusY: r * half,
                        };
                        if *fill {
                            ctx.FillEllipse(&ell, brush);
                        }
                        if *stroke {
                            ctx.DrawEllipse(&ell, brush, base_sw * width_mul, stroke_ref);
                        }
                    }

                    VectorOp::RoundRect { rect, radius, fill, stroke, width_mul, alpha_mul } => {
                        let col = base_col.fade(*alpha_mul);
                        if col.a <= 0.003 {
                            continue;
                        }
                        brush.SetColor(&col.to_d2d());
                        let rr = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: center.0 + rect.0 * half,
                                top: center.1 + rect.1 * half,
                                right: center.0 + rect.2 * half,
                                bottom: center.1 + rect.3 * half,
                            },
                            radiusX: radius * half,
                            radiusY: radius * half,
                        };
                        if *fill {
                            ctx.FillRoundedRectangle(&rr, brush);
                        }
                        if *stroke {
                            ctx.DrawRoundedRectangle(&rr, brush, base_sw * width_mul, stroke_ref);
                        }
                    }

                    VectorOp::Arc { cx, cy, r, start_deg, end_deg, width_mul, alpha_mul } => {
                        let col = base_col.fade(*alpha_mul);
                        if col.a <= 0.003 || *r <= 0.0 {
                            continue;
                        }
                        let cmds = arc_to_path_cmds(*cx, *cy, *r, *start_deg, *end_deg);
                        brush.SetColor(&col.to_d2d());
                        draw_path_cmds(
                            ctx,
                            factory,
                            brush,
                            stroke_ref,
                            &cmds,
                            center,
                            half,
                            false,
                            true,
                            base_sw * width_mul,
                        );
                    }
                }
            }

            if need_xform {
                ctx.SetTransform(&prev_xform);
            }
        }
    }

    /// Pure Direct2D helper to draw a static SF Symbols-style vector icon directly on any
    /// `ID2D1DeviceContext` (e.g. `settings_window`).
    pub fn draw_icon_on_ctx(
        ctx: &ID2D1DeviceContext,
        factory: &ID2D1Factory1,
        icon: Icon,
        center: (f32, f32),
        size: f32,
        color: Rgba,
        alpha: f32,
    ) {
        draw_icon_on_ctx_animated(
            ctx,
            factory,
            None,
            None,
            icon,
            center,
            size,
            color,
            alpha,
            SymbolEffect::None,
            0.0,
            false,
        );
    }
}

#[cfg(windows)]
pub use win_render::{draw_icon_on_ctx, draw_icon_on_ctx_animated};

/// Draw `icon` centered on `center` (logical px) at `size` px with `color` (its alpha times `alpha`),
/// using crisp SF Symbols-style Direct2D vector geometry.
#[cfg(windows)]
pub fn draw(
    comp: &crate::render::compositor::NativeCompositor,
    icon: Icon,
    center: (f32, f32),
    size: f32,
    color: Rgba,
    alpha: f32,
) {
    draw_animated(
        comp,
        icon,
        center,
        size,
        color,
        alpha,
        SymbolEffect::None,
        0.0,
        comp.reduced_motion.get(),
    );
}

/// Draw `icon` with an SF Symbols-style [`SymbolEffect`] evaluated at time `t` (seconds).
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub fn draw_animated(
    comp: &crate::render::compositor::NativeCompositor,
    icon: Icon,
    center: (f32, f32),
    size: f32,
    color: Rgba,
    alpha: f32,
    effect: SymbolEffect,
    t: f32,
    reduced_motion: bool,
) {
    draw_icon_on_ctx_animated(
        &comp.d2d_ctx,
        &comp.d2d_factory,
        Some(comp.solid_brush_ref()),
        Some(&comp.round_stroke),
        icon,
        center,
        size,
        comp.remap_ink(color),
        alpha,
        effect,
        t,
        reduced_motion,
    );
}

// ---------------------------------------------------------------- custom path icons (preserved API)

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
    trim_polyline(&[(-0.6, 0.05), (-0.2, 0.45), (0.6, -0.4)], progress)
}

/// The first `progress` (0..=1) of a polyline, measured along its length.
fn trim_polyline(pts: &[(f32, f32)], progress: f32) -> Vec<(f32, f32)> {
    let len = |s: &[(f32, f32)]| (s[1].0 - s[0].0).hypot(s[1].1 - s[0].1);
    let mut left = progress.clamp(0.0, 1.0) * pts.windows(2).map(len).sum::<f32>();
    let mut out = vec![pts[0]];
    for s in pts.windows(2) {
        if left <= 0.0 {
            break;
        }
        let (a, b, l) = (s[0], s[1], len(s));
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

    fn assert_pt_valid(ic: Icon, p: (f32, f32)) {
        assert!(p.0.is_finite() && p.1.is_finite(), "{ic:?} non-finite pt {p:?}");
        assert!(
            p.0.abs() <= 1.25 && p.1.abs() <= 1.25,
            "{ic:?} pt out of normalized bounds: {p:?}"
        );
    }

    #[test]
    fn every_sample_icon_builds_valid_vector_ops() {
        let id = EffectFrame::identity();
        assert_eq!(Icon::SAMPLES.len(), 66);
        for ic in Icon::SAMPLES {
            let ops = build_icon_ops(ic, &id);
            assert!(!ops.is_empty(), "{ic:?} produced no vector ops");
            for op in &ops {
                match op {
                    VectorOp::StrokePolyline { pts, width_mul, alpha_mul, .. } => {
                        assert!(pts.len() >= 2, "{ic:?} polyline too short");
                        assert!(*width_mul > 0.0 && (0.0..=1.0).contains(alpha_mul));
                        for &p in pts {
                            assert_pt_valid(ic, p);
                        }
                    }
                    VectorOp::FillPolygon { pts, alpha_mul, .. } => {
                        assert!(pts.len() >= 3, "{ic:?} polygon too short");
                        assert!((0.0..=1.0).contains(alpha_mul));
                        for &p in pts {
                            assert_pt_valid(ic, p);
                        }
                    }
                    VectorOp::Path { cmds, fill, stroke, alpha_mul, .. } => {
                        assert!(!cmds.is_empty() && (*fill || *stroke));
                        assert!((0.0..=1.0).contains(alpha_mul));
                        for &cmd in cmds {
                            match cmd {
                                PathCmd::Move(p) | PathCmd::Line(p) => assert_pt_valid(ic, p),
                                PathCmd::Cubic(a, b, c) => {
                                    assert_pt_valid(ic, a);
                                    assert_pt_valid(ic, b);
                                    assert_pt_valid(ic, c);
                                }
                                PathCmd::Close => {}
                            }
                        }
                    }
                    VectorOp::Circle { cx, cy, r, fill, stroke, alpha_mul, .. } => {
                        assert_pt_valid(ic, (*cx, *cy));
                        assert!(*r > 0.0 && *r <= 1.0 && (*fill || *stroke));
                        assert!((0.0..=1.0).contains(alpha_mul));
                    }
                    VectorOp::RoundRect { rect, radius, fill, stroke, alpha_mul, .. } => {
                        assert_pt_valid(ic, (rect.0, rect.1));
                        assert_pt_valid(ic, (rect.2, rect.3));
                        assert!(rect.2 > rect.0 && rect.3 > rect.1);
                        assert!(*radius >= 0.0 && (*fill || *stroke));
                        assert!((0.0..=1.0).contains(alpha_mul));
                    }
                    VectorOp::Arc { cx, cy, r, start_deg, end_deg, alpha_mul, .. } => {
                        assert_pt_valid(ic, (*cx, *cy));
                        assert!(*r > 0.0 && (end_deg - start_deg).abs() > 1.0);
                        assert!((0.0..=1.0).contains(alpha_mul));
                        let cmds = arc_to_path_cmds(*cx, *cy, *r, *start_deg, *end_deg);
                        assert!(cmds.len() >= 2);
                    }
                }
            }
        }
    }

    #[test]
    fn variable_wave_modulates_multi_part_icons() {
        let wave = eval_effect(SymbolEffect::VariableWave, 0.3, false);
        for ic in [Icon::Wifi, Icon::Volume, Icon::Bluetooth, Icon::MusicNote] {
            let ops = build_icon_ops(ic, &wave);
            let alphas: Vec<f32> = ops
                .iter()
                .map(|op| match *op {
                    VectorOp::StrokePolyline { alpha_mul, .. }
                    | VectorOp::FillPolygon { alpha_mul, .. }
                    | VectorOp::Path { alpha_mul, .. }
                    | VectorOp::Circle { alpha_mul, .. }
                    | VectorOp::RoundRect { alpha_mul, .. }
                    | VectorOp::Arc { alpha_mul, .. } => alpha_mul,
                })
                .collect();
            let min_a = alphas.iter().copied().fold(1.0f32, f32::min);
            let max_a = alphas.iter().copied().fold(0.0f32, f32::max);
            assert!(
                max_a - min_a > 0.02,
                "{ic:?} should vary sub-part alphas under VariableWave: {alphas:?}"
            );
        }
    }

    #[test]
    fn draw_on_animates_check_and_checkbox() {
        let zero = eval_effect(SymbolEffect::DrawOn(0.0), 0.0, false);
        let full = eval_effect(SymbolEffect::DrawOn(1.0), 0.0, false);
        assert!(build_icon_ops(Icon::Check, &zero).is_empty());
        assert_eq!(build_icon_ops(Icon::Check, &full).len(), 1);
        // CheckboxChecked still draws the outer rounded square at progress 0, then adds check at 1.
        assert_eq!(build_icon_ops(Icon::CheckboxChecked, &zero).len(), 1);
        assert_eq!(build_icon_ops(Icon::CheckboxChecked, &full).len(), 2);
    }

    #[test]
    fn morph_interpolates_play_pause_and_volume_mute() {
        let mid = eval_effect(SymbolEffect::Morph(0.5), 0.0, false);
        assert_eq!(build_icon_ops(Icon::Play, &mid).len(), 2);
        assert_eq!(build_icon_ops(Icon::Pause, &mid).len(), 2);
        // Volume morph adds the diagonal mute slash while fading waves.
        let vol_static = build_icon_ops(Icon::Volume, &EffectFrame::identity());
        let vol_morph = build_icon_ops(Icon::Volume, &mid);
        assert!(vol_morph.len() > vol_static.len());
    }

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
        assert_eq!(Icon::Battery(200).glyph(true), 0xE83F);
        // Battery(0) has shell + nub (2 ops); Battery(5) adds fill bar (3 ops); Charging adds bolt (4 ops).
        let id = EffectFrame::identity();
        assert_eq!(build_icon_ops(Icon::Battery(0), &id).len(), 2);
        assert_eq!(build_icon_ops(Icon::Battery(5), &id).len(), 3);
        assert_eq!(build_icon_ops(Icon::BatteryCharging(5), &id).len(), 4);
    }

    #[test]
    fn play_pause_morph_endpoints() {
        let play = play_pause_vertices(0.0);
        let pause = play_pause_vertices(1.0);
        assert_eq!(play[1][1], play[1][2], "play: right quad collapses to the triangle tip");
        assert_ne!(pause[1][1], pause[1][2]);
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

    #[test]
    fn stroke_width_scales_proportionally_with_clamps() {
        assert!((stroke_width_for(20.0) - 1.9).abs() < 1e-4);
        assert_eq!(stroke_width_for(4.0), 1.1);
        assert_eq!(stroke_width_for(100.0), 4.5);
    }
}
