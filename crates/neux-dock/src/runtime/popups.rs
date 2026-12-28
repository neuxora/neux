use super::overlays::system_animations_enabled;
use super::*;
use crate::popups::spotlight::SPOTLIGHT_MAX_HEIGHT;

const PREVIEW_THUMB_TEX_NAMESPACE: u64 = 0x5052_5657_0000_0000;
const PREVIEW_REFRESH_INTERVAL_MS: u64 = 500;
/// All of a backdrop, for `themes::backdrop_is_light`.
pub(super) const WHOLE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
const POPUP_CLOSE_SECS: f32 = 0.16;
/// How long one frame of Launchpad may spend on labels it has not drawn before.
const LABEL_BUDGET: Duration = Duration::from_millis(3);
/// Icons of Launchpad kept while it is closed, enough for its first page.
const LAUNCHPAD_KEPT_ICONS: usize = 64;
/// Physical pixels per backdrop pixel behind Launchpad, which blurs the desktop beyond recognition.
const LAUNCHPAD_BLUR_CELL: u32 = 24;

/// The desktop behind a popup window at `[x, y]` on its monitor.
fn popup_backdrop(
    bd: &DesktopBackdrop,
    kind: &PopupKind,
    [x, y]: [i32; 2],
    [w, h]: [u32; 2],
) -> (u32, u32, Vec<u8>) {
    let (bw, bh, px) = bd.crop(x, y, w, h);
    if *kind == PopupKind::Launchpad {
        crate::preview::soften_bgra(bw, bh, &px, (LAUNCHPAD_BLUR_CELL * bw / w.max(1)).max(1))
    } else {
        (bw, bh, px)
    }
}

/// The Dock on monitor `mon`.
fn dock_on(surfaces: &HashMap<isize, MonitorSurface>, mon: &MonitorDescriptor) -> Option<isize> {
    surfaces.values().find(|s| s.monitor.handle == mon.handle).map(|s| s.hwnd)
}

/// Position and size in pixels of the window for a popup whose panel is `rect`.
fn popup_window_bounds(kind: &PopupKind, rect: PopupRect, mon: &MonitorDescriptor) -> ([i32; 2], [u32; 2]) {
    let scale = mon.scale_factor.max(1.0);
    let pad = POPUP_SHADOW_PAD_LOGICAL;
    let height = if *kind == PopupKind::Spotlight {
        rect.height.max(SPOTLIGHT_MAX_HEIGHT)
    } else {
        rect.height
    };
    let size = |v: f32| ((v + pad * 2.0) * scale).round().max(64.0) as u32;
    let at = |v: f32| ((v - pad) * scale).round() as i32;
    (
        [mon.bounds.left + at(rect.x), mon.bounds.top + at(rect.y)],
        [size(rect.width), size(height)],
    )
}

/// The part of a popup window `win_h` pixels high that its panel covers.
fn panel_part(rect: PopupRect, win_h: u32, scale: f32) -> [f32; 4] {
    let used = (rect.height + POPUP_SHADOW_PAD_LOGICAL * 2.0) * scale / win_h.max(1) as f32;
    [0.0, 0.0, 1.0, used.min(1.0)]
}

/// Width in logical pixels of text being typed. Measured with a closing dot so that a trailing
/// space counts.
fn typed_width(r: Option<&mut TextRasterizer>, text: &str, font_size: f32, scale: f32) -> f32 {
    let style = TextStyle::new(font_size * scale);
    r.map_or(0.0, |r| r.measure(&format!("{text}."), &style).0 - r.measure(".", &style).0) / scale
}

impl DockApp {
    /// Resize the open popup of widget `wid` when its content changed size.
    pub(super) fn fit_widget_popup(&mut self, wid: String) {
        let Some(model) = self.widgets.build_popup(&wid) else {
            return;
        };
        let theme = PopupTheme::from_glass_config(&self.config.glass);
        let new = build_widget_bento_layout(&model, &theme, None).draw_list.size;
        let cur = self.popups.state().widget_size;
        if (new[0] - cur[0]).abs() <= 1.0 && (new[1] - cur[1]).abs() <= 1.0 {
            return;
        }
        self.popups.state_mut().widget_size = new;
        if let Some((anchor, mon_rect)) = self.popup_anchor_ctx {
            let kind = PopupKind::Widget(wid);
            self.popups
                .open_at(kind, self.popup_edge(), anchor, mon_rect, Instant::now());
        }
    }

    /// The edge the open popup hangs from.
    pub(super) fn popup_edge(&self) -> DockEdge {
        self.popups.placement().map_or(self.config.edge, |p| p.edge)
    }

    /// Whether the open popup hangs from the menu bar, not from the Dock.
    pub(super) fn popup_from_bar(&self) -> bool {
        self.config.menu_bar.enabled && self.popup_edge() == DockEdge::Top
    }

