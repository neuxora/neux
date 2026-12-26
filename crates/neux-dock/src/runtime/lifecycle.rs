use super::*;

/// Handle to the lazily-spawned Neux Dock runtime thread.
pub struct DockRuntime {
    running: Arc<AtomicBool>,
    config: Arc<RwLock<DockConfig>>,
    config_dirty: Arc<AtomicBool>,
    spotlight_toggle: Arc<AtomicBool>,
    live_data: Arc<Mutex<Vec<DockLiveData>>>,
    thread_id: Arc<AtomicU32>,
    thread: Option<JoinHandle<()>>,
}

impl DockRuntime {
    /// Start the Neux Dock runtime on a dedicated UI/render thread with the provided
    /// configuration and host callbacks.
    pub fn start(config: DockConfig, callbacks: DockCallbacks) -> Result<Self, String> {
        shell::install_panic_restore_hook();
        let running = Arc::new(AtomicBool::new(true));
        let shared_config = Arc::new(RwLock::new(config));
        let config_dirty = Arc::new(AtomicBool::new(true));
        let spotlight_toggle = Arc::new(AtomicBool::new(false));
        let live_data = Arc::new(Mutex::new(Vec::new()));
        let thread_id = Arc::new(AtomicU32::new(0));

        let thread_running = Arc::clone(&running);
        let thread_config = Arc::clone(&shared_config);
        let thread_config_dirty = Arc::clone(&config_dirty);
        let thread_spotlight_toggle = Arc::clone(&spotlight_toggle);
        let thread_live_data = Arc::clone(&live_data);
        let thread_tid = Arc::clone(&thread_id);
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<u32, String>>(1);

        let thread = std::thread::Builder::new()
            .name("neux-dock-runtime".to_string())
            .spawn(move || {
                run_dock_thread(
                    thread_running,
                    thread_config,
                    thread_config_dirty,
                    thread_spotlight_toggle,
                    thread_live_data,
                    thread_tid,
                    callbacks,
                    ready_tx,
                );
            })
            .map_err(|e| format!("failed to spawn neux-dock-runtime thread: {e}"))?;

        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(_tid)) => {}
            Ok(Err(e)) => {
                running.store(false, Ordering::SeqCst);
                let _ = thread.join();
                return Err(e);
            }
            Err(e) => {
                running.store(false, Ordering::SeqCst);
                let _ = thread.join();
                return Err(format!("neux-dock-runtime startup timed out: {e}"));
            }
        }

        Ok(Self {
            running,
            config: shared_config,
            config_dirty,
            spotlight_toggle,
            live_data,
            thread_id,
            thread: Some(thread),
        })
    }

    /// Toggle Spotlight Search popup from a global shortcut (e.g. `Ctrl+Space`).
    pub fn toggle_spotlight(&self) {
        self.spotlight_toggle.store(true, Ordering::SeqCst);
        post_thread_wake(self.thread_id.load(Ordering::SeqCst));
    }

    /// Push updated Dock settings into the running Dock runtime.
    pub fn update_config(&self, config: DockConfig) {
        if let Ok(mut guard) = self.config.write() {
            *guard = config;
        }
        self.config_dirty.store(true, Ordering::SeqCst);
        post_thread_wake(self.thread_id.load(Ordering::SeqCst));
    }

    /// Push live host data (media, weather, shelf, calendar, audio devices, notifications,
    /// system telemetry) into the running Dock runtime without blocking the caller.
    pub fn update_live_data(&self, data: DockLiveData) {
        if let Ok(mut q) = self.live_data.lock() {
            if q.len() >= 16 {
                q.remove(0);
            }
            q.push(data);
        }
        post_thread_wake(self.thread_id.load(Ordering::SeqCst));
    }

    /// Read a snapshot of the active Dock configuration.
    pub fn current_config(&self) -> DockConfig {
        self.config
            .read()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    /// Cleanly stop the Dock runtime, restore Windows taskbar & work areas, and release GPU resources.
    pub fn shutdown(&mut self) {
        self.running.store(false, Ordering::SeqCst);
        post_thread_wake(self.thread_id.load(Ordering::SeqCst));
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }

    /// Returns `true` while the Dock runtime is active.
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }
}

