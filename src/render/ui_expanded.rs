//! Native Direct2D + DirectWrite Expanded Notch shell & interactive Media page renderer.

use crate::platform::media::MediaState;
use crate::render::compositor::PillRect;
use crate::render::pages;
use crate::services::store::SettingsState;

/// Logical hit-testable rectangle for interactive controls inside the Expanded notch.
#[derive(Debug, Clone, Copy, Default)]
pub struct HitRect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl HitRect {
    pub fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.left && x <= self.right && y >= self.top && y <= self.bottom
    }
}

/// Interactive button hit targets produced each expanded frame.
#[derive(Debug, Clone, Default)]
pub struct ExpandedHitTargets {
    pub prev_track: HitRect,
    pub toggle_play: HitRect,
    pub next_track: HitRect,
    /// Whole page-indicator row (hover target).
    pub indicator: HitRect,
    pub seek_bar: HitRect,
    pub page_dots: Vec<(usize, HitRect)>,
    pub tab_shelf: HitRect,
    pub tab_clipboard: HitRect,
    pub clear_btn: HitRect,
    /// (index into shelf items, card rect)
    pub shelf_cards: Vec<(usize, HitRect)>,
    pub shelf_remove: Vec<(usize, HitRect)>,
    /// (index into clipboard items, row rect / pin chip rect)
    pub clip_rows: Vec<(usize, HitRect)>,
    pub clip_pins: Vec<(usize, HitRect)>,
    /// Click targets of pages 3-5 (Pomodoro, To-do & Calendar, Water).
    pub page_actions: Vec<(crate::render::pages::PageAction, HitRect)>,
    // C2 (pages 6-8)
    pub today: crate::render::pages::today::TodayHits,
    pub widgets: crate::render::pages::widgets::WidgetsHits,
}

/// Snapshot of state needed to render the expanded notch.
pub struct ExpandedViewModel<'a> {
    pub settings: &'a SettingsState,
    pub media: &'a MediaState,
    /// Live (extrapolated or scrub-preview) playback position.
    pub position_ms: u64,
    /// Previous / current / next synced lyric lines.
    pub lyric_lines: [Option<&'a str>; 3],
    pub visible_pages: &'a [String],
    pub active_page_idx: usize,
    pub hover_logical: Option<(f32, f32)>,
    pub opacity: f32,
    /// Page sliding out during a page switch (None when settled).
    pub outgoing: Option<OutgoingPage>,
    /// Per-page active-dot stretch 0..1 (springs, from `Motion`).
    pub dot_stretch: &'a [f32],
    /// 0..1 indicator hover fade (35% -> 100% opacity).
    pub indicator_hover: f32,
    /// 0 = play icon, 1 = pause icon (play/pause morph progress).
    pub play_morph: f32,
    pub shelf_items: &'a [crate::platform::shelf::ShelfItem],
    pub clip_items: &'a [crate::platform::clipboard::ClipboardItem],
    /// 0 = Shelf, 1 = Clipboard.
    pub shelf_tab: u8,
    pub clipboard_enabled: bool,
    /// An inbound OLE drag is hovering the overlay.
    pub drop_active: bool,
    /// Runtime data for pages 3-5.
    pub pages: &'a crate::render::pages::PagesVm<'a>,
    // C2 (pages 6-8): built only for the active page.
    pub today_view: Option<crate::render::pages::today::TodayView>,
    pub widgets_view: Option<crate::render::pages::widgets::WidgetsView>,
    pub prayer_view: Option<crate::render::pages::prayer::PrayerView>,
    #[cfg(windows)]
    pub icons: &'a std::collections::HashMap<String, windows::Win32::Graphics::Direct2D::ID2D1Bitmap>,
}

/// Collapse whitespace/newlines and cut to `max` chars with an ellipsis.
pub fn truncate_chars(s: &str, max: usize) -> String {
    let flat = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    let mut out: String = flat.chars().take(max.saturating_sub(1)).collect();
    out.push('\u{2026}');
    out
}

/// How many fixed-width cards fit in `avail_w` (at least 1).
pub fn visible_cards(avail_w: f32, card_w: f32, gap: f32) -> usize {
    (((avail_w + gap) / (card_w + gap)).floor() as usize).max(1)
}

/// Rect of card `i` in a left-aligned horizontal row.
pub fn card_rect(i: usize, left: f32, top: f32, card_w: f32, card_h: f32, gap: f32) -> HitRect {
    let l = left + i as f32 * (card_w + gap);
    HitRect::new(l, top, l + card_w, top + card_h)
}

/// True once the pointer has moved far enough from the press point to start a drag.
pub fn exceeds_drag_threshold(dx: f32, dy: f32, threshold: f32) -> bool {
    dx * dx + dy * dy > threshold * threshold
}

