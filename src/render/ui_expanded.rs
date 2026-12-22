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

/// One lyric row rendered in the expanded music page: primary line plus optional romaji.
#[derive(Debug, Clone, Copy)]
pub struct LyricWindowLine<'a> {
    pub primary: &'a str,
    pub secondary: Option<&'a str>,
}

/// Interactive button hit targets produced each expanded frame.
#[derive(Debug, Clone, Default)]
pub struct ExpandedHitTargets {
    pub prev_track: HitRect,
    pub toggle_play: HitRect,
    pub next_track: HitRect,
    /// D6 Music lyrics 2-column toggle and mute/audio-switcher button.
    pub toggle_lyrics: HitRect,
    pub toggle_mute: HitRect,
    /// E1 inline Audio Output switcher overlay targets.
    pub audio_picker_bounds: HitRect,
    pub audio_devices: Vec<(String, HitRect)>,
    pub audio_mute_chip: HitRect,
    /// D6 subtle left/right edge chevrons.
    pub prev_page: HitRect,
    pub next_page: HitRect,
    /// Whole page-indicator row (hover target).
    pub indicator: HitRect,
    pub seek_bar: HitRect,
    pub page_dots: Vec<(usize, HitRect)>,
    pub tab_shelf: HitRect,
    pub tab_clipboard: HitRect,
    pub clear_btn: HitRect,
    /// Quick "QR Share" chip on the Shelf toolbar (shares latest file immediately).
    pub shelf_qr_btn: HitRect,
    /// (index into shelf items, card rect)
    pub shelf_cards: Vec<(usize, HitRect)>,
    pub shelf_remove: Vec<(usize, HitRect)>,
    /// (index into shelf items, Share pill button rect on hovered file cards)
    pub shelf_share: Vec<(usize, HitRect)>,
    /// Close / Stop button for Quick Mirror or QR Share overlay.
    pub overlay_close: HitRect,
    /// (index into clipboard items, row rect / pin chip rect)
    pub clip_rows: Vec<(usize, HitRect)>,
    pub clip_pins: Vec<(usize, HitRect)>,
    /// Click targets of pages 3-5 (Pomodoro, To-do & Calendar, Water).
    pub page_actions: Vec<(crate::render::pages::PageAction, HitRect)>,
    // C2 (pages 6-8)
    pub today: crate::render::pages::today::TodayHits,
    pub widgets: crate::render::pages::widgets::WidgetsHits,
    /// Control Center Shortcuts page tiles.
    pub shortcuts: crate::render::pages::shortcuts::ShortcutHits,
    // ---- D3 ----
    /// The page drew something that moves on its own (marquee, equalizer): keep the frame loop on.
    pub keep_animating: bool,
    /// List on the current page that overflows: (area, max scroll). Wheel over it scrolls the list.
    pub scroll_area: Option<(HitRect, usize)>,
}

/// Snapshot of state needed to render the expanded notch.
pub struct ExpandedViewModel<'a> {
    pub settings: &'a SettingsState,
    pub media: &'a MediaState,
    /// Live (extrapolated or scrub-preview) playback position.
    pub position_ms: u64,
    /// Previous / current / next synced lyric lines.
    pub lyric_lines: [Option<LyricWindowLine<'a>>; 3],
    /// Static plain-lyrics fallback lines when synced lyrics are absent.
    pub plain_lyrics: Vec<LyricWindowLine<'a>>,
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
    /// 0..1 hover-hold icon dock expansion progress.
    pub dock_t: f32,
    /// Per-page icon entrance progress (staggered ~20 ms when the dock opens).
    pub dock_icons: &'a [f32],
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
    /// Seconds since the current track's title appeared (marquee phase restarts per track).
    pub marquee_secs: f32,
    /// First visible row/card of the current page's list (wheel scroll, reset on page change).
    pub list_scroll: usize,
    // ---- D6 ----
    /// Live battery status for the top status bar ring.
    pub battery: &'a crate::platform::system_hud::BatteryStatus,
    /// Live `HH:MM` clock string for the top status bar.
    pub clock_text: &'a str,
    /// Formatted date string (e.g. `"Tue 15 Dec 2026"`) for the top status bar.
    pub header_date: &'a str,
    /// Whether the 2-column Music synced-lyrics split is toggled on.
    pub music_lyrics_open: bool,
    /// Whether the Music mute button is currently toggled.
    pub music_muted: bool,
    // ---- E1 ----
    /// Quick Notes page view (built only when on `"notes"`).
    pub notes_view: Option<crate::render::pages::notes::NotesView<'a>>,
    /// Whether the inline Audio Output switcher overlay is open on Music.
    pub audio_picker_open: bool,
    /// Active Windows audio output devices for the inline switcher.
    pub audio_devices: &'a [crate::platform::audio_devices::AudioOutputDevice],
    // ---- Milestone I overlays ----
    /// Live Quick Mirror webcam overlay when active.
    pub mirror_overlay: Option<MirrorOverlayView<'a>>,
    /// Active AirDrop-style QR File Share overlay when sharing a file.
    pub qr_overlay: Option<&'a crate::services::qr_share::ShareSession>,
    /// Live active flags for stateful Shortcuts Control Center tiles.
    pub shortcut_states: crate::render::pages::shortcuts::ShortcutStates,
}

/// View data for the Quick Mirror live webcam overlay inside the expanded Island.
pub struct MirrorOverlayView<'a> {
    pub status: &'a crate::platform::webcam::MirrorStatus,
    #[cfg(windows)]
    pub frame_bmp: Option<&'a windows::Win32::Graphics::Direct2D::ID2D1Bitmap>,
    pub frame_size: Option<(u32, u32)>,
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

/// Signature iOS accent color for each page in the Liquid Glass Floating Dock.
pub fn page_accent(page_id: &str) -> crate::render::tokens::Rgba {
    use crate::render::tokens::colors;
    match page_id {
        "music" => colors::PINK,
        "shortcuts" => crate::render::tokens::Rgba::hex(0x5E5CE6, 1.0),
        "shelf" => colors::BLUE,
        "notes" => colors::YELLOW,
        "pomodoro" => colors::ORANGE,
        "todo" => colors::RED,
        "water" => colors::CYAN,
        "today" => colors::GREEN,
        "widgets" => crate::render::tokens::Rgba::hex(0x40C8E0, 1.0),
        "prayer" => colors::PURPLE,
        _ => colors::BLUE,
    }
}

/// macOS Dock-style Gaussian magnification (`scale`, `lift_px`) for an icon at distance `dist_slots`
/// from the pointer along the dock axis.
pub fn dock_magnification(dist_slots: f32, reduced_motion: bool) -> (f32, f32) {
    if reduced_motion || !dist_slots.is_finite() {
        return (1.0, 0.0);
    }
    let w = (-dist_slots * dist_slots * 0.95).exp();
    (1.0 + 0.28 * w, -2.5 * w)
}

/// Human-friendly label for each of the 10 reorderable pages.
pub fn page_display_name(page_id: &str) -> &'static str {
    match page_id {
        "music" => "Music & Lyrics",
        "shortcuts" => "Shortcuts",
        "shelf" => "File Shelf & Clipboard",
        "notes" => "Quick Notes",
        "pomodoro" => "Focus Timer",
        "todo" => "To-Do & Calendar",
        "water" => "Hydration",
        "today" => "Today",
        "widgets" => "Widgets",
        "prayer" => "Prayer Times",
        _ => "Neux",
    }
}

/// Fluent icon for each of the 10 reorderable pages (active capsule & hover-hold icon dock).
pub fn page_icon(page_id: &str) -> crate::render::icons::Icon {
    use crate::render::icons::Icon;
    match page_id {
        "music" => Icon::MusicNote,
        "shortcuts" => Icon::Sparkle,
        "shelf" => Icon::Folder,
        "notes" => Icon::Notes,
        "pomodoro" => Icon::Timer,
        "todo" => Icon::Check,
        "water" => Icon::WaterDrop,
        "today" => Icon::Bell,
        "widgets" => Icon::Grid,
        "prayer" => Icon::Moon,
        _ => Icon::Sparkle,
    }
}

/// Top inset of page content inside the expanded island (below the top status bar).
pub const CONTENT_TOP_INSET: f32 = 36.0;
/// Bottom space reserved for the page indicator / Liquid Glass Floating Dock.
pub const CONTENT_BOTTOM_INSET: f32 = 34.0;

/// Short title shown in the top-left of the D6 status bar.
pub fn page_header_title(page_id: &str) -> &'static str {
    match page_id {
        "music" => "Music",
        "shortcuts" => "Shortcuts",
        "shelf" => "Shelf",
        "notes" => "Notes",
        "pomodoro" => "Focus",
        "todo" => "TodoList",
        "water" => "Hydration",
        "today" => "Today",
        "widgets" => "Widgets",
        "prayer" => "Prayer",
        _ => "Neux",
    }
}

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
    let theme = crate::render::tokens::NotchTheme::resolve(
        &vm.settings.appearance.theme_id,
        &vm.settings.appearance.accent_color,
    );
    comp.with_light_ink_remap(theme.is_light, || {
        if let Some(mirror) = vm.mirror_overlay.as_ref() {
            draw_mirror_overlay(comp, pill, vm, mirror, &mut hits);
            return;
        }
        if let Some(session) = vm.qr_overlay {
            draw_qr_share_overlay(comp, pill, vm, session, &mut hits);
            return;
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
        draw_top_status_bar(comp, pill, vm, &theme, cur_id);
        draw_edge_chevrons(comp, pill, vm, &mut hits);
        draw_page_indicator(comp, pill, vm, &theme, &mut hits);
    });
    hits
}

