//! Expanded Page: Shortcuts (iOS Control Center 2x4 Liquid Glass tile grid).

use crate::render::icon_anim::SymbolEffect;
use crate::render::icons::Icon;
use crate::render::tokens::{colors, Rgba};
use crate::render::ui_expanded::HitRect;
use crate::services::store::DEFAULT_SHORTCUT_TILES;

/// Grid dimensions: 4 columns x 2 rows = 8 configurable tiles.
pub const GRID_COLS: usize = 4;
pub const GRID_ROWS: usize = 2;
pub const TILE_COUNT: usize = GRID_COLS * GRID_ROWS;
pub const TILE_GAP_X: f32 = 8.0;
pub const TILE_GAP_Y: f32 = 8.0;
pub const TILE_RADIUS: f32 = 14.0;

/// Metadata for one selectable Control Center shortcut action.
#[derive(Debug, Clone, Copy)]
pub struct ShortcutDef {
    pub id: &'static str,
    pub label: &'static str,
    pub icon: Icon,
    pub accent: Rgba,
    pub effect: SymbolEffect,
}

/// All 12 built-in Control Center shortcut actions.
pub const SHORTCUT_CATALOG: &[ShortcutDef] = &[
    ShortcutDef {
        id: "ask",
        label: "Ask Neux",
        icon: Icon::Sparkle,
        accent: colors::BLUE,
        effect: SymbolEffect::Bounce,
    },
    ShortcutDef {
        id: "ocr",
        label: "Smart OCR",
        icon: Icon::Scan,
        accent: colors::PURPLE,
        effect: SymbolEffect::Bounce,
    },
    ShortcutDef {
        id: "color_picker",
        label: "Color Picker",
        icon: Icon::WaterDrop,
        accent: colors::PINK,
        effect: SymbolEffect::Bounce,
    },
    ShortcutDef {
        id: "mirror",
        label: "Quick Mirror",
        icon: Icon::Camera,
        accent: colors::GREEN,
        effect: SymbolEffect::Bounce,
    },
    ShortcutDef {
        id: "caffeine",
        label: "Caffeine",
        icon: Icon::Sun,
        accent: colors::ORANGE,
        effect: SymbolEffect::Rotate,
    },
    ShortcutDef {
        id: "timer_5m",
        label: "5m Timer",
        icon: Icon::Timer,
        accent: colors::YELLOW,
        effect: SymbolEffect::Wiggle,
    },
    ShortcutDef {
        id: "mute",
        label: "Mute Audio",
        icon: Icon::VolumeMute,
        accent: colors::RED,
        effect: SymbolEffect::VariableWave,
    },
    ShortcutDef {
        id: "settings",
        label: "Settings",
        icon: Icon::Settings,
        accent: colors::TEXT_SECONDARY,
        effect: SymbolEffect::Rotate,
    },
    ShortcutDef {
        id: "focus_toggle",
        label: "Focus",
        icon: Icon::Timer,
        accent: colors::PURPLE,
        effect: SymbolEffect::Wiggle,
    },
    ShortcutDef {
        id: "water_drink",
        label: "+Water",
        icon: Icon::WaterDrop,
        accent: colors::CYAN,
        effect: SymbolEffect::Bounce,
    },
    ShortcutDef {
        id: "new_note",
        label: "Quick Note",
        icon: Icon::Notes,
        accent: colors::YELLOW,
        effect: SymbolEffect::Bounce,
    },
    ShortcutDef {
        id: "qr_latest",
        label: "QR Share",
        icon: Icon::External,
        accent: colors::BLUE,
        effect: SymbolEffect::Bounce,
    },
];

/// Look up a shortcut definition by id, falling back to `"ask"` (`SHORTCUT_CATALOG[0]`).
pub fn lookup(id: &str) -> &'static ShortcutDef {
    SHORTCUT_CATALOG
        .iter()
        .find(|d| d.id == id)
        .unwrap_or(&SHORTCUT_CATALOG[0])
}

/// Live active flags for stateful Control Center tiles.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShortcutStates {
    pub caffeine_active: bool,
    pub muted: bool,
    pub focus_running: bool,
    pub mirror_active: bool,
}

impl ShortcutStates {
    pub fn is_active(&self, id: &str) -> bool {
        match id {
            "caffeine" => self.caffeine_active,
            "mute" => self.muted,
            "focus_toggle" => self.focus_running,
            "mirror" => self.mirror_active,
            _ => false,
        }
    }
}

