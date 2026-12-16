//! Pure macOS Tahoe 4-edge floating squircle tray layout engine:
//! `[Launchpad + Spotlight] | [Apps] | [Media + File Shelf Stack + Widgets] | [Control Center & Clock]`
//!
//! Features smooth parabolic cosine hover magnification with neighbor compression
//! (keeping tray width/height rock-solid), launch bounce spring physics, glowing running
//! dot indicators, floating hover tooltip placement, drag insertion markers, and hit-testing.

use std::collections::BTreeMap;
use std::f32::consts::PI;

use crate::DockEdge;

/// Axis-aligned rectangle in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn center(&self) -> [f32; 2] {
        [self.x + self.w * 0.5, self.y + self.h * 0.5]
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.right() && py >= self.y && py <= self.bottom()
    }
}

/// Which of the 4 macOS Tahoe Dock sections an item belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DockSection {
    /// Launchpad + Spotlight Search
    SystemLeft = 0,
    /// Pinned & Running Applications
    Apps = 1,
    /// Media Pill + File Shelf Stack + Active Widgets
    Widgets = 2,
    /// Control Center & Clock
    SystemRight = 3,
}

/// Semantic kind of an item laid out inside the Dock tray.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DockItemKind {
    Launchpad,
    Spotlight,
    App {
        app_id: String,
        pinned: bool,
        running: bool,
        focused: bool,
        window_count: usize,
    },
    MediaPill,
    FileShelf,
    Widget {
        widget_id: String,
    },
    ControlCenter,
    Clock,
}

impl DockItemKind {
    pub fn section(&self) -> DockSection {
        match self {
            Self::Launchpad | Self::Spotlight => DockSection::SystemLeft,
            Self::App { .. } => DockSection::Apps,
            Self::MediaPill | Self::FileShelf | Self::Widget { .. } => DockSection::Widgets,
            Self::ControlCenter | Self::Clock => DockSection::SystemRight,
        }
    }
}

/// Input descriptor for a single Dock item before layout.
#[derive(Debug, Clone, PartialEq)]
pub struct DockItemInput {
    pub id: String,
    pub label: String,
    pub kind: DockItemKind,
    /// Base logical span along the Dock's main axis (width on Bottom/Top, height on Left/Right).
    /// Pass `0.0` to default to the standard icon slot size (`bar_size - 12.0`).
    pub base_main_span: f32,
    /// Whether this item participates in the macOS parabolic cosine hover magnification wave.
    pub magnifiable: bool,
}

/// Hairline divider separating two non-empty Dock sections.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DividerLayout {
    pub rect: RectF,
}

/// Glowing running-app dot indicator placed between the app icon and the screen edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RunningDotLayout {
    pub center: [f32; 2],
    pub radius: f32,
    pub focused: bool,
    pub glow_strength: f32,
}

/// Computed layout for a single Dock item.
#[derive(Debug, Clone, PartialEq)]
pub struct DockItemLayout {
    pub id: String,
    pub label: String,
    pub kind: DockItemKind,
    /// Unmagnified slot rectangle inside the tray.
    pub base_rect: RectF,
    /// Magnified + bounced visual rectangle (pops smoothly toward screen center).
    pub visual_rect: RectF,
    /// Magnification scale factor (`1.0..=max_scale`).
    pub scale: f32,
    /// Current launch-bounce offset in logical pixels (toward screen center).
    pub bounce_offset_px: f32,
    pub running_dot: Option<RunningDotLayout>,
    pub hovered: bool,
}

/// Floating macOS-style pill tooltip anchored to the currently hovered Dock item.
#[derive(Debug, Clone, PartialEq)]
pub struct TooltipLayout {
    pub text: String,
    pub rect: RectF,
    pub anchor_center: [f32; 2],
}

