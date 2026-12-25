//! Compact Media Pill + Detachable Resizable Floating Lyrics Player widget.
//!
//! Features:
//! - Compact bar pill with album art slot, 3-bar audio-reactive EQ wave, and track title
//! - 3-color ambient palette extraction from album art RGBA pixels with a B&W saturation guard
//! - Smooth 3.0s ambient palette cross-fade driven by `tick(dt_secs)`
//! - Audio-reactive wave phase and smoothed amplitude for Liquid Glass rim modulation
//! - Detachable, resizable Floating Lyrics Player (`DetachedPlayerState`) with drag/resize
//!   bounds clamping, scrubbable seek bar, and synced `lrclib` LRC lyrics tracking.

use serde::{Deserialize, Serialize};

use neux_glass_wgpu::quad_flags;

use super::{
    push_pill_chrome, DockWidget, MediaControlCmd, PopupButton, PopupItem, PopupSection,
    WidgetAction, WidgetCommand, WidgetPopupModel, WidgetRect,
};
use crate::{DockWidgetsConfig, UiQuad};

/// Duration of the ambient album-art palette cross-fade in seconds.
pub const PALETTE_CROSSFADE_SECS: f32 = 3.0;

/// Minimum saturation required before an album cover is treated as chromatic rather than B&W.
const BW_SATURATION_GUARD: f32 = 0.12;

/// 3-color ambient glass palette extracted from album artwork.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AmbientPalette {
    pub primary: [f32; 4],
    pub secondary: [f32; 4],
    pub accent: [f32; 4],
    pub is_monochrome: bool,
}

impl Default for AmbientPalette {
    fn default() -> Self {
        Self::neutral_glass()
    }
}

impl AmbientPalette {
    /// Clean neutral frosted glass palette used as fallback for B&W / grayscale covers.
    pub const fn neutral_glass() -> Self {
        Self {
            primary: [0.22, 0.25, 0.30, 1.0],
            secondary: [0.34, 0.38, 0.44, 1.0],
            accent: [0.76, 0.80, 0.86, 1.0],
            is_monochrome: true,
        }
    }

    /// Linearly interpolate between two palettes (`t` clamped to `0.0..=1.0`).
    pub fn lerp(a: Self, b: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self {
            primary: lerp_rgba(a.primary, b.primary, t),
            secondary: lerp_rgba(a.secondary, b.secondary, t),
            accent: lerp_rgba(a.accent, b.accent, t),
            is_monochrome: if t >= 0.5 {
                b.is_monochrome
            } else {
                a.is_monochrome
            },
        }
    }
}

fn lerp_rgba(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
        a[3] + (b[3] - a[3]) * t,
    ]
}

fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let s = if max > 1e-5 { delta / max } else { 0.0 };
    let h = if delta <= 1e-5 {
        0.0
    } else if (max - r).abs() <= 1e-5 {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if (max - g).abs() <= 1e-5 {
        60.0 * (((b - r) / delta) + 2.0)
    } else {
        60.0 * (((r - g) / delta) + 4.0)
    };
    (h, s, max)
}