/// Map a logical x coordinate on the seek bar to a playback position (clamped to the bar).
pub fn seek_ms_from_x(x: f32, left: f32, right: f32, duration_ms: u64) -> u64 {
    let w = right - left;
    if w <= 0.0 {
        return 0;
    }
    (((x - left) / w).clamp(0.0, 1.0) as f64 * duration_ms as f64) as u64
}

/// `m:ss` (or `h:mm:ss`) label.
pub fn fmt_time(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Human-friendly label for each of the 8 reorderable Nusa pages.
pub fn page_display_name(page_id: &str) -> &'static str {
    match page_id {
        "music" => "Music & Lyrics",
        "shelf" => "File Shelf & Clipboard",
        "pomodoro" => "Focus Timer",
        "todo" => "To-Do & Calendar",
        "water" => "Hydration",
        "today" => "Today",
        "widgets" => "Widgets",
        "prayer" => "Prayer Times",
        _ => "XarrIsland",
    }
}

/// Top inset of page content inside the expanded island (no header bar, design-spec §6).
pub const CONTENT_TOP_INSET: f32 = 14.0;
/// Bottom space reserved for the page indicator.
pub const CONTENT_BOTTOM_INSET: f32 = 26.0;

/// Page that is sliding out while a page switch runs (`t` 0 -> 1, `dir` +1 forward).
#[derive(Debug, Clone, Default)]
pub struct OutgoingPage {
    pub idx: usize,
    pub dir: i32,
    pub t: f32,
    pub today_view: Option<crate::render::pages::today::TodayView>,
    pub widgets_view: Option<crate::render::pages::widgets::WidgetsView>,
    pub prayer_view: Option<crate::render::pages::prayer::PrayerView>,
}

#[cfg(windows)]
type PageViews<'a> = (
    &'a Option<crate::render::pages::today::TodayView>,
    &'a Option<crate::render::pages::widgets::WidgetsView>,
    &'a Option<crate::render::pages::prayer::PrayerView>,
);

#[cfg(windows)]
fn page_id<'a>(vm: &'a ExpandedViewModel<'_>, idx: usize) -> &'a str {
    vm.visible_pages.get(idx).map(|s| s.as_str()).unwrap_or("music")
}