/// Input parameters for a single Dock layout pass.
#[derive(Debug, Clone, PartialEq)]
pub struct DockLayoutParams {
    pub edge: DockEdge,
    /// Monitor dimensions `[width, height]` in logical pixels.
    pub monitor_size_logical: [f32; 2],
    /// Tray thickness in logical pixels (default `56.0`).
    pub bar_size_logical: f32,
    /// Floating margin from the anchored screen edge in logical pixels (default `10.0`).
    pub floating_margin_logical: f32,
    /// Auto-hide slide progress (`0.0` = fully visible, `1.0` = fully retracted off-edge).
    pub hide_progress: f32,
    pub hover_magnification: bool,
    pub magnification_scale: f32,
    /// Cursor position in monitor-local logical coordinates, if hovering over/near the Dock.
    pub cursor_logical: Option<[f32; 2]>,
    /// Optional drag-to-pin / drag-to-reorder insertion index within the `Apps` section.
    pub drag_insertion_index: Option<usize>,
}

impl Default for DockLayoutParams {
    fn default() -> Self {
        Self {
            edge: DockEdge::Bottom,
            monitor_size_logical: [1920.0, 1080.0],
            bar_size_logical: 56.0,
            floating_margin_logical: 10.0,
            hide_progress: 0.0,
            hover_magnification: true,
            magnification_scale: 1.45,
            cursor_logical: None,
            drag_insertion_index: None,
        }
    }
}

/// Complete computed geometry for one frame of Neux Dock.
#[derive(Debug, Clone, PartialEq)]
pub struct DockLayoutResult {
    pub edge: DockEdge,
    pub tray_rect: RectF,
    pub corner_radius: f32,
    pub items: Vec<DockItemLayout>,
    pub dividers: Vec<DividerLayout>,
    pub tooltip: Option<TooltipLayout>,
    pub insertion_marker: Option<RectF>,
}

/// Damped harmonic oscillator driving the macOS-style launch bounce animation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BounceSpring {
    pub offset: f32,
    pub velocity: f32,
    pub active: bool,
}

impl Default for BounceSpring {
    fn default() -> Self {
        Self {
            offset: 0.0,
            velocity: 0.0,
            active: false,
        }
    }
}

impl BounceSpring {
    const STIFFNESS: f32 = 340.0;
    const DAMPING: f32 = 15.0;
    const LAUNCH_IMPULSE: f32 = 310.0;
    const HOP_IMPULSE: f32 = 175.0;
    const DIP_IMPULSE: f32 = -115.0;

    /// Trigger a crisp upward launch bounce impulse.
    pub fn trigger(&mut self) {
        self.velocity = Self::LAUNCH_IMPULSE;
        self.active = true;
    }

    /// Trigger a light, tactile single-hop feedback impulse (e.g. clicking a widget or focusing an app).
    pub fn trigger_hop(&mut self) {
        self.velocity = self.velocity.max(Self::HOP_IMPULSE);
        self.active = true;
    }

    /// Trigger a subtle downward squish-dip when minimizing an app window back into the Dock.
    pub fn trigger_dip(&mut self) {
        self.velocity = Self::DIP_IMPULSE;
        self.active = true;
    }

    /// Advance the spring by `dt_secs`. Returns `true` while still animating.
    pub fn step(&mut self, dt_secs: f32) -> bool {
        if !self.active {
            return false;
        }
        let dt = dt_secs.clamp(0.0, 0.05);
        let accel = -Self::STIFFNESS * self.offset - Self::DAMPING * self.velocity;
        self.velocity += accel * dt;
        self.offset += self.velocity * dt;

        // Soft floor at -5.0 for gentle minimize dip, elastic bounce above 0.0 for launches.
        if self.offset < -5.0 {
            self.offset = -5.0;
            self.velocity = -self.velocity * 0.35;
        } else if self.offset < 0.0 && self.velocity < -140.0 {
            self.offset = 0.0;
            self.velocity = -self.velocity * 0.48;
        }

        if self.offset.abs() < 0.15 && self.velocity.abs() < 1.5 {
            self.offset = 0.0;
            self.velocity = 0.0;
            self.active = false;
        }
        self.active
    }

    pub fn is_settled(&self) -> bool {
        !self.active
    }
}

/// Manages per-item launch bounce springs with 0% idle CPU when all springs are settled.
#[derive(Debug, Clone, Default)]
pub struct BounceTracker {
    springs: BTreeMap<String, BounceSpring>,
}