/// Persistent top status bar (D6): bold page title left (omitted on Music when art is shown;
/// `"Todo"` white + `"List"` green on Todo), green battery ring + date + bold time center,
/// 5-bar white mini waveform right when audio is playing.
#[cfg(windows)]
fn draw_top_status_bar(
    comp: &crate::render::compositor::NativeCompositor,
    pill: &PillRect,
    vm: &ExpandedViewModel<'_>,
    theme: &crate::render::tokens::NotchTheme,
    cur_id: &str,
) {
    use crate::render::compositor::{rect, Align};
    use crate::render::icons::{self, Icon};
    use crate::render::pages::common::draw_arc_ring;
    use crate::render::tokens::{colors, header_layout as hl, NotchThemeId, TextStyle};

    let top = pill.top + hl::TOP_PAD;
    let cy = top + hl::HEIGHT * 0.5;
    let left = pill.left + hl::SIDE_PAD;
    let right = pill.right() - hl::SIDE_PAD;
    let music_has_art = cur_id == "music" && vm.media.has_session && !vm.media.title.is_empty();

    // Left: page title (omitted on Music with active album art).
    if !music_has_art {
        if cur_id == "todo" {
            let todo_w = comp.measure_text("Todo", TextStyle::Title, false);
            comp.text("Todo", TextStyle::Title, rect(left, top, left + todo_w + 4.0, top + hl::HEIGHT), colors::TEXT_PRIMARY, Align::Leading);
            comp.text("List", TextStyle::Title, rect(left + todo_w + 1.0, top, left + todo_w + 56.0, top + hl::HEIGHT), colors::GREEN, Align::Leading);
        } else {
            comp.text(
                page_header_title(cur_id),
                TextStyle::Title,
                rect(left, top, left + 120.0, top + hl::HEIGHT),
                colors::TEXT_PRIMARY,
                Align::Leading,
            );
        }
    }

    // Center: green battery ring + tiny bolt + date + bold live time.
    let date_w = comp.measure_text(vm.header_date, TextStyle::Body, false);
    let time_w = comp.measure_text(vm.clock_text, TextStyle::Compact, true);
    let ring_d = hl::BATTERY_R * 2.0;
    let total_w = ring_d + 7.0 + date_w + 6.0 + time_w;
    let mut x = pill.left + (pill.width - total_w) * 0.5;

    let bat_frac = if vm.battery.has_battery {
        (vm.battery.percent as f32 / 100.0).clamp(0.05, 1.0)
    } else {
        1.0
    };
    let bat_col = if vm.battery.has_battery && !vm.battery.charging && vm.battery.percent <= 20 {
        colors::RED
    } else if vm.battery.has_battery && !vm.battery.charging && vm.battery.percent <= 40 {
        colors::ORANGE
    } else {
        colors::GREEN
    };
    unsafe {
        draw_arc_ring(comp, x + hl::BATTERY_R, cy, hl::BATTERY_R - 1.0, 1.8, bat_frac, bat_col, 1.0);
    }
    icons::draw(comp, Icon::Storm, (x + hl::BATTERY_R, cy), 8.0, bat_col, 1.0);
    x += ring_d + 7.0;

    comp.text(
        vm.header_date,
        TextStyle::Body,
        rect(x, top, x + date_w + 4.0, top + hl::HEIGHT),
        colors::TEXT_SECONDARY,
        Align::Leading,
    );
    x += date_w + 6.0;
    crate::render::pages::common::rolling_text(
        comp,
        &crate::render::pages::common::Ui::from_vm(vm),
        "header.clock.roll",
        vm.clock_text,
        TextStyle::Compact,
        HitRect::new(x, top, x + time_w + 4.0, top + hl::HEIGHT),
        colors::TEXT_PRIMARY,
        Align::Leading,
        1.0,
    );

    // Right: 5-bar white mini waveform when audio is playing.
    if vm.media.has_session && vm.media.playing {
        let t = vm.time_secs;
        let levels: [f32; 5] = std::array::from_fn(|i| {
            let f = i as f32;
            let env = 1.0 - ((f - 2.0).abs() * 0.22);
            (env * (0.30 + 0.70 * (0.5 + 0.5 * (t * (5.2 + 1.6 * f) + f * 1.4).sin()))).clamp(0.15, 1.0)
        });
        let wave_col = if theme.id == NotchThemeId::Custom {
            theme.accent
        } else {
            theme.text_primary
        };
        icons::waveform(comp, (right - 10.0, cy), 12.0, levels, wave_col, 0.92);
    }
}

/// Subtle `<` and `>` edge chevrons vertically centered on the left/right inner edges.
#[cfg(windows)]
fn draw_edge_chevrons(
    comp: &crate::render::compositor::NativeCompositor,
    pill: &PillRect,
    vm: &ExpandedViewModel<'_>,
    hits: &mut ExpandedHitTargets,
) {
    use crate::render::icons::{self, Dir};
    use crate::render::tokens::{colors, header_layout as hl};

    if vm.visible_pages.len() < 2 {
        return;
    }
    let cy = pill.top + pill.height * 0.5;
    let left_r = HitRect::new(pill.left, pill.top + 32.0, pill.left + hl::CHEVRON_W, pill.bottom() - 24.0);
    let right_r = HitRect::new(pill.right() - hl::CHEVRON_W, pill.top + 32.0, pill.right(), pill.bottom() - 24.0);
    hits.prev_page = left_r;
    hits.next_page = right_r;

    let l_hot = vm.hover_logical.is_some_and(|(x, y)| left_r.contains(x, y));
    let r_hot = vm.hover_logical.is_some_and(|(x, y)| right_r.contains(x, y));
    let l_col = if l_hot { colors::TEXT_PRIMARY } else { colors::TEXT_TERTIARY };
    let r_col = if r_hot { colors::TEXT_PRIMARY } else { colors::TEXT_TERTIARY };
    icons::chevron(comp, (pill.left + 11.0, cy), 7.5, Dir::Left, l_col, 1.0);
    icons::chevron(comp, (pill.right() - 11.0, cy), 7.5, Dir::Right, r_col, 1.0);
}