/// Extract a 3-color ambient glass palette from RGBA8 album art pixels.
///
/// Includes a B&W saturation guard: if the image lacks sufficient color saturation
/// (grayscale, sepia-free monochrome, or near-black/white artwork), this returns
/// [`AmbientPalette::neutral_glass()`] so the Dock glass never picks up muddy tints.
pub fn extract_ambient_palette(rgba: &[u8], width: u32, height: u32) -> AmbientPalette {
    let pixel_count = (width as usize).saturating_mul(height as usize);
    if pixel_count == 0 || rgba.len() < pixel_count * 4 {
        return AmbientPalette::neutral_glass();
    }

    // Subsample at most ~1024 pixels for fast O(1) extraction on large album covers.
    let stride = (pixel_count / 1024).max(1);
    let mut hue_bins: [(f32, f32, f32, f32); 12] = [(0.0, 0.0, 0.0, 0.0); 12];
    let mut sat_sum = 0.0f32;
    let mut max_sat = 0.0f32;
    let mut sampled = 0u32;

    let mut idx = 0usize;
    while idx < pixel_count {
        let base = idx * 4;
        let a = rgba[base + 3] as f32 / 255.0;
        if a > 0.25 {
            let r = rgba[base] as f32 / 255.0;
            let g = rgba[base + 1] as f32 / 255.0;
            let b = rgba[base + 2] as f32 / 255.0;
            let (h, s, v) = rgb_to_hsv(r, g, b);
            sat_sum += s;
            max_sat = max_sat.max(s);
            sampled += 1;

            if s >= BW_SATURATION_GUARD && v > 0.08 && v < 0.98 {
                let bin = ((h / 30.0).floor() as usize) % 12;
                let weight = s * (0.4 + 0.6 * v);
                hue_bins[bin].0 += r * weight;
                hue_bins[bin].1 += g * weight;
                hue_bins[bin].2 += b * weight;
                hue_bins[bin].3 += weight;
            }
        }
        idx += stride;
    }

    if sampled == 0 {
        return AmbientPalette::neutral_glass();
    }

    let avg_sat = sat_sum / sampled as f32;
    if avg_sat < BW_SATURATION_GUARD && max_sat < BW_SATURATION_GUARD * 1.6 {
        return AmbientPalette::neutral_glass();
    }

    let mut ranked: Vec<(usize, f32)> = hue_bins
        .iter()
        .enumerate()
        .filter(|(_, bin)| bin.3 > 1e-4)
        .map(|(i, bin)| (i, bin.3))
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));

    if ranked.is_empty() {
        return AmbientPalette::neutral_glass();
    }

    let color_of = |bin_idx: usize| -> [f32; 4] {
        let (r, g, b, w) = hue_bins[bin_idx];
        if w <= 1e-4 {
            return AmbientPalette::neutral_glass().primary;
        }
        [(r / w).clamp(0.0, 1.0), (g / w).clamp(0.0, 1.0), (b / w).clamp(0.0, 1.0), 1.0]
    };

    let primary = color_of(ranked[0].0);
    let secondary = if ranked.len() >= 2 {
        color_of(ranked[1].0)
    } else {
        lerp_rgba(primary, [0.16, 0.18, 0.24, 1.0], 0.35)
    };
    let accent = if ranked.len() >= 3 {
        color_of(ranked[2].0)
    } else {
        lerp_rgba(primary, [1.0, 1.0, 1.0, 1.0], 0.32)
    };

    AmbientPalette {
        primary,
        secondary,
        accent,
        is_monochrome: false,
    }
}

/// A single timestamped lyric line from an LRC / lrclib payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricLine {
    pub time_ms: u64,
    pub text: String,
}

/// Parse standard `[mm:ss.xx]` or `[mm:ss.xxx]` LRC synced lyrics into sorted [`LyricLine`]s.
pub fn parse_lrc(lrc: &str) -> Vec<LyricLine> {
    let mut lines = Vec::new();

    for raw_line in lrc.lines() {
        let mut rest = raw_line.trim();
        let mut timestamps = Vec::new();

        while rest.starts_with('[') {
            let Some(close) = rest.find(']') else {
                break;
            };
            let tag = &rest[1..close];
            if let Some(ms) = parse_lrc_timestamp(tag) {
                timestamps.push(ms);
            }
            rest = &rest[close + 1..];
        }

        let text = rest.trim();
        if text.is_empty() || timestamps.is_empty() {
            continue;
        }

        for time_ms in timestamps {
            lines.push(LyricLine {
                time_ms,
                text: text.to_string(),
            });
        }
    }

    lines.sort_by_key(|line| line.time_ms);
    lines
}

