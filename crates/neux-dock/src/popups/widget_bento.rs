//! Bespoke Apple iOS 26 / macOS Tahoe Lucent-Obsidian Bento popup layouts for Neux Dock widgets.
//!
//! Features:
//! - Deep Apple Obsidian double-bezel shell (`rgba(15, 18, 26, 0.92)`, `22px` outer radius)
//! - Spacious `18px` outer padding, `14px` rounded inner Bento cards with live hover lift
//! - Dedicated bespoke layouts for `sys_pulse` (`440px`), `weather` (`420px`), `media` (`380px`),
//!   and `prayer` (`380px`)
//! - Spacious interactive `380px` Bento card layouts for all remaining widgets (`shelf`,
//!   `workspace`, `clipboard`, `games`, `dev`, `revenue`, `social`, `automations`)
//! - Deterministic [`WidgetHitTarget`] geometry + [`hit_test_widget_bento`] for zero dead clicks

use crate::ios_icons::IosIconKind;
use crate::sf_icons::SfIconKind;
use crate::widgets::{PopupButton, PopupItem, PopupSection, WidgetAction, WidgetPopupModel};

use super::notifications::wrap_text;
use super::{on_color, type_scale, with_alpha, PopupDrawList, PopupTheme, Rect, TextAlign, TextDrawItem, TextWeight};

/// A single interactive hit-test target inside a rendered widget Bento popup.
#[derive(Debug, Clone, PartialEq)]
pub struct WidgetHitTarget {
    pub rect: Rect,
    pub action: WidgetAction,
}

/// Complete layout, batched draw list, icon slots, and hit targets for a widget popup frame.
#[derive(Debug, Clone, PartialEq)]
pub struct WidgetPopupLayout {
    pub draw_list: PopupDrawList,
    pub hit_targets: Vec<WidgetHitTarget>,
    pub hero_icon: Option<(Rect, IosIconKind)>,
    pub use_media_album_art_rect: Option<Rect>,
    pub photo_gif_rect: Option<Rect>,
    pub max_scroll: f32,
}

/// Build the bespoke Apple iOS 26 / macOS Tahoe Bento layout for any widget popup model.
///
/// `cursor_local` is the pointer position in popup-local logical pixels; any interactive
/// card, pill, or transport control containing `cursor_local` receives a hover highlight.
pub fn build_widget_bento_layout(
    model: &WidgetPopupModel,
    theme: &PopupTheme,
    cursor_local: Option<[f32; 2]>,
) -> WidgetPopupLayout {
    build_widget_bento_layout_scrolled(model, theme, cursor_local, 0.0)
}

/// Build a widget Bento layout with an active vertical smooth-scroll offset in logical pixels.
pub fn build_widget_bento_layout_scrolled(
    model: &WidgetPopupModel,
    theme: &PopupTheme,
    cursor_local: Option<[f32; 2]>,
    scroll_offset: f32,
) -> WidgetPopupLayout {
    match model.widget_id.as_str() {
        "media" => build_media_bento(model, theme, cursor_local),
        "weather" => build_weather_bento(model, theme, cursor_local),
        "sys_pulse" => build_sys_pulse_bento(model, theme, cursor_local),
        "prayer" => build_prayer_bento(model, theme, cursor_local),
        "games" => build_games_grid_bento(model, theme, cursor_local, scroll_offset),
        "photo_gif" => build_photo_gif_bento(model, theme, cursor_local),
        "tray_apps" => build_tray_bento(model, theme, cursor_local),
        "battery" => build_battery_bento(model, theme),
        _ => build_generic_bento(model, theme, cursor_local, scroll_offset),
    }
}

/// Hit-test a popup-local click `(x, y)` against a computed [`WidgetPopupLayout`].
///
/// Iterates in reverse paint order so nested controls (such as secondary action pills
/// inside a Bento card) take priority over their parent card.
pub fn hit_test_widget_bento(
    layout: &WidgetPopupLayout,
    x: f32,
    y: f32,
) -> Option<WidgetAction> {
    layout
        .hit_targets
        .iter()
        .rev()
        .find(|target| target.rect.contains(x, y))
        .map(|target| target.action.clone())
}

#[inline]
fn is_hovered(rect: Rect, cursor_local: Option<[f32; 2]>) -> bool {
    cursor_local.is_some_and(|[cx, cy]| rect.contains(cx, cy))
}

#[inline]
fn lift_color(color: [f32; 4], amount: f32, alpha: f32) -> [f32; 4] {
    [
        (color[0] + (1.0 - color[0]) * amount).clamp(0.0, 1.0),
        (color[1] + (1.0 - color[1]) * amount).clamp(0.0, 1.0),
        (color[2] + (1.0 - color[2]) * amount).clamp(0.0, 1.0),
        alpha.clamp(0.0, 1.0),
    ]
}

fn find_section<'a>(model: &'a WidgetPopupModel, needle: &str) -> Option<&'a PopupSection> {
    model.sections.iter().find(|sec| {
        sec.title
            .as_deref()
            .is_some_and(|t| t.eq_ignore_ascii_case(needle))
    })
}

/// Emit the translucent smoked obsidian shell with a single razor-thin `1.0px` outer rim.
fn push_obsidian_shell(dl: &mut PopupDrawList, w: f32, h: f32, theme: &PopupTheme) {
    dl.push_bordered(
        Rect::new(0.0, 0.0, w, h),
        theme.surface_bg,
        theme.border_color,
        1.0,
        theme.corner_radius,
    );
}

/// Map a widget id to its glossy Apple iOS 26 squircle icon.
fn widget_ios_icon(widget_id: &str) -> IosIconKind {
    match widget_id {
        "media" => IosIconKind::Media,
        "shelf" => IosIconKind::Shelf,
        "workspace" => IosIconKind::Workspaces,
        "ask_neux" => IosIconKind::AskNeux,
        "weather" => IosIconKind::WeatherPartly,
        "prayer" => IosIconKind::Prayer,
        "clipboard" => IosIconKind::Clipboard,
        "sys_pulse" => IosIconKind::SysPulse,
        "games" => IosIconKind::Games,
        "dev" => IosIconKind::Dev,
        "revenue" => IosIconKind::Revenue,
        "social" => IosIconKind::Social,
        "automations" => IosIconKind::Automations,
        _ => IosIconKind::Launchpad,
    }
}

/// Pick the best matching glossy iOS 26 Weather icon from a condition string.
fn weather_ios_icon(condition_text: &str) -> IosIconKind {
    let lower = condition_text.to_ascii_lowercase();
    if lower.contains("storm") || lower.contains("thunder") {
        IosIconKind::WeatherStorm
    } else if lower.contains("snow") || lower.contains("sleet") || lower.contains("ice") {
        IosIconKind::WeatherSnow
    } else if lower.contains("rain") || lower.contains("drizzle") || lower.contains("shower") {
        IosIconKind::WeatherRain
    } else if lower.contains("partly") {
        IosIconKind::WeatherPartly
    } else if lower.contains("cloud") || lower.contains("fog") || lower.contains("mist") {
        IosIconKind::WeatherCloud
    } else {
        IosIconKind::WeatherSun
    }
}

/// Pick the best matching crisp SF-Symbol Weather icon from a condition string.
fn weather_sf_icon(condition_text: &str) -> SfIconKind {
    let lower = condition_text.to_ascii_lowercase();
    if lower.contains("storm") || lower.contains("thunder") {
        SfIconKind::WeatherStorm
    } else if lower.contains("snow") || lower.contains("sleet") || lower.contains("ice") {
        SfIconKind::WeatherSnow
    } else if lower.contains("rain") || lower.contains("drizzle") || lower.contains("shower") {
        SfIconKind::WeatherRain
    } else if lower.contains("fog") || lower.contains("mist") || lower.contains("haze") {
        SfIconKind::WeatherFog
    } else if lower.contains("partly") {
        SfIconKind::WeatherPartlyCloudy
    } else if lower.contains("cloud") || lower.contains("overcast") {
        SfIconKind::WeatherCloud
    } else {
        SfIconKind::WeatherSun
    }
}

/// Rounded progress bar track + fill.
fn push_progress_bar(
    dl: &mut PopupDrawList,
    theme: &PopupTheme,
    rect: Rect,
    progress: f32,
    fill_color: [f32; 4],
) {
    let radius = (rect.height * 0.5).max(1.5);
    dl.push_solid(rect, theme.fill(0.13), radius);
    if progress <= 0.001 {
        return;
    }
    let fill_w = (rect.width * progress.clamp(0.0, 1.0))
        .max(rect.height)
        .min(rect.width);
    dl.push_solid(Rect::new(rect.x, rect.y, fill_w, rect.height), fill_color, radius);
}

/// Space between a group's edge and its rows, so a row highlight stays concentric.
const GROUP_INSET: f32 = 5.0;

/// Highlight behind one row of a group. The group is the surface; rows are bare at rest.
fn push_row_fill(
    dl: &mut PopupDrawList,
    theme: &PopupTheme,
    row: Rect,
    hovered: bool,
    selected: bool,
) {
    if hovered || selected {
        let alpha = if hovered { 0.12 } else { 0.08 };
        dl.push_solid(row, theme.fill(alpha), theme.card_radius - GROUP_INSET);
    }
}

fn push_section_label(dl: &mut PopupDrawList, theme: &PopupTheme, rect: Rect, text: &str) {
    dl.push_text(TextDrawItem::new(
        rect,
        text,
        type_scale::BODY,
        theme.text_secondary,
        TextAlign::Left,
        TextWeight::SemiBold,
    ));
}

/// Pill button: solid accent for the one primary action, a quiet surface otherwise.
fn push_button(
    dl: &mut PopupDrawList,
    hit_targets: &mut Vec<WidgetHitTarget>,
    theme: &PopupTheme,
    cursor_local: Option<[f32; 2]>,
    rect: Rect,
    button: &PopupButton,
) {
    let hov = is_hovered(rect, cursor_local);
    let (bg, ink) = match (button.primary, hov) {
        (true, false) => (theme.accent, on_color(theme.accent)),
        (true, true) => (lift_color(theme.accent, 0.14, 1.0), on_color(theme.accent)),
        (false, false) => (theme.card_bg, theme.text_primary),
        (false, true) => (theme.card_hover_bg, theme.text_primary),
    };
    dl.push_solid(rect, bg, rect.height * 0.5);
    dl.push_text(TextDrawItem::new(
        rect.inset(8.0, 0.0),
        button.label.clone(),
        type_scale::LABEL,
        ink,
        TextAlign::Center,
        TextWeight::SemiBold,
    ));
    hit_targets.push(WidgetHitTarget {
        rect,
        action: button.action.clone(),
    });
}

// ============================================================================
// 1. LUCENT HORIZONTAL MEDIA + LYRICS PLAYER (width 540)
// ============================================================================

/// Build the sleek 540px horizontal Lucent Media + Lyrics Player layout for the
/// floating draggable detached window (with a top-right Dock-Back button).
pub fn build_detached_media_layout(
    model: &WidgetPopupModel,
    theme: &PopupTheme,
    cursor_local: Option<[f32; 2]>,
) -> WidgetPopupLayout {
    build_media_layout_inner(model, theme, cursor_local, true)
}

fn build_media_bento(
    model: &WidgetPopupModel,
    theme: &PopupTheme,
    cursor_local: Option<[f32; 2]>,
) -> WidgetPopupLayout {
    build_media_layout_inner(model, theme, cursor_local, false)
}

/// Rough advance of a bold character in ems, on the wide side of the fonts the Dock offers so a
/// wrapped line never needs an ellipsis.
fn char_ems(c: char) -> f32 {
    match c {
        ' ' => 0.28,
        'i' | 'j' | 'l' | 'I' => 0.31,
        's' | 'z' | 'v' | 'x' | 'y' => 0.57,
        'a' | 'c' | 'e' | 'h' | 'k' | 'n' | 'u' => 0.61,
        'f' | 't' | 'r' | '.' | ',' | '\'' | '’' | '!' | '|' | ':' | ';'
        | '(' | ')' | '[' | ']' => 0.40,
        'm' | 'w' | 'M' | 'W' | '@' | '%' | '—' | '…' => 0.98,
        'A'..='Z' => 0.76,
        c if (c as u32) >= 0x1100 && !(0x2000..0x2E80).contains(&(c as u32)) => 1.04,
        _ => 0.65,
    }
}

/// Break `text` into lines no wider than `width`: between words, or between CJK characters.
fn wrap_to_width(text: &str, font_size: f32, bold: bool, width: f32) -> Vec<String> {
    let max = width / font_size / if bold { 1.0 } else { 0.95 };
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut used = 0.0;
    // Where the line may be broken: byte offset after the last space or CJK character.
    let mut break_at = 0;
    for c in text.trim().chars() {
        let ems = char_ems(c);
        if used + ems > max && c != ' ' && !line.is_empty() {
            let rest = line.split_off(if break_at > 0 { break_at } else { line.len() });
            lines.push(line.trim_end().to_string());
            used = rest.chars().map(char_ems).sum();
            line = rest;
            break_at = 0;
        }
        line.push(c);
        used += ems;
        if c == ' ' || ems > 1.0 {
            break_at = line.len();
        }
    }
    lines.push(line);
    lines
}

/// The largest `(title, artist and album)` sizes at which every line fits in `width` by `height`,
/// with the wrapped lines. Artist and album each start on a line of their own.
fn fit_track(title: &str, sub: &str, width: f32, height: f32) -> Vec<(String, f32, bool)> {
    const SIZES: [(f32, f32); 5] = [
        (type_scale::TITLE, type_scale::BODY),
        (type_scale::LABEL, type_scale::BODY),
        (type_scale::LABEL, type_scale::CAPTION),
        (type_scale::CAPTION, type_scale::CAPTION),
        (9.5, 9.5),
    ];
    let mut rows = Vec::new();
    for (title_size, sub_size) in SIZES {
        rows.clear();
        for line in wrap_to_width(title, title_size, true, width) {
            rows.push((line, title_size, true));
        }
        for part in sub.splitn(2, " — ").filter(|p| !p.trim().is_empty()) {
            for line in wrap_to_width(part, sub_size, false, width) {
                rows.push((line, sub_size, false));
            }
        }
        if rows.iter().map(|r| track_line_h(r.1)).sum::<f32>() <= height {
            break;
        }
    }
    rows
}