impl BounceTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn trigger(&mut self, item_id: impl Into<String>) {
        self.springs.entry(item_id.into()).or_default().trigger();
    }

    pub fn trigger_hop(&mut self, item_id: impl Into<String>) {
        self.springs
            .entry(item_id.into())
            .or_default()
            .trigger_hop();
    }

    pub fn trigger_dip(&mut self, item_id: impl Into<String>) {
        self.springs
            .entry(item_id.into())
            .or_default()
            .trigger_dip();
    }

    /// Step all active bounce springs. Returns `true` if any spring is still animating.
    pub fn step(&mut self, dt_secs: f32) -> bool {
        let mut any_active = false;
        self.springs.retain(|_, spring| {
            let active = spring.step(dt_secs);
            any_active |= active;
            active
        });
        any_active
    }

    pub fn offset_for(&self, item_id: &str) -> f32 {
        self.springs
            .get(item_id)
            .map(|s| s.offset)
            .unwrap_or(0.0)
    }

    pub fn is_idle(&self) -> bool {
        self.springs.is_empty()
    }
}

/// Compute smooth parabolic cosine hover magnification scales for each item.
///
/// For any magnifiable item within `radius_px` of `cursor_main`:
/// `wave = 0.5 * (1.0 + cos(PI * dist / radius_px))`
/// `scale = 1.0 + (max_scale - 1.0) * wave`
pub fn compute_magnification_scales(
    centers: &[f32],
    magnifiable: &[bool],
    cursor_main: Option<f32>,
    max_scale: f32,
    radius_px: f32,
) -> Vec<f32> {
    let n = centers.len().min(magnifiable.len());
    let mut scales = vec![1.0f32; n];
    let Some(cursor) = cursor_main else {
        return scales;
    };
    let clamped_max = max_scale.clamp(1.0, 2.0);
    if clamped_max <= 1.001 || radius_px <= 1.0 {
        return scales;
    }

    for i in 0..n {
        if !magnifiable[i] {
            continue;
        }
        let dist = (centers[i] - cursor).abs();
        if dist < radius_px {
            let u = dist / radius_px;
            let wave = 0.5 * (1.0 + (PI * u).cos());
            scales[i] = 1.0 + (clamped_max - 1.0) * wave;
        }
    }
    scales
}

