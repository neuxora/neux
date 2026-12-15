//! Native Direct2D + DirectWrite Compact / Minimal / Media / Lyrics / HUD pill renderer.

use crate::platform::media::MediaState;
use crate::platform::system_hud::{BatteryStatus, HudEventPayload, PopupEventPayload};
use crate::render::compositor::PillRect;
use crate::services::store::SettingsState;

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
}

#[cfg(windows)]
pub fn draw_compact_pill(
    comp: &crate::render::compositor::NativeCompositor,
    pill: &PillRect,
    vm: &CompactViewModel<'_>,
    album_art: Option<&windows::Win32::Graphics::Direct2D::ID2D1Bitmap>,
) {
    use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
    use windows::Win32::Graphics::Direct2D::{
        D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_INTERPOLATION_MODE_LINEAR,
        D2D1_ROUNDED_RECT,
    };

    use crate::render::tokens::colors;

    if vm.opacity <= 0.02 {
        return;
    }

    let ctx = &comp.d2d_ctx;
    let alpha = vm.opacity.clamp(0.0, 1.0);
    let cy = pill.top + pill.height * 0.5;

    unsafe {
        // 1. Transient HUD Mode (Volume / Brightness / Caps Lock / Input Language)
        if let Some(hud) = vm.active_hud {
            let pad_x = 16.0;
            let bar_x = pill.left + pad_x + 26.0;
            let bar_w = (pill.width - pad_x * 2.0 - 74.0).max(40.0);
            let bar_h = 6.0;

            let muted = hud.kind == "volume" && hud.muted == Some(true);
            let accent = match hud.kind.as_str() {
                "volume" if muted => colors::ACCENT_ROSE,
                "brightness" => colors::ACCENT_AMBER,
                "caps_lock" if hud.active == Some(true) => colors::ACCENT_GREEN,
                "caps_lock" => colors::TEXT_SECONDARY,
                _ => colors::ACCENT_BLUE,
            };

            // Left indicator icon circle
            if let Ok(icon_brush) = comp.create_brush(accent.with_alpha(alpha).to_d2d()) {
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: pill.left + pad_x + 8.0,
                            y: cy,
                        },
                        radiusX: 5.5,
                        radiusY: 5.5,
                    },
                    &icon_brush,
                );
            }

            if hud.kind == "volume" || hud.kind == "brightness" {
                // Background track
                if let Ok(bg) = comp.create_brush(colors::TRACK_BG.with_alpha(colors::TRACK_BG.a * alpha).to_d2d()) {
                    let track = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: bar_x,
                            top: cy - bar_h * 0.5,
                            right: bar_x + bar_w,
                            bottom: cy + bar_h * 0.5,
                        },
                        radiusX: bar_h * 0.5,
                        radiusY: bar_h * 0.5,
                    };
                    ctx.FillRoundedRectangle(&track, &bg);
                }
                // Filled level
                let frac = if muted {
                    0.0
                } else {
                    (vm.hud_level_anim / 100.0).clamp(0.0, 1.0)
                };
                if frac > 0.01 {
                    if let Ok(fill) = comp.create_brush(accent.with_alpha(alpha).to_d2d()) {
                        let fill_w = (bar_w * frac).max(bar_h);
                        let bar = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: bar_x,
                                top: cy - bar_h * 0.5,
                                right: bar_x + fill_w,
                                bottom: cy + bar_h * 0.5,
                            },
                            radiusX: bar_h * 0.5,
                            radiusY: bar_h * 0.5,
                        };
                        ctx.FillRoundedRectangle(&bar, &fill);
                    }
                }
            }

            // Right-aligned label (e.g. "64%" or "Caps Lock On" or "ENG")
            let label = if muted { Some("Muted".to_string()) } else { hud.label.clone() };
            if let Some(ref label) = label {
                if let Ok(text_brush) = comp.create_brush(colors::TEXT_PRIMARY.with_alpha(colors::TEXT_PRIMARY.a * alpha).to_d2d()) {
                    let wide: Vec<u16> = label.encode_utf16().collect();
                    let rect = D2D_RECT_F {
                        left: pill.left + pad_x + 22.0,
                        top: pill.top,
                        right: pill.right() - pad_x,
                        bottom: pill.bottom(),
                    };
                    ctx.DrawText(
                        &wide,
                        &comp.formats.hud_label,
                        &rect,
                        &text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }
            return;
        }

        // 1b. System popup (Battery / Wi-Fi / Bluetooth): dot + title left, subtitle right.
        if let Some(p) = vm.active_popup {
            let pad_x = 16.0;
            let accent = match p.state.as_str() {
                "low" => colors::ACCENT_AMBER,
                "critical" | "disconnected" => colors::ACCENT_ROSE,
                "limited" => colors::ACCENT_AMBER,
                "charging" | "full" | "connected" => colors::ACCENT_GREEN,
                _ => colors::ACCENT_BLUE,
            };
            if let Ok(b) = comp.create_brush(accent.with_alpha(alpha).to_d2d()) {
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: pill.left + pad_x + 8.0, y: cy },
                        radiusX: 5.5,
                        radiusY: 5.5,
                    },
                    &b,
                );
            }
            let text_left = pill.left + pad_x + 26.0;
            if let Ok(tb) = comp.create_brush(colors::TEXT_PRIMARY.with_alpha(colors::TEXT_PRIMARY.a * alpha).to_d2d()) {
                let wide: Vec<u16> = p.title.encode_utf16().collect();
                let rect = D2D_RECT_F {
                    left: text_left,
                    top: pill.top,
                    right: pill.left + pill.width * 0.58,
                    bottom: pill.bottom(),
                };
                ctx.DrawText(
                    &wide,
                    &comp.formats.compact_title,
                    &rect,
                    &tb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            if let Ok(sb) = comp.create_brush(colors::TEXT_SECONDARY.with_alpha(colors::TEXT_SECONDARY.a * alpha).to_d2d()) {
                let wide: Vec<u16> = p.subtitle.encode_utf16().collect();
                let rect = D2D_RECT_F {
                    left: pill.left + pill.width * 0.58,
                    top: pill.top,
                    right: pill.right() - pad_x,
                    bottom: pill.bottom(),
                };
                ctx.DrawText(
                    &wide,
                    &comp.formats.hud_label,
                    &rect,
                    &sb,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            return;
        }

        // 2. Live Media / Synced Lyrics Compact Pill
        if vm.media.has_session && !vm.media.title.is_empty() {
            let pad_x = 12.0;
            let art_size = 22.0;
            let art_x = pill.left + pad_x;
            let art_y = cy - art_size * 0.5;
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
            } else if let Ok(ph_brush) = comp.create_brush(colors::SURFACE_ELEVATED.with_alpha(0.18 * alpha).to_d2d()) {
                let rrect = D2D1_ROUNDED_RECT {
                    rect: art_rect,
                    radiusX: 6.0,
                    radiusY: 6.0,
                };
                ctx.FillRoundedRectangle(&rrect, &ph_brush);
            }

            // Center text: synced lyrics line if enabled & present, else track title
            let text_left = art_x + art_size + 10.0;
            let text_right = pill.right() - pad_x - 28.0;
            let display_str = if vm.settings.music.show_lyrics {
                vm.synced_lyric_line.unwrap_or(&vm.media.title)
            } else {
                &vm.media.title
            };

            if let Ok(text_brush) = comp.create_brush(colors::TEXT_PRIMARY.with_alpha(colors::TEXT_PRIMARY.a * alpha).to_d2d()) {
                let wide: Vec<u16> = display_str.encode_utf16().collect();
                let text_rect = D2D_RECT_F {
                    left: text_left,
                    top: pill.top,
                    right: text_right.max(text_left + 10.0),
                    bottom: pill.bottom(),
                };
                let fmt = if vm.synced_lyric_line.is_some() && vm.settings.music.show_lyrics {
                    &comp.formats.compact_lyrics
                } else {
                    &comp.formats.compact_title
                };
                ctx.DrawText(
                    &wide,
                    fmt,
                    &text_rect,
                    &text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
                );
            }

            // Right: Animated 4-bar Equalizer
            let eq_right = pill.right() - pad_x;
            draw_equalizer_bars(comp, eq_right - 18.0, cy, vm.media.playing, vm.anim_time_secs, alpha);
            return;
        }

        // 3. Minimal Mode (sleek slim pill)
        if vm.settings.general.minimal {
            if let Ok(dot_brush) = comp.create_brush(colors::ACCENT_BLUE.with_alpha(0.85 * alpha).to_d2d()) {
                ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: pill.left + 16.0,
                            y: cy,
                        },
                        radiusX: 3.0,
                        radiusY: 3.0,
                    },
                    &dot_brush,
                );
            }
            if let Ok(text_brush) = comp.create_brush(colors::TEXT_PRIMARY.with_alpha(colors::TEXT_PRIMARY.a * alpha).to_d2d()) {
                let wide: Vec<u16> = vm.clock_text.encode_utf16().collect();
                let rect = D2D_RECT_F {
                    left: pill.left + 26.0,
                    top: pill.top,
                    right: pill.right() - 12.0,
                    bottom: pill.bottom(),
                };
                ctx.DrawText(
                    &wide,
                    &comp.formats.clock,
                    &rect,
                    &text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            return;
        }

        // 4. Standard Compact Idle Mode (Status Ring + Clock & Date + Original XarrIsland Mascot)
        let mut cursor_x = pill.left + 14.0;

        // Status Ring (Battery)
        if vm.settings.general.status_ring != "none" {
            let ring_cx = cursor_x + 7.0;
            if let Some((frac, col)) = vm.ring_progress {
                crate::render::pages::common::draw_arc_ring(comp, ring_cx, cy, 6.5, 2.0, frac, col, alpha);
            } else {
                draw_status_ring(comp, ring_cx, cy, vm.battery, alpha);
            }
            cursor_x += 22.0;
        }

        // Clock & Date
        if vm.settings.general.show_clock {
            if let Ok(clock_brush) = comp.create_brush(colors::TEXT_PRIMARY.with_alpha(colors::TEXT_PRIMARY.a * alpha).to_d2d()) {
                let wide_clock: Vec<u16> = vm.clock_text.encode_utf16().collect();
                let rect = D2D_RECT_F {
                    left: cursor_x,
                    top: pill.top,
                    right: cursor_x + 48.0,
                    bottom: pill.bottom(),
                };
                ctx.DrawText(
                    &wide_clock,
                    &comp.formats.clock,
                    &rect,
                    &clock_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            if let Ok(date_brush) = comp.create_brush(colors::TEXT_SECONDARY.with_alpha(colors::TEXT_SECONDARY.a * alpha).to_d2d()) {
                let wide_date: Vec<u16> = vm.focus_label.unwrap_or(vm.date_text).encode_utf16().collect();
                let rect = D2D_RECT_F {
                    left: cursor_x + 44.0,
                    top: pill.top,
                    right: pill.right() - 36.0,
                    bottom: pill.bottom(),
                };
                ctx.DrawText(
                    &wide_date,
                    &comp.formats.date,
                    &rect,
                    &date_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }

        // Original Vector XarrIsland Mascot on the right
        if vm.settings.general.mascot {
            draw_xarr_mascot(comp, pill.right() - 20.0, cy, vm.anim_time_secs, alpha);
        }
    }
}

#[cfg(windows)]
unsafe fn draw_status_ring(
    comp: &crate::render::compositor::NativeCompositor,
    cx: f32,
    cy: f32,
    battery: &BatteryStatus,
    alpha: f32,
) {
    use windows::Win32::Graphics::Direct2D::Common::D2D_POINT_2F;
    use windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE;

    use crate::render::tokens::colors;

    let ctx = &comp.d2d_ctx;
    let r = 6.5;

    // Background ring track
    if let Ok(bg) = comp.create_brush(colors::TRACK_BG.with_alpha(colors::TRACK_BG.a * alpha).to_d2d()) {
        ctx.DrawEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: r,
                radiusY: r,
            },
            &bg,
            2.0,
            None,
        );
    }

    // Active status ring color
    let color = if battery.charging {
        colors::ACCENT_BLUE
    } else if battery.percent <= 20 {
        colors::ACCENT_ROSE
    } else if battery.percent <= 45 {
        colors::ACCENT_AMBER
    } else {
        colors::ACCENT_GREEN
    };

    if let Ok(fg) = comp.create_brush(color.with_alpha(alpha).to_d2d()) {
        // Draw proportional inner dot + ring glow based on battery percentage
        let inner_r = (2.8 * (battery.percent as f32 / 100.0).clamp(0.25, 1.0)).max(1.5);
        ctx.FillEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: inner_r,
                radiusY: inner_r,
            },
            &fg,
        );
        ctx.DrawEllipse(
            &D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: r,
                radiusY: r,
            },
            &fg,
            1.6,
            None,
        );
    }
}

