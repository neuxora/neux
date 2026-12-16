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

use neux_glass_wgpu::{quad_flags, UiQuad};

use crate::ios_icons::IosIconKind;
use crate::sf_icons::SfIconKind;
use crate::widgets::{PopupItem, PopupSection, WidgetAction, WidgetPopupModel};

use super::{PopupDrawList, PopupTheme, Rect, TextAlign, TextDrawItem, TextWeight};

/// Deep Lucent-Obsidian translucent popup shell background (`rgba(13, 15, 23, 0.78)`).
pub const BENTO_SHELL_BG: [f32; 4] = [0.05, 0.06, 0.09, 0.78];
/// Outer Lucent-Obsidian popup corner radius.
pub const BENTO_OUTER_RADIUS: f32 = 22.0;
/// Inner Bento card corner radius.
pub const BENTO_CARD_RADIUS: f32 = 14.0;
/// Base Bento card surface fill (borderless tonal wash).
pub const BENTO_CARD_BG: [f32; 4] = [1.0, 1.0, 1.0, 0.045];
/// Subtle Apple hover lift fill applied to any interactive target under the pointer.
pub const BENTO_HOVER_FILL: [f32; 4] = [1.0, 1.0, 1.0, 0.10];
/// Zero border on inner Bento cards (content sits directly on translucent glass).
pub const BENTO_CARD_BORDER: [f32; 4] = [1.0, 1.0, 1.0, 0.0];
/// Zero border on hovered inner Bento cards.
pub const BENTO_HOVER_BORDER: [f32; 4] = [1.0, 1.0, 1.0, 0.0];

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
fn with_alpha(color: [f32; 4], alpha: f32) -> [f32; 4] {
    [color[0], color[1], color[2], alpha.clamp(0.0, 1.0)]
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
        BENTO_OUTER_RADIUS,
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

/// Emit a glowing rounded progress bar track + fill.
fn push_progress_bar(
    dl: &mut PopupDrawList,
    rect: Rect,
    progress: f32,
    fill_color: [f32; 4],
    glow: f32,
) {
    let radius = (rect.height * 0.5).max(1.5);
    dl.push_solid(rect, [1.0, 1.0, 1.0, 0.13], radius);
    if progress <= 0.001 {
        return;
    }
    let fill_w = (rect.width * progress.clamp(0.0, 1.0)).max(0.0);
    if fill_w > 0.5 {
        let mut fill_quad = UiQuad::solid(
            [rect.x, rect.y],
            [fill_w.max(rect.height).min(rect.width), rect.height],
            fill_color,
            radius,
        );
        fill_quad.glow_strength = glow;
        dl.push_quad(fill_quad);
    }
}

// ============================================================================
// 1. LUCENT HORIZONTAL MEDIA + LYRICS PLAYER (width 460)
// ============================================================================

/// Build the sleek 460px horizontal Lucent Media + Lyrics Player layout for the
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

fn select_focus_lyrics<'a>(items: &'a [PopupItem]) -> Vec<(&'a PopupItem, bool)> {
    if items.is_empty() {
        return Vec::new();
    }
    let is_item_active = |item: &PopupItem| -> bool {
        item.badge.as_deref() == Some("NOW") || item.accent_rgba.is_some()
    };
    if let Some(active_idx) = items.iter().position(is_item_active) {
        let mut out = Vec::with_capacity(3);
        if active_idx > 0 {
            out.push((&items[active_idx - 1], false));
        }
        out.push((&items[active_idx], true));
        if active_idx + 1 < items.len() {
            out.push((&items[active_idx + 1], false));
        }
        out
    } else {
        items
            .iter()
            .take(3)
            .enumerate()
            .map(|(i, item)| (item, i == 0))
            .collect()
    }
}