fn parse_lrc_timestamp(tag: &str) -> Option<u64> {
    let (min_str, sec_part) = tag.split_once(':')?;
    let minutes: u64 = min_str.trim().parse().ok()?;
    let (sec_str, frac_str) = match sec_part.split_once('.') {
        Some((s, f)) => (s, Some(f)),
        None => (sec_part, None),
    };
    let seconds: u64 = sec_str.trim().parse().ok()?;
    let millis: u64 = match frac_str {
        Some(f) if f.len() == 1 => f.parse::<u64>().ok()? * 100,
        Some(f) if f.len() == 2 => f.parse::<u64>().ok()? * 10,
        Some(f) if f.len() >= 3 => f.get(..3)?.parse::<u64>().ok()?,
        _ => 0,
    };
    Some(minutes * 60_000 + seconds * 1_000 + millis)
}

/// Active media track metadata shown in the Media Pill and Detached Lyrics Player.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaTrack {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub has_album_art: bool,
}

impl Default for MediaTrack {
    fn default() -> Self {
        Self {
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            playing: false,
            position_ms: 0,
            duration_ms: 0,
            has_album_art: false,
        }
    }
}

impl MediaTrack {
    pub fn progress_ratio(&self) -> f32 {
        if self.duration_ms == 0 {
            return 0.0;
        }
        (self.position_ms as f32 / self.duration_ms as f32).clamp(0.0, 1.0)
    }

    pub fn is_active(&self) -> bool {
        !self.title.is_empty()
    }
}

/// Mouse capture drag/resize mode for the detached floating lyrics window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DragMode {
    #[default]
    None,
    Move,
    ResizeRight,
    ResizeBottom,
    ResizeBottomRight,
}

/// State for the detachable, resizable Floating Lyrics Player window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DetachedPlayerState {
    pub visible: bool,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub min_width: f32,
    pub min_height: f32,
    pub max_width: f32,
    pub max_height: f32,
    pub drag_mode: DragMode,
    pub drag_anchor_pointer: [f32; 2],
    pub drag_anchor_rect: [f32; 4],
    pub lyrics: Vec<LyricLine>,
}

impl Default for DetachedPlayerState {
    fn default() -> Self {
        Self {
            visible: false,
            x: 120.0,
            y: 120.0,
            width: 340.0,
            height: 420.0,
            min_width: 260.0,
            min_height: 240.0,
            max_width: 560.0,
            max_height: 760.0,
            drag_mode: DragMode::None,
            drag_anchor_pointer: [0.0, 0.0],
            drag_anchor_rect: [120.0, 120.0, 340.0, 420.0],
            lyrics: Vec::new(),
        }
    }
}

impl DetachedPlayerState {
    /// Load synced lyrics from raw LRC text.
    pub fn load_lrc(&mut self, lrc: &str) {
        self.lyrics = parse_lrc(lrc);
    }

    /// Return the index of the currently active synced lyric line for `position_ms`.
    pub fn active_lyric_index(&self, position_ms: u64) -> Option<usize> {
        if self.lyrics.is_empty() {
            return None;
        }
        let partition = self.lyrics.partition_point(|line| line.time_ms <= position_ms);
        if partition == 0 {
            None
        } else {
            Some(partition - 1)
        }
    }

    /// Return a centered slice of lyric lines around the active timestamp for display.
    pub fn visible_lyric_window(&self, position_ms: u64, radius: usize) -> Vec<(usize, &LyricLine, bool)> {
        if self.lyrics.is_empty() {
            return Vec::new();
        }
        let active = self.active_lyric_index(position_ms);
        let center = active.unwrap_or(0);
        let start = center.saturating_sub(radius);
        let end = (center + radius + 1).min(self.lyrics.len());
        (start..end)
            .map(|i| (i, &self.lyrics[i], active == Some(i)))
            .collect()
    }

    /// Begin a mouse-captured move or resize gesture.
    pub fn begin_drag(&mut self, mode: DragMode, pointer_x: f32, pointer_y: f32) {
        self.drag_mode = mode;
        self.drag_anchor_pointer = [pointer_x, pointer_y];
        self.drag_anchor_rect = [self.x, self.y, self.width, self.height];
    }

