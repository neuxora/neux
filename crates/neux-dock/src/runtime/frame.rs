use super::*;

const AUTO_HIDE_EDGE_TRIGGER_PX: i32 = 2;
const AUTO_HIDE_DWELL: Duration = Duration::from_millis(250);
const AUTO_HIDE_LEAVE_DELAY_MS: u64 = 350;

/// The cursor resting on the screen edge under a hidden Dock.
pub(super) struct EdgeDwell {
    since: Instant,
    /// The button was already down on arrival: something is being dragged to the Dock.
    dragging: bool,
    /// The edge was clicked, so the cursor is there for the window behind.
    clicked: bool,
}

/// Whether a hidden Dock should come out: the cursor stays on its edge without clicking there.
pub(super) fn dwell_reveals(
    dwell: &mut Option<EdgeDwell>,
    on_edge: bool,
    (held, pressed): (bool, bool),
    now: Instant,
) -> bool {
    if !on_edge {
        *dwell = None;
        return false;
    }
    let d = dwell.get_or_insert(EdgeDwell { since: now, dragging: held, clicked: false });
    d.dragging &= held;
    d.clicked |= pressed && !d.dragging;
    !d.clicked && now.duration_since(d.since) >= AUTO_HIDE_DWELL
}

/// Whether the cursor touches the screen edge in front of the bar. The rest of the edge, corners
/// included, belongs to the windows there.
pub(super) fn on_reveal_edge(
    (gx, gy): (i32, i32),
    edge: DockEdge,
    b: &ScreenRect,
    tray: RectF,
    scale: f32,
) -> bool {
    let along = |v: i32, start: i32, end: i32, pos: f32, len: f32| {
        // No layout yet: the whole edge counts.
        let at = (v - start) as f32 / scale;
        v >= start && v < end && (len <= 1.0 || (at >= pos - 16.0 && at <= pos + len + 16.0))
    };
    let px = AUTO_HIDE_EDGE_TRIGGER_PX;
    match edge {
        DockEdge::Bottom => {
            gy >= b.bottom - px && gy <= b.bottom && along(gx, b.left, b.right, tray.x, tray.w)
        }
        DockEdge::Top => gy >= b.top && gy < b.top + px && along(gx, b.left, b.right, tray.x, tray.w),
        DockEdge::Left => gx >= b.left && gx < b.left + px && along(gy, b.top, b.bottom, tray.y, tray.h),
        DockEdge::Right => {
            gx >= b.right - px && gx <= b.right && along(gy, b.top, b.bottom, tray.y, tray.h)
        }
    }
}

impl DockApp {
    fn poll_snapshot_trigger(&mut self) {
        if self.last_snap_poll.elapsed() < Duration::from_millis(200) {
            return;
        }
        self.last_snap_poll = Instant::now();
        let trigger = snapshot_trigger_path();
        if trigger.exists() {
            let _ = std::fs::remove_file(&trigger);
            self.pending_snapshot = true;
        }
    }