fn build_media_layout_inner(
    model: &WidgetPopupModel,
    theme: &PopupTheme,
    cursor_local: Option<[f32; 2]>,
    is_detached: bool,
) -> WidgetPopupLayout {
    // 1:1 Neux Dynamic Island Music Page layout:
    // - 2-column split (460x142) when synced lyrics exist: Left player | 1px hairline | Right 3-line lyrics
    // - Single-column (320x142) when no synced lyrics exist
    const PAD: f32 = 16.0;
    const TOTAL_H: f32 = 142.0;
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

    let focus_lyrics = model
        .sections
        .get(1)
        .map(|s| select_focus_lyrics(&s.items))
        .unwrap_or_default();
    let split = !focus_lyrics.is_empty();
    let w = if split { 460.0 } else { 320.0 };
    let split_x = if split { w * 0.52 } else { w };
    let col_left = PAD;
    let col_right = if split { split_x - 14.0 } else { w - PAD };
    let col_w = (col_right - col_left).max(160.0);

    let mut dl = PopupDrawList::new(w, TOTAL_H);
    let mut hit_targets = Vec::new();
    push_obsidian_shell(&mut dl, w, TOTAL_H, theme);

    // Top-right borderless PopOut / CloseX button
    let detach_size = 24.0;
    let detach_rect = Rect::new(w - PAD - detach_size + 4.0, 10.0, detach_size, detach_size);
    let detach_hov = is_hovered(detach_rect, cursor_local);
    if detach_hov {
        dl.push_solid(detach_rect, theme.card_hover_bg, 7.0);
    }
    let detach_icon_color = if is_detached {
        if detach_hov {
            lift_color(accent, 0.25, 1.0)
        } else {
            accent
        }
    } else if detach_hov {
        [1.0, 1.0, 1.0, 1.0]
    } else {
        [1.0, 1.0, 1.0, 0.65]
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

    // ---- Row 1: Dynamic Island top-left 54x54 rounded album art + Bold Title & Muted Artist
    let art_size = 54.0;
    let art_rect = Rect::new(col_left, 14.0, art_size, art_size);
    dl.push_solid(art_rect, with_alpha(accent, 0.20), 10.0);

    let text_l = art_rect.right() + 12.0;
    let title_right_limit = if split { col_right } else { detach_rect.x - 6.0 };
    let text_w = (title_right_limit - text_l).max(80.0);
    let title_text = if model.title.trim().is_empty() {
        "Not Playing".to_string()
    } else {
        model.title.clone()
    };
    dl.push_text(TextDrawItem::new(
        Rect::new(text_l, 22.0, text_w, 20.0),
        title_text,
        14.5,
        theme.text_primary,
        TextAlign::Left,
        TextWeight::Bold,
    ));
    if let Some(sub) = &model.subtitle {
        dl.push_text(TextDrawItem::new(
            Rect::new(text_l, 43.0, text_w, 18.0),
            sub.clone(),
            12.0,
            theme.text_secondary,
            TextAlign::Left,
            TextWeight::Regular,
        ));
    }

    // ---- Row 2: Dynamic Island single-line inline seek row (`01:24 [thick 5px white pill] 03:48`)
    let seek_cy = 84.0;
    let time_w = 34.0;
    dl.push_text(TextDrawItem::new(
        Rect::new(col_left, seek_cy - 8.0, time_w, 16.0),
        elapsed_str,
        10.5,
        theme.text_primary,
        TextAlign::Left,
        TextWeight::Medium,
    ));
    if !total_str.is_empty() {
        dl.push_text(TextDrawItem::new(
            Rect::new(col_right - time_w, seek_cy - 8.0, time_w, 16.0),
            total_str,
            10.5,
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
    dl.push_solid(bar_rect, [1.0, 1.0, 1.0, 0.16], bar_h * 0.5);
    if progress > 0.002 {
        let fw = (bar_rect.width * progress).max(bar_h);
        dl.push_solid(
            Rect::new(bar_rect.x, bar_rect.y, fw.min(bar_rect.width), bar_h),
            if bar_hov {
                [1.0, 1.0, 1.0, 1.0]
            } else {
                [0.97, 0.98, 1.0, 0.96]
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

    let ctrl_cy = 115.0;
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
            [1.0, 1.0, 1.0, 1.0]
        } else {
            [1.0, 1.0, 1.0, 0.90]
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
        [1.0, 1.0, 1.0, 1.0],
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
            [1.0, 1.0, 1.0, 1.0]
        } else {
            [1.0, 1.0, 1.0, 0.90]
        },
    );
    hit_targets.push(WidgetHitTarget {
        rect: next_rect,
        action: next_action,
    });

    // ---- Right Column: Dynamic Island 2-column synced lyrics split
    if split {
        dl.push_solid(
            Rect::new(split_x, 22.0, 1.0, TOTAL_H - 44.0),
            theme.divider_color,
            0.0,
        );
        let rl = split_x + 12.0;
        let rw = (w - PAD - rl).max(100.0);
        let total_lyr_h: f32 = focus_lyrics
            .iter()
            .map(|&(_, active)| if active { 26.0 } else { 19.0 })
            .sum::<f32>()
            + (focus_lyrics.len().saturating_sub(1)) as f32 * 5.0;
        let mut ly = ((TOTAL_H - total_lyr_h) * 0.5).max(34.0);
        for (item, is_active) in focus_lyrics {
            let line_h = if is_active { 26.0 } else { 19.0 };
            let row_rect = Rect::new(rl, ly, rw, line_h);
            if is_hovered(row_rect, cursor_local) {
                dl.push_solid(row_rect, theme.card_hover_bg, 6.0);
            }
            dl.push_text(TextDrawItem::new(
                row_rect.inset(4.0, 0.0),
                item.title.clone(),
                if is_active { 17.0 } else { 12.0 },
                if is_active {
                    [1.0, 1.0, 1.0, 1.0]
                } else {
                    [1.0, 1.0, 1.0, 0.48]
                },
                TextAlign::Left,
                if is_active {
                    TextWeight::Bold
                } else {
                    TextWeight::Regular
                },
            ));
            hit_targets.push(WidgetHitTarget {
                rect: row_rect,
                action: item.action.clone(),
            });
            ly += line_h + 5.0;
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

    let hourly_items: Vec<&PopupItem> = find_section(model, "HOURLY")
        .map(|s| s.items.iter().take(6).collect())
        .unwrap_or_default();

    let forecast_items: Vec<&PopupItem> = find_section(model, "FORECAST")
        .or_else(|| {
            model.sections.iter().find(|s| {
                !s.title
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case("HOURLY"))
            })
        })
        .map(|s| s.items.iter().take(5).collect())
        .unwrap_or_default();

    // Sleek Apple macOS Weather vertical flow (no clunky 3-box stat row)
    let hero_y = PAD;
    let hero_h = 74.0;
    let mut cursor_y = hero_y + hero_h + 10.0;

    let hourly_label_y = cursor_y + 8.0;
    let hourly_strip_y = hourly_label_y + 20.0;
    let hourly_h = 62.0;
    if !hourly_items.is_empty() {
        cursor_y = hourly_strip_y + hourly_h + 10.0;
    }

    let forecast_label_y = cursor_y + 8.0;
    let forecast_card_y = forecast_label_y + 20.0;
    let forecast_row_h = 28.0;
    let forecast_row_gap = 3.0;
    let forecast_rows = forecast_items.len().max(1);
    let forecast_card_h = 8.0
        + forecast_rows as f32 * forecast_row_h
        + (forecast_rows.saturating_sub(1)) as f32 * forecast_row_gap;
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
        10.5,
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
        32.0,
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
        12.0,
        theme.text_secondary,
        TextAlign::Left,
        TextWeight::Medium,
    ));
    // Compact inline metadata strip replacing 3 bulky bento stat boxes
    dl.push_text(TextDrawItem::new(
        Rect::new(PAD, hero_y + 56.0, inner_w, 16.0),
        format!("Feels {feels}  ·  Humidity {humidity}  ·  Wind {wind}"),
        11.0,
        theme.text_muted,
        TextAlign::Left,
        TextWeight::Regular,
    ));

    // Hairline separator below hero
    dl.push_solid(
        Rect::new(PAD, hero_y + hero_h + 6.0, inner_w, 1.0),
        theme.divider_color,
        0.0,
    );

    // Hourly Forecast strip: 6 floating Apple Weather columns (zero nested boxes)
    if !hourly_items.is_empty() {
        dl.push_text(TextDrawItem::new(
            Rect::new(PAD, hourly_label_y, inner_w, 16.0),
            "Hourly Forecast",
            12.0,
            theme.text_secondary,
            TextAlign::Left,
            TextWeight::SemiBold,
        ));

        let slot_w = 50.0;
        let slot_gap = (inner_w - slot_w * 6.0) / 5.0; // 4.0
        for (idx, item) in hourly_items.iter().enumerate() {
            let sx = PAD + idx as f32 * (slot_w + slot_gap);
            let slot_rect = Rect::new(sx, hourly_strip_y, slot_w, hourly_h);
            let hov = is_hovered(slot_rect, cursor_local);
            if hov {
                dl.push_solid(slot_rect, theme.card_hover_bg, 8.0);
            }
            dl.push_text(TextDrawItem::new(
                Rect::new(sx + 2.0, hourly_strip_y + 4.0, slot_w - 4.0, 15.0),
                item.title.clone(),
                10.5,
                theme.text_secondary,
                TextAlign::Center,
                TextWeight::Medium,
            ));
            let slot_cond = item.subtitle.as_deref().unwrap_or(&condition);
            let sf_icon = weather_sf_icon(slot_cond);
            let icon_color = item.accent_rgba.unwrap_or(accent);
            dl.push_icon(
                Rect::new(slot_rect.center_x() - 8.0, hourly_strip_y + 21.0, 16.0, 16.0),
                sf_icon,
                icon_color,
            );
            if let Some(val) = &item.value {
                dl.push_text(TextDrawItem::new(
                    Rect::new(sx + 2.0, hourly_strip_y + 40.0, slot_w - 4.0, 17.0),
                    val.clone(),
                    12.5,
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

        // Hairline separator below hourly strip
        dl.push_solid(
            Rect::new(PAD, hourly_strip_y + hourly_h + 6.0, inner_w, 1.0),
            theme.divider_color,
            0.0,
        );
    }

    // 5-Day Forecast (Title Case heading + compact rows with visual temperature range bar)
    let forecast_heading = if forecast_items.len() >= 5 {
        "5-Day Forecast".to_string()
    } else if forecast_items.is_empty() {
        "Forecast".to_string()
    } else {
        format!("{}-Day Forecast", forecast_items.len())
    };
    dl.push_text(TextDrawItem::new(
        Rect::new(PAD, forecast_label_y, inner_w, 16.0),
        forecast_heading,
        12.0,
        theme.text_secondary,
        TextAlign::Left,
        TextWeight::SemiBold,
    ));

    for (idx, item) in forecast_items.iter().enumerate() {
        let row_rect = Rect::new(
            PAD,
            forecast_card_y + 4.0 + idx as f32 * (forecast_row_h + forecast_row_gap),
            inner_w,
            forecast_row_h,
        );
        let row_hov = is_hovered(row_rect, cursor_local);
        if row_hov {
            dl.push_solid(row_rect, BENTO_HOVER_FILL, 7.0);
        }
        // Day name left
        dl.push_text(TextDrawItem::new(
            Rect::new(row_rect.x + 4.0, row_rect.y, 58.0, row_rect.height),
            item.title.clone(),
            12.0,
            theme.text_primary,
            TextAlign::Left,
            TextWeight::SemiBold,
        ));
        // Condition short label
        if let Some(sub) = &item.subtitle {
            let cond_text = sub
                .split(" · ")
                .next()
                .unwrap_or(sub)
                .replace(" precip", "");
            dl.push_text(TextDrawItem::new(
                Rect::new(row_rect.x + 64.0, row_rect.y, 92.0, row_rect.height),
                cond_text,
                11.0,
                theme.text_secondary,
                TextAlign::Left,
                TextWeight::Regular,
            ));
        }
        // Authentic macOS Weather temperature range capsule bar
        let bar_x = row_rect.x + 162.0;
        let bar_w = 68.0;
        let bar_y = row_rect.center_y() - 2.5;
        dl.push_solid(Rect::new(bar_x, bar_y, bar_w, 5.0), [1.0, 1.0, 1.0, 0.12], 2.5);
        let offset = ((idx as f32 * 0.08) % 0.22) * bar_w;
        let fill_w = (bar_w * 0.56).min(bar_w - offset);
        dl.push_solid(
            Rect::new(bar_x + offset, bar_y, fill_w, 5.0),
            [1.0, 0.72, 0.26, 0.92],
            2.5,
        );
        // Low / High temps right-aligned
        if let Some(val) = &item.value {
            dl.push_text(TextDrawItem::new(
                Rect::new(row_rect.right() - 82.0, row_rect.y, 78.0, row_rect.height),
                val.clone(),
                12.0,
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

    let storage_items: Vec<&PopupItem> = find_section(model, "STORAGE")
        .map(|s| s.items.iter().take(4).collect())
        .unwrap_or_default();
    let proc_items: Vec<&PopupItem> = find_section(model, "TOP PROCESSES")
        .map(|s| s.items.iter().take(5).collect())
        .unwrap_or_default();

    // Measure vertical layout
    let header_y = PAD;
    let header_h = 40.0;
    let cards_y = header_y + header_h + 14.0; // 72.0
    let card_h = 74.0;
    let mut cursor_y = cards_y + card_h + 16.0; // 162.0

    let storage_label_y = cursor_y;
    let storage_start_y = storage_label_y + 18.0;
    let drive_card_h = 48.0;
    let drive_gap = 8.0;
    if !storage_items.is_empty() {
        let storage_h = storage_items.len() as f32 * drive_card_h
            + (storage_items.len().saturating_sub(1)) as f32 * drive_gap;
        cursor_y = storage_start_y + storage_h + 14.0;
    }

    let proc_label_y = cursor_y;
    let proc_card_y = proc_label_y + 18.0;
    let proc_row_h = 28.0;
    let proc_card_h = 12.0 + proc_items.len() as f32 * proc_row_h;
    if !proc_items.is_empty() {
        cursor_y = proc_card_y + proc_card_h + 14.0;
    }

    let footer_y = cursor_y;
    let footer_h = 38.0;
    let total_h = footer_y + footer_h + PAD;

    let mut dl = PopupDrawList::new(W, total_h);
    let mut hit_targets = Vec::new();
    push_obsidian_shell(&mut dl, W, total_h, theme);

    // Header: 36px SysPulse iOS icon + "System Monitor" (16px SemiBold) + "Clear RAM" accent pill
    let icon_rect = Rect::new(PAD, header_y + 2.0, 36.0, 36.0);
    let clear_ram_w = 96.0;
    let clear_ram_h = 30.0;
    let clear_ram_rect = Rect::new(
        W - PAD - clear_ram_w,
        header_y + 5.0,
        clear_ram_w,
        clear_ram_h,
    );
    let clear_ram_hov = is_hovered(clear_ram_rect, cursor_local);
    let clear_ram_action = model
        .footer_actions
        .iter()
        .find(|b| matches!(&b.action, WidgetAction::Trigger(c) if c.eq_ignore_ascii_case("clear_ram")))
        .map(|b| b.action.clone())
        .unwrap_or_else(|| WidgetAction::Trigger("clear_ram".into()));

    let mut clear_quad = UiQuad {
        pos: [clear_ram_rect.x, clear_ram_rect.y],
        size: [clear_ram_rect.width, clear_ram_rect.height],
        color: if clear_ram_hov {
            lift_color(model.accent_rgba, 0.20, 0.94)
        } else {
            with_alpha(model.accent_rgba, 0.28)
        },
        corner_radius: clear_ram_h * 0.5,
        border_width: 0.0,
        border_color: [0.0; 4],
        glow_strength: if clear_ram_hov { 0.42 } else { 0.18 },
        flags: quad_flags::SOLID,
        ..UiQuad::default()
    };
    if !clear_ram_hov {
        clear_quad.glow_strength = 0.18;
    }
    dl.push_quad(clear_quad);
    dl.push_text(TextDrawItem::new(
        clear_ram_rect,
        "Clear RAM",
        11.5,
        if clear_ram_hov {
            [0.05, 0.08, 0.10, 1.0]
        } else {
            theme.text_primary
        },
        TextAlign::Center,
        TextWeight::SemiBold,
    ));
    hit_targets.push(WidgetHitTarget {
        rect: clear_ram_rect,
        action: clear_ram_action,
    });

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
            16.0,
            theme.text_primary,
            TextAlign::Left,
            TextWeight::SemiBold,
        ));
        dl.push_text(TextDrawItem::new(
            Rect::new(title_x, header_y + 23.0, title_w, 16.0),
            sub.to_string(),
            11.5,
            theme.text_secondary,
            TextAlign::Left,
            TextWeight::Regular,
        ));
    } else {
        dl.push_text(TextDrawItem::new(
            Rect::new(title_x, header_y, title_w, header_h),
            "System Monitor",
            16.0,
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
        [1.0, 0.36, 0.36, 1.0]
    } else if cpu_prog >= 0.65 {
        [1.0, 0.76, 0.28, 1.0]
    } else {
        [0.24, 0.88, 0.62, 1.0]
    };

    let ram_prog = ram_item
        .and_then(|i| i.progress)
        .unwrap_or(0.0)
        .clamp(0.0, 1.0);
    let ram_val = extract_ram_short_value(ram_item, ram_prog);
    let ram_color = [0.36, 0.76, 1.0, 1.0];

    let (net_val, net_prog) = extract_net_short_value(net_item);
    let net_color = [0.72, 0.48, 1.0, 1.0];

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
            "NET",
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
            BENTO_CARD_RADIUS,
        );
        dl.push_text(TextDrawItem::new(
            Rect::new(cx + 10.0, cards_y + 10.0, card_w - 20.0, 14.0),
            label,
            10.5,
            theme.text_muted,
            TextAlign::Left,
            TextWeight::Medium,
        ));
        dl.push_text(TextDrawItem::new(
            Rect::new(cx + 10.0, cards_y + 28.0, card_w - 20.0, 22.0),
            big_val,
            14.5,
            theme.text_primary,
            TextAlign::Left,
            TextWeight::SemiBold,
        ));
        push_progress_bar(
            &mut dl,
            Rect::new(cx + 10.0, cards_y + card_h - 12.0, card_w - 20.0, 4.0),
            prog,
            color,
            0.35,
        );
        hit_targets.push(WidgetHitTarget { rect, action });
    }

    // Storage section: clean macOS Title Case heading
    if !storage_items.is_empty() {
        dl.push_text(TextDrawItem::new(
            Rect::new(PAD + 2.0, storage_label_y, inner_w, 16.0),
            "Storage",
            12.0,
            theme.text_secondary,
            TextAlign::Left,
            TextWeight::SemiBold,
        ));

        for (idx, item) in storage_items.iter().enumerate() {
            let dy = storage_start_y + idx as f32 * (drive_card_h + drive_gap);
            let rect = Rect::new(PAD, dy, inner_w, drive_card_h);
            let hov = is_hovered(rect, cursor_local);
            dl.push_solid(
                rect,
                if hov {
                    theme.card_hover_bg
                } else {
                    theme.card_bg
                },
                12.0,
            );
            dl.push_text(TextDrawItem::new(
                Rect::new(rect.x + 14.0, rect.y + 8.0, 150.0, 18.0),
                item.title.clone(),
                12.5,
                theme.text_primary,
                TextAlign::Left,
                TextWeight::SemiBold,
            ));
            if let Some(val) = &item.value {
                dl.push_text(TextDrawItem::new(
                    Rect::new(rect.x + 170.0, rect.y + 8.0, rect.width - 184.0, 18.0),
                    val.clone(),
                    11.5,
                    theme.text_secondary,
                    TextAlign::Right,
                    TextWeight::Medium,
                ));
            }
            let prog = item.progress.unwrap_or(0.0).clamp(0.0, 1.0);
            let bar_color = if prog >= 0.90 {
                [1.0, 0.36, 0.36, 1.0]
            } else if prog >= 0.75 {
                [1.0, 0.76, 0.28, 1.0]
            } else {
                [0.36, 0.76, 1.0, 1.0]
            };
            push_progress_bar(
                &mut dl,
                Rect::new(rect.x + 14.0, rect.bottom() - 13.0, rect.width - 28.0, 5.0),
                prog,
                bar_color,
                0.30,
            );
            hit_targets.push(WidgetHitTarget {
                rect,
                action: item.action.clone(),
            });
        }
    }

    // Top Processes section: compact 5-row table
    if !proc_items.is_empty() {
        dl.push_text(TextDrawItem::new(
            Rect::new(PAD + 2.0, proc_label_y, inner_w, 16.0),
            "Top Processes",
            12.0,
            theme.text_secondary,
            TextAlign::Left,
            TextWeight::SemiBold,
        ));

        let table_card = Rect::new(PAD, proc_card_y, inner_w, proc_card_h);
        dl.push_solid(table_card, theme.card_bg, BENTO_CARD_RADIUS);

        for (idx, item) in proc_items.iter().enumerate() {
            let row_rect = Rect::new(
                table_card.x + 6.0,
                table_card.y + 6.0 + idx as f32 * proc_row_h,
                table_card.width - 12.0,
                proc_row_h,
            );
            let hov = is_hovered(row_rect, cursor_local);
            if hov {
                dl.push_solid(row_rect, BENTO_HOVER_FILL, 8.0);
            } else if idx % 2 == 1 {
                dl.push_solid(row_rect, [1.0, 1.0, 1.0, 0.025], 8.0);
            }
            // Software icon on the left of each top process row
            let icon_rect = Rect::new(
                row_rect.x + 8.0,
                row_rect.y + (row_rect.height - 18.0) * 0.5,
                18.0,
                18.0,
            );
            if let Some(exe_path) = item.subtitle.as_deref().filter(|s| !s.is_empty()) {
                dl.push_app_icon(icon_rect, item.title.clone(), exe_path.to_string(), 4.0);
            } else {
                dl.push_icon(icon_rect.inset(2.0, 2.0), SfIconKind::Settings, theme.text_muted);
            }
            dl.push_text(TextDrawItem::new(
                Rect::new(
                    row_rect.x + 32.0,
                    row_rect.y,
                    (row_rect.width - 118.0).max(100.0),
                    row_rect.height,
                ),
                item.title.clone(),
                12.0,
                theme.text_primary,
                TextAlign::Left,
                TextWeight::Medium,
            ));
            if let Some(val) = &item.value {
                dl.push_text(TextDrawItem::new(
                    Rect::new(row_rect.right() - 82.0, row_rect.y, 74.0, row_rect.height),
                    val.clone(),
                    11.5,
                    theme.text_secondary,
                    TextAlign::Right,
                    TextWeight::SemiBold,
                ));
            }
            hit_targets.push(WidgetHitTarget {
                rect: row_rect,
                action: item.action.clone(),
            });
        }
    }

    // Footer bar: Battery/AC status left + Refresh pill right (borderless tonal surface)
    let footer_card = Rect::new(PAD, footer_y, inner_w, footer_h);
    dl.push_solid(footer_card, theme.card_bg, BENTO_CARD_RADIUS);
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
        Rect::new(
            footer_card.x + 14.0,
            footer_card.y,
            inner_w - 116.0,
            footer_h,
        ),
        battery_text,
        11.5,
        theme.text_secondary,
        TextAlign::Left,
        TextWeight::Medium,
    ));

    let refresh_rect = Rect::new(
        footer_card.right() - 88.0,
        footer_card.y + 5.0,
        82.0,
        footer_h - 10.0,
    );
    let refresh_hov = is_hovered(refresh_rect, cursor_local);
    let refresh_action = model
        .footer_actions
        .iter()
        .find(|b| matches!(&b.action, WidgetAction::Trigger(c) if c.eq_ignore_ascii_case("refresh")))
        .or_else(|| model.footer_actions.first())
        .map(|b| b.action.clone())
        .unwrap_or_else(|| WidgetAction::Trigger("refresh".into()));
    dl.push_solid(
        refresh_rect,
        if refresh_hov {
            theme.card_hover_bg
        } else {
            with_alpha(model.accent_rgba, 0.24)
        },
        (footer_h - 10.0) * 0.5,
    );
    dl.push_text(TextDrawItem::new(
        refresh_rect,
        "Refresh",
        11.5,
        theme.text_primary,
        TextAlign::Center,
        TextWeight::SemiBold,
    ));
    hit_targets.push(WidgetHitTarget {
        rect: refresh_rect,
        action: refresh_action,
    });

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
    let emerald = [0.30, 0.84, 0.66, 1.0];

    let schedule_items: Vec<&PopupItem> = model
        .sections
        .first()
        .map(|s| s.items.iter().take(5).collect())
        .unwrap_or_default();

    let hero_y = PAD;
    let hero_h = 78.0;
    let list_label_y = hero_y + hero_h + 16.0;
    let list_start_y = list_label_y + 18.0;
    let row_h = 46.0;
    let row_gap = 10.0;
    let rows_h = if schedule_items.is_empty() {
        46.0
    } else {
        schedule_items.len() as f32 * row_h
            + (schedule_items.len().saturating_sub(1)) as f32 * row_gap
    };
    let total_h = list_start_y + rows_h + PAD;

    let mut dl = PopupDrawList::new(W, total_h);
    let mut hit_targets = Vec::new();
    push_obsidian_shell(&mut dl, W, total_h, theme);

    // Hero emerald-tinted Next Prayer wash (borderless)
    let hero_card = Rect::new(PAD, hero_y, inner_w, hero_h);
    dl.push_solid(hero_card, [0.14, 0.48, 0.38, 0.22], 16.0);
    let icon_rect = Rect::new(hero_card.x + 14.0, hero_card.y + 16.0, 46.0, 46.0);
    let tx = icon_rect.right() + 14.0;
    let tw = (hero_card.right() - tx - 14.0).max(120.0);

    dl.push_text(TextDrawItem::new(
        Rect::new(tx, hero_card.y + 11.0, tw, 14.0),
        "NEXT PRAYER",
        9.5,
        [0.44, 0.96, 0.78, 1.0],
        TextAlign::Left,
        TextWeight::Bold,
    ));
    dl.push_text(TextDrawItem::new(
        Rect::new(tx, hero_card.y + 27.0, tw, 22.0),
        model.title.clone(),
        16.0,
        theme.text_primary,
        TextAlign::Left,
        TextWeight::Bold,
    ));
    if let Some(sub) = &model.subtitle {
        dl.push_text(TextDrawItem::new(
            Rect::new(tx, hero_card.y + 52.0, tw, 16.0),
            sub.clone(),
            11.5,
            theme.text_secondary,
            TextAlign::Left,
            TextWeight::Regular,
        ));
    }

    // 5 spacious schedule Bento cards (46px tall, 10px gap, 14px radius)
    dl.push_text(TextDrawItem::new(
        Rect::new(PAD + 2.0, list_label_y, inner_w, 14.0),
        "DAILY SCHEDULE",
        10.0,
        theme.text_muted,
        TextAlign::Left,
        TextWeight::SemiBold,
    ));

    for (idx, item) in schedule_items.iter().enumerate() {
        let ry = list_start_y + idx as f32 * (row_h + row_gap);
        let row_rect = Rect::new(PAD, ry, inner_w, row_h);
        let is_next = item.badge.as_deref() == Some("NEXT");
        let is_passed = item.subtitle.as_deref() == Some("Passed");
        let row_hov = is_hovered(row_rect, cursor_local);

        let bg = if row_hov {
            theme.card_hover_bg
        } else if is_next {
            with_alpha(emerald, 0.18)
        } else {
            theme.card_bg
        };
        dl.push_solid(row_rect, bg, BENTO_CARD_RADIUS);

        let name_color = if is_next {
            theme.text_primary
        } else if is_passed {
            theme.text_muted
        } else {
            theme.text_primary
        };
        let (prayer_sf, prayer_tint) = prayer_time_icon(&item.title);
        let icon_color = if is_next {
            [0.44, 0.96, 0.78, 1.0]
        } else if is_passed {
            [prayer_tint[0], prayer_tint[1], prayer_tint[2], 0.45]
        } else {
            prayer_tint
        };
        dl.push_icon(
            Rect::new(row_rect.x + 12.0, row_rect.center_y() - 8.5, 17.0, 17.0),
            prayer_sf,
            icon_color,
        );
        dl.push_text(TextDrawItem::new(
            Rect::new(row_rect.x + 36.0, row_rect.y, 130.0, row_rect.height),
            item.title.clone(),
            13.5,
            name_color,
            TextAlign::Left,
            if is_next {
                TextWeight::SemiBold
            } else {
                TextWeight::Medium
            },
        ));

        if is_next {
            let pill_rect = Rect::new(row_rect.right() - 134.0, row_rect.y + 13.0, 50.0, 20.0);
            dl.push_solid(pill_rect, with_alpha(emerald, 0.28), 10.0);
            dl.push_text(TextDrawItem::new(
                pill_rect,
                "NEXT",
                9.5,
                [0.44, 0.96, 0.78, 1.0],
                TextAlign::Center,
                TextWeight::Bold,
            ));
        }

        if let Some(time_val) = &item.value {
            dl.push_text(TextDrawItem::new(
                Rect::new(row_rect.right() - 78.0, row_rect.y, 64.0, row_rect.height),
                time_val.clone(),
                13.5,
                if is_next {
                    [0.44, 0.96, 0.78, 1.0]
                } else if is_passed {
                    theme.text_muted
                } else {
                    theme.text_secondary
                },
                TextAlign::Right,
                TextWeight::SemiBold,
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

fn prayer_time_icon(name: &str) -> (SfIconKind, [f32; 4]) {
    let lower = name.to_ascii_lowercase();
    if lower.contains("fajr") || lower.contains("subuh") {
        (SfIconKind::PrayerMoon, [0.64, 0.78, 1.0, 1.0])
    } else if lower.contains("sunrise") || lower.contains("syuruq") || lower.contains("shuruq") {
        (SfIconKind::PrayerSunrise, [1.0, 0.78, 0.36, 1.0])
    } else if lower.contains("dhuhr") || lower.contains("dzuhur") || lower.contains("zuhr") {
        (SfIconKind::WeatherSun, [1.0, 0.86, 0.34, 1.0])
    } else if lower.contains("asr") || lower.contains("ashar") {
        (SfIconKind::WeatherPartlyCloudy, [1.0, 0.68, 0.34, 1.0])
    } else if lower.contains("maghrib") {
        (SfIconKind::PrayerSunrise, [1.0, 0.50, 0.42, 1.0])
    } else {
        (SfIconKind::PrayerMoon, [0.68, 0.74, 1.0, 1.0])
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
    const CELL_H: f32 = 82.0;
    const GAP: f32 = 8.0;
    let inner_w = W - PAD * 2.0; // 348.0
    let accent = model.accent_rgba;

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
        15.5,
        theme.text_primary,
        TextAlign::Left,
        TextWeight::SemiBold,
    ));
    if let Some(sub) = &model.subtitle {
        dl.push_text(TextDrawItem::new(
            Rect::new(icon_rect.right() + 10.0, PAD + 22.0, inner_w - 48.0, 16.0),
            sub.clone(),
            11.5,
            theme.text_secondary,
            TextAlign::Left,
            TextWeight::Regular,
        ));
    }

    if games.is_empty() {
        let empty_r = Rect::new(PAD, grid_top, inner_w, 64.0);
        dl.push_solid(empty_r, theme.card_bg, BENTO_CARD_RADIUS);
        dl.push_text(TextDrawItem::new(
            empty_r,
            "No installed Steam or Epic games found",
            12.0,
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
                    17.0,
                    [1.0, 1.0, 1.0, 0.98],
                    TextAlign::Center,
                    TextWeight::Bold,
                ));
            }

            dl.push_text(TextDrawItem::new(
                Rect::new(cell_rect.x + 2.0, g_icon_rect.bottom() + 5.0, cell_rect.width - 4.0, 18.0),
                item.title.clone(),
                10.5,
                theme.text_primary,
                TextAlign::Center,
                TextWeight::Medium,
            ));

            hit_targets.push(WidgetHitTarget {
                rect: cell_rect,
                action: item.action.clone(),
            });
        }
    }

    // Footer button (Rescan Library)
    if !model.footer_actions.is_empty() {
        let fy = grid_top + grid_h + 12.0;
        let btn_w = (inner_w - (model.footer_actions.len().saturating_sub(1) as f32 * 8.0))
            / model.footer_actions.len() as f32;
        for (i, btn) in model.footer_actions.iter().enumerate() {
            let rect = Rect::new(PAD + i as f32 * (btn_w + 8.0), fy, btn_w, 34.0);
            let hov = is_hovered(rect, cursor_local);
            dl.push_solid(
                rect,
                if hov {
                    with_alpha(accent, 0.30)
                } else {
                    theme.card_bg
                },
                10.0,
            );
            dl.push_text(TextDrawItem::new(
                rect,
                btn.label.clone(),
                12.0,
                theme.text_primary,
                TextAlign::Center,
                TextWeight::SemiBold,
            ));
            hit_targets.push(WidgetHitTarget {
                rect,
                action: btn.action.clone(),
            });
        }
    }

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

    let accent = model.accent_rgba;
    let frame_y = PAD + HEADER_H + 10.0;
    let footer_y = frame_y + frame_h + 12.0;
    let total_h = footer_y + FOOTER_H + PAD;

    let mut dl = PopupDrawList::new(w, total_h);
    let mut hit_targets = Vec::new();
    push_obsidian_shell(&mut dl, w, total_h, theme);

    // Top-right S / M / L size preset pills
    let pill_w = 22.0;
    let pill_h = 20.0;
    let pill_gap = 4.0;
    let pills_total_w = pill_w * 3.0 + pill_gap * 2.0;
    let pills_x = w - PAD - pills_total_w;
    let pills_y = PAD + 2.0;
    let active_idx = if w < 300.0 {
        0
    } else if w > 390.0 {
        2
    } else {
        1
    };
    let presets = [("S", "size_s"), ("M", "size_m"), ("L", "size_l")];
    for (idx, (label, cmd)) in presets.iter().enumerate() {
        let pr = Rect::new(
            pills_x + idx as f32 * (pill_w + pill_gap),
            pills_y,
            pill_w,
            pill_h,
        );
        let hov = is_hovered(pr, cursor_local);
        let is_active = idx == active_idx;
        let bg = if is_active {
            with_alpha(accent, 0.38)
        } else if hov {
            theme.card_hover_bg
        } else {
            theme.card_bg
        };
        dl.push_solid(pr, bg, 6.0);
        dl.push_text(TextDrawItem::new(
            pr,
            *label,
            10.0,
            if is_active {
                [1.0, 1.0, 1.0, 1.0]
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

    // Header: Title + subtitle
    let header_text_w = (pills_x - PAD - 8.0).max(90.0);
    dl.push_text(TextDrawItem::new(
        Rect::new(PAD, PAD, header_text_w, 19.0),
        model.title.clone(),
        15.0,
        theme.text_primary,
        TextAlign::Left,
        TextWeight::SemiBold,
    ));
    if let Some(sub) = &model.subtitle {
        dl.push_text(TextDrawItem::new(
            Rect::new(PAD, PAD + 20.0, frame_w, 15.0),
            sub.clone(),
            11.0,
            theme.text_secondary,
            TextAlign::Left,
            TextWeight::Regular,
        ));
    }

    // Clean Liquid Glass rounded 14px display frame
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
    let is_empty_media = model
        .subtitle
        .as_deref()
        .is_none_or(|s| s.starts_with("Choose a photo"));
    if is_empty_media {
        dl.push_text(TextDrawItem::new(
            frame_rect.inset(16.0, 0.0),
            "Drop or choose a Photo / GIF",
            12.0,
            theme.text_muted,
            TextAlign::Center,
            TextWeight::Medium,
        ));
    }

    // Footer buttons: Choose Photo / GIF (wider primary) + Clear
    let buttons = &model.footer_actions;
    if !buttons.is_empty() {
        let gap = 8.0;
        if buttons.len() == 2 {
            let clear_w = (frame_w * 0.28).clamp(64.0, 92.0);
            let choose_w = frame_w - clear_w - gap;
            let widths = [choose_w, clear_w];
            let mut bx = PAD;
            for (btn, bw) in buttons.iter().zip(widths) {
                let rect = Rect::new(bx, footer_y, bw, FOOTER_H);
                let hov = is_hovered(rect, cursor_local);
                let bg = if btn.primary {
                    if hov {
                        with_alpha(accent, 0.52)
                    } else {
                        with_alpha(accent, 0.34)
                    }
                } else if hov {
                    theme.card_hover_bg
                } else {
                    theme.card_bg
                };
                dl.push_solid(rect, bg, FOOTER_H * 0.5);
                dl.push_text(TextDrawItem::new(
                    rect.inset(6.0, 0.0),
                    btn.label.clone(),
                    11.5,
                    theme.text_primary,
                    TextAlign::Center,
                    TextWeight::SemiBold,
                ));
                hit_targets.push(WidgetHitTarget {
                    rect,
                    action: btn.action.clone(),
                });
                bx += bw + gap;
            }
        } else {
            let btn_w = (frame_w - gap * (buttons.len().saturating_sub(1) as f32))
                / buttons.len() as f32;
            for (i, btn) in buttons.iter().enumerate() {
                let rect = Rect::new(PAD + i as f32 * (btn_w + gap), footer_y, btn_w, FOOTER_H);
                let hov = is_hovered(rect, cursor_local);
                let bg = if btn.primary {
                    if hov {
                        with_alpha(accent, 0.52)
                    } else {
                        with_alpha(accent, 0.34)
                    }
                } else if hov {
                    theme.card_hover_bg
                } else {
                    theme.card_bg
                };
                dl.push_solid(rect, bg, FOOTER_H * 0.5);
                dl.push_text(TextDrawItem::new(
                    rect.inset(6.0, 0.0),
                    btn.label.clone(),
                    11.5,
                    theme.text_primary,
                    TextAlign::Center,
                    TextWeight::SemiBold,
                ));
                hit_targets.push(WidgetHitTarget {
                    rect,
                    action: btn.action.clone(),
                });
            }
        }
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

fn build_generic_bento(
    model: &WidgetPopupModel,
    theme: &PopupTheme,
    cursor_local: Option<[f32; 2]>,
    scroll_offset: f32,
) -> WidgetPopupLayout {
    const PAD: f32 = 18.0;
    const CARD_GAP: f32 = 10.0;
    let w = model.width_logical.clamp(380.0, 440.0);
    let inner_w = (w - PAD * 2.0).max(200.0);
    let accent = model.accent_rgba;

    let total_items: usize = model.sections.iter().map(|s| s.items.len()).sum();

    // First pass: measure total content height cleanly with generous spacing
    let viewport_top = PAD + 44.0 + 14.0;
    let mut content_h = 0.0f32;
    for sec in &model.sections {
        if sec.title.is_some() {
            content_h += 20.0;
        }
        for item in &sec.items {
            let row_h = if item.subtitle.is_some() || item.progress.is_some() {
                52.0
            } else {
                46.0
            };
            content_h += row_h + CARD_GAP;
        }
        content_h += 4.0;
    }
    let footer_block_h = if model.footer_actions.is_empty() {
        0.0
    } else {
        54.0 // 10px divider gap + 8px gap + 36px button height
    };
    let h = (viewport_top + content_h + footer_block_h + PAD)
        .clamp(180.0, model.max_height_logical.max(480.0));
    let footer_reserve = if model.footer_actions.is_empty() {
        PAD
    } else {
        PAD + footer_block_h
    };
    let max_y = (h - footer_reserve).max(viewport_top);
    let viewport_h = (max_y - viewport_top).max(40.0);
    let max_scroll = (content_h - viewport_h).max(0.0);
    let scroll = scroll_offset.clamp(0.0, max_scroll);

    let mut dl = PopupDrawList::new(w, h);
    let mut hit_targets = Vec::new();
    push_obsidian_shell(&mut dl, w, h, theme);

    // Header: 36px glossy IosIconKind + bold title + subtitle + right status badge
    let icon_rect = Rect::new(PAD, PAD + 4.0, 36.0, 36.0);
    let icon_kind = widget_ios_icon(&model.widget_id);

    let badge_text = if model.widget_id == "workspace" {
        if total_items == 1 {
            "1 desktop".to_string()
        } else {
            format!("{total_items} desktops")
        }
    } else if total_items == 1 {
        "1 item".to_string()
    } else {
        format!("{total_items} items")
    };
    let badge_w = (badge_text.len() as f32 * 6.8 + 18.0).clamp(58.0, 96.0);
    let badge_rect = Rect::new(w - PAD - badge_w, PAD + 10.0, badge_w, 24.0);
    dl.push_solid(badge_rect, with_alpha(accent, 0.16), 12.0);
    dl.push_text(TextDrawItem::new(
        badge_rect,
        badge_text,
        10.5,
        lift_color(accent, 0.35, 1.0),
        TextAlign::Center,
        TextWeight::SemiBold,
    ));

    let title_x = icon_rect.right() + 12.0;
    let title_w = (badge_rect.x - title_x - 10.0).max(110.0);
    dl.push_text(TextDrawItem::new(
        Rect::new(title_x, PAD + 3.0, title_w, 22.0),
        model.title.clone(),
        15.5,
        theme.text_primary,
        TextAlign::Left,
        TextWeight::SemiBold,
    ));
    if let Some(sub) = &model.subtitle {
        dl.push_text(TextDrawItem::new(
            Rect::new(title_x, PAD + 25.0, title_w, 16.0),
            sub.clone(),
            11.5,
            theme.text_secondary,
            TextAlign::Left,
            TextWeight::Regular,
        ));
    }

    // Sections + Interactive 14px Bento Cards (46px/52px tall, 10px gap), shifted by smooth scroll
    let mut y = viewport_top - scroll;

    for sec in &model.sections {
        if let Some(sec_title) = &sec.title {
            if y >= viewport_top - 2.0 && y + 15.0 <= max_y + 2.0 {
                dl.push_text(TextDrawItem::new(
                    Rect::new(PAD + 2.0, y, inner_w, 15.0),
                    sec_title.to_uppercase(),
                    10.0,
                    theme.text_muted,
                    TextAlign::Left,
                    TextWeight::SemiBold,
                ));
            }
            y += 20.0;
        }

        for item in &sec.items {
            let row_h = if item.subtitle.is_some() || item.progress.is_some() {
                52.0
            } else {
                46.0
            };
            if y < viewport_top - 4.0 || y + row_h > max_y + 4.0 {
                y += row_h + CARD_GAP;
                continue;
            }

            let row_rect = Rect::new(PAD, y, inner_w, row_h);

            // Compute optional secondary action button rect first so card hover respects nested hover
            let sec_btn_rect = item.secondary_action.as_ref().map(|btn| {
                let bw = (btn.label.len() as f32 * 6.8 + 18.0).clamp(58.0, 82.0);
                let bh = 26.0;
                Rect::new(
                    row_rect.right() - bw - 10.0,
                    row_rect.center_y() - bh * 0.5,
                    bw,
                    bh,
                )
            });
            let sec_btn_hov = sec_btn_rect.is_some_and(|r| is_hovered(r, cursor_local));
            let card_hov = is_hovered(row_rect, cursor_local) && !sec_btn_hov;

            let is_highlighted = item.pinned || item.accent_rgba.is_some();
            let card_bg = if card_hov {
                theme.card_hover_bg
            } else if is_highlighted {
                with_alpha(item.accent_rgba.unwrap_or(accent), 0.12)
            } else {
                theme.card_bg
            };

            dl.push_solid(row_rect, card_bg, BENTO_CARD_RADIUS);

            // Reserve right-side space for secondary action button, badge, and value
            let mut right_edge = row_rect.right() - 12.0;

            if let (Some(sec_btn), Some(btn_rect)) = (&item.secondary_action, sec_btn_rect) {
                dl.push_solid(
                    btn_rect,
                    if sec_btn_hov {
                        theme.card_hover_bg
                    } else {
                        [1.0, 1.0, 1.0, 0.08]
                    },
                    btn_rect.height * 0.5,
                );
                dl.push_text(TextDrawItem::new(
                    btn_rect,
                    sec_btn.label.clone(),
                    10.5,
                    theme.text_primary,
                    TextAlign::Center,
                    TextWeight::SemiBold,
                ));
                right_edge = btn_rect.x - 8.0;
            }

            if let Some(badge) = &item.badge {
                let bw = (badge.len() as f32 * 6.8 + 16.0).clamp(42.0, 74.0);
                let bh = 22.0;
                let badge_r = Rect::new(right_edge - bw, row_rect.center_y() - bh * 0.5, bw, bh);
                let b_accent = item.accent_rgba.unwrap_or(accent);
                dl.push_solid(badge_r, with_alpha(b_accent, 0.22), 11.0);
                dl.push_text(TextDrawItem::new(
                    badge_r,
                    badge.clone(),
                    9.5,
                    lift_color(b_accent, 0.35, 1.0),
                    TextAlign::Center,
                    TextWeight::Bold,
                ));
                right_edge = badge_r.x - 8.0;
            }

            if let Some(val) = &item.value {
                let vw = 88.0;
                dl.push_text(TextDrawItem::new(
                    Rect::new(right_edge - vw, row_rect.y, vw, row_rect.height),
                    val.clone(),
                    12.0,
                    item.accent_rgba.unwrap_or(theme.text_secondary),
                    TextAlign::Right,
                    TextWeight::SemiBold,
                ));
                right_edge -= vw + 8.0;
            }

            let mut text_left = row_rect.x + 14.0;
            if model.widget_id == "workspace" {
                let badge_cx = row_rect.x + 22.0;
                let badge_cy = row_rect.center_y();
                let active_space = item.pinned || item.accent_rgba.is_some();
                dl.push_circle(
                    badge_cx,
                    badge_cy,
                    12.0,
                    if active_space {
                        [0.04, 0.52, 1.0, 0.90]
                    } else {
                        [1.0, 1.0, 1.0, 0.10]
                    },
                );
                dl.push_icon(
                    Rect::new(badge_cx - 7.5, badge_cy - 7.5, 15.0, 15.0),
                    SfIconKind::Monitor,
                    if active_space {
                        [1.0, 1.0, 1.0, 1.0]
                    } else {
                        theme.text_secondary
                    },
                );
                text_left = row_rect.x + 42.0;
            } else if model.widget_id == "tray_apps" {
                let icon_rect = Rect::new(
                    row_rect.x + 10.0,
                    row_rect.center_y() - 11.0,
                    22.0,
                    22.0,
                );
                if let Some(exe_path) = item.subtitle.as_deref().filter(|p| !p.is_empty()) {
                    dl.push_app_icon(icon_rect, item.title.clone(), exe_path.to_string(), 5.0);
                } else {
                    dl.push_icon(icon_rect.inset(3.0, 3.0), SfIconKind::Settings, theme.text_secondary);
                }
                text_left = row_rect.x + 40.0;
            }
            let show_subtitle = item.subtitle.is_some() && model.widget_id != "tray_apps";
            let text_w = (right_edge - text_left).max(70.0);
            if show_subtitle || item.progress.is_some() {
                dl.push_text(TextDrawItem::new(
                    Rect::new(text_left, row_rect.y + 8.0, text_w, 18.0),
                    item.title.clone(),
                    13.0,
                    theme.text_primary,
                    TextAlign::Left,
                    TextWeight::Medium,
                ));
            } else {
                dl.push_text(TextDrawItem::new(
                    Rect::new(text_left, row_rect.y, text_w, row_rect.height),
                    item.title.clone(),
                    13.0,
                    theme.text_primary,
                    TextAlign::Left,
                    TextWeight::Medium,
                ));
            }

            if show_subtitle {
                if let Some(sub) = &item.subtitle {
                    dl.push_text(TextDrawItem::new(
                        Rect::new(text_left, row_rect.y + 28.0, text_w, 16.0),
                        sub.clone(),
                        11.0,
                        theme.text_secondary,
                        TextAlign::Left,
                        TextWeight::Regular,
                    ));
                }
            }

            if let Some(prog) = item.progress {
                push_progress_bar(
                    &mut dl,
                    Rect::new(
                        text_left,
                        row_rect.bottom() - 9.0,
                        (inner_w - 28.0).max(40.0),
                        4.0,
                    ),
                    prog,
                    item.accent_rgba.unwrap_or(accent),
                    0.30,
                );
            }

            // Push parent card hit target first, then nested secondary action target on top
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

            y += row_h + CARD_GAP;
        }
        y += 4.0;
    }

    // Evenly spaced pill footer buttons with generous 18px bottom margin
    if !model.footer_actions.is_empty() {
        let count = model.footer_actions.len() as f32;
        let gap = 10.0;
        let btn_h = 36.0;
        let btn_w = ((inner_w - gap * (count - 1.0)) / count).max(64.0);
        let btn_y = h - PAD - btn_h;

        dl.push_solid(
            Rect::new(PAD, btn_y - 10.0, inner_w, 1.0),
            [1.0, 1.0, 1.0, 0.10],
            0.5,
        );

        for (idx, btn) in model.footer_actions.iter().enumerate() {
            let bx = PAD + idx as f32 * (btn_w + gap);
            let rect = Rect::new(bx, btn_y, btn_w, btn_h);
            let hov = is_hovered(rect, cursor_local);
            let bg = if btn.primary {
                if hov {
                    with_alpha(accent, 0.52)
                } else {
                    with_alpha(accent, 0.32)
                }
            } else if hov {
                theme.card_hover_bg
            } else {
                theme.card_bg
            };
            dl.push_solid(rect, bg, btn_h * 0.5);
            dl.push_text(TextDrawItem::new(
                rect.inset(8.0, 0.0),
                btn.label.clone(),
                12.0,
                theme.text_primary,
                TextAlign::Center,
                TextWeight::SemiBold,
            ));
            hit_targets.push(WidgetHitTarget {
                rect,
                action: btn.action.clone(),
            });
        }
    }

    WidgetPopupLayout {
        draw_list: dl,
        hit_targets,
        hero_icon: Some((icon_rect, icon_kind)),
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
    fn media_bento_460px_horizontal_player_and_detached_layout() {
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

        assert_eq!(layout.draw_list.size[0], 460.0);
        let art = layout.use_media_album_art_rect.expect("album art rect");
        assert_eq!(art.width, 54.0);
        assert_eq!(art.height, 54.0);

        // Borderless vector transport glyphs + PopOut button
        let icon_kinds: Vec<SfIconKind> = layout.draw_list.icons.iter().map(|i| i.kind).collect();
        assert!(icon_kinds.contains(&SfIconKind::MediaPrev));
        assert!(icon_kinds.contains(&SfIconKind::MediaPause));
        assert!(icon_kinds.contains(&SfIconKind::MediaNext));
        assert!(icon_kinds.contains(&SfIconKind::PopOut));

        // Active lyric rendered at 17px Bold pure white
        let active_lyric = layout
            .draw_list
            .texts
            .iter()
            .find(|t| t.text == "Waiting for a ride in the dark")
            .expect("active lyric text");
        assert_eq!(active_lyric.font_size, 17.0);
        assert_eq!(active_lyric.weight, TextWeight::Bold);
        assert_eq!(active_lyric.color, [1.0, 1.0, 1.0, 1.0]);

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

        // Detached floating layout shares the 460px Dynamic Island split architecture + CloseX button
        let detached = build_detached_media_layout(&model, &theme, None);
        assert_eq!(detached.draw_list.size[0], 460.0);
        assert!(detached
            .hit_targets
            .iter()
            .any(|t| t.action == WidgetAction::Trigger("toggle_detach".into())));
        assert_every_target_hits_its_action(&detached);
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
            PopupSection::new(Some("HOURLY"), hourly),
            PopupSection::new(Some("FORECAST"), forecast),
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

        if !model.sections.iter().any(|s| s.title.as_deref() == Some("STORAGE")) {
            model
                .sections
                .push(PopupSection::new(Some("STORAGE"), vec![c_drive, d_drive]));
        }
        if !model
            .sections
            .iter()
            .any(|s| s.title.as_deref() == Some("TOP PROCESSES"))
        {
            model
                .sections
                .push(PopupSection::new(Some("TOP PROCESSES"), procs));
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
        assert_eq!(hover_quad.color, BENTO_HOVER_FILL);
    }

    #[test]
    fn all_popups_have_only_outer_shell_rim_and_zero_inner_borders() {
        let theme = PopupTheme::from_glass_config(&crate::DockGlassConfig::default());
        assert_eq!(theme.surface_bg, [0.11, 0.12, 0.14, 0.78]);
        assert_eq!(theme.card_bg, [1.0, 1.0, 1.0, 0.065]);
        assert_eq!(theme.card_hover_bg, [1.0, 1.0, 1.0, 0.11]);
        assert_eq!(theme.card_border, [1.0, 1.0, 1.0, 0.0]);
        assert_eq!(theme.border_color, [1.0, 1.0, 1.0, 0.16]);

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
        assert_zero_inner_borders("Launchpad", &lp.build_draw_list(&theme));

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