    /// Update bounds during a mouse-captured move/resize, clamped to `work_area` `[x, y, w, h]`.
    pub fn update_drag(&mut self, pointer_x: f32, pointer_y: f32, work_area: WidgetRect) {
        if self.drag_mode == DragMode::None {
            return;
        }
        let dx = pointer_x - self.drag_anchor_pointer[0];
        let dy = pointer_y - self.drag_anchor_pointer[1];
        let [ax, ay, aw, ah] = self.drag_anchor_rect;

        match self.drag_mode {
            DragMode::None => {}
            DragMode::Move => {
                let max_x = (work_area.x + work_area.width - self.width).max(work_area.x);
                let max_y = (work_area.y + work_area.height - self.height).max(work_area.y);
                self.x = (ax + dx).clamp(work_area.x, max_x);
                self.y = (ay + dy).clamp(work_area.y, max_y);
            }
            DragMode::ResizeRight => {
                let max_w = self.max_width.min(work_area.x + work_area.width - ax);
                self.width = (aw + dx).clamp(self.min_width, max_w.max(self.min_width));
            }
            DragMode::ResizeBottom => {
                let max_h = self.max_height.min(work_area.y + work_area.height - ay);
                self.height = (ah + dy).clamp(self.min_height, max_h.max(self.min_height));
            }
            DragMode::ResizeBottomRight => {
                let max_w = self.max_width.min(work_area.x + work_area.width - ax);
                let max_h = self.max_height.min(work_area.y + work_area.height - ay);
                self.width = (aw + dx).clamp(self.min_width, max_w.max(self.min_width));
                self.height = (ah + dy).clamp(self.min_height, max_h.max(self.min_height));
            }
        }
    }

    /// Release mouse capture after drag/resize finishes.
    pub fn end_drag(&mut self) {
        self.drag_mode = DragMode::None;
    }

    /// Convert a pointer X coordinate over the seek bar into a clamped `0.0..=1.0` seek ratio.
    pub fn scrub_seek_ratio(pointer_x: f32, bar_x: f32, bar_width: f32) -> f32 {
        if bar_width <= 1e-3 {
            return 0.0;
        }
        ((pointer_x - bar_x) / bar_width).clamp(0.0, 1.0)
    }
}

/// Compact Media Pill + Detachable Lyrics Player widget.
pub struct MediaWidget {
    pub track: MediaTrack,
    pub previous_palette: AmbientPalette,
    pub target_palette: AmbientPalette,
    pub crossfade_elapsed: f32,
    pub wave_phase: f32,
    pub wave_amp: f32,
    pub target_audio_level: f32,
    pub detached_player: DetachedPlayerState,
    last_art_hash: Option<u64>,
    last_lrc: String,
}

impl Default for MediaWidget {
    fn default() -> Self {
        let neutral = AmbientPalette::neutral_glass();
        Self {
            track: MediaTrack::default(),
            previous_palette: neutral,
            target_palette: neutral,
            crossfade_elapsed: PALETTE_CROSSFADE_SECS,
            wave_phase: 0.0,
            wave_amp: 0.0,
            target_audio_level: 0.0,
            detached_player: DetachedPlayerState::default(),
            last_art_hash: None,
            last_lrc: String::new(),
        }
    }
}

fn art_hash(rgba: &[u8], w: u32, h: u32) -> u64 {
    let mut hsh: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in rgba {
        hsh ^= b as u64;
        hsh = hsh.wrapping_mul(0x100_0000_01b3);
    }
    hsh ^ ((w as u64) << 32) ^ (h as u64)
}

impl MediaWidget {
    /// Update track metadata and optionally cross-fade to a newly extracted album art palette.
    pub fn update_track(&mut self, track: MediaTrack, album_art_rgba: Option<(&[u8], u32, u32)>) {
        self.track = track;
        if let Some((rgba, w, h)) = album_art_rgba {
            let hash = art_hash(rgba, w, h);
            if self.last_art_hash != Some(hash) {
                self.last_art_hash = Some(hash);
                let next = extract_ambient_palette(rgba, w, h);
                self.set_target_palette(next);
            }
        }
    }