/// Compute a complete 4-edge macOS Tahoe Liquid Glass Dock layout.
///
/// The tray's main-axis length stays **strictly constant** during hover magnification:
/// magnified icons grow perpendicular toward the screen center while neighboring icons
/// smoothly compress inside the fixed tray span.
pub fn compute_dock_layout(
    params: &DockLayoutParams,
    inputs: &[DockItemInput],
    bounces: Option<&BounceTracker>,
) -> DockLayoutResult {
    let horizontal = matches!(params.edge, DockEdge::Bottom | DockEdge::Top);
    let bar_thickness = params.bar_size_logical.clamp(38.0, 96.0);
    // Generous capsule cross-axis padding (+5px breathing room top & bottom) so icons and
    // active indicator dots sit cleanly inside the glass rim without colliding with highlights.
    let tray_thickness = (bar_thickness + 8.0).clamp(46.0, 104.0);
    let icon_size = (bar_thickness - 14.0).max(26.0);
    let tray_pad_main = 14.0f32;
    let item_gap = 8.0f32;
    let divider_pad = 9.0f32;
    let divider_thickness = 1.0f32;
    let corner_radius = (tray_thickness * 0.32).clamp(16.0, 26.0);

    // Preserve exact unified input order (free placement of apps, widgets, and system items, zero dividers).
    let ordered: Vec<&DockItemInput> = inputs.iter().collect();

    // Determine unmagnified main-axis span for every item (no section dividers).
    let mut base_spans: Vec<f32> = Vec::with_capacity(ordered.len());
    let divider_before_item: Vec<bool> = vec![false; ordered.len()];

    for item in &ordered {
        let span = if item.base_main_span > 1.0 {
            if horizontal {
                item.base_main_span
            } else {
                // On vertical left/right edges, cap wide horizontal pills so vertical dock stays compact.
                item.base_main_span.min(bar_thickness + 8.0)
            }
        } else {
            icon_size
        };
        base_spans.push(span);
    }

    // Compute exact fixed tray main-axis length.
    let mut content_main = 0.0f32;
    for (idx, &span) in base_spans.iter().enumerate() {
        if idx > 0 {
            if divider_before_item[idx] {
                content_main += divider_pad * 2.0 + divider_thickness;
            } else {
                content_main += item_gap;
            }
        }
        content_main += span;
    }

    let tray_main = (content_main + tray_pad_main * 2.0).max(tray_thickness);
    let [mon_w, mon_h] = params.monitor_size_logical;
    let margin = params.floating_margin_logical.max(0.0);
    let hide_slide = params.hide_progress.clamp(0.0, 1.0) * (tray_thickness + margin + 12.0);

    // Position the floating squircle tray on the chosen screen edge.
    let tray_rect = match params.edge {
        DockEdge::Bottom => RectF::new(
            ((mon_w - tray_main) * 0.5).max(margin),
            mon_h - margin - tray_thickness + hide_slide,
            tray_main,
            tray_thickness,
        ),
        DockEdge::Top => RectF::new(
            ((mon_w - tray_main) * 0.5).max(margin),
            margin - hide_slide,
            tray_main,
            tray_thickness,
        ),
        DockEdge::Left => RectF::new(
            margin - hide_slide,
            ((mon_h - tray_main) * 0.5).max(margin),
            tray_thickness,
            tray_main,
        ),
        DockEdge::Right => RectF::new(
            mon_w - margin - tray_thickness + hide_slide,
            ((mon_h - tray_main) * 0.5).max(margin),
            tray_thickness,
            tray_main,
        ),
    };

    // Lay out unmagnified base rects and section dividers.
    let tray_main_start = if horizontal { tray_rect.x } else { tray_rect.y };
    let tray_cross_start = if horizontal { tray_rect.y } else { tray_rect.x };
    let cross_inset = (tray_thickness - icon_size) * 0.5;

    let mut base_rects: Vec<RectF> = Vec::with_capacity(ordered.len());
    let mut base_centers: Vec<f32> = Vec::with_capacity(ordered.len());
    let mut magnifiable_flags: Vec<bool> = Vec::with_capacity(ordered.len());
    let mut dividers: Vec<DividerLayout> = Vec::new();

    let mut cursor_m = tray_main_start + tray_pad_main;
    for (idx, item) in ordered.iter().enumerate() {
        if idx > 0 {
            if divider_before_item[idx] {
                let div_pos = cursor_m + divider_pad;
                let div_len = (tray_thickness * 0.50).max(18.0);
                let div_cross = tray_cross_start + (tray_thickness - div_len) * 0.5;
                let rect = if horizontal {
                    RectF::new(div_pos, div_cross, divider_thickness, div_len)
                } else {
                    RectF::new(div_cross, div_pos, div_len, divider_thickness)
                };
                dividers.push(DividerLayout { rect });
                cursor_m += divider_pad * 2.0 + divider_thickness;
            } else {
                cursor_m += item_gap;
            }
        }

        let span = base_spans[idx];
        let rect = if horizontal {
            RectF::new(cursor_m, tray_cross_start + cross_inset, span, icon_size)
        } else {
            RectF::new(tray_cross_start + cross_inset, cursor_m, icon_size, span)
        };
        base_centers.push(cursor_m + span * 0.5);
        magnifiable_flags.push(item.magnifiable);
        base_rects.push(rect);
        cursor_m += span;
    }

    // Check if the cursor is within the interactive hover corridor of the tray.
    let active_cursor_main = params.cursor_logical.and_then(|[cx, cy]| {
        let hover_band = RectF::new(
            tray_rect.x - 16.0,
            tray_rect.y - 28.0,
            tray_rect.w + 32.0,
            tray_rect.h + 56.0,
        );
        if hover_band.contains(cx, cy) {
            Some(if horizontal { cx } else { cy })
        } else {
            None
        }
    });

    let mag_radius = (icon_size * 2.6).max(110.0);
    let scales = if params.hover_magnification {
        compute_magnification_scales(
            &base_centers,
            &magnifiable_flags,
            active_cursor_main,
            params.magnification_scale,
            mag_radius,
        )
    } else {
        vec![1.0; ordered.len()]
    };

    // Neighbor compression: redistribute magnified visual centers strictly inside the fixed
    // `[content_start, content_end]` span so the tray width/height NEVER changes.
    let content_start = tray_main_start + tray_pad_main;
    let content_end = tray_main_start + tray_main - tray_pad_main;
    let fixed_span = (content_end - content_start).max(1.0);

    let desired_weights: Vec<f32> = base_spans
        .iter()
        .zip(scales.iter())
        .map(|(&span, &s)| span * (1.0 + (s - 1.0) * 0.55))
        .collect();
    let total_desired: f32 = desired_weights.iter().sum::<f32>().max(1.0);
    let total_base: f32 = base_spans.iter().sum::<f32>().max(1.0);

    // Compute smoothly compressed main-axis centers when any item is magnified.
    let mut visual_centers = base_centers.clone();
    if (total_desired - total_base).abs() > 0.01 {
        let mut accum = 0.0f32;
        for idx in 0..ordered.len() {
            let w = desired_weights[idx];
            let frac = (accum + w * 0.5) / total_desired;
            let compressed_center = content_start + frac * fixed_span;
            // Blend 65% compressed center + 35% base center so non-hovered sections stay anchored.
            visual_centers[idx] = base_centers[idx] * 0.35 + compressed_center * 0.65;
            accum += w;
        }
    }

    // Build final DockItemLayout entries with pop-out growth, bounce, running dots, and hover.
    let mut items: Vec<DockItemLayout> = Vec::with_capacity(ordered.len());
    let mut hovered_idx: Option<usize> = None;

    for (idx, item) in ordered.iter().enumerate() {
        let base = base_rects[idx];
        let scale = scales[idx];
        let bounce_px = bounces.map(|b| b.offset_for(&item.id)).unwrap_or(0.0);
        // Subtle optical lift on app icons so running indicator dots have crisp macOS breathing room.
        let icon_lift = if matches!(item.kind, DockItemKind::App { .. }) {
            2.2
        } else {
            0.0
        };
        let vis_main = base_spans[idx] * scale;
        let vis_cross = icon_size * scale;
        let center_m = visual_centers[idx];

        // Pop magnified icons & launch bounce perpendicular toward the screen center.
        let visual_rect = match params.edge {
            DockEdge::Bottom => {
                let bottom_anchor = base.bottom() - bounce_px - icon_lift;
                RectF::new(
                    center_m - vis_main * 0.5,
                    bottom_anchor - vis_cross,
                    vis_main,
                    vis_cross,
                )
            }
            DockEdge::Top => {
                let top_anchor = base.y + bounce_px + icon_lift;
                RectF::new(center_m - vis_main * 0.5, top_anchor, vis_main, vis_cross)
            }
            DockEdge::Left => {
                let left_anchor = base.x + bounce_px + icon_lift;
                RectF::new(left_anchor, center_m - vis_main * 0.5, vis_cross, vis_main)
            }
            DockEdge::Right => {
                let right_anchor = base.right() - bounce_px - icon_lift;
                RectF::new(
                    right_anchor - vis_cross,
                    center_m - vis_main * 0.5,
                    vis_cross,
                    vis_main,
                )
            }
        };

        let is_hovered = params
            .cursor_logical
            .map(|[cx, cy]| visual_rect.contains(cx, cy) || base.contains(cx, cy))
            .unwrap_or(false);
        if is_hovered {
            hovered_idx = Some(idx);
        }

        let running_dot = match &item.kind {
            DockItemKind::App {
                running: true,
                focused,
                ..
            } => {
                let dot_center = match params.edge {
                    DockEdge::Bottom => [center_m, tray_rect.bottom() - 5.2],
                    DockEdge::Top => [center_m, tray_rect.y + 5.2],
                    DockEdge::Left => [tray_rect.x + 5.2, center_m],
                    DockEdge::Right => [tray_rect.right() - 5.2, center_m],
                };
                Some(RunningDotLayout {
                    center: dot_center,
                    radius: if *focused { 2.2 } else { 1.8 },
                    focused: *focused,
                    glow_strength: if *focused { 0.85 } else { 0.45 },
                })
            }
            _ => None,
        };

        items.push(DockItemLayout {
            id: item.id.clone(),
            label: item.label.clone(),
            kind: item.kind.clone(),
            base_rect: base,
            visual_rect,
            scale,
            bounce_offset_px: bounce_px,
            running_dot,
            hovered: is_hovered,
        });
    }

    // Floating macOS hover tooltip anchored on the screen-center side of the hovered item.
    let tooltip = hovered_idx.map(|idx| {
        let hovered = &items[idx];
        let est_w = ((hovered.label.chars().count() as f32) * 7.2 + 22.0).clamp(54.0, 240.0);
        let est_h = 26.0f32;
        let gap = 10.0f32;
        let [cx, cy] = hovered.visual_rect.center();

        let rect = match params.edge {
            DockEdge::Bottom => RectF::new(
                (cx - est_w * 0.5).clamp(8.0, (mon_w - est_w - 8.0).max(8.0)),
                (hovered.visual_rect.y - gap - est_h).max(8.0),
                est_w,
                est_h,
            ),
            DockEdge::Top => RectF::new(
                (cx - est_w * 0.5).clamp(8.0, (mon_w - est_w - 8.0).max(8.0)),
                (hovered.visual_rect.bottom() + gap).min((mon_h - est_h - 8.0).max(8.0)),
                est_w,
                est_h,
            ),
            DockEdge::Left => RectF::new(
                hovered.visual_rect.right() + gap,
                (cy - est_h * 0.5).clamp(8.0, (mon_h - est_h - 8.0).max(8.0)),
                est_w,
                est_h,
            ),
            DockEdge::Right => RectF::new(
                (hovered.visual_rect.x - gap - est_w).max(8.0),
                (cy - est_h * 0.5).clamp(8.0, (mon_h - est_h - 8.0).max(8.0)),
                est_w,
                est_h,
            ),
        };

        TooltipLayout {
            text: hovered.label.clone(),
            rect,
            anchor_center: [cx, cy],
        }
    });

    // Optional drag-to-pin / drag-to-reorder insertion marker inside the Apps section.
    let insertion_marker = params.drag_insertion_index.and_then(|ins_idx| {
        let app_rects: Vec<RectF> = items
            .iter()
            .filter(|it| matches!(it.kind, DockItemKind::App { .. }))
            .map(|it| it.base_rect)
            .collect();
        if app_rects.is_empty() {
            return None;
        }
        let pos = if ins_idx == 0 {
            if horizontal {
                app_rects[0].x - item_gap * 0.5
            } else {
                app_rects[0].y - item_gap * 0.5
            }
        } else if ins_idx >= app_rects.len() {
            let last = app_rects[app_rects.len() - 1];
            if horizontal {
                last.right() + item_gap * 0.5
            } else {
                last.bottom() + item_gap * 0.5
            }
        } else {
            let prev = app_rects[ins_idx - 1];
            let next = app_rects[ins_idx];
            if horizontal {
                (prev.right() + next.x) * 0.5
            } else {
                (prev.bottom() + next.y) * 0.5
            }
        };

        let marker_len = (icon_size * 0.78).max(20.0);
        let marker_cross = tray_cross_start + (tray_thickness - marker_len) * 0.5;
        Some(if horizontal {
            RectF::new(pos - 1.5, marker_cross, 3.0, marker_len)
        } else {
            RectF::new(marker_cross, pos - 1.5, marker_len, 3.0)
        })
    });

    DockLayoutResult {
        edge: params.edge,
        tray_rect,
        corner_radius,
        items,
        dividers,
        tooltip,
        insertion_marker,
    }
}