/// Hit targets emitted by the Shortcuts page each frame.
#[derive(Debug, Clone, Default)]
pub struct ShortcutHits {
    pub tiles: Vec<(String, HitRect)>,
}

/// Compute the 2x4 tile bounds inside `area` (4 columns x 2 rows, never overlapping).
pub fn tile_grid_rects(area: HitRect) -> [HitRect; TILE_COUNT] {
    let w = (area.right - area.left).max(0.0);
    let h = (area.bottom - area.top).max(0.0);
    let tile_w = ((w - TILE_GAP_X * (GRID_COLS as f32 - 1.0)) / GRID_COLS as f32).max(1.0);
    let tile_h = ((h - TILE_GAP_Y * (GRID_ROWS as f32 - 1.0)) / GRID_ROWS as f32).max(1.0);

    std::array::from_fn(|i| {
        let col = i % GRID_COLS;
        let row = i / GRID_COLS;
        let left = area.left + col as f32 * (tile_w + TILE_GAP_X);
        let top = area.top + row as f32 * (tile_h + TILE_GAP_Y);
        HitRect::new(left, top, left + tile_w, top + tile_h)
    })
}

/// Draw the 2x4 iOS Control Center Liquid Glass tile grid.
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
pub fn draw(
    comp: &crate::render::compositor::NativeCompositor,
    pill: &crate::render::compositor::PillRect,
    configured_tiles: &[String],
    states: ShortcutStates,
    ui: &crate::render::pages::common::Ui<'_>,
    alpha: f32,
    content_top: f32,
    content_bottom: f32,
) -> ShortcutHits {
    use crate::render::compositor::{rect, Align, LayerFx};
    use crate::render::icons;
    use crate::render::motion::MotionPreset;
    use crate::render::pages::common::is_hot;
    use crate::render::tokens::{expanded_layout as el, header_layout as hl, TextStyle};
    use windows::Win32::Graphics::Direct2D::Common::D2D_POINT_2F;

    let area = HitRect::new(
        pill.left + hl::SIDE_PAD,
        content_top + 4.0,
        pill.right() - hl::SIDE_PAD,
        content_bottom - 4.0,
    );
    let rects = tile_grid_rects(area);
    let reduced = comp.reduced_motion.get();
    let mut hits = ShortcutHits {
        tiles: Vec::with_capacity(TILE_COUNT),
    };

    for (idx, r) in rects.into_iter().enumerate() {
        let tile_id = configured_tiles
            .get(idx)
            .map(|s| s.as_str())
            .unwrap_or(DEFAULT_SHORTCUT_TILES[idx]);
        let def = lookup(tile_id);
        let active = states.is_active(def.id);

        let key = format!("shortcut.tile.{idx}");
        let h = ui.hover_t(&key, r).clamp(0.0, 1.0);
        let p = ui
            .spring(
                &format!("{key}.p"),
                is_hot(ui.press, r) as u8 as f32,
                MotionPreset::Press,
            )
            .clamp(0.0, 1.2);
        let scale = 1.0 - (1.0 - el::PRESS_SCALE) * p;
        let center = ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5);

        comp.with_layer(LayerFx::new(1.0, scale, (0.0, 0.0), 0.0, center), |c| {
            // Base glass fill: tinted glow when active, frosted translucent glass when idle.
            let fill = if active {
                def.accent.with_alpha((0.24 + 0.06 * h) * alpha)
            } else {
                Rgba::new(1.0, 1.0, 1.0, (0.08 + 0.06 * h) * alpha)
            };
            c.fill_squircle((r.left, r.top, r.right, r.bottom), TILE_RADIUS, fill);

            // Crisp 1 px accent rim when active, or subtle specular top hairline when idle.
            if active {
                c.stroke_squircle(
                    (r.left, r.top, r.right, r.bottom),
                    TILE_RADIUS,
                    1.0,
                    def.accent.with_alpha((0.72 + 0.18 * h) * alpha),
                );
            } else {
                let rim_a = (0.09 + 0.09 * h) * alpha;
                c.stroke_squircle(
                    (r.left, r.top, r.right, r.bottom),
                    TILE_RADIUS,
                    0.75,
                    colors::GLASS_SPECULAR.with_alpha(rim_a),
                );
            }

            // Subtle 1 px top specular catch along the flat crown of the squircle.
            let hair_inset = (TILE_RADIUS * 0.65).min((r.right - r.left) * 0.25);
            let hair_a = if active { 0.28 } else { 0.16 + 0.08 * h } * alpha;
            if let Ok(brush) = c.create_brush(colors::GLASS_SPECULAR.with_alpha(hair_a).to_d2d()) {
                unsafe {
                    c.d2d_ctx.DrawLine(
                        D2D_POINT_2F {
                            x: r.left + hair_inset,
                            y: r.top + 0.75,
                        },
                        D2D_POINT_2F {
                            x: r.right - hair_inset,
                            y: r.top + 0.75,
                        },
                        &brush,
                        1.0,
                        None,
                    );
                }
            }

            // Animated SF vector icon.
            let tile_h = r.bottom - r.top;
            let icon_y = r.top + tile_h * 0.37;
            let icon_col = if active {
                colors::TEXT_PRIMARY
            } else if h > 0.02 {
                def.accent
            } else {
                def.accent.fade(0.92)
            };
            let (eff, eff_t) = if p > 0.02 {
                (def.effect, (p * 0.22).clamp(0.0, 1.0))
            } else if h > 0.02 {
                (def.effect, (h * 0.22).clamp(0.0, 1.0))
            } else if active {
                (def.effect, 0.12)
            } else {
                (SymbolEffect::None, 0.0)
            };
            icons::draw_animated(
                c,
                def.icon,
                (center.0, icon_y),
                17.5,
                icon_col,
                alpha,
                eff,
                eff_t,
                reduced,
            );

            // Tile caption below the icon.
            let label_col = if active || h > 0.35 {
                colors::TEXT_PRIMARY
            } else {
                colors::TEXT_SECONDARY
            };
            c.text(
                def.label,
                TextStyle::Caption,
                rect(r.left + 4.0, r.top + tile_h * 0.58, r.right - 4.0, r.bottom - 3.0),
                label_col.fade(alpha),
                Align::Center,
            );
        });

        hits.tiles.push((def.id.to_string(), r));
    }

    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_has_twelve_unique_entries_and_lookup_works() {
        assert_eq!(SHORTCUT_CATALOG.len(), 12);
        let mut ids = Vec::new();
        for def in SHORTCUT_CATALOG {
            assert!(!def.id.is_empty());
            assert!(!def.label.is_empty());
            assert!(!ids.contains(&def.id), "duplicate shortcut id {}", def.id);
            ids.push(def.id);
            assert_eq!(lookup(def.id).id, def.id);
        }
        // Unknown id falls back cleanly to "ask".
        assert_eq!(lookup("does_not_exist").id, "ask");
        // Every default tile exists in the catalog.
        for &id in &DEFAULT_SHORTCUT_TILES {
            assert_eq!(lookup(id).id, id);
        }
    }

    #[test]
    fn grid_2x4_bounds_fit_and_never_overlap() {
        let area = HitRect::new(20.0, 36.0, 432.0, 144.0);
        let rects = tile_grid_rects(area);
        assert_eq!(rects.len(), 8);

        for (i, r) in rects.iter().enumerate() {
            assert!(r.left >= area.left - 1e-3, "tile {i} left out of bounds");
            assert!(r.right <= area.right + 1e-3, "tile {i} right out of bounds");
            assert!(r.top >= area.top - 1e-3, "tile {i} top out of bounds");
            assert!(r.bottom <= area.bottom + 1e-3, "tile {i} bottom out of bounds");
            assert!(r.right - r.left > 40.0, "tile {i} too narrow");
            assert!(r.bottom - r.top > 30.0, "tile {i} too short");
        }

        // Verify no pair of tiles overlaps.
        for i in 0..rects.len() {
            for j in (i + 1)..rects.len() {
                let a = rects[i];
                let b = rects[j];
                let overlap_x = a.left < b.right && b.left < a.right;
                let overlap_y = a.top < b.bottom && b.top < a.bottom;
                assert!(
                    !(overlap_x && overlap_y),
                    "tiles {i} and {j} overlap: {a:?} vs {b:?}"
                );
            }
        }
    }

    #[test]
    fn stateful_tile_active_flags() {
        let mut s = ShortcutStates::default();
        for def in SHORTCUT_CATALOG {
            assert!(!s.is_active(def.id));
        }
        s.caffeine_active = true;
        s.muted = true;
        s.focus_running = true;
        s.mirror_active = true;
        assert!(s.is_active("caffeine"));
        assert!(s.is_active("mute"));
        assert!(s.is_active("focus_toggle"));
        assert!(s.is_active("mirror"));
        assert!(!s.is_active("ask"));
        assert!(!s.is_active("settings"));
    }
}