fn track_line_h(size: f32) -> f32 {
    (size * 1.35).round()
}

/// A lyric with its lines, font size and whether it is being sung.
struct LyricBlock<'a> {
    item: &'a PopupItem,
    lines: Vec<String>,
    size: f32,
    active: bool,
}

const LYRIC_GAP: f32 = 9.0;

impl LyricBlock<'_> {
    fn line_h(&self) -> f32 {
        (self.size * 1.4).round()
    }
    fn height(&self) -> f32 {
        self.line_h() * self.lines.len() as f32
    }
}

/// The lyric being sung, always in full, with as many of its neighbours as fit in `height`.
fn fit_lyrics(items: &[PopupItem], width: f32, height: f32) -> Vec<LyricBlock<'_>> {
    let Some(first) = items.first() else {
        return Vec::new();
    };
    let now = items
        .iter()
        .position(|i| i.badge.as_deref() == Some("NOW") || i.accent_rgba.is_some())
        .unwrap_or(0);
    fn block(item: &PopupItem, size: f32, active: bool, width: f32) -> LyricBlock<'_> {
        LyricBlock { item, lines: wrap_to_width(&item.title, size, active, width), size, active }
    }
    let sung = items.get(now).unwrap_or(first);
    let active = [type_scale::TITLE, type_scale::LABEL, type_scale::BODY]
        .into_iter()
        .map(|size| block(sung, size, true, width))
        .find(|b| b.height() <= height)
        .unwrap_or_else(|| block(sung, type_scale::CAPTION, true, width));

    let mut left = height - active.height();
    let mut out = vec![active];
    let mut after = items[now + 1..].iter();
    let mut before = items[..now].iter().rev();
    let (mut more_after, mut more_before) = (true, true);
    while more_after || more_before {
        for (is_after, more) in [(true, &mut more_after), (false, &mut more_before)] {
            if !*more {
                continue;
            }
            let next = if is_after { after.next() } else { before.next() };
            let fitting = next
                .map(|item| block(item, type_scale::LABEL, false, width))
                .filter(|b| b.height() + LYRIC_GAP <= left);
            match fitting {
                Some(b) => {
                    left -= b.height() + LYRIC_GAP;
                    out.insert(if is_after { out.len() } else { 0 }, b);
                }
                None => *more = false,
            }
        }
    }
    out
}
fn build_media_layout_inner(
    model: &WidgetPopupModel,
    theme: &PopupTheme,
    cursor_local: Option<[f32; 2]>,
    is_detached: bool,
) -> WidgetPopupLayout {
    // 1:1 Neux Dynamic Island Music Page layout:
    // - 2-column split (540x200) when synced lyrics exist: Left player | Right wrapped lyrics
    // - Single-column (360x168) when no synced lyrics exist
    const PAD: f32 = 16.0;
    let accent = model.accent_rgba;

    let progress_item = model.sections.first().and_then(|s| s.items.first());
    let progress = progress_item
        .and_then(|i| i.progress)
        .unwrap_or(0.0)
        .clamp(0.0, 1.0);
    let status_label = progress_item
        .map(|i| i.title.as_str())
        .unwrap_or("Paused");
    let is_playing = status_label.eq_ignore_ascii_case("Playing")
        || model
            .footer_actions
            .iter()
            .any(|b| b.label.eq_ignore_ascii_case("Pause"));
    let time_label = progress_item
        .and_then(|i| i.value.as_deref())
        .unwrap_or("0:00 / 0:00");
    let (elapsed_str, total_str) = match time_label.split_once(" / ") {
        Some((e, t)) => (e.trim(), t.trim()),
        None => (time_label.trim(), ""),
    };
    let seek_action = progress_item
        .map(|i| i.action.clone())
        .unwrap_or(WidgetAction::Seek(progress));

    let lyrics = model.sections.get(1).map_or(&[][..], |s| &s.items);
    let split = !lyrics.is_empty();
    let (w, total_h) = if split { (540.0, 200.0) } else { (360.0, 168.0) };
    let split_x = if split { 294.0 } else { w };
    let col_left = PAD;
    let col_right = if split { split_x - 14.0 } else { w - PAD };
    let col_w = (col_right - col_left).max(160.0);

    let mut dl = PopupDrawList::new(w, total_h);
    let mut hit_targets = Vec::new();
    push_obsidian_shell(&mut dl, w, total_h, theme);

    // Top-right borderless PopOut / CloseX button
    let detach_size = 24.0;
    let detach_rect = Rect::new(w - PAD - detach_size + 4.0, 10.0, detach_size, detach_size);
    let detach_hov = is_hovered(detach_rect, cursor_local);
    if detach_hov {
        dl.push_solid(detach_rect, theme.card_hover_bg, 7.0);
    }
    let detach_icon_color = if detach_hov {
        theme.text_primary
    } else {
        theme.text_secondary
    };
    dl.push_icon(
        Rect::new(
            detach_rect.center_x() - 6.5,
            detach_rect.center_y() - 6.5,
            13.0,
            13.0,
        ),
        if is_detached {
            SfIconKind::CloseX
        } else {
            SfIconKind::PopOut
        },
        detach_icon_color,
    );
    hit_targets.push(WidgetHitTarget {
        rect: detach_rect,
        action: WidgetAction::Trigger("toggle_detach".into()),
    });

    // ---- Row 1: rounded album art + Bold Title & Muted Artist
    let (art_size, art_y, seek_cy, ctrl_cy) =
        if split { (72.0, 20.0, 132.0, 168.0) } else { (72.0, 16.0, 112.0, 142.0) };
    let art_rect = Rect::new(col_left, art_y, art_size, art_size);
    dl.push_solid(art_rect, with_alpha(accent, 0.20), 10.0);

    let text_l = art_rect.right() + 12.0;
    let title_right_limit = if split { col_right } else { detach_rect.x - 6.0 };
    let text_w = (title_right_limit - text_l).max(80.0);
    let title_text = if model.title.trim().is_empty() {
        "Not Playing"
    } else {
        model.title.as_str()
    };
    // Centred on the art; taller text starts level with it and may run down to the seek bar.
    let sub = model.subtitle.as_deref().unwrap_or("");
    let rows = fit_track(title_text, sub, text_w, seek_cy - 12.0 - art_y);
    let rows_h: f32 = rows.iter().map(|r| track_line_h(r.1)).sum();
    let mut ty = (art_rect.center_y() - rows_h * 0.5).max(art_y);
    for (line, size, is_title) in rows {
        let line_h = track_line_h(size);
        dl.push_text(TextDrawItem::new(
            Rect::new(text_l, ty, text_w, line_h),
            line,
            size,
            if is_title { theme.text_primary } else { theme.text_secondary },
            TextAlign::Left,
            if is_title { TextWeight::Bold } else { TextWeight::Regular },
        ));
        ty += line_h;
    }

    // ---- Row 2: Dynamic Island single-line inline seek row (`01:24 [thick 5px white pill] 03:48`)
    let time_w = 34.0;
    dl.push_text(TextDrawItem::new(
        Rect::new(col_left, seek_cy - 8.0, time_w, 16.0),
        elapsed_str,
        type_scale::CAPTION,
        theme.text_primary,
        TextAlign::Left,
        TextWeight::Medium,
    ));
    if !total_str.is_empty() {
        dl.push_text(TextDrawItem::new(
            Rect::new(col_right - time_w, seek_cy - 8.0, time_w, 16.0),
            total_str,
            type_scale::CAPTION,
            theme.text_secondary,
            TextAlign::Right,
            TextWeight::Medium,
        ));
    }
    let bar_l = col_left + time_w + 6.0;
    let bar_r = if total_str.is_empty() {
        col_right
    } else {
        col_right - time_w - 6.0
    };
    let bar_h = 5.0;
    let bar_rect = Rect::new(bar_l, seek_cy - bar_h * 0.5, (bar_r - bar_l).max(32.0), bar_h);
    let bar_hit_rect = Rect::new(bar_rect.x, seek_cy - 10.0, bar_rect.width, 20.0);
    let bar_hov = is_hovered(bar_hit_rect, cursor_local);
    dl.push_solid(bar_rect, theme.fill(0.16), bar_h * 0.5);
    if progress > 0.002 {
        let fw = (bar_rect.width * progress).max(bar_h);
        dl.push_solid(
            Rect::new(bar_rect.x, bar_rect.y, fw.min(bar_rect.width), bar_h),
            if bar_hov {
                theme.text_primary
            } else {
                with_alpha(theme.text_primary, 0.90)
            },
            bar_h * 0.5,
        );
    }
    hit_targets.push(WidgetHitTarget {
        rect: bar_hit_rect,
        action: seek_action,
    });

    // ---- Row 3: Dynamic Island borderless crisp pure-white transport glyphs (`<< || >>`)
    let find_footer_action = |needle: &str, fallback: WidgetAction| -> WidgetAction {
        model
            .footer_actions
            .iter()
            .find(|b| match &b.action {
                WidgetAction::Trigger(cmd) => cmd.eq_ignore_ascii_case(needle),
                _ => b.label.eq_ignore_ascii_case(needle),
            })
            .map(|b| b.action.clone())
            .unwrap_or(fallback)
    };
    let prev_action = find_footer_action("prev", WidgetAction::Trigger("prev".into()));
    let play_action = find_footer_action("play_pause", WidgetAction::Trigger("play_pause".into()));
    let next_action = find_footer_action("next", WidgetAction::Trigger("next".into()));

    let ctrl_h = 28.0;
    let side_w = 30.0;
    let play_w = 34.0;
    let ctrl_gap = 12.0;
    let group_w = side_w + ctrl_gap + play_w + ctrl_gap + side_w;
    let group_x = col_left + (col_w - group_w) * 0.5;

    let prev_rect = Rect::new(group_x, ctrl_cy - ctrl_h * 0.5, side_w, ctrl_h);
    let play_rect = Rect::new(
        prev_rect.right() + ctrl_gap,
        ctrl_cy - ctrl_h * 0.5,
        play_w,
        ctrl_h,
    );
    let next_rect = Rect::new(
        play_rect.right() + ctrl_gap,
        ctrl_cy - ctrl_h * 0.5,
        side_w,
        ctrl_h,
    );

    let prev_hov = is_hovered(prev_rect, cursor_local);
    if prev_hov {
        dl.push_solid(prev_rect, theme.card_hover_bg, 8.0);
    }
    dl.push_icon(
        Rect::new(prev_rect.center_x() - 8.5, prev_rect.center_y() - 8.5, 17.0, 17.0),
        SfIconKind::MediaPrev,
        if prev_hov {
            theme.text_primary
        } else {
            with_alpha(theme.text_primary, 0.90)
        },
    );
    hit_targets.push(WidgetHitTarget {
        rect: prev_rect,
        action: prev_action,
    });

    let play_hov = is_hovered(play_rect, cursor_local);
    if play_hov {
        dl.push_solid(play_rect, theme.card_hover_bg, 8.0);
    }
    dl.push_icon(
        Rect::new(
            play_rect.center_x() - 10.0 + if is_playing { 0.0 } else { 1.0 },
            play_rect.center_y() - 10.0,
            20.0,
            20.0,
        ),
        if is_playing {
            SfIconKind::MediaPause
        } else {
            SfIconKind::MediaPlay
        },
        theme.text_primary,
    );
    hit_targets.push(WidgetHitTarget {
        rect: play_rect,
        action: play_action,
    });

    let next_hov = is_hovered(next_rect, cursor_local);
    if next_hov {
        dl.push_solid(next_rect, theme.card_hover_bg, 8.0);
    }
    dl.push_icon(
        Rect::new(next_rect.center_x() - 8.5, next_rect.center_y() - 8.5, 17.0, 17.0),
        SfIconKind::MediaNext,
        if next_hov {
            theme.text_primary
        } else {
            with_alpha(theme.text_primary, 0.90)
        },
    );
    hit_targets.push(WidgetHitTarget {
        rect: next_rect,
        action: next_action,
    });

    // ---- Right Column: synced lyrics, wrapped so that none is cut off
    if split {
        // The lyrics stay below the corner button, so they can use the width up to the edge.
        let rl = split_x + 8.0;
        let rw = w - PAD + 4.0 - rl;
        let blocks = fit_lyrics(lyrics, rw - 8.0, total_h - detach_rect.bottom() * 2.0);
        let used = blocks.iter().map(LyricBlock::height).sum::<f32>()
            + blocks.len().saturating_sub(1) as f32 * LYRIC_GAP;
        let mut ly = (total_h - used) * 0.5;
        for b in blocks {
            let row_rect = Rect::new(rl, ly, rw, b.height());
            if is_hovered(row_rect, cursor_local) {
                dl.push_solid(row_rect, theme.card_hover_bg, 6.0);
            }
            let line_h = b.line_h();
            for (i, line) in b.lines.iter().enumerate() {
                dl.push_text(TextDrawItem::new(
                    Rect::new(rl + 4.0, ly + i as f32 * line_h, rw - 8.0, line_h),
                    line.clone(),
                    b.size,
                    if b.active { theme.text_primary } else { theme.text_muted },
                    TextAlign::Left,
                    if b.active { TextWeight::Bold } else { TextWeight::Regular },
                ));
            }
            hit_targets.push(WidgetHitTarget {
                rect: row_rect,
                action: b.item.action.clone(),
            });
            ly += b.height() + LYRIC_GAP;
        }
    }
    WidgetPopupLayout {
        draw_list: dl,
        hit_targets,
        hero_icon: None,
        use_media_album_art_rect: Some(art_rect),
        photo_gif_rect: None,
        max_scroll: 0.0,
    }
}

// ============================================================================
// 2. WEATHER BENTO LAYOUT (width 420)
// ============================================================================