    pub(super) fn tick_and_render_all(&mut self) {
        let now = Instant::now();
        let dt = now
            .duration_since(self.last_frame)
            .as_secs_f32()
            .clamp(0.001, 0.05);
        self.last_frame = now;
        if self.is_used() {
            crate::memory::in_use();
        }

        self.drain_live_data();
        self.poll_spotlight_indexers();
        self.poll_snapshot_trigger();

        // Periodic 1Hz maintenance: re-hide Windows taskbar if Explorer popped it up, check fullscreen.
        let periodic_tick = self.last_periodic.elapsed() >= Duration::from_secs(1);
        if periodic_tick {
            self.last_periodic = now;
            self.popup_dirty = true;
            self.shell_guard.enforce_windows_taskbar_hidden();
            let mut excluded_hwnds: Vec<isize> = self.surfaces.values().map(|s| s.hwnd).collect();
            if let Some(pw) = &self.popup_window {
                excluded_hwnds.push(pw.hwnd);
            }
            if let Some(dm) = &self.detached_media {
                excluded_hwnds.push(dm.hwnd);
            }
            if let Some(sw) = &self.switcher_window {
                excluded_hwnds.push(sw.hwnd);
            }
            for ms in self.surfaces.values_mut() {
                let prev_fs = ms.fullscreen_hidden;
                ms.fullscreen_hidden = shell::is_monitor_fullscreen(&ms.monitor, &excluded_hwnds);
                if prev_fs != ms.fullscreen_hidden || !ms.was_fully_hidden {
                    ms.needs_redraw = true;
                }
            }
            if let Some(gpu) = &self.gpu {
                self.popups.trim_vram_if_needed(Some(gpu.as_ref()));
            }
        }

        if self.app_tracker.is_dirty() {
            let _ = self.app_tracker.refresh();
            for ms in self.surfaces.values_mut() {
                ms.needs_redraw = true;
            }
        }
        self.process_drop_events();
        let _ = self.bounces.step(dt);
        let genie_frames = self.genie.step(dt);
        let all_hidden = !self.surfaces.is_empty()
            && self.surfaces.values().all(|s| s.was_fully_hidden)
            && self.popup_window.is_none()
            && self.closing_popup.is_none();
        self.last_widgets_dirty = if all_hidden {
            false
        } else {
            self.widgets.tick_all(&self.config.widgets, dt)
        };
        if self.popups.active_kind().is_some() {
            self.last_scroll_active = self.popups.step_scroll(dt);
            self.last_slide_active = self.popups.step_anim(dt);
        } else {
            self.last_scroll_active = false;
            self.last_slide_active = false;
        }

        let Some(gpu) = self.gpu.clone() else {
            return;
        };

        let global_cursor_px = get_cursor_pos_px();
        // Read every tick, so a click made elsewhere is not taken for one on the edge.
        let button = left_button_state();
        let edge = self.config.edge;
        let touches_edge = |s: &MonitorSurface| {
            global_cursor_px.is_some_and(|c| {
                let scale = s.monitor.scale_factor.max(1.0);
                on_reveal_edge(c, edge, &s.monitor.bounds, s.last_layout.tray_rect, scale)
            })
        };
        let any_edge_wake = all_hidden
            && self.config.auto_hide
            && self.surfaces.values().any(|s| !s.fullscreen_hidden && touches_edge(s));
        // Without auto-hide the Dock comes back by itself once the fullscreen window is gone.
        let comes_back =
            !self.config.auto_hide && self.surfaces.values().any(|s| !s.fullscreen_hidden);
        // Zero-allocation fast path when every dock surface is hidden (fullscreen or auto-hidden)
        // and no popup/switcher/genie/edge-wake is active.
        if all_hidden
            && !any_edge_wake
            && !comes_back
            && self.detached_media.is_none()
            && self.switcher_window.is_none()
            && genie_frames.is_empty()
            && !self.pending_snapshot
        {
            for ms in self.surfaces.values_mut() {
                ms.edge_dwell = None;
            }
            return;
        }

        let items = self.build_dock_items();
        let palette = themes::palette_for(self.config.glass.theme);
        let accent = themes::parse_hex_rgba(&self.config.glass.accent_hex, 0.92);
        let accent_bgra = [
            (accent[2] * 255.0).round() as u8,
            (accent[1] * 255.0).round() as u8,
            (accent[0] * 255.0).round() as u8,
            255u8,
        ];
        let elapsed_secs = self.start_time.elapsed().as_secs_f32();

        // Track currently hovered running app across all monitors for unified in-dock preview
        let mut next_preview_hover: Option<(String, isize, RectF)> = None;
        let mut snapshot_dock_done = false;
        // The Dock makes room for Launchpad on its monitor, until that has faded out: the glass of
        // the Dock takes its picture of the desktop as it comes back.
        let launchpad_on = self
            .popup_window
            .as_ref()
            .or(self.closing_popup.as_ref().map(|(pw, _)| pw))
            .filter(|pw| pw.kind == PopupKind::Launchpad)
            .map(|pw| pw.monitor.handle);
        // A popup of the menu bar leaves a hidden Dock hidden, and so do Launchpad, Spotlight and
        // Alt+Tab.
        let dock_popup_open = self
            .popup_window
            .as_ref()
            .is_some_and(|pw| !matches!(pw.kind, PopupKind::Launchpad | PopupKind::Spotlight))
            && launchpad_on.is_none()
            && !self.popup_from_bar();

        let launchpad_moving = self.launchpad_moving();
        for ms in self.surfaces.values_mut() {
            let mon_scale = ms.monitor.scale_factor.max(1.0);
            let ox = ms.strip.origin_logical[0];
            let oy = ms.strip.origin_logical[1];

            // Check if global cursor is over this monitor's open in-dock preview card or corridor
            let cursor_in_active_preview = self
                .active_preview
                .as_ref()
                .filter(|ap| ap.monitor_hwnd == ms.hwnd)
                .is_some_and(|ap| {
                    global_cursor_px.is_some_and(|(gx, gy)| {
                        let mon_cx = (gx - ms.monitor.bounds.left) as f32 / mon_scale;
                        let mon_cy = (gy - ms.monitor.bounds.top) as f32 / mon_scale;
                        is_cursor_in_preview_corridor(
                            [mon_cx, mon_cy],
                            ap.anchor_rect,
                            ap.layout.flyout_rect,
                            self.config.edge,
                        )
                    })
                });

            // Auto-hide polls the global cursor: it comes out after a short rest on the edge and
            // goes back 350 ms after the cursor leaves.
            if self.config.auto_hide && !ms.fullscreen_hidden && self.config.enabled {
                let touching = touches_edge(ms);
                let rested = dwell_reveals(&mut ms.edge_dwell, touching, button, now);
                let on_edge = if ms.auto_hide_revealed { touching } else { rested };
                let in_dock_zone = ms.auto_hide_revealed
                    && (cursor_in_active_preview
                        || global_cursor_px.is_some_and(|(gx, gy)| {
                            let lx = (gx - ms.strip.x_px) as f32 / mon_scale;
                            let ly = (gy - ms.strip.y_px) as f32 / mon_scale;
                            let tr = ms.last_layout.tray_rect;
                            lx >= (tr.x - ox - 16.0)
                                && lx <= (tr.right() - ox + 16.0)
                                && ly >= (tr.y - oy - 24.0)
                                && ly <= (tr.bottom() - oy + 20.0)
                        }));

                if on_edge || in_dock_zone || dock_popup_open {
                    if !ms.auto_hide_revealed {
                        diag_log("AUTO_HIDE reveal");
                    }
                    ms.auto_hide_revealed = true;
                    ms.auto_hide_leave_since = None;
                } else if ms.auto_hide_revealed {
                    let since = *ms.auto_hide_leave_since.get_or_insert(now);
                    if now.duration_since(since) >= Duration::from_millis(AUTO_HIDE_LEAVE_DELAY_MS) {
                        ms.auto_hide_revealed = false;
                        ms.auto_hide_leave_since = None;
                        ms.window.set_click_through(true);
                        diag_log("AUTO_HIDE hide");
                    }
                }
            } else {
                ms.auto_hide_revealed = !ms.fullscreen_hidden && self.config.enabled;
                ms.auto_hide_leave_since = None;
            }

            // Smooth auto-hide slide interpolation
            let target_hide = if ms.fullscreen_hidden
                || !self.config.enabled
                || launchpad_on == Some(ms.monitor.handle)
            {
                1.0
            } else if self.config.auto_hide && !ms.auto_hide_revealed {
                1.0
            } else {
                0.0
            };
            let lerp_rate = (dt * 14.0).min(1.0);
            ms.hide_progress += (target_hide - ms.hide_progress) * lerp_rate;
            if (target_hide - ms.hide_progress).abs() < 0.002 {
                ms.hide_progress = target_hide;
            }

            // Zero-waste suspension when fully auto-hidden or fullscreen-hidden:
            // suspend DXGI Desktop Duplication, trim VRAM once, and skip layout + wgpu present.
            if ms.hide_progress >= 0.998 && target_hide >= 0.998 {
                ms.cursor_local_logical = None;
                ms.prev_cursor_local = None;
                if ms.was_fully_hidden {
                    continue;
                }
                ms.was_fully_hidden = true;
                ms.capture.suspend();
                ms.glass.release_transient_textures();
                gpu.trim();
            } else {
                ms.was_fully_hidden = false;
            }

            // Synchronize cursor_local_logical from global GetCursorPos so magnification, hover,
            // and clicks work immediately even on the first frame after WS_EX_TRANSPARENT clears.
            if !ms.fullscreen_hidden && ms.hide_progress < 0.99 {
                if let Some((gx, gy)) = global_cursor_px {
                    let lx = (gx - ms.strip.x_px) as f32 / mon_scale;
                    let ly = (gy - ms.strip.y_px) as f32 / mon_scale;
                    let strip_w_log = ms.strip.width_px as f32 / mon_scale;
                    let strip_h_log = ms.strip.height_px as f32 / mon_scale;
                    let tr = ms.last_layout.tray_rect;
                    let over_last_capsule = tr.w > 1.0
                        && lx >= (tr.x - ox - 10.0)
                        && lx <= (tr.right() - ox + 10.0)
                        && ly >= (tr.y - oy - 26.0)
                        && ly <= (tr.bottom() - oy + 10.0);
                    if (over_last_capsule || cursor_in_active_preview)
                        && lx >= 0.0
                        && lx <= strip_w_log
                        && ly >= 0.0
                        && ly <= strip_h_log
                    {
                        ms.cursor_local_logical = Some([lx, ly]);
                    } else {
                        ms.cursor_local_logical = None;
                    }
                }
            } else {
                ms.cursor_local_logical = None;
            }

            // Cursor velocity for liquid glass droplet lean
            if let (Some(cur), Some(prev)) = (ms.cursor_local_logical, ms.prev_cursor_local) {
                let vx = ((cur[0] - prev[0]) / dt).clamp(-1200.0, 1200.0);
                let vy = ((cur[1] - prev[1]) / dt).clamp(-1200.0, 1200.0);
                ms.cursor_velocity = [
                    ms.cursor_velocity[0] * 0.7 + vx * 0.3,
                    ms.cursor_velocity[1] * 0.7 + vy * 0.3,
                ];
            } else {
                ms.cursor_velocity = [ms.cursor_velocity[0] * 0.85, ms.cursor_velocity[1] * 0.85];
            }
            ms.prev_cursor_local = ms.cursor_local_logical;

            let mon_w_log = ms.monitor.bounds.width().max(320) as f32 / mon_scale;
            let mon_h_log = ms.monitor.bounds.height().max(240) as f32 / mon_scale;

            let cursor_mon_log = ms.cursor_local_logical.map(|[cx, cy]| [cx + ox, cy + oy]);

            let drag_idx = ms.drop_sink.hover_snapshot().insertion_index;
            let layout_params = DockLayoutParams {
                edge: self.config.edge,
                monitor_size_logical: [mon_w_log, mon_h_log],
                bar_size_logical: self.config.bar_size,
                floating_margin_logical: self.config.floating_margin,
                hide_progress: ms.hide_progress,
                hover_magnification: self.config.hover_magnification,
                magnification_scale: self.config.magnification_scale,
                cursor_logical: cursor_mon_log,
                drag_insertion_index: drag_idx,
            };

            let dock_layout =
                layout::compute_dock_layout(&layout_params, &items, Some(&self.bounces));
            ms.last_layout = dock_layout.clone();

            // Check if a running app is hovered for unified in-dock PrintWindow preview
            for item in &dock_layout.items {
                if item.hovered {
                    if let DockItemKind::App {
                        app_id,
                        running: true,
                        ..
                    } = &item.kind
                    {
                        next_preview_hover = Some((app_id.clone(), ms.hwnd, item.visual_rect));
                    }
                }
            }

            let local_tray = RectF::new(
                dock_layout.tray_rect.x - ox,
                dock_layout.tray_rect.y - oy,
                dock_layout.tray_rect.w,
                dock_layout.tray_rect.h,
            );

            // Lucent v3 dynamic WS_EX_TRANSPARENT click-through:
            // Interactive ONLY when cursor is over the visible dock capsule OR the open hover
            // preview card / corridor; clicks pass straight through everywhere else!
            let cursor_over_interactive = if ms.fullscreen_hidden || ms.hide_progress >= 0.99 {
                false
            } else {
                let mut min_x = local_tray.x - 6.0;
                let mut min_y = local_tray.y - 6.0;
                let mut max_x = local_tray.right() + 6.0;
                let mut max_y = local_tray.bottom() + 6.0;
                match self.config.edge {
                    DockEdge::Bottom => min_y -= 26.0,
                    DockEdge::Top => max_y += 26.0,
                    DockEdge::Left => max_x += 26.0,
                    DockEdge::Right => min_x -= 26.0,
                }
                let over_capsule = global_cursor_px.is_some_and(|(gx, gy)| {
                    let lx = (gx - ms.strip.x_px) as f32 / mon_scale;
                    let ly = (gy - ms.strip.y_px) as f32 / mon_scale;
                    lx >= min_x && lx <= max_x && ly >= min_y && ly <= max_y
                });
                over_capsule || cursor_in_active_preview
            };
            ms.window.set_click_through(!cursor_over_interactive);

            // Suspend DesktopCapture & trim VRAM whenever hidden, fullscreen, retracted, or matte.
            let should_suspend_capture = ms.fullscreen_hidden
                || !self.config.enabled
                || ms.hide_progress >= 0.99
                || palette.is_matte;

            let mut backdrop_updated = false;
            if should_suspend_capture {
                if !ms.capture.is_suspended() {
                    ms.capture.suspend();
                    ms.glass.release_transient_textures();
                    gpu.trim();
                }
            } else {
                if ms.capture.is_suspended() {
                    ms.capture.resume();
                }
                let cap_rect = CaptureRect::new(
                    ms.strip.x_px,
                    ms.strip.y_px,
                    ms.strip.width_px,
                    ms.strip.height_px,
                );
                // A Dock that shows up in captures would see its own glass and feed it back every
                // frame. It looks once, before it slides in, and keeps that until it hides.
                // ponytail: with auto-hide off the backdrop goes stale; sample beside the bar if
                // that matters.
                // Reading the screen back is slow, so it also waits while Launchpad moves behind it.
                let may_look = (excluded_from_capture(self.config.hide_from_capture)
                    && !launchpad_moving)
                    || ms.capture.captured_size() == (0, 0);
                if may_look
                    && matches!(ms.capture.capture_region(cap_rect), Ok(CaptureOutcome::Updated))
                {
                    let (cw, ch) = ms.capture.captured_size();
                    ms.glass
                        .upload_backdrop_bgra(&gpu, cw, ch, ms.capture.pixels_bgra());
                    backdrop_updated = true;
                    if self.config.glass.theme.is_lens() {
                        // Ink follows what is behind the bar, and behind the preview above it.
                        let light_under = |r: [f32; 4], current| {
                            let (w, h) = (
                                ms.strip.width_px as f32 / mon_scale,
                                ms.strip.height_px as f32 / mon_scale,
                            );
                            let part = [r[0] / w, r[1] / h, r[2] / w, r[3] / h];
                            themes::backdrop_is_light(ms.capture.pixels_bgra(), cw, ch, part, current)
                        };
                        let t = local_tray;
                        ms.over_light = Some(light_under([t.x, t.y, t.w, t.h], ms.over_light));
                        if let Some(ap) = self
                            .active_preview
                            .as_mut()
                            .filter(|ap| ap.monitor_hwnd == ms.hwnd)
                        {
                            let r = ap.layout.flyout_rect;
                            ap.over_light =
                                Some(light_under([r.x - ox, r.y - oy, r.w, r.h], ap.over_light));
                        }
                    }
                }
            }

            // Drawn until it is out of sight, also for a fullscreen window: the last frame stays.
            if ms.hide_progress >= 0.99 {
                continue;
            }

            let dock_dynamic = backdrop_updated
                || ms.needs_redraw
                || ms.cursor_local_logical.is_some()
                || ms.cursor_velocity[0].abs() > 0.5
                || ms.cursor_velocity[1].abs() > 0.5
                || (ms.hide_progress > 0.002 && ms.hide_progress < 0.998)
                || !self.bounces.is_idle()
                || self.last_widgets_dirty
                || self.widget_drag.is_some()
                || self.active_preview.is_some()
                || self.pending_snapshot;
            if !dock_dynamic {
                continue;
            }
            ms.needs_redraw = false;

            let res_px = [ms.strip.width_px as f32, ms.strip.height_px as f32];
            let glass_cfg = self.config.glass.over(ms.over_light == Some(true));
            let contrast = themes::contrast_tokens(&glass_cfg);
            let mut glass_params = themes::build_glass_params(
                &glass_cfg,
                res_px,
                [local_tray.x * mon_scale, local_tray.y * mon_scale],
                [local_tray.w * mon_scale, local_tray.h * mon_scale],
                dock_layout.corner_radius * mon_scale,
            );
            glass_params.time = elapsed_secs;
            // The rim of the glass glows with the music, in the color of the album.
            let audio_wave = self.widgets.audio_wave(&self.config.widgets);
            if let Some((level, _)) = audio_wave {
                glass_params.audio_level = level;
                if !self.media_ambient_palette.is_monochrome {
                    glass_params.accent_rgba[..3]
                        .copy_from_slice(&self.media_ambient_palette.accent[..3]);
                }
            }
            glass_params.cursor_pos = ms
                .cursor_local_logical
                .map(|[cx, cy]| [cx * mon_scale, cy * mon_scale])
                .unwrap_or([-1000.0, -1000.0]);

            let extra = GlassExtendedParams {
                cursor_velocity: [
                    ms.cursor_velocity[0] * mon_scale,
                    ms.cursor_velocity[1] * mon_scale,
                ],
                ambient_strength: 0.14,
                ..themes::glass_extra(&glass_cfg, mon_scale, false)
            };

            // Layer 0: Base solid quads (dividers, system squircle tiles, widget chrome)
            let mut base_solid_quads: Vec<UiQuad> = Vec::with_capacity(48);
            // Layer 1: Textured icons & DirectWrite text
            let mut icon_text_batches: Vec<UiDrawBatch> = Vec::with_capacity(32);
            // Layer 2: Overlay solid quads (running dots, drag insertion marker)
            let mut overlay_solid_quads: Vec<UiQuad> = Vec::with_capacity(16);

            let div_col = contrast.separator;
            for d in &dock_layout.dividers {
                base_solid_quads.push(UiQuad::solid(
                    [(d.rect.x - ox) * mon_scale, (d.rect.y - oy) * mon_scale],
                    [
                        (d.rect.w * mon_scale).max(1.0),
                        (d.rect.h * mon_scale).max(1.0),
                    ],
                    div_col,
                    0.5,
                ));
            }

            for item in &dock_layout.items {
                let vx = (item.visual_rect.x - ox) * mon_scale;
                let vy = (item.visual_rect.y - oy) * mon_scale;
                let vw = item.visual_rect.w * mon_scale;
                let vh = item.visual_rect.h * mon_scale;

                match &item.kind {
                    DockItemKind::App { app_id, .. } => {
                        // Hybrid Apple Tahoe craft: native transparent icons without per-frame cloning
                        let tex_id = hash_str_u64(app_id);
                        if !ms.ui.has_texture(tex_id) {
                            let icon = if let Some(cached) = self.icon_cache.get(app_id) {
                                Some(cached)
                            } else if let Some(grp) =
                                self.app_tracker.groups().iter().find(|g| g.app_id == *app_id)
                            {
                                let first_hwnd = grp.windows.first().map(|w| w.hwnd);
                                let extracted = icons::extract_app_icon_64(&grp.exe_path, first_hwnd)
                                    .unwrap_or_else(|| icons::generate_fallback_icon(64, accent_bgra));
                                self.icon_cache.insert(app_id.clone(), extracted.clone());
                                Some(extracted)
                            } else {
                                None
                            };
                            if let Some(icon) = icon {
                                ms.ui.upload_texture_bgra(
                                    &gpu,
                                    tex_id,
                                    icon.width,
                                    icon.height,
                                    &icon.pixels,
                                );
                            }
                        }
                        if ms.ui.has_texture(tex_id) {
                            let q = UiQuad::textured(
                                [vx, vy],
                                [vw, vh],
                                [0.0, 0.0],
                                [1.0, 1.0],
                                0.0,
                            );
                            icon_text_batches.push(UiDrawBatch::textured(tex_id, vec![q]));
                        }
                    }
                    DockItemKind::Launchpad => {
                        if let Some(bmp) = self.ios_icons.get(IosIconKind::Launchpad) {
                            if !ms.ui.has_texture(bmp.tex_id) {
                                ms.ui.upload_texture_bgra(
                                    &gpu,
                                    bmp.tex_id,
                                    bmp.width,
                                    bmp.height,
                                    &bmp.pixels_bgra,
                                );
                            }
                            let q = UiQuad::textured([vx, vy], [vw, vh], [0.0, 0.0], [1.0, 1.0], 0.0);
                            icon_text_batches.push(UiDrawBatch::textured(bmp.tex_id, vec![q]));
                        }
                    }
                    DockItemKind::Spotlight => {
                        if let Some(bmp) = self.ios_icons.get(IosIconKind::Spotlight) {
                            if !ms.ui.has_texture(bmp.tex_id) {
                                ms.ui.upload_texture_bgra(
                                    &gpu,
                                    bmp.tex_id,
                                    bmp.width,
                                    bmp.height,
                                    &bmp.pixels_bgra,
                                );
                            }
                            let q = UiQuad::textured([vx, vy], [vw, vh], [0.0, 0.0], [1.0, 1.0], 0.0);
                            icon_text_batches.push(UiDrawBatch::textured(bmp.tex_id, vec![q]));
                        }
                    }
                    DockItemKind::ControlCenter => {
                        if let Some(bmp) = self.ios_icons.get(IosIconKind::ControlCenter) {
                            if !ms.ui.has_texture(bmp.tex_id) {
                                ms.ui.upload_texture_bgra(
                                    &gpu,
                                    bmp.tex_id,
                                    bmp.width,
                                    bmp.height,
                                    &bmp.pixels_bgra,
                                );
                            }
                            let q = UiQuad::textured([vx, vy], [vw, vh], [0.0, 0.0], [1.0, 1.0], 0.0);
                            icon_text_batches.push(UiDrawBatch::textured(bmp.tex_id, vec![q]));
                        }
                    }
                    DockItemKind::Clock => {
                        // Authentic macOS Sequoia Calendar squircle icon (white body + crimson month header + bold day)
                        let pad_in = (vw * 0.07).max(2.0);
                        let ix = vx + pad_in;
                        let iy = vy + pad_in;
                        let isz = (vw.min(vh) - pad_in * 2.0).max(20.0);
                        let sq_rad = (isz * 0.22).clamp(6.0, 16.0);
                        let header_h = (isz * 0.30).round();
                        base_solid_quads.push(UiQuad::solid(
                            [ix, iy],
                            [isz, isz],
                            [0.97, 0.97, 0.98, 0.98],
                            sq_rad,
                        ));
                        base_solid_quads.push(UiQuad::solid(
                            [ix, iy],
                            [isz, header_h],
                            [0.92, 0.24, 0.22, 1.0],
                            sq_rad * 0.65,
                        ));
                        let now = chrono::Local::now();
                        let mon_str = now.format("%b").to_string().to_uppercase();
                        let day_str = now.format("%d").to_string();
                        let mon_style = TextStyle::new((isz * 0.19).clamp(7.5, 13.0))
                            .weight(FontWeight::Bold)
                            .align(TextAlign::Center)
                            .color([1.0, 1.0, 1.0, 0.98])
                            .max_size(isz, header_h)
                            .ellipsis(false);
                        push_rasterized_text(
                            &gpu,
                            &mut ms.ui,
                            self.text_rasterizer.as_mut(),
                            &mon_str,
                            &mon_style,
                            [ix, iy + 0.5, isz, header_h],
                            TextAlign::Center,
                            &mut icon_text_batches,
                        );
                        let day_h = (isz - header_h).max(12.0);
                        let day_style = TextStyle::new((isz * 0.44).clamp(13.0, 28.0))
                            .weight(FontWeight::Bold)
                            .align(TextAlign::Center)
                            .color([0.11, 0.12, 0.14, 0.98])
                            .max_size(isz, day_h)
                            .tabular(true)
                            .ellipsis(false);
                        push_rasterized_text(
                            &gpu,
                            &mut ms.ui,
                            self.text_rasterizer.as_mut(),
                            &day_str,
                            &day_style,
                            [ix, iy + header_h - 1.0, isz, day_h],
                            TextAlign::Center,
                            &mut icon_text_batches,
                        );
                    }
                    DockItemKind::MediaPill
                    | DockItemKind::FileShelf
                    | DockItemKind::Widget { .. } => {
                        let wid = match &item.kind {
                            DockItemKind::MediaPill => "media",
                            DockItemKind::FileShelf => "shelf",
                            DockItemKind::Widget { widget_id } => widget_id.as_str(),
                            _ => "",
                        };
                        if wid == "media" {
                            if let Some((tex_id, aw, ah, bgra)) = &self.media_album_art {
                                if !ms.ui.has_texture(*tex_id) {
                                    ms.ui.upload_texture_bgra(&gpu, *tex_id, *aw, *ah, bgra);
                                }
                                let pad_in = (vw * 0.07).max(2.0);
                                let isz = (vw.min(vh) - pad_in * 2.0).max(20.0);
                                let q = UiQuad::textured(
                                    [vx + pad_in, vy + pad_in],
                                    [isz, isz],
                                    [0.0, 0.0],
                                    [1.0, 1.0],
                                    (isz * 0.22).clamp(6.0, 16.0),
                                );
                                icon_text_batches.push(UiDrawBatch::textured(*tex_id, vec![q]));
                            } else if let Some(bmp) = self.ios_icons.get(IosIconKind::Media) {
                                if !ms.ui.has_texture(bmp.tex_id) {
                                    ms.ui.upload_texture_bgra(
                                        &gpu,
                                        bmp.tex_id,
                                        bmp.width,
                                        bmp.height,
                                        &bmp.pixels_bgra,
                                    );
                                }
                                let q = UiQuad::textured([vx, vy], [vw, vh], [0.0, 0.0], [1.0, 1.0], 0.0);
                                icon_text_batches.push(UiDrawBatch::textured(bmp.tex_id, vec![q]));
                            }
                            if let Some((_, bars)) = audio_wave {
                                overlay_solid_quads.extend(eq_badge_quads([vx, vy, vw, vh], bars));
                            }
                        } else if wid == "photo_gif" {
                            if let Some((frame_key, pw, ph, bgra)) = self.widgets.photo_gif_frame() {
                                const DOCK_PHOTO_SLOT: u64 = crate::widgets::PHOTO_GIF_TEX_NAMESPACE;
                                if self.last_dock_photo_gif_key != frame_key || !ms.ui.has_texture(DOCK_PHOTO_SLOT) {
                                    ms.ui.upload_texture_bgra(&gpu, DOCK_PHOTO_SLOT, pw, ph, bgra);
                                    self.last_dock_photo_gif_key = frame_key;
                                }
                                let pad_in = (vh * 0.06).max(2.0);
                                let tw = (vw - pad_in * 2.0).max(20.0);
                                let th = (vh - pad_in * 2.0).max(20.0);
                                // Center-crop (aspect-cover) UV so Photo/GIF never stretches on the Dock bar
                                let img_aspect = (pw.max(1) as f32) / (ph.max(1) as f32);
                                let tile_aspect = tw / th;
                                let (uv_min, uv_max) = if img_aspect > tile_aspect {
                                    let keep = (tile_aspect / img_aspect).clamp(0.1, 1.0);
                                    let u0 = (1.0 - keep) * 0.5;
                                    ([u0, 0.0], [1.0 - u0, 1.0])
                                } else {
                                    let keep = (img_aspect / tile_aspect).clamp(0.1, 1.0);
                                    let v0 = (1.0 - keep) * 0.5;
                                    ([0.0, v0], [1.0, 1.0 - v0])
                                };
                                let q = UiQuad::textured(
                                    [vx + pad_in, vy + pad_in],
                                    [tw, th],
                                    uv_min,
                                    uv_max,
                                    (th * 0.22).clamp(6.0, 14.0),
                                );
                                icon_text_batches.push(UiDrawBatch::textured(DOCK_PHOTO_SLOT, vec![q]));
                            } else if let Some(bmp) = self.ios_icons.get(IosIconKind::AskNeux) {
                                if !ms.ui.has_texture(bmp.tex_id) {
                                    ms.ui.upload_texture_bgra(
                                        &gpu,
                                        bmp.tex_id,
                                        bmp.width,
                                        bmp.height,
                                        &bmp.pixels_bgra,
                                    );
                                }
                                let q = UiQuad::textured([vx, vy], [vw, vh], [0.0, 0.0], [1.0, 1.0], 0.0);
                                icon_text_batches.push(UiDrawBatch::textured(bmp.tex_id, vec![q]));
                            }
                        } else {
                            let ios_kind = match wid {
                                "shelf" => IosIconKind::Shelf,
                                "weather" => ios_icon_for_weather(self.weather_condition),
                                "sys_pulse" => IosIconKind::SysPulse,
                                "clipboard" => IosIconKind::Clipboard,
                                "prayer" => IosIconKind::Prayer,
                                "games" => IosIconKind::Games,
                                "workspaces" | "workspace" => IosIconKind::Workspaces,
                                "tray_apps" => IosIconKind::ControlCenter,
                                "developer" => IosIconKind::Dev,
                                "revenue" => IosIconKind::Revenue,
                                "social" => IosIconKind::Social,
                                "automations" => IosIconKind::Automations,
                                _ => IosIconKind::AskNeux,
                            };
                            if let Some(bmp) = self.ios_icons.get(ios_kind) {
                                if !ms.ui.has_texture(bmp.tex_id) {
                                    ms.ui.upload_texture_bgra(
                                        &gpu,
                                        bmp.tex_id,
                                        bmp.width,
                                        bmp.height,
                                        &bmp.pixels_bgra,
                                    );
                                }
                                let q = UiQuad::textured([vx, vy], [vw, vh], [0.0, 0.0], [1.0, 1.0], 0.0);
                                icon_text_batches.push(UiDrawBatch::textured(bmp.tex_id, vec![q]));
                            }
                        }
                    }
                }

                if let Some(dot) = &item.running_dot {
                    let dot_col = if dot.focused {
                        accent
                    } else {
                        contrast.indicator_dot
                    };
                    overlay_solid_quads.push(
                        UiQuad::circle(
                            [
                                (dot.center[0] - ox) * mon_scale,
                                (dot.center[1] - oy) * mon_scale,
                            ],
                            (dot.radius * 2.0 * mon_scale).max(3.5),
                            dot_col,
                        )
                        .with_glow(dot.glow_strength),
                    );
                } else if matches!(item.kind, DockItemKind::FileShelf)
                    && self.app_tracker.is_absorbed_running()
                {
                    let dot_r = 2.4 * mon_scale;
                    overlay_solid_quads.push(UiQuad::circle(
                        [vx + vw * 0.5, vy + vh + 3.5 * mon_scale],
                        dot_r * 2.0,
                        contrast.indicator_dot,
                    ));
                }
            }

            if let Some(ins) = &dock_layout.insertion_marker {
                overlay_solid_quads.push(
                    UiQuad::solid(
                        [(ins.x - ox) * mon_scale, (ins.y - oy) * mon_scale],
                        [
                            (ins.w * mon_scale).max(2.0),
                            (ins.h * mon_scale).max(2.0),
                        ],
                        accent,
                        2.0 * mon_scale,
                    )
                    .with_glow(0.75),
                );
            }

            // Floating hover tooltips above dock items are intentionally disabled for a clean bar.

            // Layer 4: window preview on its own glass panel
            let mut preview_batches: Vec<UiDrawBatch> = Vec::new();
            let mut preview_glass = None;
            if let Some(ap) = self
                .active_preview
                .as_mut()
                .filter(|ap| ap.monitor_hwnd == ms.hwnd)
            {
                ap.step(dt);
                let over_light = ap.over_light.or(ms.over_light) == Some(true);
                let glass_cfg = self.config.glass.over(over_light);
                let origin = [ox, oy];
                let frosted = !should_suspend_capture;
                preview_glass = Some(ap.glass(&glass_cfg, res_px, origin, mon_scale, frosted));
                let app_icon = self.icon_cache.get(&ap.app_id);
                preview_batches = ap.draw(
                    &gpu,
                    &mut ms.ui,
                    self.text_rasterizer.as_mut(),
                    self.icon_rasterizer.as_mut(),
                    app_icon.as_ref(),
                    &PopupTheme::from_glass_config(&glass_cfg),
                    origin,
                    mon_scale,
                    cursor_mon_log,
                );
            }

            // Assemble ordered z-layers
            let mut batches: Vec<UiDrawBatch> =
                Vec::with_capacity(icon_text_batches.len() + preview_batches.len() + 6);
            if !base_solid_quads.is_empty() {
                batches.push(UiDrawBatch::solid(base_solid_quads));
            }
            batches.extend(icon_text_batches);
            if !overlay_solid_quads.is_empty() {
                batches.push(UiDrawBatch::solid(overlay_solid_quads));
            }
            batches.extend(preview_batches);

            // Internal Visual QA snapshot capture if requested
            if self.pending_snapshot && !snapshot_dock_done {
                snapshot_dock_done = true;
                let out_path = snapshot_dock_png_path();
                let _ = render_frame_to_png(
                    &gpu,
                    &out_path,
                    ms.strip.width_px,
                    ms.strip.height_px,
                    &mut ms.glass,
                    &glass_params,
                    &extra,
                    &mut ms.ui,
                    &batches,
                    SnapshotOptions::over_color([24, 30, 44, 255]),
                );
            }

            let Some(frame) = ms.surface_host.acquire(&gpu, &ms.surface_cfg) else {
                continue;
            };
            let view = frame
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default());

            let mut encoder = gpu
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("neux_dock_frame_encoder"),
                });
            ms.glass
                .render_extended(&gpu, &mut encoder, &view, &glass_params, &extra);
            if let Some((params, extra)) = &preview_glass {
                ms.glass
                    .render_overlay_panel(&gpu, &mut encoder, &view, params, extra);
            }
            ms.ui
                .render_batches(&gpu, &mut encoder, &view, res_px, &batches);
            gpu.queue().submit(std::iter::once(encoder.finish()));
            gpu.queue().present(frame);
        }

        self.preview_hover_target = next_preview_hover;

        // Render secondary windows (Popup, Floating Detached Media, Alt+Tab Switcher, Genie Warp)
        self.render_popup_window(&gpu, dt);
        self.render_closing_popup(&gpu);
        self.render_detached_media_window(&gpu, dt);
        self.render_switcher_window(&gpu, elapsed_secs, palette.sheen, accent);
        self.render_genie_window(&gpu, &genie_frames);

        if self.pending_snapshot {
            self.pending_snapshot = false;
        }
    }

    /// Whether there is anything besides the menu bar to draw: the Dock, Alt+Tab, or a popup of
    /// the bar.
    pub(super) fn wants_frames(&self) -> bool {
        (self.config.enabled && !self.surfaces.is_empty())
            || self.switcher.is_active()
            || self.switcher_window.is_some()
            || (!self.menu_bars.is_empty()
                && (self.popups.is_open()
                    || self.popup_window.is_some()
                    || self.closing_popup.is_some()
                    || self.spotlight_toggle_flag.load(Ordering::SeqCst)))
    }

    /// Whether the user is at the Dock, or it is on its way in or out.
    fn is_used(&self) -> bool {
        self.popups.is_open()
            || self.popup_window.is_some()
            || self.closing_popup.is_some()
            || self.switcher.is_active()
            || self.active_preview.is_some()
            || self.spotlight_toggle_flag.load(Ordering::SeqCst)
            || self.surfaces.values().any(|s| {
                s.cursor_local_logical.is_some()
                    || (s.hide_progress > 0.002 && s.hide_progress < 0.998)
            })
    }

    /// Whether the next frame of Launchpad differs from the last one.
    fn launchpad_moving(&self) -> bool {
        self.closing_popup.as_ref().is_some_and(|(pw, _)| pw.kind == PopupKind::Launchpad)
            || self.popup_window.as_ref().is_some_and(|pw| {
                pw.kind == PopupKind::Launchpad
                    && (pw.open_anim < 0.995
                        || pw.open_vel.abs() > 0.01
                        || self.popup_dirty
                        || self.popup_dragging_left
                        || self.last_scroll_active
                        || self.last_slide_active)
            })
    }

    pub(super) fn next_frame_delay(&self) -> Duration {
        if self.launchpad_moving() {
            // Presenting waits for the display. A timer on top of that would skip refreshes.
            return Duration::from_millis(1);
        }
        if self.menu_bars.is_sliding() {
            return Duration::from_millis(8);
        }
        if !self.wants_frames() {
            return Duration::from_millis(250);
        }
        let any_dock_hover_moving = self.surfaces.values().any(|s| {
            s.cursor_local_logical.is_some()
                && (s.cursor_velocity[0].abs() > 0.5 || s.cursor_velocity[1].abs() > 0.5)
        });
        let any_dock_hover_settled = self
            .surfaces
            .values()
            .any(|s| s.cursor_local_logical.is_some());
        let popup_animating = self.popup_window.as_ref().is_some_and(|pw| {
            pw.open_anim < 0.995 || pw.open_vel.abs() > 0.01 || self.popup_dragging_left
        });
        let detached_animating = self.detached_media.as_ref().is_some_and(|dm| {
            dm.dragging || dm.open_anim < 0.995 || dm.open_vel.abs() > 0.01
        });
        let any_anim = !self.bounces.is_idle()
            || self.icons_wait
            || self.genie.is_animating()
            || self.last_scroll_active
            || self.last_slide_active
            || self.widget_drag.is_some()
            || self.active_preview.is_some()
            || self.closing_popup.is_some()
            || self.switcher.is_active()
            || self
                .surfaces
                .values()
                .any(|s| s.hide_progress > 0.002 && s.hide_progress < 0.998);

        if any_dock_hover_moving || popup_animating || detached_animating || any_anim {
            Duration::from_millis(8) // ~120 FPS responsive hover / spring animation
        } else if any_dock_hover_settled || self.last_widgets_dirty {
            Duration::from_millis(33) // ~30 FPS for stationary hover / animated GIFs
        } else if self.surfaces.values().all(|s| s.fullscreen_hidden) {
            Duration::from_millis(250) // 0% GPU while fullscreen
        } else if self.surfaces.values().all(|s| s.was_fully_hidden) {
            Duration::from_millis(100) // 10 Hz edge-poll while auto-hidden (~0% CPU, 0% GPU)
        } else {
            Duration::from_millis(250) // 4 Hz idle (wakes instantly on any Win32 input/event)
        }
    }
}

/// A small equalizer on a dark badge in the lower right corner of the media tile.
fn eq_badge_quads([x, y, w, h]: [f32; 4], bars: [f32; 3]) -> Vec<UiQuad> {
    let tile = w.min(h);
    let size = tile * 0.42;
    let at = [x + tile - size - tile * 0.12, y + tile - size - tile * 0.12];
    let mut quads = vec![UiQuad::solid(at, [size, size], [0.0, 0.0, 0.0, 0.55], size * 0.3)];
    let bar_w = size * 0.16;
    for (i, height) in bars.into_iter().enumerate() {
        let bar_h = size * 0.68 * height;
        let mid = at[0] + size * (0.5 + (i as f32 - 1.0) * 0.26);
        let top = at[1] + (size - bar_h) * 0.5;
        let white = [1.0, 1.0, 1.0, 0.96];
        quads.push(UiQuad::solid([mid - bar_w * 0.5, top], [bar_w, bar_h], white, bar_w * 0.5));
    }
    quads
}

fn snapshot_trigger_path() -> PathBuf {
    std::env::temp_dir().join("neux-dock-snap.trigger")
}

fn snapshot_dock_png_path() -> PathBuf {
    std::env::temp_dir().join("neux-dock-snap.png")
}