#[cfg(windows)]
unsafe fn draw_equalizer_bars(
    comp: &crate::render::compositor::NativeCompositor,
    left_x: f32,
    cy: f32,
    playing: bool,
    t: f32,
    alpha: f32,
) {
    use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
    use windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT;

    use crate::render::tokens::colors;

    let color = if playing {
        colors::EQ_BAR_ACTIVE
    } else {
        colors::EQ_BAR_IDLE
    };
    let Ok(brush) = comp.create_brush(color.with_alpha(color.a * alpha).to_d2d()) else {
        return;
    };

    let bar_w = 2.6;
    let gap = 2.2;
    let freqs = [5.2_f32, 7.1, 4.4, 6.3];
    let phases = [0.0_f32, 1.3, 2.7, 0.8];

    for i in 0..4 {
        let h = if playing {
            let wave = ((t * freqs[i] + phases[i]).sin() * 0.5 + 0.5).clamp(0.0, 1.0);
            4.5 + wave * 10.5
        } else {
            4.0
        };
        let x = left_x + i as f32 * (bar_w + gap);
        let rrect = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: x,
                top: cy - h * 0.5,
                right: x + bar_w,
                bottom: cy + h * 0.5,
            },
            radiusX: 1.3,
            radiusY: 1.3,
        };
        comp.d2d_ctx.FillRoundedRectangle(&rrect, &brush);
    }
}