impl Drop for DockRuntime {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run_dock_thread(
    running: Arc<AtomicBool>,
    shared_config: Arc<RwLock<DockConfig>>,
    config_dirty: Arc<AtomicBool>,
    spotlight_toggle: Arc<AtomicBool>,
    live_data: Arc<Mutex<Vec<DockLiveData>>>,
    thread_id: Arc<AtomicU32>,
    callbacks: DockCallbacks,
    ready_tx: mpsc::SyncSender<Result<u32, String>>,
) {
    let tid = current_thread_id();
    thread_id.store(tid, Ordering::SeqCst);
    let _ = ready_tx.send(Ok(tid));

    let initial_cfg = shared_config
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();

    let mut app = DockApp::new(
        Arc::clone(&running),
        shared_config,
        config_dirty,
        spotlight_toggle,
        live_data,
        initial_cfg,
        callbacks,
    );

    app.reload_config_if_dirty();
    let _disarm = crate::alt_tab::DisarmOnDrop;

    while running.load(Ordering::SeqCst) {
        for ev in pump_events() {
            app.handle_native_event(ev);
        }
        app.reload_config_if_dirty();
        app.drain_live_data();
        app.poll_alt_tab();
        if !app.config.has_bar() {
            // Spotlight belongs to the Dock and the menu bar, not to a lone Alt+Tab.
            app.spotlight_toggle_flag.store(false, Ordering::SeqCst);
        }
        if app.wants_frames() {
            app.sync_secondary_windows();
            app.tick_and_render_all();
        } else {
            // A Spotlight request made with nothing on screen must not open it later.
            app.spotlight_toggle_flag.store(false, Ordering::SeqCst);
        }
        app.tick_menu_bars();
        let delay_ms = app.next_frame_delay().as_millis().clamp(1, 250) as u32;
        wait_for_events(delay_ms);
    }

    app.teardown_all();
}

fn compute_strip_geometry(mon: &MonitorDescriptor, cfg: &DockConfig) -> StripGeometry {
    let scale = mon.scale_factor.max(1.0);
    let mon_w_log = mon.bounds.width().max(320) as f32 / scale;
    let mon_h_log = mon.bounds.height().max(240) as f32 / scale;
    let max_scale = if cfg.hover_magnification {
        cfg.magnification_scale.clamp(1.0, 2.0)
    } else {
        1.0
    };
    // Generous strip depth (+185 logical px for unified in-dock PrintWindow hover previews)
    // so magnified icons, 2-layer drop shadow, hover tooltips, and preview cards never clip.
    let thickness_log = (cfg.bar_size.clamp(36.0, 96.0) * max_scale
        + cfg.floating_margin.clamp(0.0, 48.0)
        + 96.0
        + 185.0)
        .min(match cfg.edge {
            DockEdge::Bottom | DockEdge::Top => mon_h_log * 0.45,
            DockEdge::Left | DockEdge::Right => mon_w_log * 0.45,
        });

    match cfg.edge {
        DockEdge::Bottom => {
            let h_px = (thickness_log * scale).round().max(80.0) as i32;
            let y_px = mon.bounds.bottom - h_px;
            StripGeometry {
                x_px: mon.bounds.left,
                y_px,
                width_px: mon.bounds.width().max(1) as u32,
                height_px: h_px.max(1) as u32,
                origin_logical: [0.0, (y_px - mon.bounds.top) as f32 / scale],
            }
        }
        DockEdge::Top => {
            let h_px = (thickness_log * scale).round().max(80.0) as i32;
            StripGeometry {
                x_px: mon.bounds.left,
                y_px: mon.bounds.top,
                width_px: mon.bounds.width().max(1) as u32,
                height_px: h_px.max(1) as u32,
                origin_logical: [0.0, 0.0],
            }
        }
        DockEdge::Left => {
            let w_px = (thickness_log * scale).round().max(80.0) as i32;
            StripGeometry {
                x_px: mon.bounds.left,
                y_px: mon.bounds.top,
                width_px: w_px.max(1) as u32,
                height_px: mon.bounds.height().max(1) as u32,
                origin_logical: [0.0, 0.0],
            }
        }
        DockEdge::Right => {
            let w_px = (thickness_log * scale).round().max(80.0) as i32;
            let x_px = mon.bounds.right - w_px;
            StripGeometry {
                x_px,
                y_px: mon.bounds.top,
                width_px: w_px.max(1) as u32,
                height_px: mon.bounds.height().max(1) as u32,
                origin_logical: [(x_px - mon.bounds.left) as f32 / scale, 0.0],
            }
        }
    }
}

impl DockApp {
    fn new(
        running: Arc<AtomicBool>,
        shared_config: Arc<RwLock<DockConfig>>,
        config_dirty_flag: Arc<AtomicBool>,
        spotlight_toggle_flag: Arc<AtomicBool>,
        live_data_queue: Arc<Mutex<Vec<DockLiveData>>>,
        initial_cfg: DockConfig,
        callbacks: DockCallbacks,
    ) -> Self {
        diag_log_reset();
        diag_log("START");
        shell::install_panic_restore_hook();
        if initial_cfg.has_bar() {
            crate::tray_host::ensure_started();
        }
        let default_file_manager = os_actions::detect_default_file_manager();
        let mut app_tracker = AppTracker::new(initial_cfg.pinned_apps.clone());
        if initial_cfg.widgets.file_shelf {
            app_tracker.set_absorbed_app_id(Some(default_file_manager.process_stem.clone()));
        }
        let _ = app_tracker.install_win_event_hooks();
        let _ = app_tracker.refresh();

        let mut text_rasterizer = TextRasterizer::new().ok();
        if let Some(tr) = text_rasterizer.as_mut() {
            let pref = FontPreference::from_setting(&initial_cfg.font_family);
            tr.set_font_preference(pref);
        }
        let icon_rasterizer = SfIconRasterizer::new().ok();

        let genie_enabled = initial_cfg.genie_minimize;

        Self {
            _running: running,
            shared_config,
            config_dirty_flag,
            spotlight_toggle_flag,
            live_data_queue,
            config: initial_cfg,
            callbacks,
            gpu: None,
            text_rasterizer,
            icon_rasterizer,
            surfaces: HashMap::new(),
            menu_bars: menu_bar::MenuBars::default(),
            popup_window: None,
            closing_popup: None,
            detached_media: None,
            detached_media_open: false,
            detached_media_pos_px: None,
            popup_anchor_monitor: None,
            popup_anchor_ctx: None,
            popup_dragging_left: false,
            tray_click: None,
            widget_drag: None,
            current_workspace_index: 0,
            active_preview: None,
            preview_drawn_on: None,
            preview_hover_target: None,
            preview_hysteresis: HoverHysteresis::new(220, 300),
            switcher_window: None,
            genie_window: None,
            pending_genie_capture: None,
            shell_guard: TaskbarShellGuard::new(),
            default_file_manager,
            app_tracker,
            icon_cache: IconCache::new(128),
            launchpad_icons: HashMap::new(),
            launchpad_loader: None,
            launchpad_waits: false,
            ios_icons: IosIconCache::new(),
            widgets: WidgetRegistry::with_defaults(),
            media_album_art: None,
            media_art_hash: None,
            media_ambient_palette: AmbientPalette::neutral_glass(),
            weather_condition: WeatherCondition::PartlyCloudy,
            popups: PopupHost::new(),
            switcher: WindowSwitcher::new(),
            switcher_monitor: None,
            switcher_shown_at: Instant::now(),
            switcher_pid_cache: PidExeCache::default(),
            window_mru: Vec::new(),
            genie: GenieAnimator::new(genie_enabled),
            bounces: BounceTracker::default(),
            start_menu_indexed: false,
            app_index_rx: None,
            file_index_started: false,
            file_index_in_flight: false,
            last_file_index_at: Instant::now(),
            file_index_rx: None,
            fallback_search_rx: None,
            wifi_scan_rx: None,
            bt_scan_rx: None,
            hotspot_state_rx: None,
            power_plan_rx: None,
            recent_clipboard_items: Vec::new(),
            fallback_last_query: String::new(),
            fallback_last_spawn: Instant::now() - Duration::from_secs(1),
            start_time: Instant::now(),
            last_frame: Instant::now(),
            last_periodic: Instant::now() - Duration::from_secs(2),
            last_snap_poll: Instant::now() - Duration::from_secs(1),
            needs_rebuild_windows: true,
            pending_snapshot: false,
            last_scroll_active: false,
            last_slide_active: false,
            last_widgets_dirty: false,
            popup_dirty: true,
            last_dock_photo_gif_key: 0,
            last_popup_photo_gif_key: 0,
        }
    }