/// Page indicator (design-spec §6 + D5 icon dock):
/// - When `appearance.page_icons` is off: plain dot row with stretched active dot.
/// - When `appearance.page_icons` is on: active capsule always shows a 10 px icon of the current
///   page, and resting the pointer >= 350 ms springs the row into a FILL capsule dock with 14 px
///   Fluent icons (staggered 20 ms, scale 0.6->1 + fade; reduced motion = opacity only) and a
///   hover caption above.
#[cfg(windows)]
fn draw_page_indicator(
    comp: &crate::render::compositor::NativeCompositor,
    pill: &PillRect,
    vm: &ExpandedViewModel<'_>,
    theme: &crate::render::tokens::NotchTheme,
    hits: &mut ExpandedHitTargets,
) {
    use crate::render::compositor::{rect, Align};
    use crate::render::icons::{self, Icon, SymbolEffect};
    use crate::render::tokens::{
        colors, icon_size, indicator_layout as il, mix_rgba, NotchThemeId, TextStyle,
    };

    let n = vm.visible_pages.len();
    if n < 2 {
        return;
    }
    let cy = pill.bottom() - il::BOTTOM;
    let pill_cx = pill.left + pill.width * 0.5;
    let use_icons = vm.settings.appearance.page_icons;
    let reduced = comp.reduced_motion.get();

    if !use_icons {
        let widths: Vec<f32> = (0..n)
            .map(|i| {
                il::DOT
                    + (il::ACTIVE_W - il::DOT)
                        * vm.dot_stretch.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.2)
            })
            .collect();
        let total: f32 = widths.iter().sum::<f32>() + il::GAP * (n as f32 - 1.0);
        let alpha = 0.35 + 0.65 * vm.indicator_hover.clamp(0.0, 1.0);
        let mut x = pill_cx - total * 0.5;
        for (i, w) in widths.iter().enumerate() {
            let stretch = vm.dot_stretch.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            let base_col = mix_rgba(theme.text_primary.fade(0.55), theme.accent, stretch);
            let col = base_col.fade(alpha);
            comp.fill_squircle((x, cy - il::DOT * 0.5, x + w, cy + il::DOT * 0.5), il::DOT * 0.5, col);
            hits.page_dots.push((
                i,
                HitRect::new(x - il::GAP * 0.5, cy - 10.0, x + w + il::GAP * 0.5, cy + 10.0),
            ));
            x += w + il::GAP;
        }
        hits.indicator = HitRect::new(
            pill_cx - total * 0.5 - 10.0,
            cy - 12.0,
            pill_cx + total * 0.5 + 10.0,
            cy + 12.0,
        );
        return;
    }

    let dock_t = vm.dock_t.clamp(0.0, 1.0);

    // ---- Resting row: minimalist muted 4.5 px dots + thin solid white 16x4.5 px active pill
    // (icons appear only when the pointer rests >= 350 ms and opens the hover-hold dock).
    let dot_d = 4.5f32;
    let rest_widths: Vec<f32> = (0..n)
        .map(|i| {
            dot_d
                + (il::ACTIVE_W - dot_d)
                    * vm.dot_stretch.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.15)
        })
        .collect();
    let rest_total: f32 = rest_widths.iter().sum::<f32>() + il::GAP * (n as f32 - 1.0);
    let rest_alpha = (1.0 - dock_t * 1.4).clamp(0.0, 1.0);
    if rest_alpha > 0.01 {
        let base = (0.45 + 0.55 * vm.indicator_hover.clamp(0.0, 1.0)) * rest_alpha;
        let mut x = pill_cx - rest_total * 0.5;
        for (i, w) in rest_widths.iter().enumerate() {
            let stretch = vm.dot_stretch.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            let base_col = mix_rgba(theme.text_primary.fade(0.38), theme.accent, stretch);
            let col = base_col.fade(base);
            comp.fill_squircle((x, cy - dot_d * 0.5, x + w, cy + dot_d * 0.5), dot_d * 0.5, col);
            if dock_t <= 0.35 {
                hits.page_dots.push((
                    i,
                    HitRect::new(x - il::GAP * 0.5, cy - 11.0, x + w + il::GAP * 0.5, cy + 11.0),
                ));
            }
            x += w + il::GAP;
        }
    }

    // ---- iOS 26 Liquid Glass Floating Dock (macOS magnification + sliding luminous lens)
    if dock_t > 0.01 {
        let max_dock_w = (pill.width - 24.0).max(160.0);
        let slot_w = il::DOCK_SLOT.min(((max_dock_w - 2.0 * il::DOCK_PAD) / n as f32).max(24.0));
        let dock_w = n as f32 * slot_w + 2.0 * il::DOCK_PAD;
        let cur_w = if reduced { dock_w } else { rest_total + (dock_w - rest_total) * dock_t };
        let cur_h = if reduced {
            il::DOCK_H
        } else {
            dot_d + (il::DOCK_H - dot_d) * dock_t
        };
        let dl = pill_cx - cur_w * 0.5;
        let dr = pill_cx + cur_w * 0.5;
        let dt = cy - cur_h * 0.5;
        let db = cy + cur_h * 0.5;
        let rad = cur_h * 0.5;

        // Soft translucent Liquid Glass capsule body + luminous top milk + delicate specular rim.
        comp.fill_squircle(
            (dl, dt, dr, db),
            rad,
            theme.overlay_bg.with_alpha(0.84 * dock_t),
        );
        comp.fill_squircle(
            (dl, dt, dr, db),
            rad,
            theme.fill.with_alpha(0.08 * dock_t),
        );
        comp.stroke_squircle(
            (dl, dt, dr, db),
            rad,
            1.0,
            theme.neutral_rim.with_alpha(0.30 * dock_t),
        );

        let slots_left = pill_cx - (n as f32 * slot_w) * 0.5;

        // Sliding luminous Liquid Glass active lens (accent-tinted per active page).
        let active_idx = vm.active_page_idx.min(n - 1);
        let active_target_cx = slots_left + (active_idx as f32 + 0.5) * slot_w;
        let lens_cx = if reduced {
            active_target_cx
        } else {
            vm.fx
                .borrow_mut()
                .spring(
                    "dock.lens_x",
                    active_target_cx,
                    crate::render::motion::MotionPreset::Content,
                )
                .clamp(dl + il::DOCK_PAD, dr - il::DOCK_PAD)
        };
        let active_accent = if theme.id == NotchThemeId::Custom {
            theme.accent
        } else {
            page_accent(vm.visible_pages[active_idx].as_str())
        };
        let lens_w = (slot_w - 2.0).max(22.0);
        let lens_h = (cur_h - 6.0).max(4.0);
        let lens_r = (
            lens_cx - lens_w * 0.5,
            cy - lens_h * 0.5,
            lens_cx + lens_w * 0.5,
            cy + lens_h * 0.5,
        );
        comp.fill_squircle(lens_r, lens_h * 0.5, active_accent.with_alpha(0.28 * dock_t));
        comp.fill_squircle(lens_r, lens_h * 0.5, colors::GLASS_SPECULAR.with_alpha(0.10 * dock_t));
        comp.stroke_squircle(lens_r, lens_h * 0.5, 1.0, active_accent.with_alpha(0.42 * dock_t));

        let dock_hovered = vm.hover_logical.filter(|&(hx, hy)| {
            hx >= dl - 8.0 && hx <= dr + 8.0 && hy >= dt - 8.0 && hy <= db + 8.0
        });

        let mut hovered_idx: Option<usize> = None;
        for i in 0..n {
            let ic_t = vm.dock_icons.get(i).copied().unwrap_or(dock_t).clamp(0.0, 1.0);
            let sl = slots_left + i as f32 * slot_w;
            let sr = sl + slot_w;
            let scx = (sl + sr) * 0.5;
            let slot_hit = HitRect::new(sl, cy - il::DOCK_H * 0.5 - 3.0, sr, cy + il::DOCK_H * 0.5 + 3.0);
            if dock_t > 0.35 {
                hits.page_dots.push((i, slot_hit));
            }
            let is_active = i == active_idx;
            let is_hov = vm.hover_logical.is_some_and(|(hx, hy)| slot_hit.contains(hx, hy));
            if is_hov && dock_t > 0.35 {
                hovered_idx = Some(i);
            }
            if is_hov && !is_active && ic_t > 0.05 {
                let hr = (cur_h - 6.0).max(2.0) * 0.5;
                comp.fill_squircle(
                    (sl + 2.0, dt + 3.0, sr - 2.0, db - 3.0),
                    hr,
                    colors::GLASS_SPECULAR.with_alpha(0.11 * ic_t),
                );
            }
            let (mag_s, lift_y) = match dock_hovered {
                Some((hx, _)) if dock_t > 0.4 => {
                    let dist = (hx - scx) / slot_w;
                    let (ms, ly) = dock_magnification(dist, reduced);
                    (1.0 + (ms - 1.0) * dock_t, ly * dock_t)
                }
                _ => (1.0, 0.0),
            };
            let intro_s = if reduced {
                1.0
            } else {
                il::DOCK_ICON_FROM + (1.0 - il::DOCK_ICON_FROM) * ic_t
            };
            let target_alpha = if is_active {
                1.0
            } else if is_hov {
                0.96
            } else {
                il::DOCK_INACTIVE_ALPHA
            };
            let ic = page_icon(vm.visible_pages[i].as_str());
            let ic_col = if is_active {
                colors::TEXT_PRIMARY
            } else if is_hov {
                page_accent(vm.visible_pages[i].as_str())
            } else {
                colors::TEXT_PRIMARY
            };
            let (eff, eff_t) = if is_hov {
                match ic {
                    Icon::Settings | Icon::Sun => (SymbolEffect::Rotate, 0.25),
                    Icon::Bell | Icon::Timer => (SymbolEffect::Wiggle, 0.14),
                    Icon::MusicNote => (SymbolEffect::VariableWave, vm.marquee_secs),
                    _ => (SymbolEffect::Bounce, 0.125),
                }
            } else if ic_t < 0.98 {
                (SymbolEffect::Bounce, (1.0 - ic_t) * 0.22)
            } else {
                (SymbolEffect::None, 0.0)
            };
            icons::draw_animated(
                comp,
                ic,
                (scx, cy + lift_y),
                icon_size::DOCK * intro_s * mag_s,
                ic_col,
                target_alpha * ic_t,
                eff,
                eff_t,
                reduced,
            );
        }

        // Clean unclipped Liquid Glass tooltip pill above the hovered icon.
        if let Some(hi) = hovered_idx {
            let page_id = vm.visible_pages[hi].as_str();
            let label = page_display_name(page_id);
            let accent = page_accent(page_id);
            let tw = comp.measure_text(label, TextStyle::Caption, false);
            let cap_w = (tw + 26.0).min((pill.width - 32.0).max(52.0));
            let slot_cx = slots_left + (hi as f32 + 0.5) * slot_w;
            let cl = (slot_cx - cap_w * 0.5).clamp(pill.left + 16.0, pill.right() - 16.0 - cap_w);
            let cb = dt - 6.0;
            let ct = cb - il::CAPTION_H;
            let cap_r = il::CAPTION_H * 0.5;
            comp.fill_squircle(
                (cl, ct, cl + cap_w, cb),
                cap_r,
                crate::render::tokens::Rgba::hex(0x161922, 0.92 * dock_t),
            );
            comp.fill_squircle(
                (cl, ct, cl + cap_w, cb),
                cap_r,
                colors::GLASS_SPECULAR.with_alpha(0.06 * dock_t),
            );
            comp.stroke_squircle(
                (cl, ct, cl + cap_w, cb),
                cap_r,
                1.0,
                colors::GLASS_SPECULAR.with_alpha(0.18 * dock_t),
            );
            // Tiny accent dot on the left of the tooltip label.
            let dot_cx = cl + 10.0;
            let dot_cy = (ct + cb) * 0.5;
            comp.fill_squircle(
                (dot_cx - 2.5, dot_cy - 2.5, dot_cx + 2.5, dot_cy + 2.5),
                2.5,
                accent.fade(dock_t),
            );
            comp.text(
                label,
                TextStyle::Caption,
                rect(cl + 16.0, ct, cl + cap_w - 8.0, cb),
                colors::TEXT_PRIMARY.fade(dock_t),
                Align::Leading,
            );
        }

        if dock_t > 0.35 {
            hits.indicator = HitRect::new(dl - 8.0, dt - 6.0, dr + 8.0, db + 6.0);
            return;
        }
    }

    hits.indicator = HitRect::new(
        pill_cx - rest_total * 0.5 - 10.0,
        cy - 12.0,
        pill_cx + rest_total * 0.5 + 10.0,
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
            draw_music_page(comp, pill, vm, album_art, content_top, content_bottom, hits);
        } else if active_id == "shortcuts" {
            hits.shortcuts = pages::shortcuts::draw(
                comp,
                pill,
                &vm.settings.shortcuts.tiles,
                vm.shortcut_states,
                &pages::common::Ui::from_vm(vm),
                alpha,
                content_top,
                content_bottom,
            );
        } else if active_id == "shelf" {
            draw_shelf_page(comp, pill, vm, alpha, content_top, content_bottom, hits);
        } else if let (true, Some(v)) = (active_id == "notes", vm.notes_view.as_ref()) {
            pages::notes::draw(comp, pill, v, vm, alpha, content_top, content_bottom, hits);
        } else if active_id == "pomodoro" {
            pages::pomodoro::draw(comp, pill, vm, alpha, content_top, content_bottom, hits);
        } else if active_id == "todo" {
            pages::todo::draw(comp, pill, vm, alpha, content_top, content_bottom, hits);
        } else if active_id == "water" {
            pages::water::draw(comp, pill, vm, alpha, content_top, content_bottom, hits);
        } else if let (true, Some(v)) = (active_id == "today", views.0.as_ref()) {
            hits.today = crate::render::pages::today::draw(
                comp, pill, v, &pages::common::Ui::from_vm(vm), vm.list_scroll, alpha, content_top, content_bottom,
            );
            hits.scroll_area = hits.today.scroll_area;
        } else if let (true, Some(v)) = (active_id == "widgets", views.1.as_ref()) {
            hits.widgets = crate::render::pages::widgets::draw(
                comp, pill, v, &pages::common::Ui::from_vm(vm), alpha, content_top, content_bottom,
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

/// Compute vertically centered y-positions for the 3-row Music layout inside
/// `[content_top..content_bottom]`.
/// Returns `(art_size, art_y, title_top, seek_cy, ctrl_cy)`.
pub(crate) fn music_vertical_layout(
    content_top: f32,
    content_bottom: f32,
    split: bool,
) -> (f32, f32, f32, f32, f32) {
    let avail_h = (content_bottom - content_top).max(80.0);
    let base_art: f32 = if split { 48.0 } else { 52.0 };
    let row2_h: f32 = 18.0;
    let row3_h: f32 = 26.0;
    let desired_gaps: f32 = if split { 12.0 } else { 16.0 };
    let art_size = base_art.min((avail_h - row2_h - row3_h - 8.0).max(36.0));
    let slack = (avail_h - art_size - row2_h - row3_h).max(4.0);
    let total_gap = desired_gaps.min(slack);
    let gap12 = total_gap * 0.55;
    let gap23 = total_gap * 0.45;
    let block_h = art_size + gap12 + row2_h + gap23 + row3_h;
    let block_top = content_top + ((avail_h - block_h) * 0.5).max(0.0);

    let art_y = block_top;
    let title_top = art_y + ((art_size - 38.0) * 0.5).max(0.0);
    let seek_cy = art_y + art_size + gap12 + row2_h * 0.5;
    let ctrl_cy = seek_cy + row2_h * 0.5 + gap23 + row3_h * 0.5;
    (art_size, art_y, title_top, seek_cy, ctrl_cy)
}

/// Vertical rects for the 2-line romaji secondary lyric layout inside
/// `[content_top..lyric_bottom]`: current line (`Title`, wrapped to `cur_lines` = 1 or 2
/// lines) above the upcoming line (`Body`), each with a `Caption` secondary row directly
/// beneath when present. Returns `(cur_primary, cur_secondary, next_primary, next_secondary)`.
pub(crate) fn music_secondary_lyric_layout(
    content_top: f32,
    lyric_bottom: f32,
    cur_lines: u8,
    cur_has_secondary: bool,
    has_next: bool,
    next_has_secondary: bool,
) -> [(f32, f32); 4] {
    const TITLE_LINE_H: f32 = 20.0;
    const BODY_LINE_H: f32 = 18.0;
    const CAPTION_H: f32 = 14.0;
    const CAPTION_GAP: f32 = 2.0;
    const BLOCK_GAP: f32 = 10.0;

    let cur_lines = cur_lines.min(2);
    let cur_h = cur_lines as f32 * TITLE_LINE_H;
    let next_h = if has_next { BODY_LINE_H } else { 0.0 };
    let cur_sec_h = if cur_lines > 0 && cur_has_secondary {
        CAPTION_GAP + CAPTION_H
    } else {
        0.0
    };
    let next_sec_h = if has_next && next_has_secondary {
        CAPTION_GAP + CAPTION_H
    } else {
        0.0
    };
    let gap = if cur_h > 0.0 && has_next { BLOCK_GAP } else { 0.0 };
    let total = cur_h + cur_sec_h + gap + next_h + next_sec_h;
    let avail = (lyric_bottom - content_top).max(0.0);
    let mut y = content_top + ((avail - total) * 0.5).max(0.0);

    let cur_primary = (y, y + cur_h);
    y = cur_primary.1;
    let cur_secondary = if cur_sec_h > 0.0 {
        let r = (y + CAPTION_GAP, y + CAPTION_GAP + CAPTION_H);
        y = r.1;
        r
    } else {
        (y, y)
    };
    y += gap;
    let next_primary = (y, y + next_h);
    y = next_primary.1;
    let next_secondary = if next_sec_h > 0.0 {
        (y + CAPTION_GAP, y + CAPTION_GAP + CAPTION_H)
    } else {
        (y, y)
    };
    [cur_primary, cur_secondary, next_primary, next_secondary]
}

/// Page 1: Music (D6 Nusa-style).
/// - Normal: top-left rounded square album art beside the status bar, bold title + muted artist,
///   inline `elapsed [thick white bar] -remaining` seek row, borderless white transport glyphs
///   (lyrics quote toggle left, prev / play-pause / next center, mute right).
/// - Lyrics toggle ON: 2-column split with faint vertical divider (player left, synced lyrics
///   right: 3-line wrapped normally, or 2 lines with romaji secondaries when present) and warm
///   ambient album-art gradient glow behind the shell.
#[cfg(windows)]
unsafe fn draw_music_page(
    comp: &crate::render::compositor::NativeCompositor,
    pill: &PillRect,
    vm: &ExpandedViewModel<'_>,
    album_art: Option<&windows::Win32::Graphics::Direct2D::ID2D1Bitmap>,
    content_top: f32,
    content_bottom: f32,
    hits: &mut ExpandedHitTargets,
) {
    use crate::render::compositor::{rect, Align, LayerFx};
    use crate::render::icons::{self, Icon};
    use crate::render::pages::common::{
        empty_state, icon_tile, marquee_offset, put_text, put_text_tnum, Ui,
    };
    use crate::render::tokens::{colors, expanded_layout as el, header_layout as hl, icon_size, music_layout, TextStyle};
    use windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE;

    let alpha = 1.0f32;
    let left = pill.left + hl::SIDE_PAD;
    let right = pill.right() - hl::SIDE_PAD;
    let has = vm.media.has_session && !vm.media.title.is_empty();
    if !has {
        empty_state(
            comp,
            HitRect::new(left, content_top, right, content_bottom),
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
    let split = vm.music_lyrics_open;
    let split_x = pill.left + pill.width * 0.50;
    let col_r = if split { split_x - 14.0 } else { right };

    let (art_size, art_y, title_top, seek_cy, ctrl_cy) =
        music_vertical_layout(content_top, content_bottom, split);

    // ---- Row 1: rounded square album art + title / artist (vertically centered in content area)
    let art = HitRect::new(left, art_y, left + art_size, art_y + art_size);
    match album_art {
        Some(bmp) => fill_bitmap_squircle(comp, bmp, art, 10.0),
        None => icon_tile(comp, art, 10.0, Icon::MusicNote, icon_size::LEADING, vm.accent, alpha),
    }

    let text_l = art.right + 12.0;
    let title_r = HitRect::new(text_l, title_top, col_r, title_top + 19.0);
    let title = vm.media.title.as_str();
    let tw = comp.measure_text(title, TextStyle::Title, false);
    if tw > col_r - text_l + 0.5 && !reduced {
        hits.keep_animating = true;
        let off = marquee_offset(vm.marquee_secs, tw, col_r - text_l);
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
    let sub = if vm.media.artist.is_empty() {
        vm.media.album.as_str()
    } else if !split && !vm.media.album.is_empty() {
        vm.media.artist.as_str()
    } else {
        vm.media.artist.as_str()
    };
    let sub_owned;
    let sub_line = if !split && !vm.media.artist.is_empty() && !vm.media.album.is_empty() {
        sub_owned = format!("{} - {}", vm.media.artist, vm.media.album);
        sub_owned.as_str()
    } else {
        sub
    };
    put_text(
        comp,
        sub_line,
        TextStyle::Body,
        HitRect::new(text_l, title_top + 20.0, col_r, title_top + 38.0),
        colors::TEXT_SECONDARY,
        Align::Leading,
        alpha,
    );
    if vm.media.playing && !reduced {
        hits.keep_animating = true;
    }

    // ---- Row 2: single-line inline seek row (`03:53 [thick white bar] -00:09`)
    let has_dur = vm.media.duration_ms > 0;
    let elapsed_w = if has_dur { 42.0 } else { 0.0 };
    let rem_w = if has_dur { 48.0 } else { 0.0 };
    if has_dur {
        put_text_tnum(
            comp,
            &fmt_time(vm.position_ms),
            TextStyle::Compact,
            HitRect::new(left, seek_cy - 10.0, left + elapsed_w, seek_cy + 10.0),
            colors::TEXT_PRIMARY,
            Align::Leading,
            alpha,
        );
        put_text_tnum(
            comp,
            &format!("-{}", fmt_time(vm.media.duration_ms.saturating_sub(vm.position_ms))),
            TextStyle::Compact,
            HitRect::new(col_r - rem_w, seek_cy - 10.0, col_r, seek_cy + 10.0),
            colors::TEXT_PRIMARY,
            Align::Trailing,
            alpha,
        );
    }
    let bar_l = if has_dur { left + elapsed_w + 8.0 } else { left };
    let bar_r = if has_dur { col_r - rem_w - 8.0 } else { col_r };
    let bar_h = 5.0;
    let bar_t = seek_cy - bar_h * 0.5;
    let frac = if has_dur {
        (vm.position_ms as f32 / vm.media.duration_ms as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let theme = crate::render::tokens::NotchTheme::resolve(
        &vm.settings.appearance.theme_id,
        &vm.settings.appearance.accent_color,
    );
    comp.fill_squircle((bar_l, bar_t, bar_r, bar_t + bar_h), bar_h * 0.5, theme.track_bg.fade(alpha));
    if frac > 0.002 {
        let fw = ((bar_r - bar_l) * frac).max(bar_h);
        comp.fill_squircle((bar_l, bar_t, bar_l + fw, bar_t + bar_h), bar_h * 0.5, theme.track_fill.fade(alpha));
    }
    hits.seek_bar = HitRect::new(
        bar_l,
        bar_t - music_layout::SEEK_HIT_PAD,
        bar_r,
        bar_t + bar_h + music_layout::SEEK_HIT_PAD,
    );

    // ---- Row 3: borderless crisp white glyphs (lyrics left | << || >> center | mute right when not split)
    let hit_box = |cx: f32| HitRect::new(cx - 16.0, ctrl_cy - 14.0, cx + 16.0, ctrl_cy + 14.0);

    // Far left: lyrics quote-bubble toggle
    let lyr_cx = left + 16.0;
    let lyr_hit = hit_box(lyr_cx);
    hits.toggle_lyrics = lyr_hit;
    let lyr_h = ui.hover_t("music.lyr", lyr_hit);
    let lyr_p = ui.spring(
        "music.lyr.p",
        ui.press.is_some_and(|(x, y)| lyr_hit.contains(x, y)) as u8 as f32,
        crate::render::motion::MotionPreset::Press,
    );
    let lyr_s = 1.0 - (1.0 - el::PRESS_SCALE) * lyr_p;
    let reduced = comp.reduced_motion.get();
    comp.with_layer(LayerFx::new(1.0, lyr_s, (0.0, 0.0), 0.0, (lyr_cx, ctrl_cy)), |c| {
        if split {
            let pill_bg = if theme.id == crate::render::tokens::NotchThemeId::Custom {
                theme.accent
            } else {
                theme.text_primary
            };
            let pill_fg = if theme.id == crate::render::tokens::NotchThemeId::Custom {
                theme.on_accent
            } else {
                theme.solid_bg
            };
            c.fill_squircle(
                (lyr_cx - 13.0, ctrl_cy - 11.0, lyr_cx + 13.0, ctrl_cy + 11.0),
                7.0,
                pill_bg.fade(alpha),
            );
            icons::draw_animated(
                c,
                Icon::Lyrics,
                (lyr_cx, ctrl_cy),
                15.0,
                pill_fg,
                alpha,
                if lyr_h > 0.02 { crate::render::icon_anim::SymbolEffect::Bounce } else { crate::render::icon_anim::SymbolEffect::None },
                lyr_h * 0.14,
                reduced,
            );
        } else {
            let a = (0.72 + 0.28 * lyr_h) * alpha;
            icons::draw_animated(
                c,
                Icon::Lyrics,
                (lyr_cx, ctrl_cy),
                17.0,
                colors::TEXT_PRIMARY,
                a,
                if lyr_h > 0.02 { crate::render::icon_anim::SymbolEffect::Bounce } else { crate::render::icon_anim::SymbolEffect::None },
                lyr_h * 0.14,
                reduced,
            );
        }
    });

    // Center: solid-filled borderless prev / play-pause / next
    let mid = if split { (lyr_cx + 22.0 + col_r) * 0.5 } else { (left + col_r) * 0.5 };
    let step = if split { 36.0 } else { 42.0 };
    let prev_cx = mid - step;
    let play_cx = mid;
    let next_cx = mid + step;
    hits.prev_track = hit_box(prev_cx);
    hits.toggle_play = hit_box(play_cx);
    hits.next_track = hit_box(next_cx);

    let draw_glyph_btn = |key: &str, cx: f32, r: HitRect, f: &dyn Fn(&crate::render::compositor::NativeCompositor, f32)| {
        let h = ui.hover_t(key, r);
        let p = ui.spring(
            &format!("{key}.p"),
            ui.press.is_some_and(|(x, y)| r.contains(x, y)) as u8 as f32,
            crate::render::motion::MotionPreset::Press,
        );
        let s = 1.0 + 0.06 * h - (1.0 - el::PRESS_SCALE) * p;
        comp.with_layer(LayerFx::new(1.0, s, (0.0, 0.0), 0.0, (cx, ctrl_cy)), |c| {
            f(c, (0.88 + 0.12 * h) * alpha);
        });
    };
    draw_glyph_btn("music.prev", prev_cx, hits.prev_track, &|c, a| {
        icons::skip_glyph(c, (prev_cx, ctrl_cy), 18.0, false, colors::TEXT_PRIMARY, a);
    });
    draw_glyph_btn("music.play", play_cx, hits.toggle_play, &|c, a| {
        icons::play_pause_morph(c, (play_cx, ctrl_cy), 20.0, vm.play_morph, colors::TEXT_PRIMARY, a);
    });
    draw_glyph_btn("music.next", next_cx, hits.next_track, &|c, a| {
        icons::skip_glyph(c, (next_cx, ctrl_cy), 18.0, true, colors::TEXT_PRIMARY, a);
    });

    // Far right: mute/audio toggle (hidden in 2-col lyrics split so transport stays uncramped)
    if !split {
        let mute_cx = col_r - 16.0;
        let mute_hit = hit_box(mute_cx);
        hits.toggle_mute = mute_hit;
        draw_glyph_btn("music.mute", mute_cx, mute_hit, &|c, a| {
            let ic = if vm.music_muted { Icon::VolumeMute } else { Icon::Volume };
            let col = if vm.music_muted { colors::TEXT_TERTIARY } else { colors::TEXT_PRIMARY };
            let (eff, t) = if !vm.music_muted && vm.media.playing {
                (crate::render::icon_anim::SymbolEffect::VariableWave, vm.marquee_secs)
            } else {
                (crate::render::icon_anim::SymbolEffect::None, 0.0)
            };
            icons::draw_animated(c, ic, (mute_cx, ctrl_cy), 16.0, col, a, eff, t, reduced);
        });
    }

    // ---- Right column (when 2-column lyrics split is open)
    if split {
        comp.fill_squircle(
            (split_x - 0.5, content_top + 4.0, split_x + 0.5, content_bottom - 4.0),
            0.0,
            colors::SEPARATOR.fade(alpha),
        );
        let rl = split_x + 12.0;
        let rr = right;
        let lyric_bottom = content_bottom - 4.0;
        let romaji_alpha = alpha
            * (vm.settings.music.romaji_opacity_pct as f32 / 100.0).clamp(0.0, 1.0);

        if vm.lyric_lines.iter().any(|l| l.is_some()) {
            let has_secondary = vm.lyric_lines[1..]
                .iter()
                .any(|l| l.as_ref().is_some_and(|l| l.secondary.is_some()));
            let cy = (content_top + lyric_bottom) * 0.5;
            let (lt, slide) = if reduced {
                (1.0, 0.0)
            } else {
                (vm.lyric_t.clamp(0.0, 1.0), 8.0)
            };
            let dy = slide * (1.0 - lt);
            let dim = alpha * (0.5 + 0.5 * lt);
            let dim_romaji = romaji_alpha * (0.5 + 0.5 * lt);
            if has_secondary {
                let cur = vm.lyric_lines[1];
                let next_line = vm.lyric_lines[2];
                let cur_lines = match cur {
                    Some(c) => {
                        if c.primary.contains('\n')
                            || comp.measure_text(c.primary, TextStyle::Title, false) > (rr - rl) + 0.5
                        {
                            2
                        } else {
                            1
                        }
                    }
                    None => 0,
                };
                let layout = music_secondary_lyric_layout(
                    content_top,
                    lyric_bottom,
                    cur_lines,
                    cur.is_some_and(|c| c.secondary.is_some()),
                    next_line.is_some(),
                    next_line.is_some_and(|n| n.secondary.is_some()),
                );
                if let Some(cur) = cur {
                    comp.text_wrapped(
                        cur.primary,
                        TextStyle::Title,
                        rect(rl, layout[0].0 + dy, rr, layout[0].1 + dy),
                        colors::TEXT_PRIMARY.fade(alpha * lt),
                        Align::Leading,
                    );
                    if let Some(sec) = cur.secondary {
                        put_text(
                            comp,
                            sec,
                            TextStyle::Caption,
                            HitRect::new(rl, layout[1].0 + dy, rr, layout[1].1 + dy),
                            colors::TEXT_PRIMARY,
                            Align::Leading,
                            romaji_alpha * lt,
                        );
                    }
                }
                if let Some(next_line) = next_line {
                    put_text(
                        comp,
                        next_line.primary,
                        TextStyle::Body,
                        HitRect::new(rl, layout[2].0 + dy * 0.5, rr, layout[2].1 + dy * 0.5),
                        colors::TEXT_SECONDARY,
                        Align::Leading,
                        dim,
                    );
                    if let Some(sec) = next_line.secondary {
                        put_text(
                            comp,
                            sec,
                            TextStyle::Caption,
                            HitRect::new(rl, layout[3].0 + dy * 0.5, rr, layout[3].1 + dy * 0.5),
                            colors::TEXT_SECONDARY,
                            Align::Leading,
                            dim_romaji,
                        );
                    }
                }
            } else {
                if let Some(prev_line) = vm.lyric_lines[0] {
                    put_text(
                        comp,
                        prev_line.primary,
                        TextStyle::Body,
                        HitRect::new(rl, cy - 42.0 + dy * 0.5, rr, cy - 24.0 + dy * 0.5),
                        colors::TEXT_TERTIARY,
                        Align::Leading,
                        dim,
                    );
                }
                if let Some(cur) = vm.lyric_lines[1] {
                    comp.text_wrapped(
                        cur.primary,
                        TextStyle::Title,
                        rect(rl, cy - 20.0 + dy, rr, cy + 20.0 + dy),
                        colors::TEXT_PRIMARY.fade(alpha * lt),
                        Align::Leading,
                    );
                }
                if let Some(next_line) = vm.lyric_lines[2] {
                    put_text(
                        comp,
                        next_line.primary,
                        TextStyle::Body,
                        HitRect::new(rl, cy + 22.0 + dy * 0.5, rr, cy + 40.0 + dy * 0.5),
                        colors::TEXT_SECONDARY,
                        Align::Leading,
                        dim,
                    );
                }
            }
        } else if !vm.plain_lyrics.is_empty() {
            let mut y = content_top + 2.0;
            for line in &vm.plain_lyrics {
                if y + 16.0 > lyric_bottom {
                    break;
                }
                put_text(
                    comp,
                    line.primary,
                    TextStyle::Body,
                    HitRect::new(rl, y, rr, y + 16.0),
                    colors::TEXT_PRIMARY,
                    Align::Leading,
                    alpha,
                );
                if let Some(sec) = line.secondary {
                    if y + 29.0 <= lyric_bottom {
                        put_text(
                            comp,
                            sec,
                            TextStyle::Caption,
                            HitRect::new(rl, y + 16.0, rr, y + 29.0),
                            colors::TEXT_PRIMARY,
                            Align::Leading,
                            romaji_alpha,
                        );
                    }
                }
                y += if line.secondary.is_some() { 30.0 } else { 20.0 };
            }
        } else {
            empty_state(
                comp,
                HitRect::new(rl, content_top, rr, lyric_bottom),
                Icon::Lyrics,
                "No synced lyrics",
                "Lyrics appear here when available",
                colors::TEXT_TERTIARY,
                alpha,
            );
        }
    }

    // ---- E1 inline Audio Output device switcher overlay
    if vm.audio_picker_open && vm.settings.music.audio_switcher {
        let ov = HitRect::new(left + 6.0, content_top + 2.0, right - 6.0, content_bottom - 4.0);
        hits.audio_picker_bounds = ov;
        comp.fill_squircle((ov.left, ov.top, ov.right, ov.bottom), 12.0, theme.overlay_bg.fade(alpha));
        comp.stroke_squircle((ov.left, ov.top, ov.right, ov.bottom), 12.0, 1.0, theme.neutral_rim.fade(alpha));
        // Subtle 1 px top specular hairline on inner card (no glass-on-glass).
        comp.fill_squircle(
            (ov.left + 12.0, ov.top + 0.5, ov.right - 12.0, ov.top + 1.5),
            0.5,
            theme.specular.with_alpha(0.14 * alpha),
        );

        let hdr_y = ov.top + 6.0;
        let vol_eff = if vm.music_muted {
            icons::SymbolEffect::None
        } else {
            icons::SymbolEffect::VariableWave
        };
        icons::draw_animated(
            comp,
            if vm.music_muted { Icon::VolumeMute } else { Icon::Volume },
            (ov.left + 16.0, hdr_y + 9.0),
            12.0,
            colors::TEXT_SECONDARY,
            alpha,
            vol_eff,
            vm.time_secs,
            comp.reduced_motion.get(),
        );
        put_text(
            comp,
            "Audio Output",
            TextStyle::Compact,
            HitRect::new(ov.left + 28.0, hdr_y, ov.right - 74.0, hdr_y + 18.0),
            colors::TEXT_PRIMARY,
            Align::Leading,
            alpha,
        );
        let mute_chip = HitRect::new(ov.right - 66.0, hdr_y, ov.right - 8.0, hdr_y + 18.0);
        hits.audio_mute_chip = mute_chip;
        let m_hot = vm.hover_logical.is_some_and(|(hx, hy)| mute_chip.contains(hx, hy));
        let m_fill = if vm.music_muted {
            colors::RED.fade(0.24)
        } else if m_hot {
            colors::FILL_HOVER
        } else {
            colors::FILL
        };
        comp.fill_squircle((mute_chip.left, mute_chip.top, mute_chip.right, mute_chip.bottom), 9.0, m_fill.fade(alpha));
        put_text(
            comp,
            if vm.music_muted { "Unmute" } else { "Mute" },
            TextStyle::Caption,
            mute_chip,
            if vm.music_muted { colors::RED } else { colors::TEXT_PRIMARY },
            Align::Center,
            alpha,
        );

        let rows_top = hdr_y + 22.0;
        let row_h = 22.0;
        if vm.audio_devices.is_empty() {
            put_text(
                comp,
                "No audio output devices found",
                TextStyle::Caption,
                HitRect::new(ov.left + 10.0, rows_top + 14.0, ov.right - 10.0, rows_top + 32.0),
                colors::TEXT_TERTIARY,
                Align::Center,
                alpha,
            );
        } else {
            let max_rows = (((ov.bottom - 6.0 - rows_top) / row_h).floor() as usize).clamp(1, 3);
            for (i, dev) in vm.audio_devices.iter().take(max_rows).enumerate() {
                let ry = rows_top + i as f32 * row_h;
                let r = HitRect::new(ov.left + 8.0, ry, ov.right - 8.0, ry + row_h - 2.0);
                hits.audio_devices.push((dev.id.clone(), r));
                let hot = vm.hover_logical.is_some_and(|(hx, hy)| r.contains(hx, hy));
                if hot || dev.is_default {
                    let bg = if hot { colors::FILL_HOVER } else { colors::FILL };
                    comp.fill_squircle((r.left, r.top, r.right, r.bottom), 7.0, bg.fade(alpha));
                }
                let cy = (r.top + r.bottom) * 0.5;
                let dot_col = if dev.is_default { colors::GREEN } else { colors::TEXT_TERTIARY };
                comp.fill_squircle((r.left + 8.0, cy - 3.0, r.left + 14.0, cy + 3.0), 3.0, dot_col.fade(alpha));
                put_text(
                    comp,
                    &dev.name,
                    TextStyle::Caption,
                    HitRect::new(r.left + 20.0, r.top, r.right - 8.0, r.bottom),
                    if dev.is_default { colors::TEXT_PRIMARY } else { colors::TEXT_SECONDARY },
                    Align::Leading,
                    alpha,
                );
            }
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
        empty_state, icon_button, mix, put_text, row_hover, scroll_window, segmented, separator, Ui,
    };
    use crate::render::motion::MotionPreset;
    use crate::render::tokens::{colors, expanded_layout as el, TextStyle};
    use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
    use windows::Win32::Graphics::Direct2D::D2D1_INTERPOLATION_MODE_LINEAR;

    let ui = Ui::from_vm(vm);
    let left = pill.left + crate::render::tokens::header_layout::SIDE_PAD;
    let right = pill.right() - crate::render::tokens::header_layout::SIDE_PAD;
    let tab_y = content_top + 2.0;
    let on_clip = vm.clipboard_enabled && vm.shelf_tab == 1;

    // Header: segmented toggle when clipboard history is enabled (title already lives in top bar).
    let show_toolbar = vm.clipboard_enabled || !vm.shelf_items.is_empty();
    if vm.clipboard_enabled {
        let seg = HitRect::new(left, tab_y, left + 2.0 * el::SEG_W, tab_y + el::SEG_H);
        let cells = segmented(comp, &ui, "shelf.seg", seg, &["Shelf", "Clipboard"], on_clip as usize, alpha);
        hits.tab_shelf = cells[0];
        hits.tab_clipboard = cells[1];
    }
    if show_toolbar {
        hits.clear_btn = HitRect::new(right - el::SMALL_BTN, tab_y, right, tab_y + el::SMALL_BTN);
        icon_button(comp, &ui, "shelf.clear", hits.clear_btn, Icon::Delete, el::LIST_ICON, alpha);
        let has_file = !on_clip && vm.shelf_items.iter().any(|it| it.kind == "file" && !it.path.is_empty());
        let mut count_right = right - el::SMALL_BTN - 8.0;
        if has_file {
            let qr_w = 66.0;
            let qr_r = HitRect::new(count_right - qr_w, tab_y + 1.0, count_right, tab_y + el::SEG_H - 1.0);
            hits.shelf_qr_btn = qr_r;
            let qh = ui.hover_t("shelf.qr_chip", qr_r);
            let qbg = mix(colors::BLUE.with_alpha(0.26), colors::BLUE.with_alpha(0.46), qh).fade(alpha);
            comp.fill_squircle((qr_r.left, qr_r.top, qr_r.right, qr_r.bottom), 9.0, qbg);
            comp.stroke_squircle(
                (qr_r.left, qr_r.top, qr_r.right, qr_r.bottom),
                9.0,
                1.0,
                colors::BLUE.with_alpha((0.45 + 0.30 * qh) * alpha),
            );
            put_text(
                comp,
                "QR Share",
                TextStyle::Caption,
                qr_r,
                colors::TEXT_PRIMARY,
                Align::Center,
                alpha,
            );
            count_right = qr_r.left - 8.0;
        }
        let count = if on_clip { vm.clip_items.len() } else { vm.shelf_items.len() };
        if count > 0 {
            let label = if count == 1 { "1 item".to_string() } else { format!("{count} items") };
            crate::render::pages::common::put_text_tnum(
                comp,
                &label,
                TextStyle::Caption,
                HitRect::new(count_right - 72.0, tab_y, count_right, tab_y + el::SEG_H),
                colors::TEXT_TERTIARY,
                Align::Trailing,
                alpha,
            );
        }
    }

    let body_top = if show_toolbar { tab_y + el::SEG_H + 8.0 } else { content_top + 4.0 };
    let body = HitRect::new(left, body_top, right, content_bottom);
    let hot = |r: HitRect| ui.hover.is_some_and(|(x, y)| r.contains(x, y));

    if !on_clip {
        if vm.shelf_items.is_empty() {
            let d = ui.spring("shelf.drop", vm.drop_active as u8 as f32, MotionPreset::Content);
            let tile = HitRect::new(body.left, body.top, body.right, body.bottom - 8.0);
            if d > 0.01 {
                comp.fill_squircle(
                    (tile.left, tile.top, tile.right, tile.bottom),
                    14.0,
                    colors::BLUE.with_alpha(0.14 * d).fade(alpha),
                );
            }
            comp.stroke_squircle_dashed(
                (tile.left, tile.top, tile.right, tile.bottom),
                14.0,
                1.0,
                mix(colors::TEXT_PRIMARY.with_alpha(0.25), colors::BLUE, d).fade(alpha),
            );
            let cx = (tile.left + tile.right) * 0.5;
            let cy = (tile.top + tile.bottom) * 0.5;
            let ic_col = mix(colors::TEXT_SECONDARY, colors::BLUE, d);
            icons::draw(comp, Icon::Folder, (cx, cy - 16.0), 20.0, ic_col, alpha);
            put_text(
                comp,
                "Drop files here",
                TextStyle::Title,
                HitRect::new(tile.left + 12.0, cy - 2.0, tile.right - 12.0, cy + 14.0),
                colors::TEXT_PRIMARY,
                Align::Center,
                alpha,
            );
            put_text(
                comp,
                "Drag out anytime \u{00B7} click to open or copy",
                TextStyle::Caption,
                HitRect::new(tile.left + 12.0, cy + 14.0, tile.right - 12.0, cy + 26.0),
                colors::TEXT_TERTIARY,
                Align::Center,
                alpha,
            );
        } else {
            let n = vm.shelf_items.len();
            let shown = visible_cards(right - left, el::TILE_W, el::TILE_GAP).min(n);
            let (start, max) = scroll_window(vm.list_scroll, n, shown);
            hits.scroll_area = Some((HitRect::new(left, body_top, right, body_top + el::TILE_H), max));
            for (i, item) in vm.shelf_items.iter().enumerate().skip(start).take(shown) {
                let slot = i - start;
                let r = card_rect(slot, left, body_top, el::TILE_W, el::TILE_H, el::TILE_GAP);
                hits.shelf_cards.push((i, r));
                let h = ui.hover_t(&format!("shelf.tile{slot}"), r);
                comp.fill_squircle(
                    (r.left, r.top, r.right, r.bottom),
                    el::TILE_RADIUS,
                    mix(colors::FILL, colors::FILL_HOVER, h).fade(alpha),
                );
                // Subtle 1 px top specular hairline on inner dark card.
                comp.fill_squircle(
                    (r.left + el::TILE_RADIUS, r.top + 0.5, r.right - el::TILE_RADIUS, r.top + 1.5),
                    0.5,
                    colors::GLASS_SPECULAR.with_alpha((0.10 + 0.08 * h) * alpha),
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
                    icon_button(comp, &ui, &format!("shelf.rm{slot}"), x, Icon::Close, 10.0, alpha);
                    if item.kind == "file" && !item.path.is_empty() {
                        let sb = HitRect::new(r.left + 8.0, r.bottom - 22.0, r.right - 8.0, r.bottom - 5.0);
                        hits.shelf_share.push((i, sb));
                        let sh = ui.hover_t(&format!("shelf.sh{slot}"), sb);
                        let bg = mix(colors::BLUE.with_alpha(0.78), colors::BLUE, sh).fade(alpha);
                        comp.fill_squircle((sb.left, sb.top, sb.right, sb.bottom), 8.5, bg);
                        put_text(comp, "Share", TextStyle::Caption, sb, colors::TEXT_PRIMARY, Align::Center, alpha);
                    }
                }
            }
            let after = n - start - shown;
            if after > 0 {
                put_text(
                    comp,
                    &format!("+{after} more"),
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
        let n = vm.clip_items.len();
        let shown = rows.min(n);
        let (start, max) = scroll_window(vm.list_scroll, n, shown);
        hits.scroll_area = Some((HitRect::new(left, body_top, right, body_top + shown as f32 * el::ROW_H), max));
        for (i, item) in vm.clip_items.iter().enumerate().skip(start).take(shown) {
            let slot = i - start;
            let top = body_top + slot as f32 * el::ROW_H;
            let r = HitRect::new(left, top, right, top + el::ROW_H);
            hits.clip_rows.push((i, r));
            let h = row_hover(comp, &ui, &format!("clip.row{slot}"), r, alpha);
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
            icons::draw_animated(
                comp,
                Icon::Pin,
                ((pin.left + pin.right) * 0.5, cy),
                el::LIST_ICON,
                pin_col,
                alpha * pin_a,
                if h > 0.02 { crate::render::icon_anim::SymbolEffect::Bounce } else { crate::render::icon_anim::SymbolEffect::None },
                h * 0.14,
                comp.reduced_motion.get(),
            );
            if slot + 1 < shown {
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

/// Quick Mirror live webcam overlay inside the expanded Island.
#[cfg(windows)]
fn draw_mirror_overlay(
    comp: &crate::render::compositor::NativeCompositor,
    pill: &PillRect,
    vm: &ExpandedViewModel<'_>,
    mirror: &MirrorOverlayView<'_>,
    hits: &mut ExpandedHitTargets,
) {
    use crate::platform::webcam::MirrorStatus;
    use crate::render::compositor::Align;
    use crate::render::icons::{self, Icon};
    use crate::render::pages::common::{mix, put_text, Ui};
    use crate::render::tokens::{colors, TextStyle};

    let ui = Ui::from_vm(vm);
    let pad = 16.0;
    let left = pill.left + pad;
    let right = pill.right() - pad;
    let top = pill.top + 12.0;

    // Header row: title + live dot + Close button.
    put_text(
        comp,
        "Quick Mirror",
        TextStyle::Title,
        HitRect::new(left, top, left + 120.0, top + 22.0),
        colors::TEXT_PRIMARY,
        Align::Leading,
        1.0,
    );
    if matches!(mirror.status, MirrorStatus::Active) {
        let dot_x = left + 104.0;
        let dot_y = top + 11.0;
        comp.fill_squircle((dot_x - 3.5, dot_y - 3.5, dot_x + 3.5, dot_y + 3.5), 3.5, colors::GREEN);
        put_text(
            comp,
            "Live",
            TextStyle::Caption,
            HitRect::new(dot_x + 8.0, top + 2.0, dot_x + 56.0, top + 20.0),
            colors::GREEN,
            Align::Leading,
            1.0,
        );
    }
    let close_r = HitRect::new(right - 64.0, top, right, top + 24.0);
    hits.overlay_close = close_r;
    let ch = ui.hover_t("mirror.close", close_r);
    comp.fill_squircle(
        (close_r.left, close_r.top, close_r.right, close_r.bottom),
        12.0,
        mix(colors::FILL, colors::FILL_HOVER, ch),
    );
    put_text(comp, "Close", TextStyle::Caption, close_r, colors::TEXT_PRIMARY, Align::Center, 1.0);

    // Camera viewport area.
    let body = HitRect::new(left, top + 30.0, right, pill.bottom() - 14.0);
    let bw = (body.right - body.left).max(1.0);
    let bh = (body.bottom - body.top).max(1.0);

    if let Some(bmp) = mirror.frame_bmp {
        let (fw, fh) = mirror.frame_size.unwrap_or((16, 9));
        let aspect = (fw as f32 / fh.max(1) as f32).clamp(0.5, 2.5);
        let (dw, dh) = if bw / bh > aspect {
            (bh * aspect, bh)
        } else {
            (bw, bw / aspect)
        };
        let x0 = body.left + (bw - dw) * 0.5;
        let y0 = body.top + (bh - dh) * 0.5;
        comp.draw_bitmap_rounded(bmp, (x0, y0, x0 + dw, y0 + dh), 12.0, 1.0);
        comp.stroke_squircle(
            (x0, y0, x0 + dw, y0 + dh),
            12.0,
            1.0,
            colors::GLASS_SPECULAR.with_alpha(0.22),
        );
        hits.keep_animating = true;
    } else {
        comp.fill_squircle((body.left, body.top, body.right, body.bottom), 12.0, colors::FILL);
        let cx = (body.left + body.right) * 0.5;
        let cy = (body.top + body.bottom) * 0.5;
        icons::draw(comp, Icon::Camera, (cx, cy - 14.0), 26.0, colors::TEXT_SECONDARY, 1.0);
        let msg = match mirror.status {
            MirrorStatus::Starting => "Starting camera\u{2026}",
            MirrorStatus::Active => "Waiting for camera frame\u{2026}",
            MirrorStatus::Unavailable(s) => s.as_str(),
            MirrorStatus::Stopped => "Camera stopped",
        };
        put_text(
            comp,
            msg,
            TextStyle::Caption,
            HitRect::new(body.left + 14.0, cy + 8.0, body.right - 14.0, cy + 28.0),
            colors::TEXT_SECONDARY,
            Align::Center,
            1.0,
        );
    }
}

/// AirDrop-style Local QR File Share overlay inside the expanded Island.
#[cfg(windows)]
fn draw_qr_share_overlay(
    comp: &crate::render::compositor::NativeCompositor,
    pill: &PillRect,
    vm: &ExpandedViewModel<'_>,
    session: &crate::services::qr_share::ShareSession,
    hits: &mut ExpandedHitTargets,
) {
    use crate::render::compositor::Align;
    use crate::render::pages::common::{mix, put_text, Ui};
    use crate::render::tokens::{colors, Rgba, TextStyle};
    use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};

    let ui = Ui::from_vm(vm);
    let pad = 16.0;
    let card_sz = (pill.height - pad * 2.0).clamp(112.0, 152.0);
    let qx = pill.left + pad;
    let qy = pill.top + (pill.height - card_sz) * 0.5;

    // White rounded quiet-zone card on the left.
    comp.fill_squircle(
        (qx, qy, qx + card_sz, qy + card_sz),
        12.0,
        Rgba::hex(0xFFFFFF, 1.0),
    );
    let n = session.qr.size.max(1);
    let quiet = 10.0;
    let grid_sz = (card_sz - quiet * 2.0).max(21.0);
    let cell = grid_sz / n as f32;
    let ox = qx + quiet;
    let oy = qy + quiet;
    unsafe {
        let black = D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };
        let brush = comp.solid_brush(black);
        for row in 0..n {
            for col in 0..n {
                if session.qr.get(row, col) {
                    let x0 = ox + col as f32 * cell;
                    let y0 = oy + row as f32 * cell;
                    let rc = D2D_RECT_F {
                        left: x0,
                        top: y0,
                        right: x0 + cell + 0.15,
                        bottom: y0 + cell + 0.15,
                    };
                    comp.d2d_ctx.FillRectangle(&rc, brush);
                }
            }
        }
    }

    // Right column: title, instruction, LAN URL, and Stop button.
    let rx = qx + card_sz + 16.0;
    let rr = pill.right() - pad;
    let y0 = qy + 4.0;

    put_text(
        comp,
        "QR File Share",
        TextStyle::Caption,
        HitRect::new(rx, y0, rr, y0 + 16.0),
        colors::BLUE,
        Align::Leading,
        1.0,
    );
    let fname = truncate_chars(&session.filename, 28);
    put_text(
        comp,
        &fname,
        TextStyle::Title,
        HitRect::new(rx, y0 + 18.0, rr, y0 + 40.0),
        colors::TEXT_PRIMARY,
        Align::Leading,
        1.0,
    );
    put_text(
        comp,
        "Scan with phone on same Wi-Fi",
        TextStyle::Caption,
        HitRect::new(rx, y0 + 42.0, rr, y0 + 58.0),
        colors::TEXT_SECONDARY,
        Align::Leading,
        1.0,
    );
    let url_box = HitRect::new(rx, y0 + 64.0, rr, y0 + 86.0);
    comp.fill_squircle((url_box.left, url_box.top, url_box.right, url_box.bottom), 6.0, colors::FILL);
    let url_short = truncate_chars(&session.url, 36);
    put_text(
        comp,
        &url_short,
        TextStyle::Caption,
        HitRect::new(url_box.left + 8.0, url_box.top, url_box.right - 8.0, url_box.bottom),
        colors::TEXT_TERTIARY,
        Align::Leading,
        1.0,
    );

    let stop_r = HitRect::new(rx, qy + card_sz - 28.0, rx + 84.0, qy + card_sz - 2.0);
    hits.overlay_close = stop_r;
    let sh = ui.hover_t("qr.stop", stop_r);
    comp.fill_squircle(
        (stop_r.left, stop_r.top, stop_r.right, stop_r.bottom),
        13.0,
        mix(colors::RED.with_alpha(0.22), colors::RED.with_alpha(0.38), sh),
    );
    comp.stroke_squircle(
        (stop_r.left, stop_r.top, stop_r.right, stop_r.bottom),
        13.0,
        1.0,
        colors::RED.with_alpha(0.45),
    );
    put_text(comp, "Stop", TextStyle::Caption, stop_r, colors::RED, Align::Center, 1.0);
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
    fn page_icon_maps_all_ten_pages_distinctly() {
        use crate::render::icons::Icon;
        use crate::render::tokens::PAGE_IDS;

        let expected = [
            ("music", Icon::MusicNote),
            ("shortcuts", Icon::Sparkle),
            ("shelf", Icon::Folder),
            ("notes", Icon::Notes),
            ("pomodoro", Icon::Timer),
            ("todo", Icon::Check),
            ("water", Icon::WaterDrop),
            ("today", Icon::Bell),
            ("widgets", Icon::Grid),
            ("prayer", Icon::Moon),
        ];
        assert_eq!(PAGE_IDS.len(), expected.len());
        let mut seen = Vec::new();
        for (id, want) in expected {
            let got = page_icon(id);
            assert_eq!(got, want, "wrong icon for page {id}");
            assert!(!seen.contains(&got), "duplicate icon for page {id}");
            seen.push(got);
        }
        assert_eq!(page_icon("unknown"), Icon::Sparkle);
    }

    #[test]
    fn music_layout_centers_vertically_in_content_bounds() {
        for &(top, bottom, split) in &[
            (36.0, 162.0, false),
            (36.0, 162.0, true),
            (36.0, 210.0, false),
            (36.0, 132.0, false),
        ] {
            let (art_size, art_y, title_top, seek_cy, ctrl_cy) =
                music_vertical_layout(top, bottom, split);
            let block_top = art_y;
            let block_bottom = ctrl_cy + 13.0;
            assert!(block_top >= top - 0.5, "art_y {block_top} above content_top {top}");
            assert!(block_bottom <= bottom + 0.5, "ctrl bottom {block_bottom} below content_bottom {bottom}");
            assert!(title_top >= art_y && title_top + 38.0 <= art_y + art_size + 2.5);
            assert!(seek_cy > art_y + art_size);
            assert!(ctrl_cy > seek_cy);
            let top_margin = block_top - top;
            let bottom_margin = bottom - block_bottom;
            assert!(
                (top_margin - bottom_margin).abs() < 0.5,
                "unbalanced margins: top={top_margin}, bottom={bottom_margin}"
            );
        }
    }

    #[test]
    fn secondary_lyric_layout_fits_content_bounds() {
        use crate::render::tokens::{page_height, FLOATING_TOP_OFFSET, MUSIC_LYRIC_EXTRA};
        let page_h = page_height("music") + MUSIC_LYRIC_EXTRA;
        let cases = [
            (36.0, page_h - 38.0),
            (FLOATING_TOP_OFFSET + 36.0, FLOATING_TOP_OFFSET + page_h - 38.0),
        ];
        for (content_top, lyric_bottom) in cases {
            for cur_lines in 0u8..=2 {
                for cur_sec in [false, true] {
                    for has_next in [false, true] {
                        for next_sec in [false, true] {
                            let r = music_secondary_lyric_layout(
                                content_top,
                                lyric_bottom,
                                cur_lines,
                                cur_sec && cur_lines > 0,
                                has_next,
                                next_sec && has_next,
                            );
                            for (i, &(top, bottom)) in r.iter().enumerate() {
                                assert!(bottom >= top, "rect {i} inverted: {top}..{bottom}");
                                assert!(
                                    top >= content_top - 0.01,
                                    "rect {i} above content_top: {top} < {content_top}"
                                );
                                assert!(
                                    bottom <= lyric_bottom + 0.01,
                                    "rect {i} below lyric_bottom: {bottom} > {lyric_bottom}"
                                );
                            }
                            assert!(r[0].1 <= r[1].0 + 0.01);
                            assert!(r[1].1 <= r[2].0 + 0.01);
                            assert!(r[2].1 <= r[3].0 + 0.01);
                            let top_margin = r[0].0 - content_top;
                            let bottom_margin = lyric_bottom - r[3].1;
                            assert!((top_margin - bottom_margin).abs() < 0.01);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn secondary_lyric_layout_uses_normal_text_sizes() {
        use crate::render::tokens::{page_height, MUSIC_LYRIC_EXTRA};
        let top = 36.0;
        let bottom = page_height("music") + MUSIC_LYRIC_EXTRA - 38.0;
        let r = music_secondary_lyric_layout(top, bottom, 1, true, true, true);
        assert_eq!(r[0].1 - r[0].0, 20.0);
        assert_eq!(r[1].0 - r[0].1, 2.0);
        assert_eq!(r[1].1 - r[1].0, 14.0);
        assert_eq!(r[2].0 - r[1].1, 10.0);
        assert_eq!(r[2].1 - r[2].0, 18.0);
        assert_eq!(r[3].0 - r[2].1, 2.0);
        assert_eq!(r[3].1 - r[3].0, 14.0);
        assert_eq!(r[3].1 - r[0].0, 80.0);
        let r = music_secondary_lyric_layout(top, bottom, 2, true, true, true);
        assert_eq!(r[0].1 - r[0].0, 40.0);
        assert_eq!(r[3].1 - r[0].0, 100.0);
        assert!(r[0].0 - top >= 17.0);
        assert!(bottom - r[3].1 >= 17.0);
    }
}