/// Original minimalist vector XarrIsland Mascot (floating capsule buddy with gentle breathing & blink).
#[cfg(windows)]
unsafe fn draw_xarr_mascot(
    comp: &crate::render::compositor::NativeCompositor,
    cx: f32,
    cy: f32,
    t: f32,
    alpha: f32,
) {
    use windows::Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F};
    use windows::Win32::Graphics::Direct2D::{D2D1_ELLIPSE, D2D1_ROUNDED_RECT};

    use crate::render::tokens::colors;

    let bob = (t * 2.4).sin() * 1.1;
    let y = cy + bob;

    // Soft glowing capsule body
    if let Ok(body_brush) = comp.create_brush(colors::ACCENT_BLUE.with_alpha(0.28 * alpha).to_d2d()) {
        let body = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: cx - 8.5,
                top: y - 7.0,
                right: cx + 8.5,
                bottom: y + 7.0,
            },
            radiusX: 6.5,
            radiusY: 6.5,
        };
        comp.d2d_ctx.FillRoundedRectangle(&body, &body_brush);
    }
    if let Ok(outline_brush) = comp.create_brush(colors::ACCENT_BLUE.with_alpha(0.88 * alpha).to_d2d()) {
        let body = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: cx - 8.5,
                top: y - 7.0,
                right: cx + 8.5,
                bottom: y + 7.0,
            },
            radiusX: 6.5,
            radiusY: 6.5,
        };
        comp.d2d_ctx.DrawRoundedRectangle(&body, &outline_brush, 1.2, None);
    }

    // Expressive eyes (periodic quick blink every ~4.5s)
    let blink_phase = t % 4.5;
    let eye_ry = if blink_phase > 4.35 { 0.45 } else { 1.6 };
    if let Ok(eye_brush) = comp.create_brush(colors::TEXT_PRIMARY.with_alpha(0.95 * alpha).to_d2d()) {
        for dx in [-3.0_f32, 3.0] {
            comp.d2d_ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: cx + dx,
                        y: y - 0.5,
                    },
                    radiusX: 1.4,
                    radiusY: eye_ry,
                },
                &eye_brush,
            );
        }
    }
}