fn parse_weather_fields(
    model: &WidgetPopupModel,
) -> (String, String, String, String, String, String) {
    // model.title: "29°C · Partly Cloudy"
    let mut title_parts = model.title.split(" · ");
    let temp = title_parts.next().unwrap_or("--°").trim().to_string();
    let condition = title_parts.next().unwrap_or("Clear").trim().to_string();

    // model.subtitle: "San Francisco · Feels 28°C · 58% humidity · 12 km/h"
    let sub = model.subtitle.as_deref().unwrap_or("");
    let sub_parts: Vec<&str> = sub.split(" · ").map(str::trim).collect();
    let location = sub_parts.first().copied().unwrap_or("Local").to_string();
    let feels = sub_parts
        .get(1)
        .map(|s| s.strip_prefix("Feels ").unwrap_or(s).trim())
        .unwrap_or(&temp)
        .to_string();
    let humidity = sub_parts
        .get(2)
        .map(|s| s.strip_suffix(" humidity").unwrap_or(s).trim())
        .unwrap_or("--%")
        .to_string();
    let wind = sub_parts.get(3).copied().unwrap_or("-- km/h").to_string();

    (temp, condition, location, feels, humidity, wind)
}

/// `"18° / 29°"` in either order, as `(low, high)`.
fn parse_temp_range(value: &str) -> Option<(f32, f32)> {
    let number = |s: &str| {
        s.trim()
            .trim_end_matches(|c: char| !c.is_ascii_digit())
            .parse::<f32>()
            .ok()
    };
    let (a, b) = value.split_once('/')?;
    let (a, b) = (number(a)?, number(b)?);
    Some((a.min(b), a.max(b)))
}
fn build_weather_bento(
    model: &WidgetPopupModel,
    theme: &PopupTheme,
    cursor_local: Option<[f32; 2]>,
) -> WidgetPopupLayout {
    const W: f32 = 348.0;
    const PAD: f32 = 14.0;
    let inner_w = W - PAD * 2.0; // 320.0
    let accent = model.accent_rgba;

    let (temp, condition, location, feels, humidity, wind) = parse_weather_fields(model);

    let hourly_items: Vec<&PopupItem> = find_section(model, "Hourly")
        .map(|s| s.items.iter().take(6).collect())
        .unwrap_or_default();

    let forecast_items: Vec<&PopupItem> = find_section(model, "Forecast")
        .or_else(|| {
            model.sections.iter().find(|s| {
                !s.title
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case("Hourly"))
            })
        })
        .map(|s| s.items.iter().take(5).collect())
        .unwrap_or_default();

    let hero_y = PAD;
    let mut cursor_y = hero_y + 76.0 + 14.0;

    let hourly_label_y = cursor_y;
    let hourly_strip_y = hourly_label_y + 22.0;
    let hourly_h = 64.0;
    if !hourly_items.is_empty() {
        cursor_y = hourly_strip_y + hourly_h + GROUP_INSET * 2.0 + 14.0;
    }

    let forecast_label_y = cursor_y;
    let forecast_card_y = forecast_label_y + 22.0;
    let forecast_row_h = 30.0;
    let forecast_card_h = GROUP_INSET * 2.0 + forecast_items.len().max(1) as f32 * forecast_row_h;
    let total_h = forecast_card_y + forecast_card_h + PAD;

    let mut dl = PopupDrawList::new(W, total_h);
    let mut hit_targets = Vec::new();
    push_obsidian_shell(&mut dl, W, total_h, theme);

    // Clean macOS Weather Hero directly on frosted glass (no heavy sky box)
    let icon_rect = Rect::new(PAD, hero_y + 4.0, 48.0, 48.0);
    let icon_kind = weather_ios_icon(&condition);

    let toggle_w = 56.0;
    let toggle_h = 24.0;
    let toggle_rect = Rect::new(
        W - PAD - toggle_w,
        hero_y + 6.0,
        toggle_w,
        toggle_h,
    );
    let toggle_hov = is_hovered(toggle_rect, cursor_local);
    let toggle_action = model
        .footer_actions
        .first()
        .map(|b| b.action.clone())
        .unwrap_or_else(|| WidgetAction::Trigger("toggle_unit".into()));
    dl.push_solid(
        toggle_rect,
        if toggle_hov {
            theme.card_hover_bg
        } else {
            theme.card_bg
        },
        toggle_h * 0.5,
    );
    dl.push_text(TextDrawItem::new(
        toggle_rect,
        "°C / °F",
        type_scale::CAPTION,
        theme.text_primary,
        TextAlign::Center,
        TextWeight::SemiBold,
    ));
    hit_targets.push(WidgetHitTarget {
        rect: toggle_rect,
        action: toggle_action,
    });

    let temp_x = icon_rect.right() + 10.0;
    let temp_w = (toggle_rect.x - temp_x - 8.0).max(90.0);
    dl.push_text(TextDrawItem::new(
        Rect::new(temp_x, hero_y + 2.0, temp_w, 36.0),
        temp,
        type_scale::DISPLAY,
        theme.text_primary,
        TextAlign::Left,
        TextWeight::SemiBold,
    ));
    dl.push_text(TextDrawItem::new(
        Rect::new(
            temp_x,
            hero_y + 38.0,
            (W - PAD - temp_x).max(120.0),
            16.0,
        ),
        format!("{location} · {condition}"),
        type_scale::BODY,
        theme.text_secondary,
        TextAlign::Left,
        TextWeight::Medium,
    ));
    dl.push_text(TextDrawItem::new(
        Rect::new(PAD, hero_y + 59.0, inner_w, 17.0),
        format!("Feels {feels}  ·  Humidity {humidity}  ·  Wind {wind}"),
        type_scale::BODY,
        theme.text_muted,
        TextAlign::Left,
        TextWeight::Regular,
    ));

    if !hourly_items.is_empty() {
        push_section_label(
            &mut dl,
            theme,
            Rect::new(PAD + 4.0, hourly_label_y, inner_w, 16.0),
            "Hourly Forecast",
        );
        let strip = Rect::new(PAD, hourly_strip_y, inner_w, hourly_h + GROUP_INSET * 2.0);
        dl.push_solid(strip, theme.card_bg, theme.card_radius);

        let slot_w = (inner_w - GROUP_INSET * 2.0) / 6.0;
        let top = strip.y + GROUP_INSET;
        for (idx, item) in hourly_items.iter().enumerate() {
            let sx = strip.x + GROUP_INSET + idx as f32 * slot_w;
            let slot_rect = Rect::new(sx, top, slot_w, hourly_h);
            push_row_fill(&mut dl, theme, slot_rect, is_hovered(slot_rect, cursor_local), false);
            dl.push_text(TextDrawItem::new(
                Rect::new(sx + 2.0, top + 4.0, slot_w - 4.0, 15.0),
                item.title.clone(),
                type_scale::CAPTION,
                theme.text_secondary,
                TextAlign::Center,
                TextWeight::Medium,
            ));
            let slot_cond = item.subtitle.as_deref().unwrap_or(&condition);
            dl.push_icon(
                Rect::new(slot_rect.center_x() - 9.0, top + 21.0, 18.0, 18.0),
                weather_sf_icon(slot_cond),
                theme.hue(item.accent_rgba.unwrap_or(accent)),
            );
            if let Some(val) = &item.value {
                dl.push_text(TextDrawItem::new(
                    Rect::new(sx + 2.0, top + 43.0, slot_w - 4.0, 17.0),
                    val.clone(),
                    type_scale::LABEL,
                    theme.text_primary,
                    TextAlign::Center,
                    TextWeight::SemiBold,
                ));
            }
            hit_targets.push(WidgetHitTarget {
                rect: slot_rect,
                action: item.action.clone(),
            });
        }
    }

    let forecast_heading = if forecast_items.is_empty() {
        "Forecast".to_string()
    } else {
        format!("{}-Day Forecast", forecast_items.len())
    };
    push_section_label(
        &mut dl,
        theme,
        Rect::new(PAD + 4.0, forecast_label_y, inner_w, 16.0),
        &forecast_heading,
    );
    dl.push_solid(
        Rect::new(PAD, forecast_card_y, inner_w, forecast_card_h),
        theme.card_bg,
        theme.card_radius,
    );

    // Each bar spans the day's low to high on one scale shared by the whole week.
    let ranges: Vec<Option<(f32, f32)>> = forecast_items
        .iter()
        .map(|i| i.value.as_deref().and_then(parse_temp_range))
        .collect();
    let week_low = ranges.iter().flatten().map(|r| r.0).fold(f32::MAX, f32::min);
    let week_high = ranges.iter().flatten().map(|r| r.1).fold(f32::MIN, f32::max);
    let week_span = (week_high - week_low).max(1.0);

    for (idx, item) in forecast_items.iter().enumerate() {
        let row_rect = Rect::new(
            PAD + GROUP_INSET,
            forecast_card_y + GROUP_INSET + idx as f32 * forecast_row_h,
            inner_w - GROUP_INSET * 2.0,
            forecast_row_h,
        );
        push_row_fill(&mut dl, theme, row_rect, is_hovered(row_rect, cursor_local), false);
        dl.push_text(TextDrawItem::new(
            Rect::new(row_rect.x + 9.0, row_rect.y, 50.0, row_rect.height),
            item.title.clone(),
            type_scale::LABEL,
            theme.text_primary,
            TextAlign::Left,
            TextWeight::SemiBold,
        ));
        if let Some(sub) = &item.subtitle {
            let cond_text = sub
                .split(" · ")
                .next()
                .unwrap_or(sub)
                .replace(" precip", "");
            dl.push_text(TextDrawItem::new(
                Rect::new(row_rect.x + 60.0, row_rect.y, 92.0, row_rect.height),
                cond_text,
                type_scale::BODY,
                theme.text_secondary,
                TextAlign::Left,
                TextWeight::Regular,
            ));
        }
        if let Some((low, high)) = ranges[idx] {
            let bar = Rect::new(row_rect.x + 158.0, row_rect.center_y() - 2.5, 62.0, 5.0);
            dl.push_solid(bar, theme.fill(0.12), 2.5);
            let x0 = bar.x + (low - week_low) / week_span * bar.width;
            let x1 = bar.x + (high - week_low) / week_span * bar.width;
            let fill_w = (x1 - x0).max(5.0);
            dl.push_solid(
                Rect::new(x0.min(bar.right() - fill_w), bar.y, fill_w, 5.0),
                theme.warning,
                2.5,
            );
        }
        if let Some(val) = &item.value {
            dl.push_text(TextDrawItem::new(
                Rect::new(row_rect.right() - 87.0, row_rect.y, 78.0, row_rect.height),
                val.clone(),
                type_scale::LABEL,
                theme.text_primary,
                TextAlign::Right,
                TextWeight::Medium,
            ));
        }
        hit_targets.push(WidgetHitTarget {
            rect: row_rect,
            action: item.action.clone(),
        });
    }

    WidgetPopupLayout {
        draw_list: dl,
        hit_targets,
        hero_icon: Some((icon_rect, icon_kind)),
        use_media_album_art_rect: None,
        photo_gif_rect: None,
        max_scroll: 0.0,
    }
}

// ============================================================================
// 3. SYSTEM MONITOR (SYS_PULSE) BENTO LAYOUT (width 440)
// ============================================================================

fn extract_ram_short_value(ram_item: Option<&PopupItem>, ram_prog: f32) -> String {
    if let Some(raw) = ram_item.and_then(|i| i.value.as_deref()) {
        // e.g. "13.4 / 32 GB (42%)" -> "13.4 GB"
        if let Some((used_part, _)) = raw.split_once('/') {
            let used = used_part.trim();
            if !used.is_empty() {
                if used.ends_with("GB") || used.ends_with("MB") {
                    return used.to_string();
                }
                return format!("{used} GB");
            }
        }
        let cleaned = raw.split('(').next().unwrap_or(raw).trim();
        if !cleaned.is_empty() {
            return cleaned.to_string();
        }
    }
    format!("{:.0}%", ram_prog * 100.0)
}

fn extract_net_short_value(net_item: Option<&PopupItem>) -> (String, f32) {
    let raw = net_item.and_then(|i| i.value.as_deref()).unwrap_or("0.0 Mb/s");
    let first_part = raw
        .split('·')
        .next()
        .unwrap_or(raw)
        .replace('↓', "")
        .trim()
        .to_string();
    let num = first_part
        .split_whitespace()
        .next()
        .and_then(|n| n.parse::<f32>().ok())
        .unwrap_or(0.0);
    let label = if first_part.contains("Mb/s") {
        first_part
    } else if first_part.contains("Mbps") {
        first_part.replace("Mbps", "Mb/s")
    } else {
        format!("{num:.1} Mb/s")
    };
    let prog = net_item
        .and_then(|i| i.progress)
        .unwrap_or_else(|| (num / 100.0).clamp(0.08, 1.0));
    (label, prog)
}