    /// Start a 3-second cross-fade to a new ambient palette.
    pub fn set_target_palette(&mut self, next: AmbientPalette) {
        if next == self.target_palette {
            return;
        }
        self.previous_palette = self.current_palette();
        self.target_palette = next;
        self.crossfade_elapsed = 0.0;
    }

    /// Compute the currently active cross-faded ambient palette.
    pub fn current_palette(&self) -> AmbientPalette {
        let t = (self.crossfade_elapsed / PALETTE_CROSSFADE_SECS).clamp(0.0, 1.0);
        AmbientPalette::lerp(self.previous_palette, self.target_palette, t)
    }

    /// Feed a real-time normalized audio peak/RMS level (`0.0..=1.0`) for the EQ & rim wave.
    pub fn set_audio_level(&mut self, level: f32) {
        self.target_audio_level = level.clamp(0.0, 1.0);
    }

    /// Compute the 3 animated EQ bar heights (`0.15..=1.0`) for the compact Media Pill.
    pub fn eq_bar_heights(&self) -> [f32; 3] {
        if !self.track.playing {
            return [0.22, 0.22, 0.22];
        }
        // The loudness sets the height; the phase only keeps the bars from moving as one.
        [(1.0, 0.0), (1.35, 1.4), (0.85, 2.7)].map(|(speed, offset)| {
            let sway = (self.wave_phase * speed + offset).sin() * 0.5 + 0.5;
            0.18 + 0.82 * self.wave_amp * (0.45 + 0.55 * sway)
        })
    }
}