/// Hit-test a logical monitor coordinate against the laid-out Dock items.
/// Tests magnified `visual_rect` first so popped-out icons are immediately clickable,
/// then falls back to `base_rect`.
pub fn hit_test(layout: &DockLayoutResult, x: f32, y: f32) -> Option<&DockItemLayout> {
    layout
        .items
        .iter()
        .find(|it| it.visual_rect.contains(x, y))
        .or_else(|| layout.items.iter().find(|it| it.base_rect.contains(x, y)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_inputs() -> Vec<DockItemInput> {
        vec![
            DockItemInput {
                id: "launchpad".into(),
                label: "Launchpad".into(),
                kind: DockItemKind::Launchpad,
                base_main_span: 0.0,
                magnifiable: true,
            },
            DockItemInput {
                id: "spotlight".into(),
                label: "Spotlight".into(),
                kind: DockItemKind::Spotlight,
                base_main_span: 0.0,
                magnifiable: true,
            },
            DockItemInput {
                id: "app-firefox".into(),
                label: "Firefox".into(),
                kind: DockItemKind::App {
                    app_id: "firefox".into(),
                    pinned: true,
                    running: true,
                    focused: true,
                    window_count: 2,
                },
                base_main_span: 0.0,
                magnifiable: true,
            },
            DockItemInput {
                id: "app-code".into(),
                label: "VS Code".into(),
                kind: DockItemKind::App {
                    app_id: "code".into(),
                    pinned: true,
                    running: false,
                    focused: false,
                    window_count: 0,
                },
                base_main_span: 0.0,
                magnifiable: true,
            },
            DockItemInput {
                id: "shelf".into(),
                label: "File Shelf".into(),
                kind: DockItemKind::FileShelf,
                base_main_span: 0.0,
                magnifiable: true,
            },
            DockItemInput {
                id: "control-center".into(),
                label: "Control Center".into(),
                kind: DockItemKind::ControlCenter,
                base_main_span: 0.0,
                magnifiable: false,
            },
            DockItemInput {
                id: "clock".into(),
                label: "12:30 PM".into(),
                kind: DockItemKind::Clock,
                base_main_span: 78.0,
                magnifiable: false,
            },
        ]
    }

    #[test]
    fn tray_width_stays_fixed_during_hover_magnification() {
        let inputs = sample_inputs();
        let rest_params = DockLayoutParams::default();
        let rest = compute_dock_layout(&rest_params, &inputs, None);

        // Hover directly over the Firefox icon center.
        let firefox_center = rest.items[2].base_rect.center();
        let hover_params = DockLayoutParams {
            cursor_logical: Some(firefox_center),
            ..rest_params
        };
        let hovered = compute_dock_layout(&hover_params, &inputs, None);

        assert!((rest.tray_rect.w - hovered.tray_rect.w).abs() < 1e-4);
        assert!((rest.tray_rect.x - hovered.tray_rect.x).abs() < 1e-4);
        assert!(hovered.items[2].scale > 1.40);
        assert!(hovered.items[2].visual_rect.y < hovered.items[2].base_rect.y);
        assert_eq!(hovered.dividers.len(), 0);
        assert!(hovered.tooltip.is_some());
        assert_eq!(hovered.tooltip.as_ref().unwrap().text, "Firefox");
        assert!(hovered.items[2].running_dot.is_some());
        assert!(hovered.items[3].running_dot.is_none());
    }

    #[test]
    fn layout_supports_all_four_edges_and_hit_testing() {
        let inputs = sample_inputs();
        for edge in [
            DockEdge::Bottom,
            DockEdge::Top,
            DockEdge::Left,
            DockEdge::Right,
        ] {
            let params = DockLayoutParams {
                edge,
                drag_insertion_index: Some(1),
                ..DockLayoutParams::default()
            };
            let layout = compute_dock_layout(&params, &inputs, None);
            assert!(layout.insertion_marker.is_some());
            let target = &layout.items[2];
            let [cx, cy] = target.visual_rect.center();
            let hit = hit_test(&layout, cx, cy).expect("should hit item");
            assert_eq!(hit.id, "app-firefox");
        }
    }

    #[test]
    fn bounce_tracker_animates_and_settles_to_idle() {
        let mut tracker = BounceTracker::new();
        assert!(tracker.is_idle());

        tracker.trigger("app-firefox");
        assert!(!tracker.is_idle());

        assert!(tracker.step(0.016));
        assert!(tracker.offset_for("app-firefox") > 0.0);

        for _ in 0..240 {
            tracker.step(0.016);
        }
        assert!(tracker.is_idle());
        assert_eq!(tracker.offset_for("app-firefox"), 0.0);
    }
}