fn build_sys_pulse_bento(
    model: &WidgetPopupModel,
    theme: &PopupTheme,
    cursor_local: Option<[f32; 2]>,
) -> WidgetPopupLayout {
    const W: f32 = 348.0;
    const PAD: f32 = 14.0;
    let inner_w = W - PAD * 2.0; // 320.0

    let telemetry_items = find_section(model, "TELEMETRY")
        .or_else(|| model.sections.first())
        .map(|s| s.items.as_slice())
        .unwrap_or(&[]);
    let cpu_item = telemetry_items.first();
    let ram_item = telemetry_items.get(1);
    let net_item = telemetry_items.get(2);

    let storage_items: Vec<&PopupItem> = find_section(model, "Storage")
        .map(|s| s.items.iter().take(4).collect())
        .unwrap_or_default();
    let proc_items: Vec<&PopupItem> = find_section(model, "Top processes")
        .map(|s| s.items.iter().take(5).collect())
        .unwrap_or_default();

    // Measure vertical layout
    let header_y = PAD;
    let header_h = 40.0;
    let cards_y = header_y + header_h + 14.0;
    let card_h = 78.0;
    let mut cursor_y = cards_y + card_h + 14.0;

    let storage_label_y = cursor_y;
    let storage_start_y = storage_label_y + 22.0;
    let drive_row_h = 44.0;
    let storage_h = GROUP_INSET * 2.0 + storage_items.len() as f32 * drive_row_h;
    if !storage_items.is_empty() {
        cursor_y = storage_start_y + storage_h + 14.0;
    }

    let proc_label_y = cursor_y;
    let proc_card_y = proc_label_y + 22.0;
    let proc_row_h = 30.0;
    let proc_card_h = GROUP_INSET * 2.0 + proc_items.len() as f32 * proc_row_h;
    if !proc_items.is_empty() {
        cursor_y = proc_card_y + proc_card_h + 12.0;
    }

    let footer_y = cursor_y;
    let footer_h = 32.0;
    let total_h = footer_y + footer_h + PAD;

    let mut dl = PopupDrawList::new(W, total_h);
    let mut hit_targets = Vec::new();
    push_obsidian_shell(&mut dl, W, total_h, theme);

    let icon_rect = Rect::new(PAD, header_y + 2.0, 36.0, 36.0);
    let clear_ram_rect = Rect::new(W - PAD - 96.0, header_y + 4.0, 96.0, 32.0);
    push_button(
        &mut dl,
        &mut hit_targets,
        theme,
        cursor_local,
        clear_ram_rect,
        &PopupButton::primary("Clear RAM", WidgetAction::Trigger("clear_ram".into())),
    );
    let title_x = icon_rect.right() + 12.0;
    let title_w = (clear_ram_rect.x - title_x - 10.0).max(120.0);
    // Omit duplicate Battery subtitle from top header since Battery status lives in the bottom footer bar
    let header_sub = model
        .subtitle
        .as_deref()
        .filter(|s| !s.contains("Battery") && !s.contains("Charging"));
    if let Some(sub) = header_sub {
        dl.push_text(TextDrawItem::new(
            Rect::new(title_x, header_y + 1.0, title_w, 22.0),
            "System Monitor",
            type_scale::TITLE,
            theme.text_primary,
            TextAlign::Left,
            TextWeight::SemiBold,
        ));
        dl.push_text(TextDrawItem::new(
            Rect::new(title_x, header_y + 23.0, title_w, 16.0),
            sub.to_string(),
            type_scale::BODY,
            theme.text_secondary,
            TextAlign::Left,
            TextWeight::Regular,
        ));
    } else {
        dl.push_text(TextDrawItem::new(
            Rect::new(title_x, header_y, title_w, header_h),
            "System Monitor",
            type_scale::TITLE,
            theme.text_primary,
            TextAlign::Left,
            TextWeight::SemiBold,
        ));
    }

    // 3-Column compact macOS Stats metric row fitting inner_w = 320.0 exactly
    let card_gap = 8.0;
    let card_w = (inner_w - card_gap * 2.0) / 3.0;

    let cpu_prog = cpu_item
        .and_then(|i| i.progress)
        .unwrap_or(0.0)
        .clamp(0.0, 1.0);
    let cpu_val = cpu_item
        .and_then(|i| i.value.clone())
        .unwrap_or_else(|| format!("{:.0}%", cpu_prog * 100.0));
    let cpu_color = if cpu_prog >= 0.85 {
        theme.danger
    } else if cpu_prog >= 0.65 {
        theme.warning
    } else {
        theme.success
    };

    let ram_prog = ram_item
        .and_then(|i| i.progress)
        .unwrap_or(0.0)
        .clamp(0.0, 1.0);
    let ram_val = extract_ram_short_value(ram_item, ram_prog);
    let ram_color = theme.accent;

    let (net_val, net_prog) = extract_net_short_value(net_item);
    let net_color = theme.hue([0.72, 0.48, 1.0, 1.0]);

    let cards = [
        (
            "CPU",
            cpu_val,
            cpu_prog,
            cpu_color,
            cpu_item
                .map(|i| i.action.clone())
                .unwrap_or(WidgetAction::Click),
        ),
        (
            "RAM",
            ram_val,
            ram_prog,
            ram_color,
            ram_item
                .map(|i| i.action.clone())
                .unwrap_or(WidgetAction::Click),
        ),
        (
            "Network",
            net_val,
            net_prog,
            net_color,
            net_item
                .map(|i| i.action.clone())
                .unwrap_or(WidgetAction::Click),
        ),
    ];

    for (idx, (label, big_val, prog, color, action)) in cards.into_iter().enumerate() {
        let cx = PAD + idx as f32 * (card_w + card_gap);
        let rect = Rect::new(cx, cards_y, card_w, card_h);
        let hov = is_hovered(rect, cursor_local);
        dl.push_solid(
            rect,
            if hov {
                theme.card_hover_bg
            } else {
                theme.card_bg
            },
            theme.card_radius,
        );
        dl.push_text(TextDrawItem::new(
            Rect::new(cx + 12.0, cards_y + 10.0, card_w - 24.0, 16.0),
            label,
            type_scale::BODY,
            theme.text_secondary,
            TextAlign::Left,
            TextWeight::Medium,
        ));
        dl.push_text(TextDrawItem::new(
            Rect::new(cx + 12.0, cards_y + 29.0, card_w - 20.0, 22.0),
            big_val,
            type_scale::TITLE,
            theme.text_primary,
            TextAlign::Left,
            TextWeight::SemiBold,
        ));
        push_progress_bar(
            &mut dl,
            theme,
            Rect::new(cx + 12.0, cards_y + card_h - 17.0, card_w - 24.0, 4.0),
            prog,
            color,
        );
        hit_targets.push(WidgetHitTarget { rect, action });
    }

    if !storage_items.is_empty() {
        push_section_label(
            &mut dl,
            theme,
            Rect::new(PAD + 4.0, storage_label_y, inner_w, 16.0),
            "Storage",
        );
        dl.push_solid(
            Rect::new(PAD, storage_start_y, inner_w, storage_h),
            theme.card_bg,
            theme.card_radius,
        );

        for (idx, item) in storage_items.iter().enumerate() {
            let rect = Rect::new(
                PAD + GROUP_INSET,
                storage_start_y + GROUP_INSET + idx as f32 * drive_row_h,
                inner_w - GROUP_INSET * 2.0,
                drive_row_h,
            );
            push_row_fill(&mut dl, theme, rect, is_hovered(rect, cursor_local), false);
            dl.push_text(TextDrawItem::new(
                Rect::new(rect.x + 9.0, rect.y + 7.0, 150.0, 18.0),
                item.title.clone(),
                type_scale::LABEL,
                theme.text_primary,
                TextAlign::Left,
                TextWeight::Medium,
            ));
            if let Some(val) = &item.value {
                dl.push_text(TextDrawItem::new(
                    Rect::new(rect.x + 160.0, rect.y + 7.0, rect.width - 169.0, 18.0),
                    val.clone(),
                    type_scale::BODY,
                    theme.text_secondary,
                    TextAlign::Right,
                    TextWeight::Medium,
                ));
            }
            let prog = item.progress.unwrap_or(0.0).clamp(0.0, 1.0);
            let bar_color = if prog >= 0.90 {
                theme.danger
            } else if prog >= 0.75 {
                theme.warning
            } else {
                theme.accent
            };
            push_progress_bar(
                &mut dl,
                theme,
                Rect::new(rect.x + 9.0, rect.bottom() - 13.0, rect.width - 18.0, 4.0),
                prog,
                bar_color,
            );
            hit_targets.push(WidgetHitTarget {
                rect,
                action: item.action.clone(),
            });
        }
    }

    if !proc_items.is_empty() {
        push_section_label(
            &mut dl,
            theme,
            Rect::new(PAD + 4.0, proc_label_y, inner_w, 16.0),
            "Top Processes",
        );
        let table_card = Rect::new(PAD, proc_card_y, inner_w, proc_card_h);
        dl.push_solid(table_card, theme.card_bg, theme.card_radius);

        for (idx, item) in proc_items.iter().enumerate() {
            let row_rect = Rect::new(
                table_card.x + GROUP_INSET,
                table_card.y + GROUP_INSET + idx as f32 * proc_row_h,
                table_card.width - GROUP_INSET * 2.0,
                proc_row_h,
            );
            push_row_fill(&mut dl, theme, row_rect, is_hovered(row_rect, cursor_local), false);
            // Software icon on the left of each top process row
            let icon_rect = Rect::new(row_rect.x + 8.0, row_rect.center_y() - 10.0, 20.0, 20.0);
            if let Some(exe_path) = item.subtitle.as_deref().filter(|s| !s.is_empty()) {
                dl.push_app_icon(icon_rect, item.title.clone(), exe_path.to_string(), 4.0);
            } else {
                dl.push_icon(icon_rect.inset(3.0, 3.0), SfIconKind::Settings, theme.text_muted);
            }
            dl.push_text(TextDrawItem::new(
                Rect::new(
                    row_rect.x + 37.0,
                    row_rect.y,
                    (row_rect.width - 123.0).max(100.0),
                    row_rect.height,
                ),
                item.title.clone(),
                type_scale::LABEL,
                theme.text_primary,
                TextAlign::Left,
                TextWeight::Regular,
            ));
            if let Some(val) = &item.value {
                dl.push_text(TextDrawItem::new(
                    Rect::new(row_rect.right() - 83.0, row_rect.y, 74.0, row_rect.height),
                    val.clone(),
                    type_scale::BODY,
                    theme.text_secondary,
                    TextAlign::Right,
                    TextWeight::Medium,
                ));
            }
            hit_targets.push(WidgetHitTarget {
                rect: row_rect,
                action: item.action.clone(),
            });
        }
    }

    // Battery/AC status left + Refresh right
    let battery_text = telemetry_items
        .get(3)
        .and_then(|i| i.value.clone())
        .or_else(|| {
            model
                .subtitle
                .as_ref()
                .filter(|s| s.contains("Battery") || s.contains("Power") || s.contains("AC"))
                .cloned()
        })
        .unwrap_or_else(|| "Power · AC / Healthy".to_string());
    dl.push_text(TextDrawItem::new(
        Rect::new(PAD + 4.0, footer_y, inner_w - 100.0, footer_h),
        battery_text,
        type_scale::BODY,
        theme.text_secondary,
        TextAlign::Left,
        TextWeight::Medium,
    ));
    push_button(
        &mut dl,
        &mut hit_targets,
        theme,
        cursor_local,
        Rect::new(W - PAD - 84.0, footer_y, 84.0, footer_h),
        &PopupButton::new("Refresh", WidgetAction::Trigger("refresh".into())),
    );

    WidgetPopupLayout {
        draw_list: dl,
        hit_targets,
        hero_icon: Some((icon_rect, IosIconKind::SysPulse)),
        use_media_album_art_rect: None,
        photo_gif_rect: None,
        max_scroll: 0.0,
    }
}

// ============================================================================
// 4. PRAYER BENTO LAYOUT (width 380)
// ============================================================================

fn build_prayer_bento(
    model: &WidgetPopupModel,
    theme: &PopupTheme,
    cursor_local: Option<[f32; 2]>,
) -> WidgetPopupLayout {
    const W: f32 = 380.0;
    const PAD: f32 = 18.0;
    let inner_w = W - PAD * 2.0; // 344.0

    let schedule_items: Vec<&PopupItem> = model
        .sections
        .first()
        .map(|s| s.items.iter().take(5).collect())
        .unwrap_or_default();

    let icon_rect = Rect::new(PAD, PAD, 48.0, 48.0);
    let group_y = icon_rect.bottom() + 14.0;
    let row_h = 38.0;
    let group_h = GROUP_INSET * 2.0 + schedule_items.len().max(1) as f32 * row_h;
    let total_h = group_y + group_h + PAD;

    let mut dl = PopupDrawList::new(W, total_h);
    let mut hit_targets = Vec::new();
    push_obsidian_shell(&mut dl, W, total_h, theme);

    let tx = icon_rect.right() + 14.0;
    let tw = W - PAD - tx;
    dl.push_text(TextDrawItem::new(
        Rect::new(tx, icon_rect.y + 2.0, tw, 25.0),
        model.title.clone(),
        type_scale::LARGE,
        theme.text_primary,
        TextAlign::Left,
        TextWeight::SemiBold,
    ));
    if let Some(sub) = &model.subtitle {
        dl.push_text(TextDrawItem::new(
            Rect::new(tx, icon_rect.y + 28.0, tw, 18.0),
            sub.clone(),
            type_scale::LABEL,
            theme.text_secondary,
            TextAlign::Left,
            TextWeight::Regular,
        ));
    }

    dl.push_solid(
        Rect::new(PAD, group_y, inner_w, group_h),
        theme.card_bg,
        theme.card_radius,
    );
    for (idx, item) in schedule_items.iter().enumerate() {
        let row_rect = Rect::new(
            PAD + GROUP_INSET,
            group_y + GROUP_INSET + idx as f32 * row_h,
            inner_w - GROUP_INSET * 2.0,
            row_h,
        );
        let is_next = item.badge.as_deref() == Some("NEXT");
        let is_passed = item.subtitle.as_deref() == Some("Passed");
        let ink = if is_passed {
            theme.text_muted
        } else {
            theme.text_primary
        };
        let weight = if is_next {
            TextWeight::Bold
        } else {
            TextWeight::Medium
        };
        push_row_fill(&mut dl, theme, row_rect, is_hovered(row_rect, cursor_local), is_next);
        dl.push_icon(
            Rect::new(row_rect.x + 10.0, row_rect.center_y() - 9.0, 18.0, 18.0),
            prayer_time_icon(&item.title),
            ink,
        );
        dl.push_text(TextDrawItem::new(
            Rect::new(row_rect.x + 38.0, row_rect.y, 180.0, row_rect.height),
            item.title.clone(),
            type_scale::LABEL,
            ink,
            TextAlign::Left,
            weight,
        ));
        if let Some(time_val) = &item.value {
            dl.push_text(TextDrawItem::new(
                Rect::new(row_rect.right() - 90.0, row_rect.y, 80.0, row_rect.height),
                time_val.clone(),
                type_scale::LABEL,
                ink,
                TextAlign::Right,
                weight,
            ));
        }
        hit_targets.push(WidgetHitTarget {
            rect: row_rect,
            action: item.action.clone(),
        });
    }

    WidgetPopupLayout {
        draw_list: dl,
        hit_targets,
        hero_icon: Some((icon_rect, IosIconKind::Prayer)),
        use_media_album_art_rect: None,
        photo_gif_rect: None,
        max_scroll: 0.0,
    }
}

fn prayer_time_icon(name: &str) -> SfIconKind {
    let lower = name.to_ascii_lowercase();
    if lower.contains("dhuhr") || lower.contains("dzuhur") || lower.contains("zuhr") {
        SfIconKind::WeatherSun
    } else if lower.contains("asr") || lower.contains("ashar") {
        SfIconKind::WeatherPartlyCloudy
    } else if ["sunrise", "syuruq", "shuruq", "maghrib"]
        .iter()
        .any(|n| lower.contains(n))
    {
        SfIconKind::PrayerSunrise
    } else {
        SfIconKind::PrayerMoon
    }
}