impl DockWidget for MediaWidget {
    fn id(&self) -> &'static str {
        "media"
    }

    fn label(&self) -> &'static str {
        "Media"
    }

    fn bar_width_logical(&self, bar_height: f32) -> f32 {
        (bar_height * 2.85).clamp(148.0, 196.0)
    }

    fn is_visible(&self, config: &DockWidgetsConfig) -> bool {
        config.media_pill && self.track.is_active()
    }

    fn tick(&mut self, dt_secs: f32) -> bool {
        let dt = dt_secs.clamp(0.0, 0.1);
        let mut dirty = false;

        if self.crossfade_elapsed < PALETTE_CROSSFADE_SECS {
            self.crossfade_elapsed = (self.crossfade_elapsed + dt).min(PALETTE_CROSSFADE_SECS);
            if PALETTE_CROSSFADE_SECS - self.crossfade_elapsed <= 1e-4 {
                self.crossfade_elapsed = PALETTE_CROSSFADE_SECS;
            }
            dirty = true;
        }

        let target_amp = if self.track.playing {
            self.target_audio_level
        } else {
            0.0
        };
        let amp_delta = target_amp - self.wave_amp;
        if amp_delta.abs() > 0.002 {
            // Up with the beat, down a little slower.
            let rate = if amp_delta > 0.0 { 28.0 } else { 12.0 };
            self.wave_amp += amp_delta * (dt * rate).min(1.0);
            dirty = true;
        } else {
            self.wave_amp = target_amp;
        }

        if self.track.playing {
            // 20 turns are whole turns for every bar, so none of them jumps here.
            self.wave_phase = (self.wave_phase + dt * (6.0 + self.wave_amp * 6.0))
                % (std::f32::consts::TAU * 20.0);
            self.track.position_ms = (self.track.position_ms + (dt * 1000.0) as u64)
                .min(self.track.duration_ms.max(self.track.position_ms));
            dirty = true;
        }

        dirty
    }

    fn build_bar_quads(
        &self,
        bounds: WidgetRect,
        hovered: bool,
        pressed: bool,
        out: &mut Vec<UiQuad>,
    ) {
        let palette = self.current_palette();
        push_pill_chrome(bounds, hovered, pressed, palette.primary, out);

        // Ambient 2-stop glow sweep inside the pill
        let mut sweep = UiQuad::solid(
            [bounds.x + 1.0, bounds.y + 1.0],
            [bounds.width - 2.0, bounds.height - 2.0],
            [palette.secondary[0], palette.secondary[1], palette.secondary[2], 0.16],
            (bounds.height * 0.42).clamp(9.0, 17.0),
        );
        sweep.flags = quad_flags::GLOSSY_SHEEN;
        out.push(sweep);

        // Album art rounded square slot on the left
        let art_size = (bounds.height - 8.0).max(20.0);
        let art_x = bounds.x + 5.0;
        let art_y = bounds.y + (bounds.height - art_size) * 0.5;
        let art_quad = if self.track.has_album_art {
            UiQuad::textured([art_x, art_y], [art_size, art_size], [0.0, 0.0], [1.0, 1.0], 7.0)
        } else {
            UiQuad::solid([art_x, art_y], [art_size, art_size], palette.accent, 7.0)
        };
        out.push(art_quad);

        // 3-bar EQ wave on the right side of the pill
        let bars = self.eq_bar_heights();
        let bar_w = 3.0;
        let bar_gap = 2.5;
        let max_bar_h = (bounds.height - 14.0).max(10.0);
        let right_x = bounds.x + bounds.width - 10.0 - (bar_w * 3.0 + bar_gap * 2.0);
        for (i, h_ratio) in bars.iter().enumerate() {
            let h = (max_bar_h * h_ratio).max(3.0);
            let x = right_x + i as f32 * (bar_w + bar_gap);
            let y = bounds.y + (bounds.height - h) * 0.5;
            out.push(UiQuad::solid([x, y], [bar_w, h], palette.accent, 1.5));
        }
    }

    fn build_popup_model(&self) -> Option<WidgetPopupModel> {
        let palette = self.current_palette();
        let mut model = WidgetPopupModel::new(self.id(), &self.track.title);
        model.subtitle = Some(if self.track.album.is_empty() {
            self.track.artist.clone()
        } else {
            format!("{} — {}", self.track.artist, self.track.album)
        });
        model.width_logical = 340.0;
        model.accent_rgba = palette.accent;

        let mut progress_item = PopupItem::new(
            "seek",
            if self.track.playing { "Playing" } else { "Paused" },
            WidgetAction::Seek(self.track.progress_ratio()),
        );
        progress_item.progress = Some(self.track.progress_ratio());
        progress_item.value = Some(format!(
            "{} / {}",
            format_ms(self.track.position_ms),
            format_ms(self.track.duration_ms)
        ));

        let mut sections = vec![PopupSection::new(Some("Now Playing"), vec![progress_item])];

        let lyric_window = self.detached_player.visible_lyric_window(self.track.position_ms, 2);
        if !lyric_window.is_empty() {
            let items = lyric_window
                .into_iter()
                .map(|(idx, line, is_active)| {
                    let mut item = PopupItem::new(
                        format!("lyric_{idx}"),
                        line.text.clone(),
                        WidgetAction::Seek(if self.track.duration_ms > 0 {
                            line.time_ms as f32 / self.track.duration_ms as f32
                        } else {
                            0.0
                        }),
                    );
                    item.badge = if is_active { Some("NOW".to_string()) } else { None };
                    item.accent_rgba = if is_active { Some(palette.accent) } else { None };
                    item
                })
                .collect();
            sections.push(PopupSection::new(Some("Synced Lyrics"), items));
        }

        model.sections = sections;
        model.footer_actions = vec![
            PopupButton::new("Prev", WidgetAction::Trigger("prev".to_string())),
            PopupButton::primary(
                if self.track.playing { "Pause" } else { "Play" },
                WidgetAction::Trigger("play_pause".to_string()),
            ),
            PopupButton::new("Next", WidgetAction::Trigger("next".to_string())),
            PopupButton::new("Lyrics", WidgetAction::Trigger("detach".to_string())),
        ];
        Some(model)
    }

    fn handle_action(&mut self, action: &WidgetAction) -> WidgetCommand {
        match action {
            WidgetAction::Click => WidgetCommand::OpenPopup(self.id()),
            WidgetAction::RightClick => {
                self.track.playing = !self.track.playing;
                WidgetCommand::MediaControl(MediaControlCmd::PlayPause)
            }
            WidgetAction::Seek(ratio) => {
                let r = ratio.clamp(0.0, 1.0);
                self.track.position_ms = (self.track.duration_ms as f32 * r) as u64;
                WidgetCommand::MediaControl(MediaControlCmd::SeekRatio(r))
            }
            WidgetAction::Trigger(cmd) => match cmd.as_str() {
                "play_pause" => {
                    self.track.playing = !self.track.playing;
                    WidgetCommand::MediaControl(MediaControlCmd::PlayPause)
                }
                "next" => WidgetCommand::MediaControl(MediaControlCmd::Next),
                "prev" => WidgetCommand::MediaControl(MediaControlCmd::Previous),
                "detach" => {
                    self.detached_player.visible = !self.detached_player.visible;
                    WidgetCommand::DetachLyricsPlayer
                }
                _ => WidgetCommand::None,
            },
            _ => WidgetCommand::None,
        }
    }

    fn on_live_data(&mut self, data: &crate::DockLiveData) {
        if let Some(level) = data.media_audio_level {
            self.set_audio_level(level);
        }
        if let Some(m) = &data.media {
            let track = MediaTrack {
                title: m.title.clone(),
                artist: m.artist.clone(),
                album: m.album.clone(),
                playing: m.playing,
                position_ms: m.position_ms,
                duration_ms: m.duration_ms,
                has_album_art: m.album_art_rgba.is_some(),
            };
            let art_ref = m
                .album_art_rgba
                .as_ref()
                .map(|(w, h, px)| (px.as_slice(), *w, *h));
            self.update_track(track, art_ref);
            self.set_audio_level(m.audio_level);
            if let Some(lrc) = &m.lrc_lyrics {
                if self.last_lrc != *lrc {
                    self.last_lrc = lrc.clone();
                    self.detached_player.load_lrc(lrc);
                }
            }
        }
    }

    fn audio_wave(&self) -> Option<(f32, [f32; 3])> {
        self.track.playing.then(|| (self.wave_amp, self.eq_bar_heights()))
    }

    fn bar_pill_text(&self) -> Option<String> {
        if self.track.title.is_empty() {
            None
        } else {
            Some(self.track.title.clone())
        }
    }
}