    fn teardown_all(&mut self) {
        self.preview_hysteresis.reset();
        self.active_preview = None;
        self.preview_hover_target = None;
        self.switcher.cancel();
        self.switcher_window = None;
        self.genie_window = None;
        self.popups.close_at(Instant::now());
        self.popup_window = None;
        self.closing_popup = None;
        self.detached_media_open = false;
        self.detached_media = None;
        for ms in self.surfaces.values_mut() {
            ms.capture.suspend();
            ms.glass.release_transient_textures();
            ms.ui.clear_textures();
        }
        self.surfaces.clear();
        self.menu_bars.clear();
        if let Some(gpu) = &self.gpu {
            gpu.trim();
        }
        self.gpu = None;
        self.shell_guard.restore_windows_taskbar();
    }

    fn ensure_gpu(&mut self) -> Option<Arc<GpuContext>> {
        if self.gpu.is_none() {
            match GpuContext::new() {
                Ok(ctx) => self.gpu = Some(Arc::new(ctx)),
                Err(e) => {
                    eprintln!("neux-dock GpuContext init failed: {e}");
                    return None;
                }
            }
        }
        self.gpu.clone()
    }

    /// The monitors that carry the Dock and the menu bar, with their current work areas.
    pub(super) fn target_monitors(&self) -> Vec<MonitorDescriptor> {
        shell::filter_monitors_for_mode(&shell::enumerate_monitors(), self.config.monitors, (0, 0))
    }