    pub(super) fn sync_secondary_windows(&mut self) {
        // Before the popup window is made below, or Spotlight would wait for the next frame.
        self.handle_global_spotlight_toggle();
        let Some(gpu) = self.gpu.clone() else {
            return;
        };
        self.tick_tray_click();
        // When Spotlight or Launchpad opens over the other, it starts loading anew.
        let kind = self.popups.active_kind();
        let loading = matches!(kind, Some(PopupKind::Launchpad | PopupKind::Spotlight))
            && self.popup_window.as_ref().map(|pw| &pw.kind) == kind;
        if !loading {
            self.release_launchpad_icons();
        }
        // Lyrics can arrive, or go with the next song, while the player is open.
        if matches!(self.popups.active_kind(), Some(PopupKind::Widget(w)) if w == "media") {
            self.fit_widget_popup("media".to_string());
        }

        // Results also arrive between key presses.
        self.popups.fit_spotlight();

        // 1. Live Interactive Popup window
        if let (Some(kind), Some(placement)) = (
            self.popups.active_kind().cloned(),
            self.popups.placement(),
        ) {
            let mon = self
                .popup_anchor_monitor
                .clone()
                .or_else(|| self.surfaces.values().next().map(|s| s.monitor.clone()));
            // On another monitor the scale and the backdrop differ, so start over there.
            let same_kind = self.popup_window.as_ref().is_some_and(|pw| {
                pw.kind == kind && mon.as_ref().is_none_or(|m| m.handle == pw.monitor.handle)
            });
            let needs_resize = self.popup_window.as_ref().is_some_and(|pw| {
                let ([x, y], [w, h]) = popup_window_bounds(&kind, placement.rect, &pw.monitor);
                pw.x_px.abs_diff(x) > 1
                    || pw.y_px.abs_diff(y) > 1
                    || pw.width_px.abs_diff(w) > 1
                    || pw.height_px.abs_diff(h) > 1
            });
            // Spotlight's panel grows and shrinks inside its window.
            if let Some(pw) = self.popup_window.as_mut().filter(|_| same_kind && !needs_resize) {
                let size = [placement.rect.width, placement.rect.height];
                if pw.logical_size != size {
                    pw.logical_size = size;
                    if let Some(bd) = &pw.backdrop {
                        let (bw, bh, px) = popup_backdrop(
                            bd,
                            &kind,
                            [pw.x_px - pw.monitor.bounds.left, pw.y_px - pw.monitor.bounds.top],
                            [pw.width_px, pw.height_px],
                        );
                        let part =
                            panel_part(placement.rect, pw.height_px, pw.monitor.scale_factor.max(1.0));
                        pw.over_light =
                            themes::backdrop_is_light(&px, bw, bh, part, Some(pw.over_light));
                    }
                    self.popup_dirty = true;
                }
            }
            if same_kind && needs_resize {
                if let (Some(pw), Some(mon)) = (self.popup_window.as_mut(), mon.as_ref()) {
                    let ([win_x, win_y], [win_w, win_h]) =
                        popup_window_bounds(&kind, placement.rect, mon);
                    let part = panel_part(placement.rect, win_h, mon.scale_factor.max(1.0));
                    pw._window.set_bounds(win_x, win_y, win_w, win_h);
                    if let Ok(surface_cfg) = pw.surface_host.configure(&gpu, win_w, win_h) {
                        pw.surface_cfg = surface_cfg;
                        pw.x_px = win_x;
                        pw.y_px = win_y;
                        pw.width_px = win_w;
                        pw.height_px = win_h;
                        pw.logical_size = [placement.rect.width, placement.rect.height];
                        if let Some(bd) = &pw.backdrop {
                            let (bw, bh, px) = popup_backdrop(
                                bd,
                                &kind,
                                [win_x - mon.bounds.left, win_y - mon.bounds.top],
                                [win_w, win_h],
                            );
                            pw.over_light = themes::backdrop_is_light(
                                &px,
                                bw,
                                bh,
                                part,
                                Some(pw.over_light),
                            );
                            pw.glass.upload_backdrop_bgra(&gpu, bw, bh, &px);
                        }
                        self.popup_dirty = true;
                    }
                }
            }
            let needs_create = !same_kind;
            if needs_create {
                self.popup_dirty = true;
                let prev_pw = self
                    .popup_window
                    .take()
                    .or_else(|| self.closing_popup.take().map(|(pw, _)| pw));
                if let Some(prev_pw) = &prev_pw {
                    diag_log(&format!("POPUP close kind={:?}", prev_pw.kind));
                }
                if let Some(mon) = mon {
                    // Captured before the popup exists, so it never blurs itself. When switching
                    // popups the old one may still be on screen, so its backdrop is reused.
                    let theme = self.config.glass.theme;
                    let ([win_x, win_y], [win_w, win_h]) =
                        popup_window_bounds(&kind, placement.rect, &mon);
                    let part = panel_part(placement.rect, win_h, mon.scale_factor.max(1.0));
                    let kept = prev_pw
                        .and_then(|p| p.backdrop.filter(|_| p.monitor.handle == mon.handle));
                    // Copying the screen takes longest, so it runs next to the rest. The new window
                    // is still empty meanwhile and does not show up in the copy.
                    let (bounds, backdrop_kind) = (mon.bounds, kind.clone());
                    let backdrop = themes::popup_uses_backdrop(theme).then(|| {
                        std::thread::spawn(move || {
                            let bd = kept.or_else(|| {
                                DesktopBackdrop::capture(bounds, themes::backdrop_shrink(theme))
                            })?;
                            let (bw, bh, px) = popup_backdrop(
                                &bd,
                                &backdrop_kind,
                                [win_x - bounds.left, win_y - bounds.top],
                                [win_w, win_h],
                            );
                            let light = themes::backdrop_is_light(&px, bw, bh, part, None);
                            Some((bd, (bw, bh, px), light))
                        })
                    });

                    if let Ok(window) = NativeWindow::create(
                        "Neux Dock Popup",
                        win_x,
                        win_y,
                        win_w,
                        win_h,
                        false,
                        false,
                    ) {
                        let hwnd = window.hwnd();
                        if let Ok(surface_host) =
                            unsafe { gpu.create_dcomp_surface_for_hwnd(hwnd) }
                        {
                            apply_capture_affinity(hwnd, self.config.hide_from_capture);
                            if let Ok(surface_cfg) = surface_host.configure(&gpu, win_w, win_h) {
                                diag_log(&format!(
                                    "POPUP open kind={:?} size={:.0}x{:.0} alpha_mode={:?}",
                                    kind,
                                    placement.rect.width,
                                    placement.rect.height,
                                    surface_cfg.alpha_mode
                                ));
                                let mut glass = GlassRenderer::new(&gpu, surface_cfg.format);
                                let ui = UiRenderer::new(&gpu, surface_cfg.format);
                                let mut over_light = false;
                                let backdrop = backdrop.and_then(|b| b.join().ok().flatten()).map(
                                    |(bd, (bw, bh, px), light)| {
                                        over_light = light;
                                        glass.upload_backdrop_bgra(&gpu, bw, bh, &px);
                                        bd
                                    },
                                );
                                window.focus();
                                if kind == PopupKind::Launchpad {
                                    if let Some(dock) = dock_on(&self.surfaces, &mon) {
                                        window.show_below(dock);
                                    }
                                }
                                self.popup_window = Some(PopupWindowSurface {
                                    _window: window,
                                    hwnd,
                                    surface_host,
                                    surface_cfg,
                                    glass,
                                    ui,
                                    kind,
                                    monitor: mon,
                                    backdrop,
                                    over_light,
                                    x_px: win_x,
                                    y_px: win_y,
                                    width_px: win_w,
                                    height_px: win_h,
                                    logical_size: [placement.rect.width, placement.rect.height],
                                    opened_at: Instant::now(),
                                    open_anim: if system_animations_enabled() { 0.0 } else { 1.0 },
                                    open_vel: 0.0,
                                    cursor_local_logical: None,
                                    last_frame: None,
                                });
                            }
                        }
                    }
                }
            }
        } else if let Some(prev_pw) = self.popup_window.take() {
            diag_log(&format!("POPUP close kind={:?}", prev_pw.kind));
            if prev_pw.last_frame.is_some() && system_animations_enabled() {
                self.closing_popup = Some((prev_pw, Instant::now()));
            }
            self.popups.trim_vram_if_needed(Some(gpu.as_ref()));
        }

        // 1b. Floating Detachable Media + Lyrics Player window (460px horizontal Lucent player)
        if self.detached_media_open {
            if let Some(model) = self.widgets.build_popup("media") {
                let popup_theme = PopupTheme::from_glass_config(&self.config.glass);
                let layout = build_detached_media_layout(&model, &popup_theme, None);
                let desired_size = layout.draw_list.size;
                let needs_create = match &self.detached_media {
                    Some(dm) => {
                        (dm.logical_size[0] - desired_size[0]).abs() > 1.0
                            || (dm.logical_size[1] - desired_size[1]).abs() > 1.0
                    }
                    None => true,
                };
                if needs_create {
                    let prev_open_anim = self
                        .detached_media
                        .as_ref()
                        .map(|dm| dm.open_anim)
                        .unwrap_or(0.0);
                    let prev_pos = self
                        .detached_media
                        .as_ref()
                        .map(|dm| (dm.x_px, dm.y_px))
                        .or(self.detached_media_pos_px);
                    self.detached_media = None;

                    let mon = self
                        .popup_anchor_monitor
                        .clone()
                        .or_else(|| self.surfaces.values().next().map(|s| s.monitor.clone()));
                    if let Some(mon) = mon {
                        let scale = mon.scale_factor.max(1.0);
                        let pad = POPUP_SHADOW_PAD_LOGICAL;
                        let win_w = ((desired_size[0] + pad * 2.0) * scale)
                            .round()
                            .max(64.0) as u32;
                        let win_h = ((desired_size[1] + pad * 2.0) * scale)
                            .round()
                            .max(64.0) as u32;
                        let (win_x, win_y) = prev_pos.unwrap_or_else(|| {
                            let cx = mon.bounds.left + (mon.bounds.width() - win_w as i32) / 2;
                            let dock_clearance =
                                ((self.config.bar_size + self.config.floating_margin + 36.0)
                                    * scale)
                                    .round() as i32;
                            let cy = (mon.bounds.bottom - win_h as i32 - dock_clearance)
                                .max(mon.bounds.top + 24);
                            (cx, cy)
                        });
                        if let Ok(window) = NativeWindow::create(
                            "Neux Floating Media",
                            win_x,
                            win_y,
                            win_w,
                            win_h,
                            true,
                            false,
                        ) {
                            let hwnd = window.hwnd();
                            if let Ok(surface_host) =
                                unsafe { gpu.create_dcomp_surface_for_hwnd(hwnd) }
                            {
                                apply_capture_affinity(hwnd, self.config.hide_from_capture);
                                if let Ok(surface_cfg) = surface_host.configure(&gpu, win_w, win_h)
                                {
                                    diag_log(&format!(
                                        "DETACHED_MEDIA open size={:.0}x{:.0} pos=({win_x},{win_y})",
                                        desired_size[0], desired_size[1]
                                    ));
                                    let glass = GlassRenderer::new(&gpu, surface_cfg.format);
                                    let ui = UiRenderer::new(&gpu, surface_cfg.format);
                                    self.detached_media_pos_px = Some((win_x, win_y));
                                    self.detached_media = Some(DetachedMediaSurface {
                                        window,
                                        hwnd,
                                        surface_host,
                                        surface_cfg,
                                        glass,
                                        ui,
                                        monitor: mon,
                                        x_px: win_x,
                                        y_px: win_y,
                                        width_px: win_w,
                                        height_px: win_h,
                                        logical_size: desired_size,
                                        backdrop: None,
                                        backdrop_pos: (win_x, win_y),
                                        backdrop_at: Instant::now(),
                                        over_light: false,
                                        open_anim: prev_open_anim,
                                        open_vel: 0.0,
                                        cursor_local_logical: None,
                                        dragging: false,
                                        drag_moved: false,
                                        drag_start_cursor_px: (0, 0),
                                        drag_start_win_px: (win_x, win_y),
                                    });
                                }
                            }
                        }
                    }
                }
            }
        } else if self.detached_media.take().is_some() {
            diag_log("DETACHED_MEDIA close");
        }

        // 2. Unified In-Dock PrintWindow Hover Preview (rendered inside the tall Dock window)
        let now = Instant::now();
        let global_cursor = get_cursor_pos_px();
        if self.config.hover_live_previews && !self.popups.is_open() {
            let cursor_in_preview = self.active_preview.as_ref().is_some_and(|ap| {
                let Some(ms) = self.surfaces.get(&ap.monitor_hwnd) else {
                    return false;
                };
                let Some((gx, gy)) = global_cursor else {
                    return false;
                };
                let scale = ms.monitor.scale_factor.max(1.0);
                let mon_cx = (gx - ms.monitor.bounds.left) as f32 / scale;
                let mon_cy = (gy - ms.monitor.bounds.top) as f32 / scale;
                is_cursor_in_preview_corridor(
                    [mon_cx, mon_cy],
                    ap.anchor_rect,
                    ap.layout.flyout_rect,
                    self.config.edge,
                )
            });

            if let Some((app_id, _, _)) = &self.preview_hover_target {
                self.preview_hysteresis.on_hover_icon(app_id.clone(), now);
            } else if cursor_in_preview {
                self.preview_hysteresis.on_hover_flyout();
            } else {
                self.preview_hysteresis.on_leave(now);
            }

            if let Some(active_app_id) = self.preview_hysteresis.tick(now).map(|s| s.to_string()) {
                let needs_create = self
                    .active_preview
                    .as_ref()
                    .map(|ap| ap.app_id != active_app_id)
                    .unwrap_or(true);
                let needs_refresh = self
                    .active_preview
                    .as_ref()
                    .is_some_and(|ap| {
                        ap.last_refresh.elapsed() >= Duration::from_millis(PREVIEW_REFRESH_INTERVAL_MS)
                    });

                if needs_create {
                    let previous = self.active_preview.take();
                    if let Some(grp) = self
                        .app_tracker
                        .groups()
                        .iter()
                        .find(|g| g.app_id == active_app_id && !g.windows.is_empty())
                    {
                        if let Some((_, mon_hwnd, anchor_r)) = self.preview_hover_target.clone() {
                            if let Some(ms) = self.surfaces.get(&mon_hwnd) {
                                let scale = ms.monitor.scale_factor.max(1.0);
                                // Clamp flyout strictly inside the tall Dock window's logical bounds!
                                let strip_bounds = PreviewRect::new(
                                    ms.strip.origin_logical[0],
                                    ms.strip.origin_logical[1],
                                    ms.strip.width_px as f32 / scale,
                                    ms.strip.height_px as f32 / scale,
                                );
                                let anchor = PreviewRect::new(
                                    anchor_r.x, anchor_r.y, anchor_r.w, anchor_r.h,
                                );
                                let win_infos: Vec<PreviewWindowInfo> = grp
                                    .windows
                                    .iter()
                                    .map(|w| PreviewWindowInfo {
                                        hwnd: w.hwnd,
                                        title: w.title.clone(),
                                        minimized: w.is_minimized,
                                        aspect_ratio: query_window_aspect_ratio(w.hwnd),
                                    })
                                    .collect();
                                let layout = compute_flyout_layout(
                                    anchor,
                                    strip_bounds,
                                    self.config.edge,
                                    &win_infos,
                                );
                                if layout.flyout_rect.w > 1.0 && layout.flyout_rect.h > 1.0 {
                                    let mut thumbs = HashMap::new();
                                    for card in &layout.cards {
                                        if !card.minimized && card.hwnd != 0 {
                                            if let Some((tw, th, bgra)) =
                                                capture_window_preview_bgra(card.hwnd, 420, 260)
                                            {
                                                let tex_id = PREVIEW_THUMB_TEX_NAMESPACE
                                                    | ((card.hwnd as u64) & 0xFFFF_FFFF);
                                                thumbs.insert(card.hwnd, (tex_id, tw, th, bgra, true));
                                            }
                                        }
                                    }
                                    diag_log(&format!(
                                        "PREVIEW app={} cards={} thumbs={}",
                                        active_app_id,
                                        layout.cards.len(),
                                        thumbs.len()
                                    ));
                                    self.active_preview = Some(ActiveInDockPreview::new(
                                        active_app_id,
                                        grp.display_name.clone(),
                                        mon_hwnd,
                                        anchor,
                                        layout,
                                        thumbs,
                                        previous.as_ref(),
                                    ));
                                }
                            }
                        }
                    }
                } else if needs_refresh {
                    if let Some(ap) = self.active_preview.as_mut() {
                        ap.reopen();
                        ap.last_refresh = now;
                        for card in &ap.layout.cards {
                            if !card.minimized && card.hwnd != 0 {
                                if let Some((tw, th, bgra)) =
                                    capture_window_preview_bgra(card.hwnd, 420, 260)
                                {
                                    let tex_id = PREVIEW_THUMB_TEX_NAMESPACE
                                        | ((card.hwnd as u64) & 0xFFFF_FFFF);
                                    ap.thumbs.insert(card.hwnd, (tex_id, tw, th, bgra, true));
                                }
                            }
                        }
                    }
                } else if let Some(ap) = self.active_preview.as_mut() {
                    ap.reopen();
                }
            } else {
                ActiveInDockPreview::dismiss(&mut self.active_preview);
            }
        } else if self.active_preview.is_some() {
            self.preview_hysteresis.reset();
            ActiveInDockPreview::dismiss(&mut self.active_preview);
        }
        if self.active_preview.as_ref().is_some_and(ActiveInDockPreview::is_gone) {
            self.active_preview = None;
        }
        // Whatever took the preview away, its last frame must be painted over.
        let shown_on = self.active_preview.as_ref().map(|ap| ap.monitor_hwnd);
        if self.preview_drawn_on != shown_on {
            if let Some(ms) = self.preview_drawn_on.and_then(|h| self.surfaces.get_mut(&h)) {
                ms.needs_redraw = true;
            }
            self.preview_drawn_on = shown_on;
        }

        // 3. Opt-in Alt+Tab Switcher overlay window
        if self.config.alt_tab_switcher && self.switcher.is_visible() {
            if self.switcher_window.is_none() {
                if let Some(mon) = self.switcher_monitor.clone() {
                    let scale = mon.scale_factor.max(1.0);
                    let panel = self.switcher.layout().window_rect();
                    if panel.w > 1.0 && panel.h > 1.0 {
                        let wx = mon.bounds.left + (panel.x * scale).round() as i32;
                        let wy = mon.bounds.top + (panel.y * scale).round() as i32;
                        let ww = (panel.w * scale).round().max(120.0) as u32;
                        let wh = (panel.h * scale).round().max(100.0) as u32;
                        // Taken before the overlay exists, so it never blurs itself.
                        let backdrop = if themes::palette_for(self.config.glass.theme).is_matte {
                            None
                        } else {
                            crate::preview::capture_screen_region_bgra(
                                wx,
                                wy,
                                ww as i32,
                                wh as i32,
                                themes::backdrop_shrink(self.config.glass.theme),
                            )
                        };
                        if let Ok(window) = NativeWindow::create(
                            "Neux Dock Switcher",
                            wx,
                            wy,
                            ww,
                            wh,
                            true,
                            false,
                        ) {
                            let hwnd = window.hwnd();
                            if let Ok(surface_host) =
                                unsafe { gpu.create_dcomp_surface_for_hwnd(hwnd) }
                            {
                                apply_capture_affinity(hwnd, self.config.hide_from_capture);
                                if let Ok(surface_cfg) = surface_host.configure(&gpu, ww, wh) {
                                    let mut glass = GlassRenderer::new(&gpu, surface_cfg.format);
                                    let mut over_light = false;
                                    if let Some((bw, bh, px)) = &backdrop {
                                        over_light =
                                            themes::backdrop_is_light(px, *bw, *bh, WHOLE, None);
                                        glass.upload_backdrop_bgra(&gpu, *bw, *bh, px);
                                    }
                                    let ui = UiRenderer::new(&gpu, surface_cfg.format);
                                    self.switcher.sync_dwm_thumbnails(hwnd, scale);
                                    self.switcher_window = Some(SwitcherWindowSurface {
                                        _window: window,
                                        hwnd,
                                        surface_host,
                                        surface_cfg,
                                        glass,
                                        ui,
                                        over_light,
                                        scale,
                                        width_px: ww,
                                        height_px: wh,
                                        cursor_local_logical: None,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        } else if self.switcher_window.is_some() {
            self.switcher_window = None;
        }

        // 4. Genie minimize/restore warp overlay window
        if self.config.genie_minimize && self.genie.is_animating() {
            if self.genie_window.is_none() {
                if let Some(mon) = self.surfaces.values().next().map(|s| s.monitor.clone()) {
                    let ww = mon.bounds.width().max(320) as u32;
                    let wh = mon.bounds.height().max(240) as u32;
                    if let Ok(window) = NativeWindow::create(
                        "Neux Dock Genie",
                        mon.bounds.left,
                        mon.bounds.top,
                        ww,
                        wh,
                        true,
                        true,
                    ) {
                        let hwnd = window.hwnd();
                        if let Ok(surface_host) =
                            unsafe { gpu.create_dcomp_surface_for_hwnd(hwnd) }
                        {
                            apply_capture_affinity(hwnd, self.config.hide_from_capture);
                            if let Ok(surface_cfg) = surface_host.configure(&gpu, ww, wh) {
                                let mut genie_renderer =
                                    GenieRenderer::new(&gpu, surface_cfg.format);
                                if let Some((cw, ch, px)) = self.pending_genie_capture.take() {
                                    genie_renderer.upload_window_bgra(&gpu, cw, ch, &px);
                                } else {
                                    let sample_w = 160u32;
                                    let sample_h = 100u32;
                                    let mut px = vec![0u8; (sample_w * sample_h * 4) as usize];
                                    for chunk in px.chunks_exact_mut(4) {
                                        chunk[0] = 220;
                                        chunk[1] = 210;
                                        chunk[2] = 205;
                                        chunk[3] = 200;
                                    }
                                    genie_renderer.upload_window_bgra(&gpu, sample_w, sample_h, &px);
                                }
                                window.show_no_activate();
                                self.genie_window = Some(GenieWindowSurface {
                                    _window: window,
                                    _hwnd: hwnd,
                                    surface_host,
                                    surface_cfg,
                                    genie_renderer,
                                    width_px: ww,
                                    height_px: wh,
                                });
                            }
                        }
                    }
                }
            }
        } else if self.genie_window.is_some() {
            self.genie_window = None;
        }
    }

    /// Stop loading icons and free those Launchpad loaded, except the ones it opens with.
    fn release_launchpad_icons(&mut self) {
        self.icons_wait = false;
        let Some(loader) = self.icon_loader.as_mut().filter(|l| !l.is_idle()) else {
            return;
        };
        loader.forget();
        let lp = &self.popups.state().launchpad;
        let keep: std::collections::HashSet<&String> =
            lp.icon_paths().take(LAUNCHPAD_KEPT_ICONS).collect();
        self.launchpad_icons.retain(|key, _| keep.contains(key));
    }

    /// Fade a dismissed popup back toward the edge it opened from, then drop its window.
    pub(super) fn render_closing_popup(&mut self, gpu: &GpuContext) {
        let Some((pw, since)) = self.closing_popup.as_mut() else {
            return;
        };
        let t = since.elapsed().as_secs_f32() / POPUP_CLOSE_SECS;
        let Some(last) = pw.last_frame.as_ref().filter(|_| t < 1.0) else {
            self.closing_popup = None;
            return;
        };
        let alpha = (1.0 - t).powi(2);
        // Launchpad covers the screen, so it leaves by growing: shrinking would bare the edges.
        let k = 1.0 + if pw.kind == PopupKind::Launchpad { 0.06 } else { -0.05 } * t * t;
        let place = |p: [f32; 2]| {
            [
                last.pivot[0] + (p[0] - last.pivot[0]) * k,
                last.pivot[1] + (p[1] - last.pivot[1]) * k,
            ]
        };
        let leave = |mut glass: neux_glass_wgpu::GlassParams| {
            glass.rect_origin = place(glass.rect_origin);
            glass.rect_size = glass.rect_size.map(|v| v * k);
            glass.corner_radius *= k;
            glass.opacity *= alpha;
            glass.shadow_strength *= alpha;
            glass
        };
        let mut batches = last.batches.clone();
        for q in batches.iter_mut().flat_map(|b| &mut b.quads) {
            q.pos = place(q.pos);
            q.size = q.size.map(|v| v * k);
            q.corner_radius *= k;
            q.color[3] *= alpha;
            q.border_color[3] *= alpha;
        }
        let frame = PopupFrame {
            glass: leave(last.glass),
            extra: last.extra,
            panels: last.panels.iter().map(|&(at, glass, extra)| (at, leave(glass), extra)).collect(),
            batches,
            pivot: last.pivot,
        };
        present_popup(gpu, pw, &frame);
    }

    pub(super) fn render_popup_window(
        &mut self,
        gpu: &GpuContext,
        dt: f32,
    ) {
        let Some(pw) = self.popup_window.as_mut() else {
            return;
        };

        let full_screen = pw.kind == PopupKind::Launchpad;
        let background_icons = full_screen || pw.kind == PopupKind::Spotlight;
        if let Some(loader) = self.icon_loader.as_mut().filter(|_| background_icons) {
            for (key, icon) in loader.finished().collect::<Vec<_>>() {
                let icon = icon.unwrap_or_else(|| {
                    let c = themes::parse_hex_rgba(&self.config.glass.accent_hex, 1.0);
                    let [r, g, b, _] = c.map(|v| (v * 255.0).round() as u8);
                    icons::generate_fallback_icon(64, [b, g, r, 255])
                });
                if full_screen {
                    self.launchpad_icons.insert(key, icon);
                } else {
                    // This cache drops old icons, which are then asked for again.
                    loader.allow_again(&key);
                    self.icon_cache.insert(key, icon);
                }
                self.popup_dirty |= self.icons_wait;
            }
        }

        // The opening starts with the first frame on screen, and a slow frame does not make it jump.
        let dt = if pw.last_frame.is_none() { 0.0 } else { dt.min(0.02) };
        // Silky macOS Sequoia underdamped spring for popup open (scale + slide + fade)
        let open_spring_active = step_open_spring(&mut pw.open_anim, &mut pw.open_vel, dt);
        let popup_active_anim = open_spring_active
            || self.last_scroll_active
            || self.last_slide_active
            || self.popup_dragging_left
            || self.last_widgets_dirty;
        if !self.popup_dirty && !popup_active_anim && !self.pending_snapshot {
            return;
        }
        self.popup_dirty = false;
        let open_t = pw.open_anim;
        let open_alpha = open_t.clamp(0.0, 1.0);
        // A popup of the menu bar grows out of the item that opened it.
        let bar_item_x = self
            .menu_bars
            .open_center()
            .zip(self.popups.placement())
            .filter(|(_, p)| !full_screen && p.edge == DockEdge::Top)
            .map(|(x, p)| (x - p.rect.x).clamp(0.0, p.rect.width));
        let anim_scale = if full_screen {
            1.0 + 0.10 * (1.0 - open_alpha)
        } else if bar_item_x.is_some() {
            (0.80 + 0.20 * open_t).clamp(0.75, 1.04)
        } else {
            (0.90 + 0.10 * open_t).clamp(0.85, 1.04)
        };
        let from_top = self.popups.placement().is_some_and(|p| p.edge == DockEdge::Top);
        let slide_dir = if from_top || pw.kind == PopupKind::Spotlight {
            -1.0
        } else {
            1.0
        };
        let scale = pw.monitor.scale_factor.max(1.0);
        let slide_y_px =
            if full_screen { 0.0 } else { (1.0 - open_t) * 16.0 * scale * slide_dir };
        let pad_px = POPUP_SHADOW_PAD_LOGICAL * scale;
        let res_px = [pw.width_px as f32, pw.height_px as f32];
        let panel_w_px = pw.logical_size[0] * scale;
        let panel_h_px = pw.logical_size[1] * scale;
        let pivot_x = pad_px + bar_item_x.map_or(panel_w_px * 0.5, |x| x * scale);
        let pivot_y = if full_screen {
            pad_px + panel_h_px * 0.5
        } else if slide_dir > 0.0 {
            pad_px + panel_h_px
        } else {
            pad_px
        };

        let glass_cfg = self.config.glass.over(pw.over_light);
        let popup_theme = PopupTheme::from_glass_config(&glass_cfg);
        let cursor_popup_local = pw
            .cursor_local_logical
            .map(|[cx, cy]| [cx - POPUP_SHADOW_PAD_LOGICAL, cy - POPUP_SHADOW_PAD_LOGICAL])
            .or_else(|| self.popups.hover_pos());
        if full_screen {
            let lp = &mut self.popups.state_mut().launchpad;
            lp.px_scale = scale;
            lp.query_widths = [lp.split_query().0, &lp.query].map(|text| {
                typed_width(self.text_rasterizer.as_mut(), text, crate::popups::type_scale::LABEL, scale)
            });
        }
        let (draw_list, hero_icon, album_art_rect, photo_gif_rect) = match self.popups.active_kind().cloned() {
            Some(PopupKind::Widget(wid)) => {
                if let Some(model) = self.widgets.build_popup(&wid) {
                    let scroll = self.popups.state().widget_scroll;
                    let layout = build_widget_bento_layout_scrolled(
                        &model,
                        &popup_theme,
                        cursor_popup_local,
                        scroll,
                    );
                    self.popups.state_mut().widget_max_scroll = layout.max_scroll;
                    (
                        Some(layout.draw_list),
                        layout.hero_icon,
                        layout.use_media_album_art_rect,
                        layout.photo_gif_rect,
                    )
                } else {
                    (self.popups.build_draw_list(&popup_theme), None, None, None)
                }
            }
            _ => (self.popups.build_draw_list(&popup_theme), None, None, None),
        };
        let Some(mut dl) = draw_list else {
            return;
        };
        dl.add_glass_rims(&popup_theme);
        if pw.kind == PopupKind::Spotlight {
            let sp = &self.popups.state().spotlight;
            let size = crate::popups::type_scale::LARGE;
            let widths = [&sp.query[..sp.cursor], &sp.query]
                .map(|text| typed_width(self.text_rasterizer.as_mut(), text, size, scale));
            sp.push_caret(&mut dl, &popup_theme, widths);
        }

        let is_media_popup =
            matches!(self.popups.active_kind(), Some(PopupKind::Widget(wid)) if wid == "media");
        let anim_rect_w = panel_w_px * anim_scale;
        let anim_rect_h = panel_h_px * anim_scale;
        let anim_rect_x = pivot_x + (pad_px - pivot_x) * anim_scale;
        let anim_rect_y = pivot_y + (pad_px - pivot_y) * anim_scale + slide_y_px;
        let (mut glass_params, mut extra) = themes::popup_material(
            &glass_cfg,
            res_px,
            [anim_rect_x, anim_rect_y],
            [anim_rect_w, anim_rect_h],
            popup_theme.corner_radius * scale * anim_scale,
            scale,
            pw.backdrop.is_some(),
            is_media_popup.then_some(self.media_ambient_palette),
        );
        if full_screen {
            themes::make_full_screen(&mut glass_params, &mut extra, [pad_px; 2], [panel_w_px, panel_h_px]);
        }
        glass_params.opacity *= open_alpha;
        glass_params.shadow_strength *= open_alpha;

        // Scale and offset all PopupDrawList quads by (pad_px, pad_px)
        let mut solid_quads: Vec<UiQuad> = Vec::with_capacity(dl.quads.len());
        let mut batches: Vec<UiDrawBatch> =
            Vec::with_capacity(dl.texts.len() + dl.icons.len() + dl.app_icons.len() + 5);
        let mut panels = Vec::new();
        // A quad in window pixels as a glass panel of its own.
        let glass_panel = |q: &UiQuad, opacity: f32| {
            let (mut glass, extra) = themes::popup_material(
                &glass_cfg,
                res_px,
                [
                    pivot_x + (q.pos[0] - pivot_x) * anim_scale,
                    pivot_y + (q.pos[1] - pivot_y) * anim_scale + slide_y_px,
                ],
                q.size.map(|v| v * anim_scale),
                q.corner_radius * anim_scale,
                scale,
                true,
                None,
            );
            glass.opacity *= open_alpha * opacity;
            glass.shadow_strength *= open_alpha * opacity;
            (glass, extra)
        };
        for (idx, q) in dl.quads.iter().enumerate() {
            // Skip the outermost solid surface quad (index 0) so the frosted Liquid Glass
            // shader renders the translucent panel, top specular rim, and 2-layer shadow cleanly.
            if idx == 0 {
                continue;
            }
            let mut sq = *q;
            sq.pos = [q.pos[0] * scale + pad_px, q.pos[1] * scale + pad_px];
            sq.size = [q.size[0] * scale, q.size[1] * scale];
            sq.corner_radius *= scale;
            sq.border_width *= scale;
            sq.color[3] *= pw.open_anim;
            sq.border_color[3] *= pw.open_anim;
            if let Some((_, opacity)) =
                dl.glass_card.filter(|&(at, _)| at == idx && pw.backdrop.is_some())
            {
                batches.push(UiDrawBatch::solid(std::mem::take(&mut solid_quads)));
                let (glass, extra) = glass_panel(&sq, opacity);
                panels.push((batches.len(), glass, extra));
                continue;
            }
            solid_quads.push(sq);
        }

        if !solid_quads.is_empty() {
            batches.push(UiDrawBatch::solid(solid_quads));
        }

        // Render bespoke Bento hero iOS icon (weather live condition, sys_pulse, shelf, etc.)
        if let Some((rect, ios_kind)) = hero_icon {
            let resolved_kind = match self.popups.active_kind() {
                Some(PopupKind::Widget(wid)) if wid == "weather" => {
                    ios_icon_for_weather(self.weather_condition)
                }
                _ => ios_kind,
            };
            if let Some(bmp) = self.ios_icons.get(resolved_kind) {
                if !pw.ui.has_texture(bmp.tex_id) {
                    pw.ui.upload_texture_bgra(
                        gpu,
                        bmp.tex_id,
                        bmp.width,
                        bmp.height,
                        &bmp.pixels_bgra,
                    );
                }
                let rx = rect.x * scale + pad_px;
                let ry = rect.y * scale + pad_px;
                let rw = (rect.width * scale).max(16.0);
                let rh = (rect.height * scale).max(16.0);
                let mut q = UiQuad::textured([rx, ry], [rw, rh], [0.0, 0.0], [1.0, 1.0], 0.0);
                q.color[3] = pw.open_anim;
                batches.push(UiDrawBatch::textured(bmp.tex_id, vec![q]));
            }
        }

        // Render live SMTC album art (or fallback iOS Media icon) for the Media Bento popup
        if let Some(rect) = album_art_rect {
            let rx = rect.x * scale + pad_px;
            let ry = rect.y * scale + pad_px;
            let rw = (rect.width * scale).max(20.0);
            let rh = (rect.height * scale).max(20.0);
            if let Some((tex_id, aw, ah, bgra)) = &self.media_album_art {
                if !pw.ui.has_texture(*tex_id) {
                    pw.ui.upload_texture_bgra(gpu, *tex_id, *aw, *ah, bgra);
                }
                let mut q = UiQuad::textured(
                    [rx, ry],
                    [rw, rh],
                    [0.0, 0.0],
                    [1.0, 1.0],
                    12.0 * scale,
                );
                q.color[3] = pw.open_anim;
                batches.push(UiDrawBatch::textured(*tex_id, vec![q]));
            } else if let Some(bmp) = self.ios_icons.get(IosIconKind::Media) {
                if !pw.ui.has_texture(bmp.tex_id) {
                    pw.ui.upload_texture_bgra(
                        gpu,
                        bmp.tex_id,
                        bmp.width,
                        bmp.height,
                        &bmp.pixels_bgra,
                    );
                }
                let mut q = UiQuad::textured([rx, ry], [rw, rh], [0.0, 0.0], [1.0, 1.0], 0.0);
                q.color[3] = pw.open_anim;
                batches.push(UiDrawBatch::textured(bmp.tex_id, vec![q]));
            }
        }

        if let Some(rect) = photo_gif_rect {
            if let Some((frame_key, pw_img, ph_img, bgra)) = self.widgets.photo_gif_frame() {
                const POPUP_PHOTO_SLOT: u64 = crate::widgets::PHOTO_GIF_TEX_NAMESPACE;
                if self.last_popup_photo_gif_key != frame_key || !pw.ui.has_texture(POPUP_PHOTO_SLOT) {
                    pw.ui.upload_texture_bgra(gpu, POPUP_PHOTO_SLOT, pw_img, ph_img, bgra);
                    self.last_popup_photo_gif_key = frame_key;
                }
                // Preserve natural aspect ratio (centered aspect-fit) so photos and GIFs never stretch.
                let box_w = (rect.width * scale).max(24.0);
                let box_h = (rect.height * scale).max(24.0);
                let img_aspect = (pw_img.max(1) as f32) / (ph_img.max(1) as f32);
                let box_aspect = box_w / box_h;
                let (rw, rh) = if img_aspect > box_aspect {
                    (box_w, (box_w / img_aspect).max(16.0))
                } else {
                    ((box_h * img_aspect).max(16.0), box_h)
                };
                let rx = rect.x * scale + pad_px + (box_w - rw) * 0.5;
                let ry = rect.y * scale + pad_px + (box_h - rh) * 0.5;
                let mut q = UiQuad::textured([rx, ry], [rw, rh], [0.0, 0.0], [1.0, 1.0], 12.0 * scale);
                q.color[3] = open_alpha;
                batches.push(UiDrawBatch::textured(POPUP_PHOTO_SLOT, vec![q]));
            }
        }

        // Render extracted Windows app icons
        self.icons_wait = false;
        if !dl.app_icons.is_empty() {
            let accent = themes::parse_hex_rgba(&self.config.glass.accent_hex, 0.95);
            let accent_bgra = [
                (accent[2] * 255.0).round() as u8,
                (accent[1] * 255.0).round() as u8,
                (accent[0] * 255.0).round() as u8,
                255u8,
            ];
            // Other threads load the icons of Spotlight and Launchpad, so typing and scrolling never
            // wait for them. Launchpad goes on with every other page after what is on screen.
            let mut loader =
                background_icons.then(|| self.icon_loader.get_or_insert_with(IconLoader::new));
            if let Some(loader) = loader.as_mut().filter(|l| full_screen && l.is_idle()) {
                for path in self.popups.state().launchpad.icon_paths() {
                    if !self.launchpad_icons.contains_key(path) {
                        loader.request(path, path, false);
                    }
                }
            }
            for app_icon in &dl.app_icons {
                let tex_id = hash_str_u64(&app_icon.app_key);
                if !pw.ui.has_texture(tex_id) {
                    let icon = if let Some(loader) = &mut loader {
                        let loaded = if full_screen {
                            self.launchpad_icons.get(&app_icon.app_key).cloned()
                        } else {
                            self.icon_cache.get(&app_icon.app_key)
                        };
                        let Some(icon) = loaded else {
                            loader.request(&app_icon.app_key, &app_icon.exe_path, true);
                            self.icons_wait = true;
                            continue;
                        };
                        icon
                    } else if let Some(cached) = self.icon_cache.get(&app_icon.app_key) {
                        cached
                    } else {
                        let extracted = icons::extract_app_icon_64(&app_icon.exe_path, None)
                            .unwrap_or_else(|| icons::generate_fallback_icon(64, accent_bgra));
                        self.icon_cache
                            .insert(app_icon.app_key.clone(), extracted.clone());
                        extracted
                    };
                    pw.ui.upload_texture_bgra(
                        gpu,
                        tex_id,
                        icon.width,
                        icon.height,
                        &icon.pixels,
                    );
                }
                let rx = app_icon.rect.x * scale + pad_px;
                let ry = app_icon.rect.y * scale + pad_px;
                let rw = (app_icon.rect.width * scale).max(8.0);
                let rh = (app_icon.rect.height * scale).max(8.0);
                let mut q = UiQuad::textured(
                    [rx, ry],
                    [rw, rh],
                    [0.0, 0.0],
                    [1.0, 1.0],
                    app_icon.corner_radius * scale,
                );
                q.color[3] = pw.open_anim;
                batches.push(UiDrawBatch::textured(tex_id, vec![q]));
            }
        }

        // Render crisp SF-Symbol vector icons at unmodulated color (100% LRU cache hit during open spring!)
        let icon_text_start = batches.len();
        for icon in &dl.icons {
            let rx = icon.rect.x * scale + pad_px;
            let ry = icon.rect.y * scale + pad_px;
            let rw = (icon.rect.width * scale).max(12.0);
            let rh = (icon.rect.height * scale).max(12.0);
            let icon_px = rw.min(rh).round().clamp(12.0, 64.0) as u32;
            push_sf_icon_centered(
                gpu,
                &mut pw.ui,
                self.icon_rasterizer.as_mut(),
                icon.kind,
                icon_px,
                icon.color,
                [rx, ry, rw, rh],
                &mut batches,
            );
        }

        // Rasterize every TextDrawItem at unmodulated color (eliminates per-frame DirectWrite cache thrash!)
        let texts_started = Instant::now();
        for item in &dl.texts {
            let align = match item.align {
                PopupTextAlign::Left => TextAlign::Left,
                PopupTextAlign::Center => TextAlign::Center,
                PopupTextAlign::Right => TextAlign::Right,
            };
            let weight = match item.weight {
                PopupTextWeight::Regular => FontWeight::Regular,
                PopupTextWeight::Medium => FontWeight::Medium,
                PopupTextWeight::SemiBold => FontWeight::SemiBold,
                PopupTextWeight::Bold => FontWeight::Bold,
            };
            let rx = item.rect.x * scale + pad_px;
            let ry = item.rect.y * scale + pad_px;
            let rw = (item.rect.width * scale).max(16.0);
            let rh = (item.rect.height * scale).max(14.0);
            let style = TextStyle::new(item.font_size * scale)
                .weight(weight)
                .align(align)
                .color(item.color)
                .max_size(rw, rh)
                .ellipsis(item.ellipsis);
            // The labels of a new page come in over a few frames instead of holding one up.
            if full_screen
                && texts_started.elapsed() > LABEL_BUDGET
                && self.text_rasterizer.as_ref().is_some_and(|r| !r.is_cached(&item.text, &style))
            {
                self.popup_dirty = true;
                continue;
            }
            let first = batches.len();
            push_rasterized_text(
                gpu,
                &mut pw.ui,
                self.text_rasterizer.as_mut(),
                &item.text,
                &style,
                [rx, ry, rw, rh],
                align,
                &mut batches,
            );
            for q in batches[first..].iter_mut().flat_map(|b| &mut b.quads) {
                q.color[3] *= item.alpha;
            }
        }
        // Composite live SMTC album art over Control Center's Mini Media Player art slot
        // (drawn after dl.icons so it cleanly covers the fallback music-note placeholder,
        // and inside batches[icon_text_start..] so open_alpha & spring transforms apply once).
        if self.popups.active_kind() == Some(&PopupKind::ControlCenter) {
            if let (Some(art_rect), Some((tex_id, aw, ah, bgra))) = (
                self.popups.state().control_center.media_art_rect(),
                &self.media_album_art,
            ) {
                if !pw.ui.has_texture(*tex_id) {
                    pw.ui.upload_texture_bgra(gpu, *tex_id, *aw, *ah, bgra);
                }
                let rx = art_rect.x * scale + pad_px;
                let ry = art_rect.y * scale + pad_px;
                let rw = (art_rect.width * scale).max(16.0);
                let rh = (art_rect.height * scale).max(16.0);
                let q = UiQuad::textured(
                    [rx, ry],
                    [rw, rh],
                    [0.0, 0.0],
                    [1.0, 1.0],
                    8.0 * scale,
                );
                batches.push(UiDrawBatch::textured(*tex_id, vec![q]));
            }
        }
        // Render floating overlay layer (Launchpad context menu, quick-folder tooltips) strictly on top
        if !dl.overlay_quads.is_empty() {
            let glass_bg = pw.backdrop.as_ref().map(|_| popup_theme.overlay_bg);
            let quads = dl.overlay_quads.iter().map(|q| UiQuad {
                pos: q.pos.map(|v| v * scale + pad_px),
                size: q.size.map(|v| v * scale),
                corner_radius: q.corner_radius * scale,
                border_width: q.border_width * scale,
                ..*q
            });
            push_overlay_quads(quads, glass_bg, |q| glass_panel(q, 1.0), &mut batches, &mut panels);
        }
        for item in &dl.overlay_texts {
            let align = match item.align {
                PopupTextAlign::Left => TextAlign::Left,
                PopupTextAlign::Center => TextAlign::Center,
                PopupTextAlign::Right => TextAlign::Right,
            };
            let weight = match item.weight {
                PopupTextWeight::Regular => FontWeight::Regular,
                PopupTextWeight::Medium => FontWeight::Medium,
                PopupTextWeight::SemiBold => FontWeight::SemiBold,
                PopupTextWeight::Bold => FontWeight::Bold,
            };
            let rx = item.rect.x * scale + pad_px;
            let ry = item.rect.y * scale + pad_px;
            let rw = (item.rect.width * scale).max(16.0);
            let rh = (item.rect.height * scale).max(14.0);
            let style = TextStyle::new(item.font_size * scale)
                .weight(weight)
                .align(align)
                .color(item.color)
                .max_size(rw, rh)
                .ellipsis(item.ellipsis);
            push_rasterized_text(
                gpu,
                &mut pw.ui,
                self.text_rasterizer.as_mut(),
                &item.text,
                &style,
                [rx, ry, rw, rh],
                align,
                &mut batches,
            );
        }

        // Modulate icon & text quad alpha on GPU instead of mutating rasterizer cache key
        if open_alpha < 0.999 {
            for batch in &mut batches[icon_text_start..] {
                for q in &mut batch.quads {
                    q.color[3] *= open_alpha;
                }
            }
        }

        // Apply unified macOS Sequoia spring scale + slide transform to every UI quad
        if (anim_scale - 1.0).abs() > 0.0005 || slide_y_px.abs() > 0.05 {
            for batch in &mut batches {
                for q in &mut batch.quads {
                    q.pos[0] = pivot_x + (q.pos[0] - pivot_x) * anim_scale;
                    q.pos[1] = pivot_y + (q.pos[1] - pivot_y) * anim_scale + slide_y_px;
                    q.size[0] *= anim_scale;
                    q.size[1] *= anim_scale;
                    q.corner_radius *= anim_scale;
                    q.color[3] = q.color[3].clamp(0.0, 1.0);
                    q.border_color[3] = q.border_color[3].clamp(0.0, 1.0);
                }
            }
        }

        if self.pending_snapshot {
            let out_path = snapshot_popup_png_path();
            let _ = render_frame_to_png(
                gpu,
                &out_path,
                pw.width_px,
                pw.height_px,
                &mut pw.glass,
                &glass_params,
                &extra,
                &mut pw.ui,
                &batches,
                SnapshotOptions::over_color([24, 30, 44, 255]),
            );
        }

        let frame = PopupFrame {
            glass: glass_params,
            extra,
            panels,
            batches,
            pivot: [pivot_x, pivot_y],
        };
        if present_popup(gpu, pw, &frame) {
            pw.last_frame = Some(frame);
        }
    }

    pub(super) fn toggle_detached_media(&mut self) {
        self.detached_media_open = !self.detached_media_open;
        diag_log(&format!(
            "DETACHED_MEDIA toggle open={}",
            self.detached_media_open
        ));
        if self.detached_media_open {
            if matches!(
                self.popups.active_kind(),
                Some(PopupKind::Widget(wid)) if wid == "media"
            ) {
                self.popups.close_at(Instant::now());
            }
        } else {
            self.detached_media = None;
        }
    }
}

fn snapshot_popup_png_path() -> PathBuf {
    std::env::temp_dir().join("neux-dock-popup.png")
}

#[cfg(windows)]
fn query_window_aspect_ratio(hwnd: isize) -> f32 {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

    if hwnd == 0 {
        return 16.0 / 9.0;
    }
    let mut rc = RECT::default();
    if unsafe { GetWindowRect(HWND(hwnd as *mut core::ffi::c_void), &mut rc) }.is_ok() {
        let w = (rc.right - rc.left) as f32;
        let h = (rc.bottom - rc.top) as f32;
        if w > 32.0 && h > 32.0 {
            return (w / h).clamp(0.55, 2.4);
        }
    }
    16.0 / 9.0
}

#[cfg(not(windows))]
fn query_window_aspect_ratio(_hwnd: isize) -> f32 {
    16.0 / 9.0
}

#[cfg(windows)]
#[allow(dead_code)]
fn query_window_rect_logical(hwnd: isize, mon: &MonitorDescriptor) -> Option<[f32; 4]> {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

    if hwnd == 0 {
        return None;
    }
    let mut rc = RECT::default();
    unsafe { GetWindowRect(HWND(hwnd as *mut core::ffi::c_void), &mut rc).ok()? };
    let s = mon.scale_factor.max(1.0);
    Some([
        (rc.left - mon.bounds.left) as f32 / s,
        (rc.top - mon.bounds.top) as f32 / s,
        (rc.right - rc.left).max(1) as f32 / s,
        (rc.bottom - rc.top).max(1) as f32 / s,
    ])
}

#[cfg(not(windows))]
fn query_window_rect_logical(_hwnd: isize, _mon: &MonitorDescriptor) -> Option<[f32; 4]> {
    None
}

/// Batches the quads of menus and tooltips. Where popups are glass, those in `glass_bg` become glass
/// panels, whose own shadow replaces the menu's.
fn push_overlay_quads(
    quads: impl Iterator<Item = UiQuad>,
    glass_bg: Option<[f32; 4]>,
    glass_panel: impl Fn(&UiQuad) -> (neux_glass_wgpu::GlassParams, GlassExtendedParams),
    batches: &mut Vec<UiDrawBatch>,
    panels: &mut Vec<(usize, neux_glass_wgpu::GlassParams, GlassExtendedParams)>,
) {
    let mut run = Vec::new();
    for q in quads {
        if glass_bg == Some(q.color) {
            batches.push(UiDrawBatch::solid(std::mem::take(&mut run)));
            let (glass, extra) = glass_panel(&q);
            panels.push((batches.len(), glass, extra));
        } else if glass_bg.is_none() || q.color != crate::popups::MENU_SHADOW {
            run.push(q);
        }
    }
    batches.push(UiDrawBatch::solid(run));
}

/// Present one popup frame. False when the surface was not ready.
fn present_popup(
    gpu: &GpuContext,
    pw: &mut PopupWindowSurface,
    PopupFrame { glass, extra, panels, batches, .. }: &PopupFrame,
) -> bool {
    let Some(frame) = pw.surface_host.acquire(gpu, &pw.surface_cfg) else {
        return false;
    };
    let view = frame
        .texture
        .create_view(&wgpu::TextureViewDescriptor::default());
    let size = [pw.width_px as f32, pw.height_px as f32];
    draw_popup_frame(gpu, &view, size, &mut pw.glass, &mut pw.ui, (glass, extra), panels, batches);
    gpu.queue().present(frame);
    true
}

/// The glass panel, then the batches, with each further panel right before the batch it names.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_popup_frame(
    gpu: &GpuContext,
    view: &wgpu::TextureView,
    size: [f32; 2],
    glass: &mut GlassRenderer,
    ui: &mut UiRenderer,
    (params, extra): (&neux_glass_wgpu::GlassParams, &GlassExtendedParams),
    panels: &[(usize, neux_glass_wgpu::GlassParams, GlassExtendedParams)],
    batches: &[UiDrawBatch],
) {
    let new_encoder = || {
        gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("neux_dock_popup_encoder"),
        })
    };
    let mut encoder = new_encoder();
    glass.render_extended(gpu, &mut encoder, view, params, extra);
    let mut drawn = 0;
    for (at, params, extra) in panels {
        ui.render_batches(gpu, &mut encoder, view, size, &batches[drawn..*at]);
        // All UI passes fill one instance buffer and all panels one uniform, so each pair has to be
        // submitted before the next.
        gpu.queue().submit(std::iter::once(std::mem::replace(&mut encoder, new_encoder()).finish()));
        glass.render_overlay_panel(gpu, &mut encoder, view, params, extra);
        drawn = *at;
    }
    ui.render_batches(gpu, &mut encoder, view, size, &batches[drawn..]);
    gpu.queue().submit(std::iter::once(encoder.finish()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::popups::{LaunchpadApp, LaunchpadState, Rect};

    /// Launchpad with an app's menu open and a tooltip, over a dark and a bright desktop.
    /// Renders to `NEUX_VISUAL_QA_DIR`.
    #[test]
    #[ignore = "writes PNGs for a human to look at"]
    fn visual_qa_overlay_glass() {
        let dir = PathBuf::from(std::env::var("NEUX_VISUAL_QA_DIR").expect("NEUX_VISUAL_QA_DIR"));
        std::fs::create_dir_all(&dir).unwrap();
        let gpu = GpuContext::new().unwrap();
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let mut glass = GlassRenderer::new(&gpu, format);
        let mut ui = UiRenderer::new(&gpu, format);
        let mut text = TextRasterizer::new().unwrap();
        let mut lp = LaunchpadState::default();
        lp.all_apps = (0..18).map(|i| LaunchpadApp::new(format!("App {i}"), format!("app{i}.exe"))).collect();
        lp.pinned_apps = lp.all_apps.clone();

        for (name, light) in [("dark", false), ("light", true)] {
            let cfg = crate::DockGlassConfig { theme: crate::DockThemePreset::LiquidGlass, ..Default::default() }
                .over(light);
            let theme = PopupTheme::from_glass_config(&cfg);
            let mut dl = lp.build_draw_list(&theme);
            let [w, h] = dl.size.map(|v| v as u32);
            let menu = Rect::new(200.0, 150.0, 190.0, 180.0);
            let tip = Rect::new(60.0, 80.0, 150.0, 22.0);
            dl.push_overlay_solid(menu, crate::popups::MENU_SHADOW, 12.0);
            dl.push_overlay_bordered(menu, theme.overlay_bg, theme.border_color, 1.0, 12.0);
            dl.push_overlay_solid(Rect::new(206.0, 186.0, 178.0, 30.0), theme.accent_soft, 8.0);
            dl.push_overlay_solid(tip, theme.overlay_bg, 6.0);
            let bgra: Vec<u8> = (0..w * h)
                .flat_map(|i| {
                    let k = (((i % w) as f32 + (i / w) as f32 * 0.7) * 0.03).sin() * 0.5 + 0.5;
                    let base = if light { 170.0 } else { 20.0 };
                    [(base + 80.0 * k) as u8, (base + 60.0 * (1.0 - k)) as u8, (base + 40.0) as u8, 255]
                })
                .collect();
            glass.upload_backdrop_bgra(&gpu, w, h, &bgra);
            let res = [w as f32, h as f32];
            let material = |q: &UiQuad| {
                themes::popup_material(&cfg, res, q.pos, q.size, q.corner_radius, 1.0, true, None)
            };
            let (params, extra) = material(&UiQuad::solid([0.0; 2], res, [0.0; 4], 26.0));
            let mut batches = vec![UiDrawBatch::solid(dl.quads[1..].to_vec())];
            let mut panels = Vec::new();
            let mut texts = |items: &[(Rect, String)], batches: &mut Vec<UiDrawBatch>| {
                for (r, s) in items {
                    let style = TextStyle::new(13.0).color(theme.text_primary).max_size(r.width, r.height);
                    push_rasterized_text(
                        &gpu, &mut ui, Some(&mut text), s, &style, [r.x, r.y, r.width, r.height],
                        TextAlign::Center, batches,
                    );
                }
            };
            let under: Vec<_> = dl.texts.iter().map(|t| (t.rect, t.text.clone())).collect();
            texts(&under, &mut batches);
            push_overlay_quads(dl.overlay_quads.iter().copied(), Some(theme.overlay_bg), material, &mut batches, &mut panels);
            assert_eq!(panels.len(), 2);
            let mut over = vec![(tip, "Quit Neux & Restore".to_string())];
            for (i, s) in ["Open", "Run as Administrator", "Pin to Front", "Copy Path", "Uninstall"].iter().enumerate() {
                over.push((Rect::new(206.0, 156.0 + 32.0 * i as f32, 178.0, 30.0), s.to_string()));
            }
            texts(&over, &mut batches);
            let rgba = neux_glass_wgpu::render_to_rgba(&gpu, w, h, format, SnapshotOptions::over_color([90, 90, 90, 255]), |view| {
                draw_popup_frame(&gpu, view, res, &mut glass, &mut ui, (&params, &extra), &panels, &batches);
            })
            .unwrap();
            neux_glass_wgpu::write_rgba_png(dir.join(format!("overlay_{name}.png")), w, h, &rgba).unwrap();
        }
    }
}