fn format_ms(ms: u64) -> String {
    let total_secs = ms / 1000;
    format!("{}:{:02}", total_secs / 60, total_secs % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_extraction_guards_bw_images_and_extracts_chromatic_covers() {
        // Pure grayscale / B&W 4x4 artwork should trigger the B&W saturation guard.
        let mut bw = Vec::with_capacity(4 * 4 * 4);
        for i in 0..16u8 {
            let v = i * 15;
            bw.extend_from_slice(&[v, v, v, 255]);
        }
        let bw_palette = extract_ambient_palette(&bw, 4, 4);
        assert!(bw_palette.is_monochrome);
        assert_eq!(bw_palette, AmbientPalette::neutral_glass());

        // Vibrant cyan + magenta cover should produce a chromatic 3-color palette.
        let mut vibrant = Vec::with_capacity(4 * 4 * 4);
        for i in 0..16 {
            if i < 10 {
                vibrant.extend_from_slice(&[30, 190, 245, 255]);
            } else {
                vibrant.extend_from_slice(&[235, 55, 165, 255]);
            }
        }
        let color_palette = extract_ambient_palette(&vibrant, 4, 4);
        assert!(!color_palette.is_monochrome);
        assert!(color_palette.primary[2] > color_palette.primary[0]);
    }

    #[test]
    fn palette_crossfade_advances_over_three_seconds() {
        let mut widget = MediaWidget::default();
        widget.track.title = "Test Song".into();
        widget.track.playing = true;
        let target = AmbientPalette {
            primary: [0.9, 0.2, 0.3, 1.0],
            secondary: [0.2, 0.4, 0.9, 1.0],
            accent: [1.0, 0.8, 0.3, 1.0],
            is_monochrome: false,
        };
        widget.set_target_palette(target);
        assert_eq!(widget.crossfade_elapsed, 0.0);

        // Advance 1.5s (15 ticks of 0.1s) -> halfway
        for _ in 0..15 {
            assert!(widget.tick(0.1));
        }
        let mid = widget.current_palette();
        assert!((mid.primary[0] - (0.22 + 0.9) * 0.5).abs() < 0.02);

        // Advance another 1.5s -> complete
        for _ in 0..15 {
            widget.tick(0.1);
        }
        assert_eq!(widget.current_palette(), target);
    }

    #[test]
    fn detached_player_parses_lrc_tracks_active_index_and_clamps_drag() {
        let mut player = DetachedPlayerState::default();
        player.load_lrc(
            "[ti:Sample]\n[00:05.00]First line\n[00:12.50]Second line\n[00:20.250]Third line\n",
        );
        assert_eq!(player.lyrics.len(), 3);
        assert_eq!(player.active_lyric_index(4_999), None);
        assert_eq!(player.active_lyric_index(5_000), Some(0));
        assert_eq!(player.active_lyric_index(12_500), Some(1));
        assert_eq!(player.active_lyric_index(99_000), Some(2));

        let work = WidgetRect::new(0.0, 0.0, 1920.0, 1040.0);
        player.begin_drag(DragMode::Move, 100.0, 100.0);
        player.update_drag(-500.0, 2000.0, work);
        assert_eq!(player.x, 0.0);
        assert_eq!(player.y, 1040.0 - player.height);
        player.end_drag();
        assert_eq!(player.drag_mode, DragMode::None);

        let ratio = DetachedPlayerState::scrub_seek_ratio(150.0, 100.0, 200.0);
        assert!((ratio - 0.25).abs() < 1e-4);

        // Malformed non-ASCII fractional timestamps must be skipped, not panic.
        player.load_lrc("[00:10.aキ]broken\n[00:10.25]ok\n");
        assert_eq!(player.lyrics.len(), 1);
        assert_eq!(player.lyrics[0].text, "ok");
    }

    #[test]
    fn audio_level_live_data_updates_level_without_replacing_track() {
        let mut widget = MediaWidget::default();
        let data = crate::DockLiveData {
            media_audio_level: Some(0.75),
            ..Default::default()
        };
        widget.on_live_data(&data);
        assert!((widget.target_audio_level - 0.75).abs() < 1e-6);
        assert!(widget.track.title.is_empty());
    }

    #[test]
    fn equalizer_follows_the_loudness() {
        let mut widget = MediaWidget::default();
        assert_eq!(widget.audio_wave(), None);
        widget.track.playing = true;
        let mut peak = |level: f32| {
            widget.set_audio_level(level);
            for _ in 0..30 {
                widget.tick(0.033);
            }
            let (amp, bars) = widget.audio_wave().unwrap();
            assert!((amp - level).abs() < 0.02, "{amp} for {level}");
            assert!(bars.iter().all(|b| (0.17..=1.0).contains(b)), "{bars:?}");
            bars.into_iter().fold(0.0, f32::max)
        };
        assert!(peak(1.0) > 0.5);
        assert!(peak(0.0) < 0.21);
    }

    #[test]
    fn repeated_album_art_skips_palette_reextraction() {
        let mut widget = MediaWidget::default();
        let art = [255u8, 0, 0, 255, 0, 255, 0, 255];
        let track = MediaTrack {
            title: "Track".to_string(),
            duration_ms: 180_000,
            ..Default::default()
        };
        widget.update_track(track.clone(), Some((&art, 2, 1)));
        let custom = AmbientPalette {
            primary: [0.5, 0.5, 0.5, 1.0],
            secondary: [0.2, 0.4, 0.9, 1.0],
            accent: [1.0, 0.8, 0.3, 1.0],
            is_monochrome: false,
        };
        widget.target_palette = custom;
        widget.update_track(track, Some((&art, 2, 1)));
        assert_eq!(widget.target_palette, custom);
    }
}