    fn apply_shell_policy(&mut self) {
        // Read before hiding the taskbar, so the saved originals are the visible layout's.
        let monitors = self.target_monitors();
        if self.config.enabled && self.config.hide_windows_taskbar {
            if !self.shell_guard.is_taskbar_hidden() {
                self.shell_guard.hide_windows_taskbar();
            }
            self.shell_guard.apply_work_area_reservation(
                &monitors,
                self.config.edge,
                self.config.bar_size,
                self.config.floating_margin,
                self.config.auto_hide,
            );
        } else if self.shell_guard.is_taskbar_hidden()
            || !self.shell_guard.saved_work_areas().is_empty()
        {
            self.shell_guard.restore_windows_taskbar();
        }
    }

    fn rebuild_monitor_windows(&mut self) {
        self.needs_rebuild_windows = false;
        self.surfaces.clear();
        self.popup_window = None;
        self.closing_popup = None;
        self.preview_hysteresis.reset();
        self.active_preview = None;
        self.preview_hover_target = None;
        self.switcher.cancel();
        self.switcher_window = None;
        self.genie_window = None;

        if self.config.menu_bar.enabled || !self.menu_bars.is_empty() {
            // The Dock's saved originals include the bar's space, which is about to change.
            self.shell_guard.restore_work_areas();
            self.menu_bars.clear();
        }

        if !self.config.active() {
            self.apply_shell_policy();
            if let Some(gpu) = &self.gpu {
                gpu.trim();
            }
            return;
        }

        // The menu bar shows the tray too, with or without the Dock.
        if self.config.has_bar() {
            crate::tray_host::ensure_started();
        }
        let Some(gpu) = self.ensure_gpu() else {
            return;
        };

        let target_monitors = self.target_monitors();
        if self.config.menu_bar.enabled {
            self.menu_bars.create(&gpu, &target_monitors, &self.config);
        }
        self.apply_shell_policy();
        if !self.config.enabled {
            return;
        }

        for mon in target_monitors {
            let strip = compute_strip_geometry(&mon, &self.config);
            let window = match NativeWindow::create(
                "Neux Dock",
                strip.x_px,
                strip.y_px,
                strip.width_px,
                strip.height_px,
                true,
                true,
            ) {
                Ok(w) => w,
                Err(e) => {
                    eprintln!("neux-dock NativeWindow::create failed for {}: {e}", mon.name);
                    continue;
                }
            };

            let hwnd = window.hwnd();

            let surface_host = match unsafe { gpu.create_dcomp_surface_for_hwnd(hwnd) } {
                Ok(h) => h,
                Err(e) => {
                    eprintln!("neux-dock create_dcomp_surface_for_hwnd failed: {e}");
                    continue;
                }
            };
            apply_capture_affinity(hwnd, self.config.hide_from_capture);
            let surface_cfg = match surface_host.configure(&gpu, strip.width_px, strip.height_px) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("neux-dock configure surface failed: {e}");
                    continue;
                }
            };
            diag_log(&format!(
                "SURFACE mon={} alpha_mode={:?} dcomp={}",
                mon.name,
                surface_cfg.alpha_mode,
                surface_host.uses_direct_composition()
            ));

            let capture = DesktopCapture::new(
                (mon.bounds.left, mon.bounds.top),
                (
                    mon.bounds.width().max(1) as u32,
                    mon.bounds.height().max(1) as u32,
                ),
            );
            let glass = GlassRenderer::new(&gpu, surface_cfg.format);
            let ui = UiRenderer::new(&gpu, surface_cfg.format);

            let drop_sink = DockDropSink::new(|_pt| (DropZone::AppsSection, 0));
            let drop_reg = DockDropRegistration::register(hwnd, Arc::clone(&drop_sink)).ok();

