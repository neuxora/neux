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
    // ---- D3 ----
    /// The page drew something that moves on its own (marquee, equalizer): keep the frame loop on.
    pub keep_animating: bool,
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
    // ---- D3 ----
    /// Keyed spring store for control hover / press / selection animations (stepped by the frame loop).
    pub fx: &'a std::cell::RefCell<crate::render::motion::Motion>,
    /// Logical point where the left button went down (None when released).
    pub press: Option<(f32, f32)>,
    /// Music accent (album-art dominant color, fallback pink).
    pub accent: crate::render::tokens::Rgba,
    /// 0..1 progress of the current lyric line entering.
    pub lyric_t: f32,
    /// Seconds since start (marquee / equalizer phase).
    pub time_secs: f32,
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
#[derive(Default)]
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
    use crate::render::icons::Icon;
    use crate::render::pages::common::empty_state;
    use crate::render::tokens::{colors, expanded_layout as el};

    let alpha = 1.0f32;
    unsafe {
        if active_id == "music" {
            draw_music_page(comp, pill, vm, album_art, content_top, hits);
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
            // Page data not ready yet (or unknown id): clean empty state, no card.
            empty_state(
                comp,
                HitRect::new(pill.left + el::PAD, content_top, pill.right() - el::PAD, content_bottom),
                Icon::Sparkle,
                page_display_name(active_id),
                "Getting this page ready",
                colors::TEXT_SECONDARY,
                alpha,
            );
        }
    }
}

/// Fill a squircle with `bmp` scaled to cover `r` (center-cropped): rounded album art.
#[cfg(windows)]
unsafe fn fill_bitmap_squircle(
    comp: &crate::render::compositor::NativeCompositor,
    bmp: &windows::Win32::Graphics::Direct2D::ID2D1Bitmap,
    r: HitRect,
    radius: f32,
) {
    use crate::render::compositor::squircle_path;
    use windows::Foundation::Numerics::Matrix3x2;

    let size = bmp.GetSize();
    if size.width <= 0.0 || size.height <= 0.0 {
        return;
    }
    let side = r.right - r.left;
    let s = side / size.width.min(size.height);
    let dx = r.left - (size.width * s - side) * 0.5;
    let dy = r.top - (size.height * s - side) * 0.5;
    let Ok(brush) = comp.d2d_ctx.CreateBitmapBrush(bmp, None, None) else {
        return;
    };
    brush.SetTransform(&Matrix3x2 { M11: s, M12: 0.0, M21: 0.0, M22: s, M31: dx, M32: dy });
    if let Ok(g) = comp.path_geometry(&squircle_path((r.left, r.top, r.right, r.bottom), [radius; 4], 0.0)) {
        comp.d2d_ctx.FillGeometry(&g, &brush, None);
    }
}