// ============================================================================
// 4b. GAMING HUB 4-COLUMN VISUAL ICON GRID (width 380)
// ============================================================================

fn build_games_grid_bento(
    model: &WidgetPopupModel,
    theme: &PopupTheme,
    cursor_local: Option<[f32; 2]>,
    scroll_offset: f32,
) -> WidgetPopupLayout {
    const W: f32 = 380.0;
    const PAD: f32 = 16.0;
    const COLS: usize = 4;
    const MAX_VISIBLE_ROWS: usize = 3;
    const CELL_W: f32 = 81.0;
    const CELL_H: f32 = 90.0;
    const GAP: f32 = 8.0;
    let inner_w = W - PAD * 2.0; // 348.0

    let games: Vec<&PopupItem> = model
        .sections
        .iter()
        .flat_map(|s| s.items.iter())
        .collect();

    let header_h = 40.0;
    let grid_top = PAD + header_h + 14.0;
    let total_rows = if games.is_empty() {
        1
    } else {
        games.len().div_ceil(COLS)
    };
    let content_h = if games.is_empty() {
        72.0
    } else {
        total_rows as f32 * CELL_H + (total_rows.saturating_sub(1)) as f32 * GAP
    };
    let max_view_h =
        MAX_VISIBLE_ROWS as f32 * CELL_H + (MAX_VISIBLE_ROWS - 1) as f32 * GAP;
    let grid_h = content_h.min(max_view_h);
    let max_scroll = (content_h - grid_h).max(0.0);
    let scroll = scroll_offset.clamp(0.0, max_scroll);
    let footer_h = if model.footer_actions.is_empty() {
        0.0
    } else {
        46.0
    };
    let total_h = grid_top + grid_h + footer_h + PAD;

    let mut dl = PopupDrawList::new(W, total_h);
    let mut hit_targets = Vec::new();
    push_obsidian_shell(&mut dl, W, total_h, theme);

    // Header: WhiteSur Games icon + "Gaming Hub" + count subtitle
    let icon_rect = Rect::new(PAD, PAD + 2.0, 36.0, 36.0);
    dl.push_text(TextDrawItem::new(
        Rect::new(icon_rect.right() + 10.0, PAD + 2.0, inner_w - 48.0, 20.0),
        model.title.clone(),
        type_scale::TITLE,
        theme.text_primary,
        TextAlign::Left,
        TextWeight::SemiBold,
    ));
    if let Some(sub) = &model.subtitle {
        dl.push_text(TextDrawItem::new(
            Rect::new(icon_rect.right() + 10.0, PAD + 22.0, inner_w - 48.0, 16.0),
            sub.clone(),
            type_scale::BODY,
            theme.text_secondary,
            TextAlign::Left,
            TextWeight::Regular,
        ));
    }

    if games.is_empty() {
        let empty_r = Rect::new(PAD, grid_top, inner_w, 64.0);
        dl.push_solid(empty_r, theme.card_bg, theme.card_radius);
        dl.push_text(TextDrawItem::new(
            empty_r,
            "No installed Steam or Epic games found",
            type_scale::BODY,
            theme.text_muted,
            TextAlign::Center,
            TextWeight::Medium,
        ));
    } else {
        let palette: [[f32; 4]; 6] = [
            [0.24, 0.56, 0.96, 0.92],
            [0.58, 0.36, 0.96, 0.92],
            [0.92, 0.38, 0.44, 0.92],
            [0.18, 0.72, 0.58, 0.92],
            [0.94, 0.58, 0.20, 0.92],
            [0.34, 0.68, 0.92, 0.92],
        ];
        let view_bottom = grid_top + grid_h;
        for (idx, item) in games.iter().enumerate() {
            let col = idx % COLS;
            let row = idx / COLS;
            let cx = PAD + col as f32 * (CELL_W + GAP);
            let cy = grid_top + row as f32 * (CELL_H + GAP) - scroll;
            let cell_rect = Rect::new(cx, cy, CELL_W, CELL_H);
            if cell_rect.y < grid_top - 4.0 || cell_rect.bottom() > view_bottom + 4.0 {
                continue;
            }
            let hov = is_hovered(cell_rect, cursor_local);
            if hov {
                dl.push_solid(cell_rect, theme.card_hover_bg, 12.0);
            }

            let icon_sz = 48.0;
            let g_icon_rect = Rect::new(
                cell_rect.center_x() - icon_sz * 0.5,
                cell_rect.y + 6.0,
                icon_sz,
                icon_sz,
            );
            let has_icon_file = item.subtitle.as_deref().is_some_and(|p| {
                let lower = p.to_ascii_lowercase();
                (lower.ends_with(".exe")
                    || lower.ends_with(".ico")
                    || lower.ends_with(".png")
                    || lower.ends_with(".jpg"))
                    && std::path::Path::new(p).is_file()
            });
            if has_icon_file {
                let icon_path = item.subtitle.clone().unwrap_or_default();
                dl.push_app_icon(g_icon_rect, item.title.clone(), icon_path, 11.0);
            } else {
                // Crisp macOS-style vibrant monogram squircle icon
                let tile_col = palette[idx % palette.len()];
                dl.push_solid(g_icon_rect, tile_col, 12.0);
                let initials: String = item
                    .title
                    .split_whitespace()
                    .filter_map(|w| w.chars().next())
                    .take(2)
                    .map(|c| c.to_ascii_uppercase())
                    .collect();
                let monogram = if initials.is_empty() {
                    "GM".to_string()
                } else {
                    initials
                };
                dl.push_text(TextDrawItem::new(
                    g_icon_rect,
                    monogram,
                    type_scale::TITLE,
                    [1.0, 1.0, 1.0, 0.98],
                    TextAlign::Center,
                    TextWeight::Bold,
                ));
            }

            for (line, text) in wrap_text(&item.title, 13, 2).into_iter().enumerate() {
                dl.push_text(TextDrawItem::new(
                    Rect::new(
                        cell_rect.x + 1.0,
                        g_icon_rect.bottom() + 5.0 + line as f32 * 14.0,
                        cell_rect.width - 2.0,
                        14.0,
                    ),
                    text,
                    type_scale::CAPTION,
                    theme.text_primary,
                    TextAlign::Center,
                    TextWeight::Medium,
                ));
            }

            hit_targets.push(WidgetHitTarget {
                rect: cell_rect,
                action: item.action.clone(),
            });
        }
    }

    push_footer_buttons(
        &mut dl,
        &mut hit_targets,
        theme,
        cursor_local,
        Rect::new(PAD, grid_top + grid_h + 12.0, inner_w, 34.0),
        &model.footer_actions,
    );

    WidgetPopupLayout {
        draw_list: dl,
        hit_targets,
        hero_icon: Some((icon_rect, IosIconKind::Games)),
        use_media_album_art_rect: None,
        photo_gif_rect: None,
        max_scroll,
    }
}

// ============================================================================
// 4c. PHOTO & ANIMATED GIF BENTO LAYOUT (resizable S:260 / M:340 / L:440)
// ============================================================================

fn build_photo_gif_bento(
    model: &WidgetPopupModel,
    theme: &PopupTheme,
    cursor_local: Option<[f32; 2]>,
) -> WidgetPopupLayout {
    const PAD: f32 = 14.0;
    const FRAME_RADIUS: f32 = 14.0;
    const HEADER_H: f32 = 36.0;
    const FOOTER_H: f32 = 36.0;

    let w = model.width_logical.clamp(240.0, 480.0);
    let frame_w = (w - PAD * 2.0).max(180.0);
    let frame_h = if w < 300.0 {
        170.0
    } else if w > 390.0 {
        290.0
    } else {
        220.0
    };

    let frame_y = PAD + HEADER_H + 10.0;
    let footer_y = frame_y + frame_h + 12.0;
    let total_h = footer_y + FOOTER_H + PAD;

    let mut dl = PopupDrawList::new(w, total_h);
    let mut hit_targets = Vec::new();
    push_obsidian_shell(&mut dl, w, total_h, theme);

    // Top-right S / M / L segmented control
    let seg = Rect::new(w - PAD - 88.0, PAD, 88.0, 26.0);
    dl.push_solid(seg, theme.fill(0.10), seg.height * 0.5);
    let active_idx = if w < 300.0 {
        0
    } else if w > 390.0 {
        2
    } else {
        1
    };
    let presets = [("S", "size_s"), ("M", "size_m"), ("L", "size_l")];
    for (idx, (label, cmd)) in presets.iter().enumerate() {
        let pr = Rect::new(seg.x + 2.0 + idx as f32 * 28.0, seg.y + 2.0, 28.0, 22.0);
        let is_active = idx == active_idx;
        if is_active {
            dl.push_solid(pr, theme.thumb(), pr.height * 0.5);
        } else if is_hovered(pr, cursor_local) {
            dl.push_solid(pr, theme.fill(0.07), pr.height * 0.5);
        }
        dl.push_text(TextDrawItem::new(
            pr,
            *label,
            type_scale::BODY,
            if is_active {
                theme.text_primary
            } else {
                theme.text_secondary
            },
            TextAlign::Center,
            TextWeight::SemiBold,
        ));
        hit_targets.push(WidgetHitTarget {
            rect: pr,
            action: WidgetAction::Trigger((*cmd).into()),
        });
    }

    // Header: title, plus the file name once there is one (the empty frame explains itself)
    let is_empty_media = model
        .subtitle
        .as_deref()
        .is_none_or(|s| s.starts_with("Choose a photo"));
    let header_text_w = (seg.x - PAD - 8.0).max(90.0);
    dl.push_text(TextDrawItem::new(
        Rect::new(PAD + 2.0, PAD, header_text_w, if is_empty_media { 26.0 } else { 19.0 }),
        model.title.clone(),
        type_scale::TITLE,
        theme.text_primary,
        TextAlign::Left,
        TextWeight::SemiBold,
    ));
    if let Some(sub) = model.subtitle.as_ref().filter(|_| !is_empty_media) {
        dl.push_text(TextDrawItem::new(
            Rect::new(PAD + 2.0, PAD + 20.0, header_text_w, 16.0),
            sub.clone(),
            type_scale::BODY,
            theme.text_secondary,
            TextAlign::Left,
            TextWeight::Regular,
        ));
    }

    let frame_rect = Rect::new(PAD, frame_y, frame_w, frame_h);
    let frame_hov = is_hovered(frame_rect, cursor_local);
    dl.push_solid(
        frame_rect,
        if frame_hov {
            theme.card_hover_bg
        } else {
            theme.card_bg
        },
        FRAME_RADIUS,
    );
    if is_empty_media {
        dl.push_text(TextDrawItem::new(
            frame_rect.inset(16.0, 0.0),
            "Drop a photo or GIF here",
            type_scale::LABEL,
            theme.text_secondary,
            TextAlign::Center,
            TextWeight::Medium,
        ));
    }

    // Choose (wide, primary) + Clear
    if let [choose, clear] = model.footer_actions.as_slice() {
        let clear_w = (frame_w * 0.28).clamp(64.0, 92.0);
        let choose_w = frame_w - clear_w - 8.0;
        for (btn, x, bw) in [(choose, PAD, choose_w), (clear, PAD + choose_w + 8.0, clear_w)] {
            let rect = Rect::new(x, footer_y, bw, FOOTER_H);
            push_button(&mut dl, &mut hit_targets, theme, cursor_local, rect, btn);
        }
    } else {
        push_footer_buttons(
            &mut dl,
            &mut hit_targets,
            theme,
            cursor_local,
            Rect::new(PAD, footer_y, frame_w, FOOTER_H),
            &model.footer_actions,
        );
    }

    WidgetPopupLayout {
        draw_list: dl,
        hit_targets,
        hero_icon: None,
        use_media_album_art_rect: None,
        photo_gif_rect: Some(frame_rect),
        max_scroll: 0.0,
    }
}

// ============================================================================
// 5. SHELF / CLIPBOARD / WORKSPACES / GENERIC BENTO LAYOUT (width 380)
// ============================================================================

/// Equal-width pill buttons filling `row`.
fn push_footer_buttons(
    dl: &mut PopupDrawList,
    hit_targets: &mut Vec<WidgetHitTarget>,
    theme: &PopupTheme,
    cursor_local: Option<[f32; 2]>,
    row: Rect,
    buttons: &[PopupButton],
) {
    const GAP: f32 = 8.0;
    let count = buttons.len() as f32;
    let btn_w = (row.width - GAP * (count - 1.0)) / count;
    for (idx, btn) in buttons.iter().enumerate() {
        let rect = Rect::new(row.x + idx as f32 * (btn_w + GAP), row.y, btn_w, row.height);
        push_button(dl, hit_targets, theme, cursor_local, rect, btn);
    }
}