            window.show_no_activate();
            let empty_layout = DockLayoutResult {
                edge: self.config.edge,
                tray_rect: RectF::default(),
                corner_radius: 18.0,
                items: Vec::new(),
                dividers: Vec::new(),
                tooltip: None,
                insertion_marker: None,
            };
            self.surfaces.insert(
                hwnd,
                MonitorSurface {
                    monitor: mon,
                    strip,
                    window,
                    hwnd,
                    surface_host,
                    surface_cfg,
                    capture,
                    glass,
                    ui,
                    drop_sink,
                    _drop_reg: drop_reg,
                    cursor_local_logical: None,
                    prev_cursor_local: None,
                    cursor_velocity: [0.0, 0.0],
                    hide_progress: if self.config.auto_hide { 1.0 } else { 0.0 },
                    auto_hide_revealed: !self.config.auto_hide,
                    auto_hide_leave_since: None,
                    edge_dwell: None,
                    last_layout: empty_layout,
                    fullscreen_hidden: false,
                    was_fully_hidden: false,
                    needs_redraw: true,
                    over_light: None,
                },
            );
        }
    }

    fn reload_config_if_dirty(&mut self) {
        if !self.config_dirty_flag.swap(false, Ordering::SeqCst) && !self.needs_rebuild_windows {
            return;
        }
        let next = self
            .shared_config
            .read()
            .map(|g| g.clone())
            .unwrap_or_default();

        let topology_changed = next.enabled != self.config.enabled
            || next.menu_bar.enabled != self.config.menu_bar.enabled
            || next.edge != self.config.edge
            || next.monitors != self.config.monitors
            || (next.bar_size - self.config.bar_size).abs() > 0.5
            || (next.floating_margin - self.config.floating_margin).abs() > 0.5;

        let shell_changed = next.hide_windows_taskbar != self.config.hide_windows_taskbar
            || next.auto_hide != self.config.auto_hide;
        let capture_changed = next.hide_from_capture != self.config.hide_from_capture;

        self.app_tracker.set_pinned_apps(next.pinned_apps.clone());
        {
            let lp = &mut self.popups.state_mut().launchpad;
            lp.dock_pinned_paths = next.pinned_apps.clone();
            lp.folders = next.launchpad_folders.clone();
        }
        self.app_tracker.set_absorbed_app_id(if next.widgets.file_shelf {
            Some(self.default_file_manager.process_stem.clone())
        } else {
            None
        });
        self.genie.set_enabled(next.genie_minimize);
        if !next.alt_tab_switcher && self.switcher.is_visible() {
            self.switcher.cancel();
            self.switcher_window = None;
        }
        let font_pref = FontPreference::from_setting(&next.font_family);
        if let Some(tr) = self.text_rasterizer.as_mut() {
            if tr.set_font_preference(font_pref) {
                for ms in self.surfaces.values_mut() {
                    ms.ui.clear_textures();
                }
                if let Some(pw) = self.popup_window.as_mut() {
                    pw.ui.clear_textures();
                }
                if let Some(dm) = self.detached_media.as_mut() {
                    dm.ui.clear_textures();
                }
                if let Some(sw) = self.switcher_window.as_mut() {
                    sw.ui.clear_textures();
                }
            }
        }
        self.config = next;
        self.popup_dirty = true;
        self.menu_bars.redraw();
        for ms in self.surfaces.values_mut() {
            ms.needs_redraw = true;
        }

        if topology_changed || self.needs_rebuild_windows {
            self.rebuild_monitor_windows();
        } else {
            if shell_changed {
                self.apply_shell_policy();
                for ms in self.surfaces.values_mut() {
                    if !self.config.auto_hide {
                        ms.auto_hide_revealed = true;
                        ms.auto_hide_leave_since = None;
                    }
                }
            }
            if capture_changed {
                let hide = self.config.hide_from_capture;
                self.menu_bars.set_capture_affinity(hide);
                for ms in self.surfaces.values() {
                    apply_capture_affinity(ms.hwnd, hide);
                }
                if let Some(pw) = &self.popup_window {
                    apply_capture_affinity(pw.hwnd, hide);
                }
                if let Some(dm) = &self.detached_media {
                    apply_capture_affinity(dm.hwnd, hide);
                }
                if let Some(sw) = &self.switcher_window {
                    apply_capture_affinity(sw.hwnd, hide);
                }
                if let Some(gw) = &self.genie_window {
                    apply_capture_affinity(gw._hwnd, hide);
                }
            }
        }
    }
}