/// Draw the expanded content: the active page (sliding in while `vm.outgoing` slides out) and the
/// bottom page indicator. Everything is drawn at full alpha: the caller wraps the call in
/// `comp.with_layer(..)` for the expand/collapse choreography.
#[cfg(windows)]
pub fn draw_expanded_notch(
    comp: &crate::render::compositor::NativeCompositor,
    pill: &PillRect,
    vm: &ExpandedViewModel<'_>,
    album_art: Option<&windows::Win32::Graphics::Direct2D::ID2D1Bitmap>,
) -> ExpandedHitTargets {
    use crate::render::compositor::LayerFx;
    use crate::render::motion::page_offsets;
    use windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE;
    use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

    let mut hits = ExpandedHitTargets::default();
    if vm.opacity <= 0.05 {
        return hits;
    }
    let content_top = pill.top + CONTENT_TOP_INSET;
    let content_bottom = pill.bottom() - CONTENT_BOTTOM_INSET;
    let pivot = (pill.left + pill.width * 0.5, pill.top + pill.height * 0.5);
    let cur_views: PageViews<'_> = (&vm.today_view, &vm.widgets_view, &vm.prayer_view);
    let cur_id = page_id(vm, vm.active_page_idx);

    match vm.outgoing.as_ref() {
        Some(o) => {
            let (odx, oa, idx, ia) = page_offsets(o.t, o.dir);
            let clip = D2D_RECT_F {
                left: pill.left + 8.0,
                top: pill.top,
                right: pill.right() - 8.0,
                bottom: pill.bottom(),
            };
            let out_views: PageViews<'_> = (&o.today_view, &o.widgets_view, &o.prayer_view);
            // Keep sliding content inside the shell.
            unsafe { comp.d2d_ctx.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
            comp.with_layer(LayerFx::new(oa, 1.0, (odx, 0.0), 0.0, pivot), |c| {
                let mut discard = ExpandedHitTargets::default();
                draw_page_body(
                    c, pill, vm, album_art, page_id(vm, o.idx), out_views,
                    content_top, content_bottom, &mut discard,
                );
            });
            comp.with_layer(LayerFx::new(ia, 1.0, (idx, 0.0), 0.0, pivot), |c| {
                draw_page_body(
                    c, pill, vm, album_art, cur_id, cur_views, content_top, content_bottom, &mut hits,
                );
            });
            unsafe { comp.d2d_ctx.PopAxisAlignedClip() };
        }
        None => draw_page_body(
            comp, pill, vm, album_art, cur_id, cur_views, content_top, content_bottom, &mut hits,
        ),
    }
    draw_page_indicator(comp, pill, vm, &mut hits);
    hits
}

/// Page indicator (design-spec §6): capsule row at the bottom center; the active dot stretches to
/// 16 px; 35% opacity at rest, 100% while hovered (`vm.indicator_hover` 0..1). Fills `hits.page_dots`.
#[cfg(windows)]
fn draw_page_indicator(
    comp: &crate::render::compositor::NativeCompositor,
    pill: &PillRect,
    vm: &ExpandedViewModel<'_>,
    hits: &mut ExpandedHitTargets,
) {
    use crate::render::tokens::colors;
    let n = vm.visible_pages.len().max(1);
    if n < 2 {
        return;
    }
    let (dot, active_w, gap) = (6.0f32, 16.0f32, 6.0f32);
    let widths: Vec<f32> = (0..n)
        .map(|i| dot + (active_w - dot) * vm.dot_stretch.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.2))
        .collect();
    let total: f32 = widths.iter().sum::<f32>() + gap * (n as f32 - 1.0);
    let cy = pill.bottom() - 14.0;
    let alpha = 0.35 + 0.65 * vm.indicator_hover.clamp(0.0, 1.0);
    let mut x = pill.left + (pill.width - total) * 0.5;
    for (i, w) in widths.iter().enumerate() {
        let stretch = vm.dot_stretch.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        let col = colors::TEXT_PRIMARY.fade(alpha * (0.55 + 0.45 * stretch));
        comp.fill_squircle((x, cy - dot * 0.5, x + w, cy + dot * 0.5), dot * 0.5, col);
        hits.page_dots.push((i, HitRect::new(x - gap * 0.5, cy - 10.0, x + w + gap * 0.5, cy + 10.0)));
        x += w + gap;
    }
    // Hover target for the whole row (drives `indicator_hover`).
    hits.indicator = HitRect::new(
        pill.left + (pill.width - total) * 0.5 - 10.0,
        cy - 12.0,
        pill.left + (pill.width + total) * 0.5 + 10.0,
        cy + 12.0,
    );
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
fn draw_page_body(
    comp: &crate::render::compositor::NativeCompositor,
    pill: &PillRect,
    vm: &ExpandedViewModel<'_>,
    album_art: Option<&windows::Win32::Graphics::Direct2D::ID2D1Bitmap>,
    active_id: &str,
    views: PageViews<'_>,
    content_top: f32,
    content_bottom: f32,
    hits: &mut ExpandedHitTargets,
) {
    use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
    use windows::Win32::Graphics::Direct2D::{
        D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_INTERPOLATION_MODE_LINEAR,
        D2D1_ROUNDED_RECT,
    };
    use windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL;

    use crate::render::icons::{self, Icon};
    use crate::render::tokens::{colors, icon_size, music_layout};

    let ctx = &comp.d2d_ctx;
    let alpha = 1.0f32;
    let pad = 18.0;
    let _ = (D2D_POINT_2F { x: 0.0, y: 0.0 }, D2D1_ELLIPSE::default());

    unsafe {
        
        if active_id == "music" {
            // Album Art (76x76 logical px)
            let art_size = music_layout::ART_SIZE;
            let art_x = pill.left + pad;
            let art_y = content_top + 6.0;
            let art_rect = D2D_RECT_F {
                left: art_x,
                top: art_y,
                right: art_x + art_size,
                bottom: art_y + art_size,
            };

            if let Some(bmp) = album_art {
                ctx.DrawBitmap(
                    bmp,
                    Some(&art_rect),
                    alpha,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    None,
                    None,
                );
            } else if let Ok(ph) = comp.create_brush(colors::SURFACE_ELEVATED.with_alpha(0.14 * alpha).to_d2d()) {
                let rrect = D2D1_ROUNDED_RECT {
                    rect: art_rect,
                    radiusX: 14.0,
                    radiusY: 14.0,
                };
                ctx.FillRoundedRectangle(&rrect, &ph);
            }

            // Track Metadata
            let meta_x = art_x + art_size + 14.0;
            let meta_right = pill.right() - pad;

            let title = if vm.media.has_session && !vm.media.title.is_empty() {
                vm.media.title.as_str()
            } else {
                "Nothing Playing"
            };
            let subtitle = if vm.media.has_session && !vm.media.artist.is_empty() {
                vm.media.artist.as_str()
            } else {
                "Play media in Spotify, YouTube, or any Windows app"
            };

            if let Ok(title_brush) = comp.create_brush(colors::TEXT_PRIMARY.with_alpha(colors::TEXT_PRIMARY.a * alpha).to_d2d()) {
                let w: Vec<u16> = title.encode_utf16().collect();
                ctx.DrawText(
                    &w,
                    &comp.formats.expanded_title,
                    &D2D_RECT_F {
                        left: meta_x,
                        top: art_y + 2.0,
                        right: meta_right,
                        bottom: art_y + 26.0,
                    },
                    &title_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            if let Ok(sub_brush) = comp.create_brush(colors::TEXT_SECONDARY.with_alpha(colors::TEXT_SECONDARY.a * alpha).to_d2d()) {
                let w: Vec<u16> = subtitle.encode_utf16().collect();
                ctx.DrawText(
                    &w,
                    &comp.formats.expanded_subtitle,
                    &D2D_RECT_F {
                        left: meta_x,
                        top: art_y + 26.0,
                        right: meta_right,
                        bottom: art_y + 48.0,
                    },
                    &sub_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            // Seek bar
            let prog_y = art_y + art_size + 14.0;
            let prog_left = pill.left + pad;
            let prog_right = pill.right() - pad;
            let prog_w = (prog_right - prog_left).max(40.0);
            let frac = if vm.media.duration_ms > 0 {
                (vm.position_ms as f32 / vm.media.duration_ms as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            hits.seek_bar = HitRect::new(
                prog_left,
                prog_y - music_layout::SEEK_HIT_PAD,
                prog_right,
                prog_y + music_layout::SEEK_BAR_H + music_layout::SEEK_HIT_PAD,
            );

            // Elapsed / remaining labels
            if vm.media.has_session && vm.media.duration_ms > 0 {
                let label_top = prog_y + music_layout::SEEK_BAR_H + 2.0;
                let label_bottom = label_top + music_layout::TIME_LABEL_H;
                if let Ok(tb) = comp.create_brush(colors::TEXT_MUTED.with_alpha(colors::TEXT_MUTED.a * alpha).to_d2d()) {
                    let elapsed: Vec<u16> = fmt_time(vm.position_ms).encode_utf16().collect();
                    ctx.DrawText(
                        &elapsed,
                        &comp.formats.caption,
                        &D2D_RECT_F {
                            left: prog_left,
                            top: label_top,
                            right: prog_left + music_layout::TIME_LABEL_W,
                            bottom: label_bottom,
                        },
                        &tb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    let remaining = format!(
                        "-{}",
                        fmt_time(vm.media.duration_ms.saturating_sub(vm.position_ms))
                    );
                    let rem: Vec<u16> = remaining.encode_utf16().collect();
                    ctx.DrawText(
                        &rem,
                        &comp.formats.caption_right,
                        &D2D_RECT_F {
                            left: prog_right - music_layout::TIME_LABEL_W,
                            top: label_top,
                            right: prog_right,
                            bottom: label_bottom,
                        },
                        &tb,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }

            if let Ok(bg) = comp.create_brush(colors::TRACK_BG.with_alpha(colors::TRACK_BG.a * alpha).to_d2d()) {
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: prog_left,
                            top: prog_y,
                            right: prog_right,
                            bottom: prog_y + music_layout::SEEK_BAR_H,
                        },
                        radiusX: 2.0,
                        radiusY: 2.0,
                    },
                    &bg,
                );
            }
            if frac > 0.005 {
                if let Ok(fg) = comp.create_brush(colors::TRACK_FILL.with_alpha(colors::TRACK_FILL.a * alpha).to_d2d()) {
                    ctx.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: prog_left,
                                top: prog_y,
                                right: prog_left + prog_w * frac,
                                bottom: prog_y + music_layout::SEEK_BAR_H,
                            },
                            radiusX: 2.0,
                            radiusY: 2.0,
                        },
                        &fg,
                    );
                }
            }

            // Media Transport Controls (Prev / Play-Pause / Next)
            let btn_y = prog_y + music_layout::SEEK_BAR_H + music_layout::TIME_LABEL_H + 6.0;
            let cx = pill.left + pill.width * 0.5;
            let prev_btn = HitRect::new(cx - 72.0, btn_y, cx - 32.0, btn_y + 32.0);
            let play_btn = HitRect::new(cx - 22.0, btn_y - 2.0, cx + 22.0, btn_y + 34.0);
            let next_btn = HitRect::new(cx + 32.0, btn_y, cx + 72.0, btn_y + 32.0);

            hits.prev_track = prev_btn;
            hits.toggle_play = play_btn;
            hits.next_track = next_btn;

            // Round transport controls (FILL circle, FILL_HOVER on hover) with icons.
            let hov = |r: HitRect| vm.hover_logical.is_some_and(|(x, y)| r.contains(x, y));
            for (r, ic) in [(prev_btn, Icon::Previous), (next_btn, Icon::Next)] {
                let fill = if hov(r) { colors::FILL_HOVER } else { colors::FILL };
                comp.fill_squircle((r.left, r.top, r.right, r.bottom), 16.0, fill);
                icons::draw(
                    comp, ic, ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5),
                    icon_size::BUTTON, colors::TEXT_PRIMARY, alpha,
                );
            }
            let fill = if hov(play_btn) { colors::TEXT_PRIMARY } else { colors::TEXT_PRIMARY.fade(0.92) };
            comp.fill_squircle((play_btn.left, play_btn.top, play_btn.right, play_btn.bottom), 18.0, fill);
            icons::play_pause_morph(
                comp,
                ((play_btn.left + play_btn.right) * 0.5, (play_btn.top + play_btn.bottom) * 0.5),
                18.0,
                vm.play_morph,
                colors::ISLAND_BG,
                alpha,
            );

            // Lyrics view: previous (dim) / current (highlighted) / next (dim)
            if vm.lyric_lines.iter().any(|l| l.is_some()) {
                let top = btn_y + 34.0 + 8.0;
                for (i, line) in vm.lyric_lines.iter().enumerate() {
                    let Some(text) = line else { continue };
                    let (col, a) = if i == 1 {
                        (colors::ACCENT_BLUE, 0.95)
                    } else {
                        (colors::TEXT_SECONDARY, music_layout::LYRIC_OPACITY_DIM)
                    };
                    if let Ok(br) = comp.create_brush(col.with_alpha(col.a * a * alpha).to_d2d()) {
                        let w: Vec<u16> = text.encode_utf16().collect();
                        let y = top + i as f32 * music_layout::LYRIC_LINE_H;
                        ctx.DrawText(
                            &w,
                            &comp.formats.compact_lyrics,
                            &D2D_RECT_F {
                                left: pill.left + pad,
                                top: y,
                                right: pill.right() - pad,
                                bottom: y + music_layout::LYRIC_LINE_H,
                            },
                            &br,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
            }
        } else if active_id == "shelf" {
            draw_shelf_page(comp, pill, vm, alpha, content_top, content_bottom, hits);
        } else if active_id == "pomodoro" {
            pages::pomodoro::draw(comp, pill, vm, alpha, content_top, content_bottom, hits);
        } else if active_id == "todo" {
            pages::todo::draw(comp, pill, vm, alpha, content_top, content_bottom, hits);
        } else if active_id == "water" {
            pages::water::draw(comp, pill, vm, alpha, content_top, content_bottom, hits);
        } else if let (true, Some(v)) = (active_id == "today", views.0.as_ref()) {
            hits.today = crate::render::pages::today::draw(
                comp, pill, v, vm.hover_logical, alpha, content_top, content_bottom,
            );
        } else if let (true, Some(v)) = (active_id == "widgets", views.1.as_ref()) {
            hits.widgets = crate::render::pages::widgets::draw(
                comp, pill, v, vm.hover_logical, alpha, content_top, content_bottom,
            );
        } else if let (true, Some(v)) = (active_id == "prayer", views.2.as_ref()) {
            crate::render::pages::prayer::draw(comp, pill, v, alpha, content_top, content_bottom);
        } else {
            // Preview shell for Milestone B & C pages (Shelf, Pomodoro, Todo, Water, Today, Widgets, Prayer)
            let card = D2D_RECT_F {
                left: pill.left + pad,
                top: content_top + 6.0,
                right: pill.right() - pad,
                bottom: content_bottom - 4.0,
            };
            if let Ok(card_bg) = comp.create_brush(colors::SURFACE_ELEVATED.with_alpha(colors::SURFACE_ELEVATED.a * alpha).to_d2d()) {
                ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: card,
                        radiusX: 16.0,
                        radiusY: 16.0,
                    },
                    &card_bg,
                );
            }
            if let Ok(title_brush) = comp.create_brush(colors::TEXT_PRIMARY.with_alpha(colors::TEXT_PRIMARY.a * alpha).to_d2d()) {
                let heading = page_display_name(active_id);
                let w: Vec<u16> = heading.encode_utf16().collect();
                ctx.DrawText(
                    &w,
                    &comp.formats.expanded_title,
                    &D2D_RECT_F {
                        left: card.left + 16.0,
                        top: card.top + 14.0,
                        right: card.right - 16.0,
                        bottom: card.top + 38.0,
                    },
                    &title_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            if let Ok(sub_brush) = comp.create_brush(colors::TEXT_SECONDARY.with_alpha(colors::TEXT_SECONDARY.a * alpha).to_d2d()) {
                let desc = "Native GPU page ready — use Left / Right arrows or page dots to switch.";
                let w: Vec<u16> = desc.encode_utf16().collect();
                ctx.DrawText(
                    &w,
                    &comp.formats.expanded_subtitle,
                    &D2D_RECT_F {
                        left: card.left + 16.0,
                        top: card.top + 44.0,
                        right: card.right - 16.0,
                        bottom: card.bottom - 14.0,
                    },
                    &sub_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }
    }

    hits
}

#[cfg(windows)]
pub(crate) unsafe fn fill_rrect(
    comp: &crate::render::compositor::NativeCompositor,
    r: HitRect,
    radius: f32,
    col: crate::render::tokens::Rgba,
    alpha: f32,
) {
    use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
    use windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT;
    if let Ok(b) = comp.create_brush(col.with_alpha(col.a * alpha).to_d2d()) {
        comp.d2d_ctx.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: r.left, top: r.top, right: r.right, bottom: r.bottom },
                radiusX: radius,
                radiusY: radius,
            },
            &b,
        );
    }
}

#[cfg(windows)]
pub(crate) unsafe fn draw_label(
    comp: &crate::render::compositor::NativeCompositor,
    text: &str,
    fmt: &windows::Win32::Graphics::DirectWrite::IDWriteTextFormat,
    r: HitRect,
    col: crate::render::tokens::Rgba,
    alpha: f32,
) {
    use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
    use windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP;
    use windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL;
    if let Ok(b) = comp.create_brush(col.with_alpha(col.a * alpha).to_d2d()) {
        let w: Vec<u16> = text.encode_utf16().collect();
        comp.d2d_ctx.DrawText(
            &w,
            fmt,
            &D2D_RECT_F { left: r.left, top: r.top, right: r.right, bottom: r.bottom },
            &b,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

#[cfg(windows)]
unsafe fn draw_dashed_zone(
    comp: &crate::render::compositor::NativeCompositor,
    r: HitRect,
    stroke: crate::render::tokens::Rgba,
    alpha: f32,
) {
    use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
    use windows::Win32::Graphics::Direct2D::{
        D2D1_DASH_STYLE_DASH, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES1,
    };
    use crate::render::tokens::shelf_layout as sl;
    let props = D2D1_STROKE_STYLE_PROPERTIES1 {
        dashStyle: D2D1_DASH_STYLE_DASH,
        miterLimit: 10.0,
        ..Default::default()
    };
    let (Ok(style), Ok(b)) = (
        comp.d2d_factory.CreateStrokeStyle(&props, None),
        comp.create_brush(stroke.with_alpha(stroke.a * alpha).to_d2d()),
    ) else {
        return;
    };
    comp.d2d_ctx.DrawRoundedRectangle(
        &D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F { left: r.left, top: r.top, right: r.right, bottom: r.bottom },
            radiusX: sl::DROP_ZONE_RADIUS,
            radiusY: sl::DROP_ZONE_RADIUS,
        },
        &b,
        sl::DROP_STROKE_W,
        &style,
    );
}

/// Shelf | Clipboard page: segmented toggle, Clear, item cards / clipboard rows, drop zone.
#[cfg(windows)]
unsafe fn draw_shelf_page(
    comp: &crate::render::compositor::NativeCompositor,
    pill: &PillRect,
    vm: &ExpandedViewModel<'_>,
    alpha: f32,
    content_top: f32,
    content_bottom: f32,
    hits: &mut ExpandedHitTargets,
) {
    use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
    use windows::Win32::Graphics::Direct2D::D2D1_INTERPOLATION_MODE_LINEAR;

    use crate::render::tokens::{colors, shelf_layout as sl};

    let pad = 18.0;
    let left = pill.left + pad;
    let right = pill.right() - pad;
    let tab_y = content_top + 2.0;
    let on_clip = vm.clipboard_enabled && vm.shelf_tab == 1;
    let hover = vm.hover_logical;
    let hovered = |r: HitRect| hover.is_some_and(|(x, y)| r.contains(x, y));

    // Segmented toggle (hidden when clipboard history is disabled: Shelf only).
    hits.tab_shelf = HitRect::new(left, tab_y, left + sl::TAB_W, tab_y + sl::TAB_H);
    if vm.clipboard_enabled {
        hits.tab_clipboard =
            HitRect::new(left + sl::TAB_W, tab_y, left + 2.0 * sl::TAB_W, tab_y + sl::TAB_H);
        fill_rrect(
            comp,
            HitRect::new(left, tab_y, left + 2.0 * sl::TAB_W, tab_y + sl::TAB_H),
            sl::TAB_H * 0.5,
            colors::SURFACE_ELEVATED,
            alpha,
        );
    }
    let seg = |r: HitRect, label: &str, active: bool| {
        if active {
            fill_rrect(comp, r, sl::TAB_H * 0.5, colors::SEGMENT_ACTIVE, alpha);
        }
        let col = if active { colors::TEXT_PRIMARY } else { colors::TEXT_SECONDARY };
        draw_label(comp, label, &comp.formats.caption_center, r, col, alpha);
    };
    seg(hits.tab_shelf, "Shelf", !on_clip);
    if vm.clipboard_enabled {
        seg(hits.tab_clipboard, "Clipboard", on_clip);
    }

    hits.clear_btn = HitRect::new(right - sl::CLEAR_W, tab_y, right, tab_y + sl::TAB_H);
    draw_pill_button(comp, hits.clear_btn, "Clear", hover, alpha, false);

    let body_top = tab_y + sl::TAB_H + sl::BODY_GAP;
    let body = HitRect::new(left, body_top, right, content_bottom);

    if !on_clip {
        if vm.shelf_items.is_empty() {
            draw_dashed_zone(comp, body, colors::TEXT_MUTED, alpha);
            draw_label(
                comp,
                "Drop files, text or links here",
                &comp.formats.caption_center,
                body,
                colors::TEXT_SECONDARY,
                alpha,
            );
        } else {
            let shown = visible_cards(right - left, sl::CARD_W, sl::CARD_GAP).min(vm.shelf_items.len());
            for (i, item) in vm.shelf_items.iter().take(shown).enumerate() {
                let r = card_rect(i, left, body_top, sl::CARD_W, sl::CARD_H, sl::CARD_GAP);
                hits.shelf_cards.push((i, r));
                let hot = hovered(r);
                let bg = if hot { colors::SURFACE_ELEVATED_HOVER } else { colors::SURFACE_ELEVATED };
                fill_rrect(comp, r, sl::CARD_RADIUS, bg, alpha);

                let ix = r.left + (sl::CARD_W - sl::ICON_SIZE) * 0.5;
                let iy = r.top + 18.0;
                let icon = item.icon_hash.as_ref().and_then(|h| vm.icons.get(h));
                if let Some(bmp) = icon {
                    comp.d2d_ctx.DrawBitmap(
                        bmp,
                        Some(&D2D_RECT_F {
                            left: ix,
                            top: iy,
                            right: ix + sl::ICON_SIZE,
                            bottom: iy + sl::ICON_SIZE,
                        }),
                        alpha,
                        D2D1_INTERPOLATION_MODE_LINEAR,
                        None,
                        None,
                    );
                } else {
                    fill_rrect(
                        comp,
                        HitRect::new(ix, iy, ix + sl::ICON_SIZE, iy + sl::ICON_SIZE),
                        8.0,
                        colors::TRACK_BG,
                        alpha,
                    );
                }
                let name = truncate_chars(&item.name, sl::NAME_MAX_CHARS);
                draw_label(
                    comp,
                    &name,
                    &comp.formats.caption_center,
                    HitRect::new(r.left + 4.0, iy + sl::ICON_SIZE + 10.0, r.right - 4.0, r.bottom - 8.0),
                    colors::TEXT_PRIMARY,
                    alpha,
                );

                if hot {
                    let x = HitRect::new(
                        r.right - sl::REMOVE_SIZE - 4.0,
                        r.top + 4.0,
                        r.right - 4.0,
                        r.top + 4.0 + sl::REMOVE_SIZE,
                    );
                    hits.shelf_remove.push((i, x));
                    draw_pill_button(comp, x, "x", hover, alpha, false);
                }
            }
            if vm.shelf_items.len() > shown {
                let more = format!("+{} more", vm.shelf_items.len() - shown);
                draw_label(
                    comp,
                    &more,
                    &comp.formats.caption_right,
                    HitRect::new(right - 120.0, body_top + sl::CARD_H + 6.0, right, body_top + sl::CARD_H + 22.0),
                    colors::TEXT_MUTED,
                    alpha,
                );
            }
        }
    } else if vm.clip_items.is_empty() {
        draw_label(
            comp,
            "Copy some text and it will show up here",
            &comp.formats.caption_center,
            body,
            colors::TEXT_SECONDARY,
            alpha,
        );
    } else {
        let rows = (((body.bottom - body.top) + sl::ROW_GAP) / (sl::ROW_H + sl::ROW_GAP)).floor() as usize;
        for (i, item) in vm.clip_items.iter().take(rows.max(1)).enumerate() {
            let top = body_top + i as f32 * (sl::ROW_H + sl::ROW_GAP);
            let r = HitRect::new(left, top, right, top + sl::ROW_H);
            hits.clip_rows.push((i, r));
            let bg = if hovered(r) { colors::SURFACE_ELEVATED_HOVER } else { colors::SURFACE_ELEVATED };
            fill_rrect(comp, r, sl::ROW_H * 0.5, bg, alpha);
            draw_label(
                comp,
                &truncate_chars(&item.text, sl::ROW_TEXT_MAX_CHARS),
                &comp.formats.caption,
                HitRect::new(r.left + 12.0, r.top + 4.0, r.right - sl::PIN_W - 16.0, r.bottom - 4.0),
                colors::TEXT_PRIMARY,
                alpha,
            );
            let pin = HitRect::new(r.right - sl::PIN_W - 4.0, r.top + 3.0, r.right - 4.0, r.bottom - 3.0);
            hits.clip_pins.push((i, pin));
            if item.pinned {
                fill_rrect(comp, pin, (sl::ROW_H - 6.0) * 0.5, colors::ACCENT_AMBER, alpha * 0.9);
                draw_label(comp, "Pinned", &comp.formats.caption_center, pin, colors::OBSIDIAN_SOLID, alpha);
            } else {
                fill_rrect(comp, pin, (sl::ROW_H - 6.0) * 0.5, colors::TRACK_BG, alpha);
                draw_label(comp, "Pin", &comp.formats.caption_center, pin, colors::TEXT_SECONDARY, alpha);
            }
        }
    }

    if vm.drop_active {
        let zone = HitRect::new(left, tab_y, right, content_bottom);
        fill_rrect(comp, zone, sl::DROP_ZONE_RADIUS, colors::DROP_ZONE_FILL, alpha);
        draw_dashed_zone(comp, zone, colors::DROP_ZONE_STROKE, alpha);
        draw_label(comp, "Drop to add to Shelf", &comp.formats.expanded_title, zone, colors::TEXT_PRIMARY, alpha);
    }
}

#[cfg(windows)]
pub(crate) unsafe fn draw_pill_button(
    comp: &crate::render::compositor::NativeCompositor,
    rect: HitRect,
    label: &str,
    hover: Option<(f32, f32)>,
    alpha: f32,
    primary: bool,
) {
    use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
    use windows::Win32::Graphics::Direct2D::{D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ROUNDED_RECT};
    use windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL;

    use crate::render::tokens::colors;

    let hovered = hover.map(|(x, y)| rect.contains(x, y)).unwrap_or(false);
    let bg_col = if primary {
        if hovered {
            colors::ACCENT_BLUE.with_alpha(1.0 * alpha)
        } else {
            colors::ACCENT_BLUE.with_alpha(0.85 * alpha)
        }
    } else if hovered {
        colors::SURFACE_ELEVATED_HOVER.with_alpha(colors::SURFACE_ELEVATED_HOVER.a * alpha)
    } else {
        colors::SURFACE_ELEVATED.with_alpha(colors::SURFACE_ELEVATED.a * alpha)
    };

    let h = rect.bottom - rect.top;
    if let Ok(bg) = comp.create_brush(bg_col.to_d2d()) {
        comp.d2d_ctx.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: rect.left,
                    top: rect.top,
                    right: rect.right,
                    bottom: rect.bottom,
                },
                radiusX: h * 0.5,
                radiusY: h * 0.5,
            },
            &bg,
        );
    }

    let text_col = if primary {
        colors::OBSIDIAN_SOLID.with_alpha(alpha)
    } else {
        colors::TEXT_PRIMARY.with_alpha(colors::TEXT_PRIMARY.a * alpha)
    };
    if let Ok(fg) = comp.create_brush(text_col.to_d2d()) {
        let w: Vec<u16> = label.encode_utf16().collect();
        comp.d2d_ctx.DrawText(
            &w,
            &comp.formats.caption_center,
            &D2D_RECT_F {
                left: rect.left,
                top: rect.top,
                right: rect.right,
                bottom: rect.bottom,
            },
            &fg,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seek_x_maps_and_clamps() {
        assert_eq!(seek_ms_from_x(100.0, 100.0, 300.0, 200_000), 0);
        assert_eq!(seek_ms_from_x(200.0, 100.0, 300.0, 200_000), 100_000);
        assert_eq!(seek_ms_from_x(999.0, 100.0, 300.0, 200_000), 200_000);
        assert_eq!(seek_ms_from_x(-5.0, 100.0, 300.0, 200_000), 0);
        assert_eq!(seek_ms_from_x(150.0, 100.0, 100.0, 200_000), 0);
    }

    #[test]
    fn shelf_layout_logic() {
        assert_eq!(truncate_chars("a\n  b", 10), "a b");
        assert_eq!(truncate_chars("abcdefghij", 5), "abcd\u{2026}");
        assert_eq!(visible_cards(404.0, 90.0, 8.0), 4);
        assert_eq!(visible_cards(10.0, 90.0, 8.0), 1);
        let r = card_rect(2, 10.0, 5.0, 90.0, 100.0, 8.0);
        assert_eq!((r.left, r.right, r.top, r.bottom), (206.0, 296.0, 5.0, 105.0));
        assert!(r.contains(250.0, 50.0) && !r.contains(300.0, 50.0));
        assert!(!exceeds_drag_threshold(2.0, 2.0, 4.0));
        assert!(exceeds_drag_threshold(3.0, 3.0, 4.0));
    }

    #[test]
    fn time_labels() {
        assert_eq!(fmt_time(65_000), "1:05");
        assert_eq!(fmt_time(3_725_000), "1:02:05");
    }
}