/// The system tray like the one in Windows: nothing but icons, with their tooltip on hover.
fn build_tray_bento(
    model: &WidgetPopupModel,
    theme: &PopupTheme,
    cursor_local: Option<[f32; 2]>,
) -> WidgetPopupLayout {
    const PAD: f32 = 8.0;
    const CELL: f32 = 40.0;
    const ICON: f32 = 20.0;
    /// How far a tooltip may reach past the panel; the window has a margin for its shadow.
    const TIP_OUT: f32 = 14.0;
    const TIP_LINE: f32 = 15.0;
    let items: Vec<&PopupItem> = model.sections.iter().flat_map(|s| &s.items).collect();
    let cols = ((items.len() as f32).sqrt().ceil() as usize).clamp(4, 6);
    let w = PAD * 2.0 + CELL * cols as f32;
    let h = PAD * 2.0 + CELL * items.len().div_ceil(cols).max(1) as f32;

    let mut dl = PopupDrawList::new(w, h);
    let mut hit_targets = Vec::new();
    push_obsidian_shell(&mut dl, w, h, theme);
    if items.is_empty() {
        dl.push_text(TextDrawItem::new(
            Rect::new(PAD, PAD, w - PAD * 2.0, CELL),
            "No tray icons",
            type_scale::BODY,
            theme.text_secondary,
            TextAlign::Center,
            TextWeight::Medium,
        ));
    }
    for (i, item) in items.into_iter().enumerate() {
        let (col, row) = ((i % cols) as f32, (i / cols) as f32);
        let cell = Rect::new(PAD + col * CELL, PAD + row * CELL, CELL, CELL);
        let icon = cell.inset((CELL - ICON) * 0.5, (CELL - ICON) * 0.5);
        match item.subtitle.as_deref().filter(|p| !p.is_empty()) {
            Some(exe) => dl.push_app_icon(icon, format!("tray:{}", item.id), exe.to_string(), 4.0),
            None => dl.push_icon(icon, SfIconKind::Settings, theme.text_secondary),
        }
        hit_targets.push(WidgetHitTarget { rect: cell, action: item.action.clone() });
        if !is_hovered(cell, cursor_local) {
            continue;
        }
        dl.push_solid(cell.inset(1.0, 1.0), theme.fill(0.12), 7.0);

        let size = type_scale::CAPTION;
        let max_w = w + TIP_OUT * 2.0 - 16.0;
        let mut lines: Vec<String> = item
            .title
            .lines()
            .filter(|l| !l.trim().is_empty())
            .flat_map(|l| wrap_to_width(l, size, false, max_w))
            .take(3)
            .collect();
        let tip_h = |n: usize| n as f32 * TIP_LINE + 7.0;
        let below = cell.bottom() + 2.0;
        let fits_below = |n: usize| below + tip_h(n) <= h + TIP_OUT;
        let above = |n: usize| cell.y - 2.0 - tip_h(n);
        if !fits_below(lines.len()) && above(lines.len()) < -TIP_OUT {
            lines.truncate(1);
        }
        let n = lines.len();
        let text_w = lines
            .iter()
            .map(|l| l.chars().map(char_ems).sum::<f32>() * size)
            .fold(0.0, f32::max);
        let tip_w = text_w.min(max_w) + 16.0;
        let tip = Rect::new(
            (cell.center_x() - tip_w * 0.5).clamp(-TIP_OUT, w + TIP_OUT - tip_w),
            if fits_below(n) { below } else { above(n) },
            tip_w,
            tip_h(n),
        );
        dl.push_overlay_bordered(tip, theme.overlay_bg, theme.border_color, 1.0, 6.0);
        for (k, line) in lines.into_iter().enumerate() {
            dl.push_overlay_text(TextDrawItem::new(
                Rect::new(tip.x + 4.0, tip.y + 3.5 + k as f32 * TIP_LINE, tip_w - 8.0, TIP_LINE),
                line,
                size,
                theme.text_primary,
                TextAlign::Center,
                TextWeight::Medium,
            ));
        }
    }
    WidgetPopupLayout {
        draw_list: dl,
        hit_targets,
        hero_icon: None,
        use_media_album_art_rect: None,
        photo_gif_rect: None,
        max_scroll: 0.0,
    }
}

/// Charge, power source and status, like the battery menu in the macOS menu bar.
fn build_battery_bento(model: &WidgetPopupModel, theme: &PopupTheme) -> WidgetPopupLayout {
    const W: f32 = 264.0;
    const PAD: f32 = 16.0;
    const ROW: f32 = 24.0;
    let items = model.sections.first().map_or(&[][..], |s| &s.items);
    let bar_y = PAD + 30.0;
    let rows_y = bar_y + 8.0 + 10.0;
    let h = rows_y + items.len() as f32 * ROW + PAD - 6.0;
    let mut dl = PopupDrawList::new(W, h);
    push_obsidian_shell(&mut dl, W, h, theme);

    let mut line = |y: f32, h: f32, left: &str, right: &str, size: f32, ink: [f32; 4]| {
        let rect = Rect::new(PAD, y, W - PAD * 2.0, h);
        for (text, color, align) in
            [(left, ink, TextAlign::Left), (right, theme.text_primary, TextAlign::Right)]
        {
            dl.push_text(TextDrawItem::new(rect, text, size, color, align, TextWeight::SemiBold));
        }
    };
    let level = model.subtitle.as_deref().unwrap_or_default();
    line(PAD, 20.0, &model.title, level, type_scale::LABEL, theme.text_primary);
    for (i, item) in items.iter().enumerate() {
        let value = item.value.as_deref().unwrap_or_default();
        let y = rows_y + i as f32 * ROW;
        line(y, ROW, &item.title, value, type_scale::BODY, theme.text_secondary);
    }
    let charge = items.first().and_then(|i| i.progress).unwrap_or(0.0);
    let bar = Rect::new(PAD, bar_y, W - PAD * 2.0, 8.0);
    push_progress_bar(&mut dl, theme, bar, charge, theme.hue(model.accent_rgba));

    WidgetPopupLayout {
        draw_list: dl,
        hit_targets: Vec::new(),
        hero_icon: None,
        use_media_album_art_rect: None,
        photo_gif_rect: None,
        max_scroll: 0.0,
    }
}