/// Page 1: Music. Row 1 art + title (marquee when it overflows) + artist + equalizer, Row 2 seek
/// bar in the album accent + times, Row 3 round prev / play-pause morph / next, then lyrics.
#[cfg(windows)]
unsafe fn draw_music_page(
    comp: &crate::render::compositor::NativeCompositor,
    pill: &PillRect,
    vm: &ExpandedViewModel<'_>,
    album_art: Option<&windows::Win32::Graphics::Direct2D::ID2D1Bitmap>,
    content_top: f32,
    hits: &mut ExpandedHitTargets,
) {
    use crate::render::compositor::{rect, Align};
    use crate::render::icons::{self, Icon};
    use crate::render::pages::common::{
        empty_state, icon_tile, marquee_offset, progress_bar, put_text, put_text_tnum, round_button,
        Glyph, Ui,
    };
    use crate::render::tokens::{colors, expanded_layout as el, icon_size, music_layout, TextStyle};
    use windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE;

    let alpha = 1.0f32;
    let left = pill.left + el::PAD;
    let right = pill.right() - el::PAD;
    let has = vm.media.has_session && !vm.media.title.is_empty();
    if !has {
        empty_state(
            comp,
            HitRect::new(left, content_top, right, content_top + 196.0),
            Icon::MusicNote,
            "Nothing Playing",
            "Play music in Spotify, YouTube or any app",
            vm.accent,
            alpha,
        );
        return;
    }
    let ui = Ui::from_vm(vm);
    let reduced = comp.reduced_motion.get();
    let y0 = content_top + 2.0;

    // ---- Row 1: art, title / artist, equalizer
    let art = HitRect::new(left, y0, left + el::ART, y0 + el::ART);
    match album_art {
        Some(bmp) => fill_bitmap_squircle(comp, bmp, art, el::ART_RADIUS),
        None => icon_tile(comp, art, el::ART_RADIUS, Icon::MusicNote, icon_size::LEADING, vm.accent, alpha),
    }
    let eq_w = 4.0 * 3.0 + 3.0 * 2.5;
    let text_l = art.right + 14.0;
    let text_r = right - eq_w - 14.0;
    let title_r = HitRect::new(text_l, y0 + 6.0, text_r, y0 + 28.0);
    let title = vm.media.title.as_str();
    let tw = comp.measure_text(title, TextStyle::Title, false);
    if tw > text_r - text_l + 0.5 && !reduced {
        hits.keep_animating = true;
        let off = marquee_offset(vm.time_secs, tw, text_r - text_l);
        comp.d2d_ctx.PushAxisAlignedClip(
            &rect(title_r.left, title_r.top, title_r.right, title_r.bottom),
            D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        );
        put_text(
            comp,
            title,
            TextStyle::Title,
            HitRect::new(text_l - off, title_r.top, text_l - off + tw + 8.0, title_r.bottom),
            colors::TEXT_PRIMARY,
            Align::Leading,
            alpha,
        );
        comp.d2d_ctx.PopAxisAlignedClip();
    } else {
        put_text(comp, title, TextStyle::Title, title_r, colors::TEXT_PRIMARY, Align::Leading, alpha);
    }
    let sub = if vm.media.artist.is_empty() { vm.media.album.as_str() } else { vm.media.artist.as_str() };
    put_text(
        comp,
        sub,
        TextStyle::Body,
        HitRect::new(text_l, y0 + 29.0, text_r, y0 + 49.0),
        colors::TEXT_SECONDARY,
        Align::Leading,
        alpha,
    );
    let pm = vm.play_morph.clamp(0.0, 1.0);
    let t = vm.time_secs;
    let levels: [f32; 4] = std::array::from_fn(|i| {
        let f = i as f32;
        pm * (0.35 + 0.65 * (0.5 + 0.5 * (t * (5.0 + 1.9 * f) + f * 1.7).sin()))
    });
    icons::equalizer(comp, (right - eq_w * 0.5, y0 + 28.0), 18.0, levels, vm.accent, alpha);
    if vm.media.playing && !reduced {
        hits.keep_animating = true;
    }

    // ---- Row 2: seek bar + times
    let bar_y = art.bottom + 14.0;
    let frac = if vm.media.duration_ms > 0 {
        (vm.position_ms as f32 / vm.media.duration_ms as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    progress_bar(comp, left, right, bar_y, frac, vm.accent, alpha);
    hits.seek_bar = HitRect::new(
        left,
        bar_y - music_layout::SEEK_HIT_PAD,
        right,
        bar_y + el::TRACK_H + music_layout::SEEK_HIT_PAD,
    );
    let cap_y = bar_y + el::TRACK_H + 4.0;
    if vm.media.duration_ms > 0 {
        put_text_tnum(
            comp,
            &fmt_time(vm.position_ms),
            TextStyle::Caption,
            HitRect::new(left, cap_y, left + 64.0, cap_y + el::CAPTION_H),
            colors::TEXT_SECONDARY,
            Align::Leading,
            alpha,
        );
        put_text_tnum(
            comp,
            &format!("-{}", fmt_time(vm.media.duration_ms.saturating_sub(vm.position_ms))),
            TextStyle::Caption,
            HitRect::new(right - 64.0, cap_y, right, cap_y + el::CAPTION_H),
            colors::TEXT_SECONDARY,
            Align::Trailing,
            alpha,
        );
    }

    // ---- Row 3: round controls, centered
    let ctrl_y = cap_y + el::CAPTION_H + 6.0;
    let cx = (left + right) * 0.5;
    let c = el::CTRL;
    let at = |x: f32| HitRect::new(x, ctrl_y, x + c, ctrl_y + c);
    let play = at(cx - c * 0.5);
    let prev = at(cx - c * 0.5 - el::CTRL_GAP - c);
    let next = at(cx + c * 0.5 + el::CTRL_GAP);
    hits.prev_track = prev;
    hits.toggle_play = play;
    hits.next_track = next;
    round_button(comp, &ui, "music.prev", prev, Glyph::Icon(Icon::Previous), None, alpha);
    round_button(
        comp,
        &ui,
        "music.play",
        play,
        Glyph::PlayPause(vm.play_morph),
        Some(colors::TEXT_PRIMARY.with_alpha(0.92)),
        alpha,
    );
    round_button(comp, &ui, "music.next", next, Glyph::Icon(Icon::Next), None, alpha);

    // ---- Lyrics: the old line moves up and rests at 35%, the new one slides up 10 px + fades in.
    if vm.lyric_lines.iter().any(|l| l.is_some()) {
        let ly = ctrl_y + c + 6.0;
        let (t, slide) = if reduced { (1.0, 0.0) } else { (vm.lyric_t.clamp(0.0, 1.0), el::LYRIC_SLIDE) };
        let slot = |i: f32| {
            HitRect::new(left, ly + i * el::LYRIC_LINE_H, right, ly + (i + 1.0) * el::LYRIC_LINE_H)
        };
        if let Some(prev_line) = vm.lyric_lines[0] {
            let a = 1.0 - (1.0 - el::LYRIC_PREV_ALPHA) * t;
            put_text(comp, prev_line, TextStyle::Body, slot(1.0 - t * (!reduced) as u8 as f32), colors::TEXT_PRIMARY, Align::Center, a * alpha);
        }
        if let Some(cur) = vm.lyric_lines[1] {
            let mut r = slot(1.0);
            r.top += slide * (1.0 - t);
            r.bottom += slide * (1.0 - t);
            put_text(comp, cur, TextStyle::Body, r, colors::TEXT_PRIMARY, Align::Center, t * alpha);
        }
    }
}

#[cfg(windows)]
pub(crate) unsafe fn fill_rrect(
    comp: &crate::render::compositor::NativeCompositor,
    r: HitRect,
    radius: f32,
    col: crate::render::tokens::Rgba,
    alpha: f32,
) {
    comp.fill_squircle((r.left, r.top, r.right, r.bottom), radius, col.fade(alpha));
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

/// Page 2: Shelf | Clipboard. Segmented control with a sliding capsule, stroke-less item tiles
/// (FILL + Fluent icon + caption), spec list rows for the clipboard, accent glow while a drop hovers.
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
    use crate::render::compositor::Align;
    use crate::render::icons::{self, Icon};
    use crate::render::pages::common::{
        empty_state, icon_button, mix, put_text, row_hover, segmented, separator, Ui,
    };
    use crate::render::motion::MotionPreset;
    use crate::render::tokens::{colors, expanded_layout as el, TextStyle};
    use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
    use windows::Win32::Graphics::Direct2D::D2D1_INTERPOLATION_MODE_LINEAR;

    let ui = Ui::from_vm(vm);
    let left = pill.left + el::PAD;
    let right = pill.right() - el::PAD;
    let tab_y = content_top + 2.0;
    let on_clip = vm.clipboard_enabled && vm.shelf_tab == 1;

    // Header: segmented toggle (a plain "Shelf" title when clipboard history is off) + Clear.
    if vm.clipboard_enabled {
        let seg = HitRect::new(left, tab_y, left + 2.0 * el::SEG_W, tab_y + el::SEG_H);
        let cells = segmented(comp, &ui, "shelf.seg", seg, &["Shelf", "Clipboard"], on_clip as usize, alpha);
        hits.tab_shelf = cells[0];
        hits.tab_clipboard = cells[1];
    } else {
        hits.tab_shelf = HitRect::new(left, tab_y, left + el::SEG_W, tab_y + el::SEG_H);
        icons::draw(comp, Icon::Folder, (left + 7.0, tab_y + el::SEG_H * 0.5), el::LIST_ICON, colors::TEXT_SECONDARY, alpha);
        put_text(
            comp,
            "Shelf",
            TextStyle::Title,
            HitRect::new(left + 20.0, tab_y, left + el::SEG_W + 40.0, tab_y + el::SEG_H),
            colors::TEXT_PRIMARY,
            Align::Leading,
            alpha,
        );
    }
    hits.clear_btn = HitRect::new(right - el::SMALL_BTN, tab_y, right, tab_y + el::SMALL_BTN);
    icon_button(comp, &ui, "shelf.clear", hits.clear_btn, Icon::Delete, el::LIST_ICON, alpha);
    let count = if on_clip { vm.clip_items.len() } else { vm.shelf_items.len() };
    if count > 0 {
        let label = if count == 1 { "1 item".to_string() } else { format!("{count} items") };
        crate::render::pages::common::put_text_tnum(
            comp,
            &label,
            TextStyle::Caption,
            HitRect::new(right - el::SMALL_BTN - 90.0, tab_y, right - el::SMALL_BTN - 8.0, tab_y + el::SEG_H),
            colors::TEXT_TERTIARY,
            Align::Trailing,
            alpha,
        );
    }

    let body_top = tab_y + el::SEG_H + 12.0;
    let body = HitRect::new(left, body_top, right, content_bottom);
    let hot = |r: HitRect| ui.hover.is_some_and(|(x, y)| r.contains(x, y));

    if !on_clip {
        if vm.shelf_items.is_empty() {
            let d = ui.spring("shelf.drop", vm.drop_active as u8 as f32, MotionPreset::Content);
            let tile = HitRect::new(body.left, body.top, body.right, body.bottom - 4.0);
            comp.fill_squircle(
                (tile.left, tile.top, tile.right, tile.bottom),
                el::TILE_RADIUS,
                mix(colors::FILL, colors::BLUE.with_alpha(0.20), d).fade(alpha),
            );
            empty_state(
                comp,
                tile,
                Icon::Folder,
                "Drop files, text or links",
                "They stay here until you drag them out",
                mix(colors::TEXT_SECONDARY, colors::BLUE, d),
                alpha,
            );
        } else {
            let shown = visible_cards(right - left, el::TILE_W, el::TILE_GAP).min(vm.shelf_items.len());
            for (i, item) in vm.shelf_items.iter().take(shown).enumerate() {
                let r = card_rect(i, left, body_top, el::TILE_W, el::TILE_H, el::TILE_GAP);
                hits.shelf_cards.push((i, r));
                let h = ui.hover_t(&format!("shelf.tile{i}"), r);
                comp.fill_squircle(
                    (r.left, r.top, r.right, r.bottom),
                    el::TILE_RADIUS,
                    mix(colors::FILL, colors::FILL_HOVER, h).fade(alpha),
                );
                let ix = r.left + (el::TILE_W - el::TILE_ICON) * 0.5;
                let iy = r.top + 14.0;
                match item.icon_hash.as_ref().and_then(|k| vm.icons.get(k)) {
                    Some(bmp) => comp.d2d_ctx.DrawBitmap(
                        bmp,
                        Some(&D2D_RECT_F {
                            left: ix,
                            top: iy,
                            right: ix + el::TILE_ICON,
                            bottom: iy + el::TILE_ICON,
                        }),
                        alpha,
                        D2D1_INTERPOLATION_MODE_LINEAR,
                        None,
                        None,
                    ),
                    None => {
                        let ic = match item.kind.as_str() {
                            "url" => Icon::Globe,
                            "text" => Icon::Copy,
                            _ => Icon::Document,
                        };
                        icons::draw(comp, ic, (r.left + el::TILE_W * 0.5, iy + el::TILE_ICON * 0.5), 28.0, colors::TEXT_SECONDARY, alpha);
                    }
                }
                put_text(
                    comp,
                    &item.name,
                    TextStyle::Caption,
                    HitRect::new(r.left + 8.0, iy + el::TILE_ICON + 10.0, r.right - 8.0, iy + el::TILE_ICON + 26.0),
                    colors::TEXT_PRIMARY,
                    Align::Center,
                    alpha,
                );
                let kind = match item.kind.as_str() {
                    "url" => "Link",
                    "text" => "Text",
                    _ => "File",
                };
                put_text(
                    comp,
                    kind,
                    TextStyle::Caption,
                    HitRect::new(r.left + 8.0, iy + el::TILE_ICON + 26.0, r.right - 8.0, iy + el::TILE_ICON + 40.0),
                    colors::TEXT_TERTIARY,
                    Align::Center,
                    alpha,
                );
                if hot(r) {
                    let x = HitRect::new(r.right - 24.0, r.top + 6.0, r.right - 6.0, r.top + 24.0);
                    hits.shelf_remove.push((i, x));
                    icon_button(comp, &ui, &format!("shelf.rm{i}"), x, Icon::Close, 10.0, alpha);
                }
            }
            if vm.shelf_items.len() > shown {
                put_text(
                    comp,
                    &format!("+{} more", vm.shelf_items.len() - shown),
                    TextStyle::Caption,
                    HitRect::new(right - 110.0, body_top + el::TILE_H * 0.5 - 8.0, right, body_top + el::TILE_H * 0.5 + 8.0),
                    colors::TEXT_TERTIARY,
                    Align::Trailing,
                    alpha,
                );
            }
        }
    } else if vm.clip_items.is_empty() {
        empty_state(
            comp,
            body,
            Icon::Clipboard,
            "Clipboard is empty",
            "Copy some text and it will show up here",
            colors::TEXT_SECONDARY,
            alpha,
        );
    } else {
        let rows = (((body.bottom - body.top) / el::ROW_H).floor() as usize).clamp(1, el::CLIP_ROWS);
        let shown = rows.min(vm.clip_items.len());
        for (i, item) in vm.clip_items.iter().take(shown).enumerate() {
            let top = body_top + i as f32 * el::ROW_H;
            let r = HitRect::new(left, top, right, top + el::ROW_H);
            hits.clip_rows.push((i, r));
            let h = row_hover(comp, &ui, &format!("clip.row{i}"), r, alpha);
            let cy = top + el::ROW_H * 0.5;
            icons::draw(comp, Icon::Document, (left + 17.0, cy), el::LIST_ICON, colors::TEXT_SECONDARY, alpha);
            let pin = HitRect::new(right - 32.0, top + 4.0, right - 4.0, top + el::ROW_H - 4.0);
            hits.clip_pins.push((i, pin));
            put_text(
                comp,
                &truncate_chars(&item.text, 120),
                TextStyle::Body,
                HitRect::new(left + 34.0, top, pin.left - 6.0, top + el::ROW_H),
                colors::TEXT_PRIMARY,
                Align::Leading,
                alpha,
            );
            let pin_a = if item.pinned { 1.0 } else { 0.55 * h };
            let pin_col = if item.pinned { colors::ORANGE } else { colors::TEXT_SECONDARY };
            icons::draw(comp, Icon::Pin, ((pin.left + pin.right) * 0.5, cy), el::LIST_ICON, pin_col, alpha * pin_a);
            if i + 1 < shown {
                separator(comp, left + 34.0, right - 6.0, top + el::ROW_H - 0.5, alpha);
            }
        }
    }

    // Inbound drag over the overlay: accent glow (no stroke), centered hint.
    let d = ui.spring("shelf.drop.all", vm.drop_active as u8 as f32, MotionPreset::Content);
    if d > 0.01 && (on_clip || !vm.shelf_items.is_empty()) {
        let zone = HitRect::new(left, body_top - 4.0, right, content_bottom);
        for g in [6.0f32, 4.0, 2.0] {
            comp.fill_squircle(
                (zone.left - g, zone.top - g, zone.right + g, zone.bottom + g),
                el::TILE_RADIUS + g,
                colors::BLUE.fade(0.05 * d * alpha),
            );
        }
        comp.fill_squircle(
            (zone.left, zone.top, zone.right, zone.bottom),
            el::TILE_RADIUS,
            colors::ISLAND_BG.fade(0.82 * d * alpha),
        );
        comp.fill_squircle(
            (zone.left, zone.top, zone.right, zone.bottom),
            el::TILE_RADIUS,
            colors::BLUE.fade(0.20 * d * alpha),
        );
        empty_state(comp, zone, Icon::Add, "Drop to add to Shelf", "Release to keep it here", colors::BLUE, alpha * d);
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
    use crate::render::compositor::Align;
    use crate::render::pages::common::mix;
    use crate::render::tokens::{colors, TextStyle};

    let hovered = hover.map(|(x, y)| rect.contains(x, y)).unwrap_or(false);
    let bg = match (primary, hovered) {
        (true, true) => mix(colors::BLUE, colors::TEXT_PRIMARY, 0.15),
        (true, false) => colors::BLUE,
        (false, true) => colors::FILL_HOVER,
        (false, false) => colors::FILL,
    };
    let h = rect.bottom - rect.top;
    comp.fill_squircle((rect.left, rect.top, rect.right, rect.bottom), h * 0.5, bg.fade(alpha));
    comp.text(
        label,
        TextStyle::Caption,
        crate::render::compositor::rect(rect.left, rect.top, rect.right, rect.bottom),
        colors::TEXT_PRIMARY.fade(alpha),
        Align::Center,
    );
}

/// Album accent from the average RGB (0..1) of a 4x4 downsample (design-spec §3): saturation is
/// boosted, brightness clamped to 0.70..1.0 so it stays readable on black. Near-gray art stays gray.
pub fn accent_from_avg(r: f32, g: f32, b: f32) -> crate::render::tokens::Rgba {
    let max = r.max(g).max(b);
    let d = max - r.min(g).min(b);
    let h = if d < 1e-4 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    let s0 = if max > 1e-4 { d / max } else { 0.0 };
    let s = if s0 < 0.12 { s0 } else { (s0 * 1.4).clamp(0.55, 1.0) };
    let v = max.clamp(0.70, 1.0);
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = match h.floor() as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    crate::render::tokens::Rgba::new(r1 + m, g1 + m, b1 + m, 1.0)
}

/// Dominant color of encoded album art (PNG/JPEG bytes): WIC downsample to 4x4, average, boost.
#[cfg(windows)]
pub fn dominant_from_bytes(bytes: &[u8]) -> Option<crate::render::tokens::Rgba> {
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA, IWICImagingFactory,
        WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
        WICDecodeMetadataCacheOnDemand,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = wic.CreateStream().ok()?;
        stream.InitializeFromMemory(bytes).ok()?;
        let decoder = wic
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let scaler = wic.CreateBitmapScaler().ok()?;
        scaler.Initialize(&frame, 4, 4, WICBitmapInterpolationModeFant).ok()?;
        let conv = wic.CreateFormatConverter().ok()?;
        conv.Initialize(
            &scaler,
            &GUID_WICPixelFormat32bppBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )
        .ok()?;
        let mut px = [0u8; 64];
        conv.CopyPixels(std::ptr::null(), 16, &mut px).ok()?;
        let (mut r, mut g, mut b) = (0.0f32, 0.0f32, 0.0f32);
        for p in px.chunks_exact(4) {
            b += p[0] as f32;
            g += p[1] as f32;
            r += p[2] as f32;
        }
        let n = 16.0 * 255.0;
        Some(accent_from_avg(r / n, g / n, b / n))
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

    #[test]
    fn album_accent_boosts_and_clamps() {
        // Muted red keeps its hue, gains saturation and brightness.
        let c = accent_from_avg(0.5, 0.2, 0.2);
        assert!(c.r >= 0.7 && c.g < c.r && (c.g - c.b).abs() < 1e-4);
        // Very dark blue is lifted to the minimum brightness.
        let d = accent_from_avg(0.0, 0.0, 0.1);
        assert!(d.b >= 0.7 && d.r < 0.01);
        // Near-gray art stays neutral instead of picking a random hue.
        let g = accent_from_avg(0.50, 0.51, 0.50);
        assert!((g.r - g.g).abs() < 0.12 && (g.r - g.b).abs() < 0.12);
    }
}