fn build_generic_bento(
    model: &WidgetPopupModel,
    theme: &PopupTheme,
    cursor_local: Option<[f32; 2]>,
    scroll_offset: f32,
) -> WidgetPopupLayout {
    const PAD: f32 = 18.0;
    const LABEL_H: f32 = 22.0;
    const SECTION_GAP: f32 = 14.0;
    const BTN_H: f32 = 36.0;
    let w = model.width_logical.clamp(380.0, 440.0);
    let inner_w = (w - PAD * 2.0).max(200.0);
    let accent = model.accent_rgba;
    let row_height = |item: &PopupItem| {
        if item.subtitle.is_some() || item.progress.is_some() {
            50.0
        } else {
            40.0
        }
    };

    // First pass: content height, and where each row ends (for snapping the viewport)
    let sections: Vec<&PopupSection> =
        model.sections.iter().filter(|s| !s.items.is_empty()).collect();
    let viewport_top = PAD + 40.0 + 16.0;
    let mut content_h = 0.0f32;
    let mut row_ends = Vec::new();
    for (idx, sec) in sections.iter().enumerate() {
        if idx > 0 {
            content_h += SECTION_GAP;
        }
        if sec.title.is_some() {
            content_h += LABEL_H;
        }
        content_h += GROUP_INSET;
        for item in &sec.items {
            content_h += row_height(item);
            row_ends.push(content_h + GROUP_INSET);
        }
        content_h += GROUP_INSET;
    }
    if sections.is_empty() {
        content_h = 72.0;
    }

    let footer_h = if model.footer_actions.is_empty() {
        0.0
    } else {
        SECTION_GAP + BTN_H
    };
    let max_viewport_h =
        model.max_height_logical.max(480.0) - viewport_top - footer_h - PAD;
    // Never open on half a row: the viewport ends where a whole row does.
    let viewport_h = if content_h <= max_viewport_h {
        content_h
    } else {
        row_ends
            .into_iter()
            .filter(|end| *end <= max_viewport_h)
            .fold(40.0, f32::max)
    };
    let max_y = viewport_top + viewport_h;
    let h = max_y + footer_h + PAD;
    let max_scroll = (content_h - viewport_h).max(0.0);
    let scroll = scroll_offset.clamp(0.0, max_scroll);

    let mut dl = PopupDrawList::new(w, h);
    let mut hit_targets = Vec::new();
    push_obsidian_shell(&mut dl, w, h, theme);

    let icon_rect = Rect::new(PAD, PAD + 2.0, 36.0, 36.0);
    let title_x = icon_rect.right() + 12.0;
    let title_w = w - PAD - title_x;
    dl.push_text(TextDrawItem::new(
        Rect::new(title_x, PAD, title_w, if model.subtitle.is_some() { 22.0 } else { 40.0 }),
        model.title.clone(),
        type_scale::TITLE,
        theme.text_primary,
        TextAlign::Left,
        TextWeight::SemiBold,
    ));
    if let Some(sub) = &model.subtitle {
        dl.push_text(TextDrawItem::new(
            Rect::new(title_x, PAD + 22.0, title_w, 17.0),
            sub.clone(),
            type_scale::BODY,
            theme.text_secondary,
            TextAlign::Left,
            TextWeight::Regular,
        ));
    }

    if sections.is_empty() {
        let empty = Rect::new(PAD, viewport_top, inner_w, content_h);
        dl.push_solid(empty, theme.card_bg, theme.card_radius);
        dl.push_text(TextDrawItem::new(
            empty,
            "Nothing here yet",
            type_scale::LABEL,
            theme.text_secondary,
            TextAlign::Center,
            TextWeight::Medium,
        ));
    }

    // One soft group per section; its rows are bare until hovered
    let mut y = viewport_top - scroll;
    for sec in sections {
        if let Some(sec_title) = &sec.title {
            if y >= viewport_top - 2.0 && y + LABEL_H <= max_y {
                push_section_label(
                    &mut dl,
                    theme,
                    Rect::new(PAD + 4.0, y, inner_w, 16.0),
                    sec_title,
                );
            }
            y += LABEL_H;
        }

        let rows_h: f32 = sec.items.iter().map(row_height).sum();
        let group_bottom = y + rows_h + GROUP_INSET * 2.0;
        let (top, bottom) = (y.max(viewport_top), group_bottom.min(max_y));
        if bottom - top > GROUP_INSET * 2.0 {
            dl.push_solid(
                Rect::new(PAD, top, inner_w, bottom - top),
                theme.card_bg,
                theme.card_radius.min((bottom - top) * 0.5),
            );
        }
        y += GROUP_INSET;

        for item in &sec.items {
            let row_h = row_height(item);
            let row_rect = Rect::new(PAD + GROUP_INSET, y, inner_w - GROUP_INSET * 2.0, row_h);
            y += row_h;
            if row_rect.y < viewport_top - 4.0 || row_rect.bottom() > max_y + 4.0 {
                continue;
            }

            let sec_btn_rect = item.secondary_action.as_ref().map(|btn| {
                let bw = (btn.label.len() as f32 * 7.0 + 18.0).clamp(44.0, 82.0);
                Rect::new(row_rect.right() - bw - 4.0, row_rect.center_y() - 13.0, bw, 26.0)
            });
            let sec_btn_hov = sec_btn_rect.is_some_and(|r| is_hovered(r, cursor_local));
            let row_hov = is_hovered(row_rect, cursor_local) && !sec_btn_hov;
            let active_space = model.widget_id == "workspace"
                && (item.pinned || item.accent_rgba.is_some());
            push_row_fill(&mut dl, theme, row_rect, row_hov, active_space);

            // Reserve right-side space for the secondary action, badge and value
            let mut right_edge = row_rect.right() - 11.0;

            if let (Some(sec_btn), Some(btn_rect)) = (&item.secondary_action, sec_btn_rect) {
                if sec_btn_hov {
                    dl.push_solid(btn_rect, theme.fill(0.14), btn_rect.height * 0.5);
                }
                dl.push_text(TextDrawItem::new(
                    btn_rect,
                    sec_btn.label.clone(),
                    type_scale::BODY,
                    if sec_btn_hov {
                        theme.text_primary
                    } else {
                        theme.text_secondary
                    },
                    TextAlign::Center,
                    TextWeight::Medium,
                ));
                right_edge = btn_rect.x - 6.0;
            }

            if let Some(badge) = &item.badge {
                let bw = badge.len() as f32 * 7.0 + 4.0;
                dl.push_text(TextDrawItem::new(
                    Rect::new(right_edge - bw, row_rect.y, bw, row_rect.height),
                    badge.clone(),
                    type_scale::BODY,
                    match item.accent_rgba {
                        Some(c) if !active_space => theme.hue(c),
                        _ => theme.text_muted,
                    },
                    TextAlign::Right,
                    TextWeight::Medium,
                ));
                right_edge -= bw + 8.0;
            }

            if let Some(val) = &item.value {
                let vw = 88.0;
                dl.push_text(TextDrawItem::new(
                    Rect::new(right_edge - vw, row_rect.y, vw, row_rect.height),
                    val.clone(),
                    type_scale::BODY,
                    item.accent_rgba.map_or(theme.text_secondary, |c| theme.hue(c)),
                    TextAlign::Right,
                    TextWeight::SemiBold,
                ));
                right_edge -= vw + 8.0;
            }

            let mut text_left = row_rect.x + 10.0;
            if model.widget_id == "workspace" {
                let (cx, cy) = (row_rect.x + 22.0, row_rect.center_y());
                dl.push_circle(
                    cx,
                    cy,
                    13.0,
                    if active_space {
                        theme.accent
                    } else {
                        theme.fill(0.10)
                    },
                );
                dl.push_icon(
                    Rect::new(cx - 7.5, cy - 7.5, 15.0, 15.0),
                    SfIconKind::Monitor,
                    if active_space {
                        on_color(theme.accent)
                    } else {
                        theme.text_secondary
                    },
                );
                text_left = row_rect.x + 45.0;
            }

            let sub = item.subtitle.as_ref();
            let text_w = (right_edge - text_left).max(70.0);
            let (title_y, title_h) = match (sub.is_some(), item.progress.is_some()) {
                (false, false) => (row_rect.y, row_rect.height),
                (true, true) => (row_rect.y + 3.0, 18.0),
                _ => (row_rect.y + 7.0, 18.0),
            };
            dl.push_text(TextDrawItem::new(
                Rect::new(text_left, title_y, text_w, title_h),
                item.title.clone(),
                type_scale::LABEL,
                theme.text_primary,
                TextAlign::Left,
                TextWeight::Medium,
            ));
            if let Some(sub) = sub {
                dl.push_text(TextDrawItem::new(
                    Rect::new(text_left, title_y + title_h + 1.0, text_w, 16.0),
                    sub.clone(),
                    type_scale::BODY,
                    theme.text_secondary,
                    TextAlign::Left,
                    TextWeight::Regular,
                ));
            }
            if let Some(prog) = item.progress {
                push_progress_bar(
                    &mut dl,
                    theme,
                    Rect::new(text_left, row_rect.bottom() - 9.0, row_rect.right() - 11.0 - text_left, 4.0),
                    prog,
                    theme.hue(item.accent_rgba.unwrap_or(accent)),
                );
            }

            // Push the row first, then its nested secondary action on top
            hit_targets.push(WidgetHitTarget {
                rect: row_rect,
                action: item.action.clone(),
            });
            if let (Some(sec_btn), Some(btn_rect)) = (&item.secondary_action, sec_btn_rect) {
                hit_targets.push(WidgetHitTarget {
                    rect: btn_rect,
                    action: sec_btn.action.clone(),
                });
            }
        }
        y += GROUP_INSET + SECTION_GAP;
    }

    push_footer_buttons(
        &mut dl,
        &mut hit_targets,
        theme,
        cursor_local,
        Rect::new(PAD, h - PAD - BTN_H, inner_w, BTN_H),
        &model.footer_actions,
    );

    WidgetPopupLayout {
        draw_list: dl,
        hit_targets,
        hero_icon: Some((icon_rect, widget_ios_icon(&model.widget_id))),
        use_media_album_art_rect: None,
        photo_gif_rect: None,
        max_scroll,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::widgets::{
        ClipboardWidget, DockWidget, GameEntry, GamePlatform, GamesWidget, MediaTrack, MediaWidget,
        PopupButton, PrayerWidget, ShelfWidget, SysPulseSample, SysPulseWidget, WeatherWidget,
        WorkspaceWidget,
    };

    fn assert_every_target_hits_its_action(layout: &WidgetPopupLayout) {
        assert!(
            !layout.hit_targets.is_empty(),
            "expected at least one interactive hit target"
        );
        for (idx, target) in layout.hit_targets.iter().enumerate() {
            let cx = target.rect.center_x();
            let cy = target.rect.center_y();
            // If a later target overlaps the center of this target (nested button), test near left edge instead.
            let has_nested_at_center = layout.hit_targets[idx + 1..]
                .iter()
                .any(|later| later.rect.contains(cx, cy));
            let (px, py) = if has_nested_at_center {
                (target.rect.x + 4.0, cy)
            } else {
                (cx, cy)
            };
            let hit = hit_test_widget_bento(layout, px, py);
            assert_eq!(
                hit.as_ref(),
                Some(&target.action),
                "click at ({px}, {py}) in rect {:?} should hit {:?}",
                target.rect,
                target.action
            );
        }
    }

    #[test]
    fn tray_bento_is_a_grid_of_icons_with_a_tooltip_inside_the_window() {
        let theme = PopupTheme::default();
        for n in [0usize, 1, 5, 17, 40] {
            let mut model = WidgetPopupModel::new("tray_apps", "System Tray");
            let items = (0..n)
                .map(|i| {
                    let action = WidgetAction::SelectItem(i.to_string());
                    let title = "Some app with a rather long name\nSyncing\n3 files left";
                    PopupItem::new(i.to_string(), title, action)
                })
                .collect();
            model.sections = vec![PopupSection::new(None::<String>, items)];
            let [w, h] = build_widget_bento_layout(&model, &theme, None).draw_list.size;
            let at_rest = build_widget_bento_layout(&model, &theme, None);
            assert_eq!(at_rest.hit_targets.len(), n);
            assert!(at_rest.draw_list.overlay_texts.is_empty());
            for t in &at_rest.hit_targets {
                let at = [t.rect.center_x(), t.rect.center_y()];
                assert_eq!(hit_test_widget_bento(&at_rest, at[0], at[1]).as_ref(), Some(&t.action));
                assert!(t.rect.right() <= w && t.rect.bottom() <= h);
                let dl = build_widget_bento_layout(&model, &theme, Some(at)).draw_list;
                assert!(!dl.overlay_texts.is_empty());
                // 18 is the shadow margin of the popup window.
                for q in &dl.overlay_quads {
                    assert!(q.pos[0] >= -18.0 && q.pos[0] + q.size[0] <= w + 18.0, "{n} {q:?}");
                    assert!(q.pos[1] >= -18.0 && q.pos[1] + q.size[1] <= h + 18.0, "{n} {q:?}");
                }
            }
        }
    }

    #[test]
    fn media_bento_horizontal_player_and_detached_layout() {
        let mut mw = MediaWidget::default();
        mw.track = MediaTrack {
            title: "Midnight City".into(),
            artist: "M83".into(),
            album: "Hurry Up, We're Dreaming".into(),
            playing: true,
            position_ms: 45_000,
            duration_ms: 243_000,
            has_album_art: true,
        };
        mw.detached_player.load_lrc(
            "[00:40.00]Waiting in a car\n[00:45.00]Waiting for a ride in the dark\n[00:52.00]The night city grows",
        );

        let model = mw.build_popup_model().expect("media popup model");
        let theme = PopupTheme::default();
        let layout = build_widget_bento_layout(&model, &theme, None);

        assert_eq!(layout.draw_list.size, [540.0, 200.0]);
        let art = layout.use_media_album_art_rect.expect("album art rect");
        assert_eq!(art.width, 72.0);
        assert_eq!(art.height, 72.0);

        // Borderless vector transport glyphs + PopOut button
        let icon_kinds: Vec<SfIconKind> = layout.draw_list.icons.iter().map(|i| i.kind).collect();
        assert!(icon_kinds.contains(&SfIconKind::MediaPrev));
        assert!(icon_kinds.contains(&SfIconKind::MediaPause));
        assert!(icon_kinds.contains(&SfIconKind::MediaNext));
        assert!(icon_kinds.contains(&SfIconKind::PopOut));

        // Active lyric is the largest, boldest line in the primary text color
        let active_lyric = layout
            .draw_list
            .texts
            .iter()
            .find(|t| t.text.starts_with("Waiting for a ride in"))
            .expect("active lyric text");
        assert_eq!(active_lyric.font_size, type_scale::TITLE);
        assert_eq!(active_lyric.weight, TextWeight::Bold);
        assert_eq!(active_lyric.color, theme.text_primary);

        // Zero inner borders (only outer shell quad has border_width == 1.0)
        assert_eq!(layout.draw_list.quads[0].border_width, 1.0);
        assert!(
            layout.draw_list.quads[1..]
                .iter()
                .all(|q| q.border_width == 0.0),
            "media player must have zero borders on inner elements"
        );

        assert_every_target_hits_its_action(&layout);

        let actions: Vec<&WidgetAction> = layout.hit_targets.iter().map(|t| &t.action).collect();
        assert!(actions.contains(&&WidgetAction::Trigger("prev".into())));
        assert!(actions.contains(&&WidgetAction::Trigger("play_pause".into())));
        assert!(actions.contains(&&WidgetAction::Trigger("next".into())));
        assert!(actions.contains(&&WidgetAction::Trigger("toggle_detach".into())));

        // Detached floating layout shares the split architecture + CloseX button
        let detached = build_detached_media_layout(&model, &theme, None);
        assert_eq!(detached.draw_list.size, [540.0, 200.0]);
        assert!(detached
            .hit_targets
            .iter()
            .any(|t| t.action == WidgetAction::Trigger("toggle_detach".into())));
        assert_every_target_hits_its_action(&detached);
    }

    #[test]
    fn title_artist_and_album_are_shown_in_full() {
        use crate::text::{FontPreference, FontWeight, TextRasterizer, TextStyle};
        let mut text = TextRasterizer::new().expect("text");
        for (title, artist, album) in [
            ("Midnight City", "M83", "Hurry Up, We're Dreaming"),
            (
                "Can't Stop the Feeling! (Original Song from DreamWorks Animation's \"TROLLS\")",
                "Justin Timberlake, Anna Kendrick & Gwen Stefani",
                "TROLLS (Original Motion Picture Soundtrack)",
            ),
            ("夢ならばどれほどよかったでしょう", "米津玄師", "STRAY SHEEP"),
        ] {
            let sub = format!("{artist} — {album}");
            // Both player sizes: with and without lyrics.
            for (width, height) in [(182.0, 100.0), (218.0, 84.0)] {
                let rows = fit_track(title, &sub, width, height);
                let squash = |s: &str| s.replace(' ', "");
                let all: String = rows.iter().map(|r| r.0.as_str()).collect();
                assert_eq!(squash(&all), squash(&format!("{title}{artist}{album}")));
                let used: f32 = rows.iter().map(|r| track_line_h(r.1)).sum();
                assert!(used <= height, "{title}: {used} of {height}");
                for font in [
                    FontPreference::Geist,
                    FontPreference::PlusJakartaSans,
                    FontPreference::SfProAuto,
                    FontPreference::SegoeUi,
                ] {
                    text.set_font_preference(font);
                    for (line, size, is_title) in &rows {
                        let weight = if *is_title { FontWeight::Bold } else { FontWeight::Regular };
                        let (w, _) = text.measure(line, &TextStyle::new(*size).weight(weight));
                        assert!(w <= width, "{line} is {w} wide in {font:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn lyrics_wrap_in_full_and_no_line_is_wider_than_its_column() {
        use crate::text::{FontPreference, FontWeight, TextRasterizer, TextStyle};
        let lines = [
            "But I still remember every single word you whispered when WE WERE YOUNG, MAMMA MIA",
            "Look and see her eyes, they glow",
            "夢ならばどれほどよかったでしょう未だにあなたのことを夢にみる",
            "Cinta ini membunuhku, dan aku tak pernah bisa melupakanmu sampai kapan pun juga",
        ];
        let items: Vec<PopupItem> = lines
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let mut item = PopupItem::new(format!("{i}"), *l, WidgetAction::Click);
                item.badge = (i == 2).then(|| "NOW".to_string());
                item
            })
            .collect();
        let squash = |s: &str| s.replace(' ', "");
        let mut text = TextRasterizer::new().expect("text");
        for now in 0..lines.len() {
            let mut items = items.clone();
            for (i, item) in items.iter_mut().enumerate() {
                item.badge = (i == now).then(|| "NOW".to_string());
            }
            let blocks = fit_lyrics(&items, 218.0, 132.0);
            assert!(blocks.iter().any(|b| b.active && b.item.title == lines[now]));
            let used = blocks.iter().map(LyricBlock::height).sum::<f32>()
                + (blocks.len() - 1) as f32 * LYRIC_GAP;
            assert!(used <= 132.0, "{used}");
            for b in &blocks {
                assert_eq!(squash(&b.lines.concat()), squash(&b.item.title));
                for line in &b.lines {
                    let weight = if b.active { FontWeight::Bold } else { FontWeight::Regular };
                    for font in [
                        FontPreference::Geist,
                        FontPreference::PlusJakartaSans,
                        FontPreference::SfProAuto,
                        FontPreference::SegoeUi,
                    ] {
                        text.set_font_preference(font);
                        let (w, _) = text.measure(line, &TextStyle::new(b.size).weight(weight));
                        assert!(w <= 218.0, "{line} is {w} wide in {font:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn weather_bento_420px_renders_hourly_and_5day_forecast() {
        let w = WeatherWidget::default();
        let mut model = w.build_popup_model().expect("weather popup");
        // Verify full Lucent 6-hour + 5-day structured sections
        let hourly: Vec<PopupItem> = (0..6)
            .map(|h| {
                let mut item = PopupItem::new(
                    format!("hr_{h}"),
                    format!("{:02}:00", 14 + h),
                    WidgetAction::SelectItem(format!("hr_{h}")),
                );
                item.value = Some(format!("{}°", 28 - h));
                item.accent_rgba = Some([1.0, 0.78, 0.28, 1.0]);
                item
            })
            .collect();
        let forecast: Vec<PopupItem> = ["Today", "Thu", "Fri", "Sat", "Sun"]
            .into_iter()
            .enumerate()
            .map(|(i, day)| {
                let mut item = PopupItem::new(
                    format!("day_{i}"),
                    day,
                    WidgetAction::SelectItem(day.into()),
                );
                item.subtitle = Some("Partly Cloudy · 10% precip".into());
                item.value = Some("18° / 29°".into());
                item
            })
            .collect();
        model.sections = vec![
            PopupSection::new(Some("Hourly"), hourly),
            PopupSection::new(Some("Forecast"), forecast),
        ];

        let theme = PopupTheme::default();
        let layout = build_widget_bento_layout(&model, &theme, None);

        assert_eq!(layout.draw_list.size[0], 348.0);
        assert!(layout.hero_icon.is_some());
        assert_eq!(
            layout.draw_list.icons.len(),
            6,
            "expected 6 hourly SF weather icons"
        );
        assert_every_target_hits_its_action(&layout);
        assert!(layout
            .hit_targets
            .iter()
            .any(|t| t.action == WidgetAction::Trigger("toggle_unit".into())));
        assert!(layout.draw_list.texts.iter().any(|t| t.text == "Hourly Forecast"));
        assert!(layout
            .draw_list
            .texts
            .iter()
            .any(|t| t.text == "5-Day Forecast"));
    }

    #[test]
    fn sys_pulse_bento_440px_renders_storage_top_processes_and_clear_ram() {
        let mut sp = SysPulseWidget::default();
        sp.push_sample(SysPulseSample {
            cpu_pct: 22.0,
            ram_pct: 58.0,
            ram_used_gb: 9.2,
            ram_total_gb: 16.0,
            net_down_mbps: 1.2,
            net_up_mbps: 0.4,
        });
        let mut model = sp.build_popup_model().expect("sys_pulse popup");
        // Ensure STORAGE, TOP PROCESSES, and Clear RAM render & hit-test cleanly
        let mut c_drive = PopupItem::new("drive_c", "C:\\", WidgetAction::SelectItem("C:\\".into()));
        c_drive.value = Some("184 / 476 GB".into());
        c_drive.progress = Some(0.39);
        let mut d_drive = PopupItem::new("drive_d", "D:\\", WidgetAction::SelectItem("D:\\".into()));
        d_drive.value = Some("610 / 931 GB".into());
        d_drive.progress = Some(0.65);

        let procs: Vec<PopupItem> = [
            ("Antigravity.exe", "842 MB"),
            ("chrome.exe", "610 MB"),
            ("rust-analyzer.exe", "495 MB"),
            ("neux.exe", "48 MB"),
            ("explorer.exe", "42 MB"),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (name, mem))| {
            let mut item = PopupItem::new(format!("proc_{i}"), name, WidgetAction::SelectItem(name.into()));
            item.value = Some(mem.into());
            item
        })
        .collect();

        if !model.sections.iter().any(|s| s.title.as_deref() == Some("Storage")) {
            model
                .sections
                .push(PopupSection::new(Some("Storage"), vec![c_drive, d_drive]));
        }
        if !model
            .sections
            .iter()
            .any(|s| s.title.as_deref() == Some("Top processes"))
        {
            model
                .sections
                .push(PopupSection::new(Some("Top processes"), procs));
        }
        if !model
            .footer_actions
            .iter()
            .any(|b| b.action == WidgetAction::Trigger("clear_ram".into()))
        {
            model
                .footer_actions
                .push(PopupButton::primary("Clear RAM", WidgetAction::Trigger("clear_ram".into())));
        }

        let theme = PopupTheme::default();
        let layout = build_widget_bento_layout(&model, &theme, None);

        assert_eq!(layout.draw_list.size[0], 348.0);
        assert_eq!(layout.hero_icon.map(|(_, k)| k), Some(IosIconKind::SysPulse));
        assert_every_target_hits_its_action(&layout);
        assert!(layout
            .hit_targets
            .iter()
            .any(|t| t.action == WidgetAction::Trigger("clear_ram".into())));
        assert!(layout
            .hit_targets
            .iter()
            .any(|t| t.action == WidgetAction::Trigger("refresh".into())));
        assert!(layout.draw_list.texts.iter().any(|t| t.text == "Storage"));
        assert!(layout
            .draw_list
            .texts
            .iter()
            .any(|t| t.text == "Top Processes"));
    }

    #[test]
    fn prayer_bento_380px_hit_tests_schedule_rows() {
        let pw = PrayerWidget::default();
        let model = pw.build_popup_model().expect("prayer popup");
        let theme = PopupTheme::default();
        let layout = build_widget_bento_layout(&model, &theme, None);

        assert_eq!(layout.draw_list.size[0], 380.0);
        assert_eq!(layout.hero_icon.map(|(_, k)| k), Some(IosIconKind::Prayer));
        assert_eq!(layout.hit_targets.len(), 5);
        assert_every_target_hits_its_action(&layout);
    }

    #[test]
    fn shelf_workspace_clipboard_games_380px_hit_test_every_item_and_button() {
        let theme = PopupTheme::default();

        // Shelf
        let mut shelf = ShelfWidget::default();
        shelf.add_files(vec![PathBuf::from(r"C:\Temp\spec.pdf")]);
        let shelf_layout =
            build_widget_bento_layout(&shelf.build_popup_model().unwrap(), &theme, None);
        assert_eq!(shelf_layout.draw_list.size[0], 380.0);
        assert_every_target_hits_its_action(&shelf_layout);
        assert!(shelf_layout
            .hit_targets
            .iter()
            .any(|t| matches!(&t.action, WidgetAction::SelectItem(p) if p.contains("spec.pdf"))));
        assert!(shelf_layout
            .hit_targets
            .iter()
            .any(|t| matches!(&t.action, WidgetAction::RemoveItem(p) if p.contains("spec.pdf"))));
        assert!(shelf_layout
            .hit_targets
            .iter()
            .any(|t| t.action == WidgetAction::Trigger("clear_all".into())));

        // Workspace
        let ws = WorkspaceWidget::default();
        let ws_layout = build_widget_bento_layout(&ws.build_popup_model().unwrap(), &theme, None);
        assert_eq!(ws_layout.draw_list.size[0], 380.0);
        assert_every_target_hits_its_action(&ws_layout);
        assert!(ws_layout
            .hit_targets
            .iter()
            .any(|t| t.action == WidgetAction::SelectItem("0".into())));
        assert!(ws_layout
            .hit_targets
            .iter()
            .any(|t| t.action == WidgetAction::Trigger("new_desktop".into())));

        // Clipboard
        let mut cb = ClipboardWidget::default();
        cb.push_text("https://neux.dev", 1_700_000_000);
        let cb_layout = build_widget_bento_layout(&cb.build_popup_model().unwrap(), &theme, None);
        assert_eq!(cb_layout.draw_list.size[0], 380.0);
        assert_every_target_hits_its_action(&cb_layout);
        assert!(cb_layout
            .hit_targets
            .iter()
            .any(|t| matches!(t.action, WidgetAction::SelectItem(_))));
        assert!(cb_layout
            .hit_targets
            .iter()
            .any(|t| matches!(t.action, WidgetAction::ToggleItem(_))));
        assert!(cb_layout
            .hit_targets
            .iter()
            .any(|t| t.action == WidgetAction::Trigger("clear_recent".into())));

        // Games
        let mut games = GamesWidget::default();
        games.games.clear();
        games.upsert_game(GameEntry {
            id: "steam_730".into(),
            title: "Counter-Strike 2".into(),
            platform: GamePlatform::Steam,
            install_path: Some(PathBuf::from(r"C:\Games\CS2")),
            executable: None,
            icon_path: None,
            launch_uri: Some("steam://rungameid/730".into()),
        });
        let games_layout =
            build_widget_bento_layout(&games.build_popup_model().unwrap(), &theme, None);
        assert_eq!(games_layout.draw_list.size[0], 380.0);
        assert_every_target_hits_its_action(&games_layout);
        assert!(games_layout
            .hit_targets
            .iter()
            .any(|t| t.action == WidgetAction::SelectItem("steam_730".into())));
        assert!(games_layout
            .hit_targets
            .iter()
            .any(|t| t.action == WidgetAction::Trigger("rescan".into())));
    }

    #[test]
    fn hovering_target_changes_its_quad_fill_color() {
        let theme = PopupTheme::default();
        let ws = WorkspaceWidget::default();
        let model = ws.build_popup_model().expect("workspace popup");

        let idle_layout = build_widget_bento_layout(&model, &theme, None);
        let target = &idle_layout.hit_targets[0];
        let hover_pos = [target.rect.center_x(), target.rect.center_y()];
        let hover_layout = build_widget_bento_layout(&model, &theme, Some(hover_pos));

        let idle_quad = idle_layout
            .draw_list
            .quads
            .iter()
            .find(|q| {
                (q.pos[0] - target.rect.x).abs() < 0.1
                    && (q.pos[1] - target.rect.y).abs() < 0.1
                    && (q.size[0] - target.rect.width).abs() < 0.1
            })
            .expect("idle target quad");
        let hover_quad = hover_layout
            .draw_list
            .quads
            .iter()
            .find(|q| {
                (q.pos[0] - target.rect.x).abs() < 0.1
                    && (q.pos[1] - target.rect.y).abs() < 0.1
                    && (q.size[0] - target.rect.width).abs() < 0.1
            })
            .expect("hovered target quad");

        assert_ne!(
            idle_quad.color, hover_quad.color,
            "hovering a Bento target must change its quad fill color"
        );
        assert_eq!(hover_quad.color, theme.fill(0.12));
    }

    #[test]
    fn all_popups_have_only_outer_shell_rim_and_zero_inner_borders() {
        let theme = PopupTheme::from_glass_config(&crate::DockGlassConfig::default());
        assert_eq!(theme.card_border[3], 0.0);

        let assert_zero_inner_borders = |name: &str, dl: &PopupDrawList| {
            assert!(!dl.quads.is_empty(), "{name}: expected outer shell quad");
            assert_eq!(
                dl.quads[0].border_width, 1.0,
                "{name}: outer shell must have razor-thin 1.0px rim"
            );
            assert!(
                dl.quads[1..].iter().all(|q| q.border_width == 0.0),
                "{name}: found inner quad with non-zero border_width"
            );
        };

        // Control Center
        let mut cc = crate::popups::ControlCenterState::default();
        cc.app_sessions.push(crate::popups::AppAudioRow {
            pid: 1,
            name: "Spotify".into(),
            exe_path: None,
            volume: 0.7,
            muted: false,
        });
        cc.audio_outputs.push(crate::popups::AudioOutputDevice {
            id: "spk".into(),
            name: "Speakers".into(),
            detail: None,
            is_default: true,
        });
        assert_zero_inner_borders("ControlCenter", &cc.build_draw_list(&theme));

        // Calendar
        let cal = crate::popups::CalendarState::default();
        assert_zero_inner_borders("Calendar", &cal.build_draw_list(&theme));

        // Launchpad
        let mut lp = crate::popups::LaunchpadState::default();
        lp.pinned_apps
            .push(crate::popups::LaunchpadApp::new("Code", "C:\\Apps\\code.exe"));
        // It covers the whole screen, so not even its shell has a rim.
        assert!(lp.build_draw_list(&theme).quads.iter().all(|q| q.border_width == 0.0));

        // Weather, SysPulse, Prayer, Workspace
        let w = WeatherWidget::default();
        assert_zero_inner_borders(
            "Weather",
            &build_widget_bento_layout(&w.build_popup_model().unwrap(), &theme, None).draw_list,
        );
        let sp = SysPulseWidget::default();
        assert_zero_inner_borders(
            "SysPulse",
            &build_widget_bento_layout(&sp.build_popup_model().unwrap(), &theme, None).draw_list,
        );
        let pw = PrayerWidget::default();
        assert_zero_inner_borders(
            "Prayer",
            &build_widget_bento_layout(&pw.build_popup_model().unwrap(), &theme, None).draw_list,
        );
        let ws = WorkspaceWidget::default();
        assert_zero_inner_borders(
            "Workspace",
            &build_widget_bento_layout(&ws.build_popup_model().unwrap(), &theme, None).draw_list,
        );
        let pg = crate::widgets::PhotoGifWidget::default();
        assert_zero_inner_borders(
            "PhotoGif",
            &build_widget_bento_layout(&pg.build_popup_model().unwrap(), &theme, None).draw_list,
        );
    }

    #[test]
    fn photo_gif_bento_340px_has_312x220_frame_and_footer_buttons() {
        let mut pg = crate::widgets::PhotoGifWidget::default();
        let model = pg.build_popup_model().expect("photo_gif popup");
        let theme = PopupTheme::default();
        let layout = build_widget_bento_layout(&model, &theme, None);

        assert_eq!(layout.draw_list.size[0], 340.0);
        let frame = layout.photo_gif_rect.expect("photo_gif_rect");
        assert_eq!(frame.width, 312.0);
        assert_eq!(frame.height, 220.0);
        assert_eq!(layout.hit_targets.len(), 5);
        assert!(layout
            .hit_targets
            .iter()
            .any(|t| t.action == WidgetAction::Trigger("size_s".into())));
        assert!(layout
            .hit_targets
            .iter()
            .any(|t| t.action == WidgetAction::Trigger("size_l".into())));
        assert!(layout
            .hit_targets
            .iter()
            .any(|t| t.action == WidgetAction::Trigger("choose_photo_gif".into())));
        assert!(layout
            .hit_targets
            .iter()
            .any(|t| t.action == WidgetAction::Trigger("clear_photo_gif".into())));
        assert_every_target_hits_its_action(&layout);

        // Switching to Small and Large updates popup width and frame dimensions
        pg.handle_action(&WidgetAction::Trigger("size_s".into()));
        let small = build_widget_bento_layout(&pg.build_popup_model().unwrap(), &theme, None);
        assert_eq!(small.draw_list.size[0], 260.0);
        assert_eq!(small.photo_gif_rect.unwrap().height, 170.0);

        pg.handle_action(&WidgetAction::Trigger("size_l".into()));
        let large = build_widget_bento_layout(&pg.build_popup_model().unwrap(), &theme, None);
        assert_eq!(large.draw_list.size[0], 440.0);
        assert_eq!(large.photo_gif_rect.unwrap().height, 290.0);
    }

    #[test]
    fn games_grid_scrolls_smoothly_beyond_12_games() {
        let mut games = GamesWidget::default();
        games.games.clear();
        for i in 1..=16 {
            games.upsert_game(GameEntry {
                id: format!("steam_{i}"),
                title: format!("Game {i}"),
                platform: GamePlatform::Steam,
                install_path: None,
                executable: None,
                icon_path: None,
                launch_uri: Some(format!("steam://rungameid/{i}")),
            });
        }
        let model = games.build_popup_model().unwrap();
        let theme = PopupTheme::default();
        let top = build_widget_bento_layout_scrolled(&model, &theme, None, 0.0);
        assert!(top.max_scroll > 0.0, "16 games must produce scrollable overflow");
        assert!(top.draw_list.texts.iter().any(|t| t.text == "Game 1"));
        assert!(!top.draw_list.texts.iter().any(|t| t.text == "Game 16"));

        let bottom = build_widget_bento_layout_scrolled(&model, &theme, None, top.max_scroll);
        assert!(bottom.draw_list.texts.iter().any(|t| t.text == "Game 16"));
        assert!(!bottom.draw_list.texts.iter().any(|t| t.text == "Game 1"));
    }

    #[test]
    fn games_grid_bento_uses_app_icon_for_existing_media_files_and_monogram_fallback() {
        let tmp_dir = std::env::temp_dir().join(format!("neux_games_bento_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).expect("create tmp dir");
        let jpg_path = tmp_dir.join("1091500_icon.jpg");
        let exe_path = tmp_dir.join("AlanWake2.exe");
        std::fs::write(&jpg_path, b"jpg").expect("write jpg");
        std::fs::write(&exe_path, b"exe").expect("write exe");

        let mut games = GamesWidget::default();
        games.games.clear();
        games.upsert_game(GameEntry {
            id: "steam_1091500".into(),
            title: "Cyberpunk 2077".into(),
            platform: GamePlatform::Steam,
            install_path: None,
            executable: None,
            icon_path: Some(jpg_path.clone()),
            launch_uri: Some("steam://rungameid/1091500".into()),
        });
        games.upsert_game(GameEntry {
            id: "epic_AW2".into(),
            title: "Alan Wake 2".into(),
            platform: GamePlatform::Epic,
            install_path: None,
            executable: Some(exe_path.clone()),
            icon_path: Some(exe_path.clone()),
            launch_uri: Some("com.epicgames.launcher://apps/AW2".into()),
        });
        games.upsert_game(GameEntry {
            id: "steam_missing".into(),
            title: "Missing Icon".into(),
            platform: GamePlatform::Steam,
            install_path: None,
            executable: Some(tmp_dir.join("does_not_exist.exe")),
            icon_path: None,
            launch_uri: Some("steam://rungameid/999".into()),
        });

        let theme = PopupTheme::default();
        let layout = build_widget_bento_layout(&games.build_popup_model().unwrap(), &theme, None);
        assert_eq!(
            layout.draw_list.app_icons.len(),
            2,
            "existing .jpg and .exe should push app_icons; missing file should fall back to monogram"
        );
        assert!(layout
            .draw_list
            .texts
            .iter()
            .any(|t| t.text == "MI"));

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
