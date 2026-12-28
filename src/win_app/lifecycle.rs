use super::*;
use super::dragdrop::{set_dragging_out, OverlayDropTarget};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Threading::{
    CreateWaitableTimerExW, SetWaitableTimer, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, INFINITE,
    TIMER_ALL_ACCESS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    MsgWaitForMultipleObjectsEx, MWMO_INPUTAVAILABLE, QS_ALLINPUT, WM_PAINT,
};

fn crash_log_path(
    dir: &std::path::Path,
    timestamp: &chrono::DateTime<chrono::Local>,
) -> std::path::PathBuf {
    let base = format!("crash-{}", timestamp.format("%Y%m%d-%H%M%S"));
    let mut path = dir.join(format!("{base}.log"));
    let mut suffix = 1u32;
    while path.exists() {
        path = dir.join(format!("{base}-{suffix}.log"));
        suffix += 1;
    }
    path
}

/// Global panic hook: writes a crash report, restores the Windows shell, notifies the user,
/// then delegates to the previous hook so debug/test panics are never swallowed.
fn install_panic_hook() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, MB_ICONERROR, MB_OK, MB_TOPMOST,
    };

    static INSTALLED: std::sync::Once = std::sync::Once::new();
    static IN_HOOK: AtomicBool = AtomicBool::new(false);
    INSTALLED.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if IN_HOOK.swap(true, Ordering::SeqCst) {
                previous(info);
                return;
            }
            let message = if let Some(s) = info.payload().downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = info.payload().downcast_ref::<String>() {
                s.clone()
            } else {
                "non-string panic payload".to_string()
            };
            let location = info
                .location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                .unwrap_or_else(|| "unknown".to_string());
            let thread = std::thread::current()
                .name()
                .unwrap_or("<unnamed>")
                .to_string();
            let timestamp = chrono::Local::now();
            let dir = crate::services::log::logs_dir();
            let _ = std::fs::create_dir_all(&dir);
            let path = crash_log_path(&dir, &timestamp);
            let backtrace = if std::env::var("RUST_BACKTRACE")
                .map(|v| v != "0")
                .unwrap_or(false)
            {
                format!("{}", std::backtrace::Backtrace::force_capture())
            } else {
                "(backtrace disabled; set RUST_BACKTRACE=1 to capture)".to_string()
            };
            let report = format!(
                "Neux crash report\n=================\nTimestamp: {}\nVersion: {}\nOS: {}\nThread: {}\nPanic: {}\nLocation: {}\n\nBacktrace:\n{}\n",
                timestamp.format("%Y-%m-%d %H:%M:%S %:z"),
                env!("CARGO_PKG_VERSION"),
                crate::services::log::os_summary(),
                thread,
                message,
                location,
                backtrace
            );
            let _ = std::fs::write(&path, report);
            let crash_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("crash.log");
            crate::services::log::try_error(
                "panic",
                format!(
                    "Panic in thread {thread}: {message} at {location}; crash log: {crash_name}"
                ),
            );
            neux_dock::shell::emergency_restore_windows_shell();
            let text = format!(
                "Neux encountered an unexpected error and needs to close.\n\nA crash log was saved to:\n{}\n\nPlease report this issue with the crash log attached.",
                path.display()
            );
            let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            unsafe {
                let _ = MessageBoxW(
                    HWND::default(),
                    windows::core::PCWSTR(wide.as_ptr()),
                    w!("Neux crashed"),
                    MB_OK | MB_ICONERROR | MB_TOPMOST,
                );
            }
            // Restore once more in case a dock tick was already in flight when the dialog opened.
            neux_dock::shell::emergency_restore_windows_shell();
            previous(info);
            IN_HOOK.store(false, Ordering::SeqCst);
        }));
    });
}

pub fn run() -> Result<(), String> {
    crate::services::log::init();
    install_panic_hook();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = OleInitialize(None);

        // Single-instance guard (`Local\Neux.SingleInstance`).
        // If Neux is already running, wake its Settings window instead of silently exiting.
        let mutex_name = w!("Local\\Neux.SingleInstance");
        let _mutex = CreateMutexW(None, false, mutex_name);
        if GetLastError() == ERROR_ALREADY_EXISTS {
            crate::services::log::info(
                "app",
                "Another Neux instance is already running; waking its Settings window",
            );
            use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};
            if let Ok(existing) = FindWindowW(w!("NeuxOverlayWindow"), None) {
                let _ = PostMessageW(
                    existing,
                    crate::settings_window::WM_APP_OPEN_SETTINGS,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
            CoUninitialize();
            return Ok(());
        }

        let settings_path = crate::services::store::app_data_dir().join("settings.json");
        let settings_existed = settings_path.exists();
        if settings_existed
            && std::fs::read_to_string(&settings_path)
                .ok()
                .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
                .is_none()
        {
            crate::services::log::error(
                "store",
                "Failed to read/parse %APPDATA%\\Neux\\settings.json; falling back to defaults",
            );
        }
        let settings_store = Arc::new(SettingsStore::open_default());
        let settings = settings_store.get();
        crate::services::log::info(
            "store",
            format!(
                "Settings loaded from %APPDATA%\\Neux\\settings.json (existing={}, island_enabled={}, dock_enabled={}, update_channel={})",
                settings_existed,
                settings.general.island_enabled,
                settings.dock.enabled,
                settings.updates.channel
            ),
        );
        let bus = EventBus::new();
        let overlay_state = Arc::new(OverlayRuntimeState::new());
        let monitor_ctrl = Arc::new(MonitorController::new());
        let art_cache = Arc::new(ArtCache::default());
        let media_ctrl = Arc::new(MediaController::new(Arc::clone(&art_cache)));

        let service_registry = Arc::new(ServiceRegistry::new());
        let clipboard_svc = Arc::new(ClipboardService::new(
            settings.shelf.clipboard_max,
            settings.shelf.clipboard_keep,
        ));
        let notif_svc = Arc::new(NotificationService::new());
        service_registry.register(clipboard_svc.clone());
        service_registry.register(notif_svc.clone());
        let shelf_store = Arc::new(ShelfStore::open_default(
            Arc::clone(&art_cache),
            settings.shelf.clear_on_startup,
        ));

        let tokio_rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("neux-async")
            .enable_all()
            .build()
            .map_err(|e| format!("tokio runtime failed: {e}"))?;

        // Determine initial overlay geometry on target monitor.
        let monitors = enumerate_monitors();
        let target_mon = monitor_ctrl
            .select_monitor(&monitors, &settings, None, false)
            .ok_or("no monitors detected")?;
        let geom = crate::platform::monitors::compute_overlay_geometry(&target_mon, &settings);
        monitor_ctrl.set_last_geometry(geom.clone());

        let hinstance = GetModuleHandleW(None).unwrap_or_default();
        let class_name = w!("NeuxOverlayWindow");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: crate::render::branding::load_app_icon(32),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let ex_style = WS_EX_NOREDIRECTIONBITMAP
            | WS_EX_NOACTIVATE
            | WS_EX_TOOLWINDOW
            | WS_EX_TOPMOST;
        let hwnd = CreateWindowExW(
            ex_style,
            class_name,
            w!("Neux"),
            WS_POPUP,
            geom.x,
            geom.y,
            geom.width,
            geom.height,
            None,
            None,
            hinstance,
            None,
        )
        .map_err(|e| format!("CreateWindowExW failed: {e}"))?;

        overlay_state.set_hwnd(hwnd.0 as isize);
        bus.attach_hwnd(hwnd.0 as isize);

        let mut compositor = NativeCompositor::new(
            hwnd,
            geom.width.max(1) as u32,
            geom.height.max(1) as u32,
            geom.effective_scale as f32,
        )?;
        compositor.set_font_preference(
            crate::render::fonts::FontPreference::from_setting(
                &settings.appearance.font_family,
            ),
        );
        let _ = neux_dock::set_window_exclude_from_capture(
            hwnd.0 as isize,
            settings.general.hide_from_capture,
        );

        let taskbar_created_msg = register_taskbar_created_message();
        let _ = add_tray_icon(hwnd);

        let classic = !settings
            .appearance
            .notch_style
            .eq_ignore_ascii_case("floating");
        let init_pill = if settings.general.mascot_idle {
            PILL_MASCOT_IDLE
        } else if settings.general.minimal {
            PILL_MINIMAL
        } else {
            PILL_COMPACT_IDLE
        }
        .for_style(classic)
        .with_radius_scale(settings.appearance.corner_radius_scale);
        let top_off = if classic { 0.0 } else { FLOATING_TOP_OFFSET };

        let audio_pulse_gate = Arc::new(crate::platform::audio_pulse::AudioPulseGate::new());
        let context_gate = Arc::new(crate::platform::privacy::ContextGate::new(
            settings.general.context_aware,
        ));
        neux_dock::memory::spawn();
        let call_duck = crate::platform::call::CallDuck::spawn(
            crate::services::store::app_data_dir().join("data"),
        );
        call_duck.update(&settings.music);
        let mut app_state = AppState {
            hwnd,
            taskbar_created_msg,
            compositor,
            springs: NotchSprings::new(init_pill, top_off),
            settings_store: Arc::clone(&settings_store),
            settings: settings.clone(),
            bus: bus.clone(),
            overlay_state: Arc::clone(&overlay_state),
            monitor_ctrl: Arc::clone(&monitor_ctrl),
            media_ctrl: Arc::clone(&media_ctrl),
            service_registry: Arc::clone(&service_registry),
            tokio_rt,
            media: MediaState::default(),
            media_snapshot_at: Instant::now(),
            seek_drag_ms: None,
            battery: query_battery_status(),
            active_hud: None,
            active_popup: None,
            lyrics: None,
            lyrics_track_key: String::new(),
            lyrics_request_seq: 0,
            active_page_idx: 0,
            mode: if settings.general.minimal { 2 } else { 1 },
            pointer_inside: false,
            tracking_leave: false,
            hover_logical: None,
            expanded_hits: ExpandedHitTargets::default(),
            anim_timer_active: false,
            island_hidden: false,
            start_time: Instant::now(),
            last_frame: Instant::now(),
            last_render_end: Instant::now(),
            clock_text: String::new(),
            date_text: String::new(),
            header_date: String::new(),
            win_transparency: windows_transparency_enabled(),
            shelf_items: shelf_store.list(),
            clip_items: clipboard_svc.list(),
            shelf: Arc::clone(&shelf_store),
            clipboard: Arc::clone(&clipboard_svc),
            shelf_tab: 0,
            drop_active: false,
            drop_restore: None,
            dragging_out: false,
            shelf_press: None,
            gesture: None,
            pages: PagesRuntime::new(&settings),
            pending_focus: None,
            notif_svc: Arc::clone(&notif_svc),
            mascot_reaction: None,
            notifications: Vec::new(),
            notifs_initialized: false,
            agenda: Arc::new(AgendaStore::new()),
            weather: Arc::new(WeatherStore::new()),
            prayer_rt: PrayerRuntime::new(&settings.prayer, Local::now().naive_local()),
            day_tint_col: crate::render::tokens::Rgba::new(0.0, 0.0, 0.0, 0.0),
            ask: None,
            ocr_toast: None,
            activities: Default::default(),
            clip_pill: None,
            shot_pill: None,
            shot_gate: Default::default(),
            clip_seq: 0,
            pending_url: None,
            ocr_running: false,
            motion: Motion::new(),
            page_out: None,
            // ---- D3 ----
            ctl_motion: std::cell::RefCell::new(Motion::new()),
            press_logical: None,
            lyric_key: String::new(),
            marquee_key: (String::new(), 0.0),
            list_scroll: 0,
            indicator_hot: false,
            dock_open: false,
            layout_key: u8::MAX,
            music_muted: false,
            notes_store: crate::services::notes::NotesStore::load(),
            notes_selected: 0,
            notes_input: crate::render::text_input::TextBuffer::default(),
            notes_focused: false,
            sys_pulse_sampler: crate::services::sys_pulse::SysPulseSampler::new(),
            sys_pulse: crate::services::sys_pulse::SystemPulse::default(),
            audio_level: 0.0,
            audio_pulse_gate: Arc::clone(&audio_pulse_gate),
            happy_until: None,
            water_goal_met: None,
            context_gate: Arc::clone(&context_gate),
            call_duck,
            call_held: 0,
            call_since: None,
            call_warned: None,
            call_hits: Default::default(),
            call_drag: None,
            privacy_mic: None,
            privacy_cam: None,
            fg_category: Default::default(),
            code_since: None,
            last_nudge: None,
            focus_summary: Default::default(),
            audio_picker_open: false,
            audio_devices: Vec::new(),
            caffeine: crate::platform::caffeine::CaffeineController::new(),
            webcam_mirror: None,
            mirror_bmp: None,
            mirror_frame_size: None,
            mirror_frame_seq: 0,
            qr_share: None,
            eyedropper_active: false,
            eyedropper_arm_released: false,
            dock: None,
            dock_art_cache: None,
            clock_ticks: 0,
            last_win_light_theme: None,
            glass_over_light: None,
            dock_dnd_active: !settings.general.notch_alerts,
            applied_scenario: settings.general.scenario_profile.clone(),
            auto_gaming_prev_profile: None,
            pre_gaming_notch_alerts: None,
            pre_gaming_dock_auto_hide: None,
            registered_spotlight_hotkey: "ctrl_space".to_string(),
        };
        if !settings.dock.enabled || !settings.dock.hide_windows_taskbar {
            neux_dock::shell::recover_interrupted_shell_if_needed();
        }
        app_state.sync_windows_theme();
        if app_state.applied_scenario != "normal" {
            let initial_prof = app_state.applied_scenario.clone();
            app_state.apply_scenario_profile(&initial_prof, false);
        }
        app_state.sync_spotlight_hotkey();
        app_state.sync_dock_runtime();
        app_state.agenda.refresh_if_due(
            &app_state.tokio_rt,
            &app_state.bus,
            &app_state.settings.todo.calendar_ics_url,
        );
        app_state.refresh_clock();
        app_state.render_frame();
        let rt_handle = app_state.tokio_rt.handle().clone();

        APP.with(|cell| {
            *cell.borrow_mut() = Some(app_state);
        });

        // Inbound drag-and-drop (files / text) onto the overlay.
        let drop_target: IDropTarget = OverlayDropTarget {
            accepting: Cell::new(false),
        }
        .into();
        let _ = RegisterDragDrop(hwnd, &drop_target);

        // Register global emergency shell restore hotkey (Ctrl+Alt+Shift+R).
        let _ = neux_dock::shell::register_emergency_hotkey(hwnd.0 as isize);

        // Show without stealing focus (when Island is enabled) and start 1-second clock timer.
        APP.with(|cell| {
            if let Some(app) = cell.borrow_mut().as_mut() {
                app.sync_island_visibility();
            }
        });
        let _ = SetTimer(hwnd, TIMER_CLOCK, CLOCK_TICK_MS, None);

        // Spawn background platform services.
        media_ctrl.spawn_watcher(bus.clone());
        spawn_fullscreen_watcher(
            bus.clone(),
            Arc::clone(&overlay_state),
            Arc::clone(&settings_store),
        );
        spawn_input_hook(
            bus.clone(),
            Arc::clone(&overlay_state),
            Arc::clone(&settings_store),
        );
        spawn_system_hud_watchers(bus.clone(), Arc::clone(&settings_store));
        crate::platform::audio_pulse::spawn(bus.clone(), audio_pulse_gate);
        crate::platform::privacy::spawn_privacy_watcher(
            bus.clone(),
            Arc::clone(&context_gate),
        );
        crate::platform::foreground::spawn_foreground_watcher(bus.clone(), context_gate);
        if settings.general.download_activities {
            crate::platform::downloads::spawn(bus.clone());
        }
        if settings.general.local_api {
            crate::services::log::info(
                "local_api",
                "Local API enabled; starting named-pipe server",
            );
            crate::platform::local_api::spawn(bus.clone());
        }
        service_registry.sync_with_settings(&bus, &settings);

        {
            let update_bus = bus.clone();
            let update_store = Arc::clone(&settings_store);
            rt_handle.spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(4)).await;
                loop {
                    let s = update_store.get();
                    if s.updates.auto_check {
                        let channel = crate::services::updater::UpdateChannel::from_setting(
                            &s.updates.channel,
                        );
                        if let Ok(crate::services::updater::UpdateStatus::Available(info)) =
                            crate::services::updater::check_latest_release_for_channel_async(
                                channel,
                            )
                            .await
                        {
                            let skipped = !s.updates.skipped_version.trim().is_empty()
                                && s.updates
                                    .skipped_version
                                    .trim()
                                    .eq_ignore_ascii_case(info.version.trim());
                            if !skipped {
                                let badge = if info.prerelease { " (Beta)" } else { "" };
                                let can_auto_install = s.updates.auto_install
                                    && std::env::current_exe()
                                        .map(|p| {
                                            !crate::services::updater::is_dev_build_path(&p)
                                        })
                                        .unwrap_or(false);
                                if can_auto_install {
                                    update_bus.emit(AppEvent::Popup(PopupEventPayload {
                                        kind: "update".to_string(),
                                        title: format!(
                                            "Updating to Neux v{}{badge}",
                                            info.version
                                        ),
                                        subtitle: "Downloading update automatically..."
                                            .to_string(),
                                        level: None,
                                        state: info.tag_name.clone(),
                                    }));
                                    match crate::services::updater::download_and_apply_update_async(
                                        &info,
                                    )
                                    .await
                                    {
                                        Ok(()) => {
                                            update_bus.emit(AppEvent::TrayAction(
                                                TrayCommand::Exit,
                                            ));
                                            return;
                                        }
                                        Err(e) => {
                                            crate::services::log::error(
                                                "updater",
                                                format!(
                                                    "Auto-install v{} failed: {e}",
                                                    info.version
                                                ),
                                            );
                                        }
                                    }
                                }
                                crate::services::log::info(
                                    "updater",
                                    format!("Update available: v{}", info.version),
                                );
                                update_bus.emit(AppEvent::UpdateAvailable(info));
                            }
                        }
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(4 * 3600)).await;
                }
            });
        }

        // First-run onboarding: non-blocking welcome window when the user has not completed or
        // skipped it yet. Reopenable later from Settings → About → Show welcome tour.
        if !settings.general.onboarding_done {
            if let Err(e) = crate::onboarding::open(
                Arc::clone(&settings_store),
                bus.clone(),
                Some(Arc::clone(&notif_svc)),
            ) {
                crate::services::log::error(
                    "onboarding",
                    format!("Failed to open onboarding window: {e}"),
                );
            }
        }

        // Debug-only smoke hook: open the Settings window at startup.
        #[cfg(debug_assertions)]
        if std::env::var_os("NEUX_OPEN_SETTINGS").is_some()
            || std::env::var_os("XARR_OPEN_SETTINGS").is_some()
        {
            if let Err(e) =
                crate::settings_window::open(Arc::clone(&settings_store), bus.clone())
            {
                crate::services::log::error(
                    "settings",
                    format!("NEUX_OPEN_SETTINGS failed: {e}"),
                );
            }
        }

        // Hybrid 0%-CPU-idle / native-refresh-rate DWM VSync message loop:
        // - Idle: blocks on GetMessageW (0% CPU)
        // - Animating: drains PeekMessageW without input starvation, renders 1 VSync-paced frame when
        //   it is due, and waits for the next one without holding up the other windows of this thread
        let mut msg = MSG::default();
        let frame_timer = FrameTimer::new();
        let mut last_frame = Instant::now();
        loop {
            let animating = APP.with(|cell| {
                let Ok(mut borrow) = cell.try_borrow_mut() else {
                    return false;
                };
                let Some(app) = borrow.as_mut().filter(|app| app.anim_timer_active) else {
                    return false;
                };
                // A frame follows the drain below, so TIMER_ANIM must not draw one as well.
                app.last_render_end = Instant::now();
                true
            });
            if animating {
                let mut quit = false;
                while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        quit = true;
                        break;
                    }
                    dispatch(&msg);
                    // A window that repaints itself nonstop must not keep the Notch from its frame.
                    if msg.message == WM_PAINT {
                        break;
                    }
                }
                if quit {
                    break;
                }
                // Asked again after every message: one may start something that moves faster.
                let interval = APP.with(|cell| {
                    let borrow = cell.try_borrow().ok()?;
                    borrow.as_ref().map(|app| app.frame_interval())
                });
                let t0 = Instant::now();
                let next_frame = last_frame + interval.unwrap_or_default();
                if t0 < next_frame {
                    frame_timer.wait(next_frame - t0);
                    continue;
                }
                last_frame = t0;
                APP.with(|cell| {
                    let Ok(mut borrow) = cell.try_borrow_mut() else {
                        return;
                    };
                    if let Some(app) = borrow.as_mut().filter(|app| app.anim_timer_active) {
                        app.tick_eyedropper();
                        app.render_frame();
                    }
                });
            } else {
                if !GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
                    break;
                }
                dispatch(&msg);
            }
        }

        service_registry.stop_all();
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::UnregisterHotKey(
            hwnd,
            HOTKEY_CUSTOM_SPOTLIGHT,
        );
        neux_dock::shell::unregister_emergency_hotkey(hwnd.0 as isize);
        let _ = RevokeDragDrop(hwnd);
        drop(drop_target);
        remove_tray_icon(hwnd);
        APP.with(|cell| {
            if let Some(app) = cell.borrow_mut().take() {
                app.call_duck.shutdown();
                app.tokio_rt.shutdown_background();
            }
        });
        crate::services::log::info("app", "Neux shutting down");
        neux_dock::shell::emergency_restore_windows_shell();
        OleUninitialize();
        CoUninitialize();
        Ok(())
    }
}

pub(super) unsafe fn dispatch(msg: &MSG) {
    let _ = TranslateMessage(msg);
    DispatchMessageW(msg);
    // Windows hands out WM_TIMER only when no WM_PAINT is pending, so an animated window would stop every timer.
    if msg.message == WM_PAINT {
        let mut timer = MSG::default();
        if PeekMessageW(&mut timer, HWND::default(), WM_TIMER, WM_TIMER, PM_REMOVE).as_bool() {
            if timer.message == WM_QUIT {
                // WM_QUIT passes every filter; put it back for the main loop.
                PostQuitMessage(timer.wParam.0 as i32);
            } else {
                DispatchMessageW(&timer);
            }
        }
    }
}

/// Waits for the next frame with sub-millisecond precision, or until a message arrives.
pub(super) struct FrameTimer(Option<HANDLE>);

impl FrameTimer {
    pub(super) fn new() -> Self {
        Self(
            unsafe {
                CreateWaitableTimerExW(
                    None,
                    windows::core::PCWSTR::null(),
                    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_ALL_ACCESS.0,
                )
            }
            .ok(),
        )
    }

    pub(super) fn wait(&self, time: std::time::Duration) {
        // Negative = relative, in units of 100 ns.
        let due = -(time.as_nanos() as i64 / 100).max(1);
        unsafe {
            let timer = self
                .0
                .filter(|&t| SetWaitableTimer(t, &due, 0, None, None, false).is_ok());
            let (handles, ms) = match &timer {
                Some(t) => (Some(std::slice::from_ref(t)), INFINITE),
                None => (None, time.as_millis() as u32 + 1),
            };
            let _ = MsgWaitForMultipleObjectsEx(handles, ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }
}

impl Drop for FrameTimer {
    fn drop(&mut self) {
        if let Some(t) = self.0.take() {
            let _ = unsafe { CloseHandle(t) };
        }
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_QUERYENDSESSION {
        return LRESULT(1);
    }
    let mut handled = false;
    let mut release_capture = false;
    let mut deferred: Option<Deferred> = None;

    APP.with(|cell| {
        // Win32 calls like SetWindowRgn/SetCapture/ShowWindow send messages synchronously
        // back into wnd_proc while APP is borrowed; let DefWindowProcW handle those.
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return;
        };
        let Some(app) = borrow.as_mut() else {
            return;
        };

        if app.taskbar_created_msg != 0 && msg == app.taskbar_created_msg {
            let _ = add_tray_icon(hwnd);
            handled = true;
            return;
        }

        match msg {
            WM_APP_WAKE => {
                app.process_events();
                handled = true;
            }
            WM_APP_DOCK_DND => {
                let dnd = wparam.0 != 0;
                app.dock_dnd_active = dnd;
                let desired_alerts = !dnd;
                if app.settings.general.notch_alerts != desired_alerts {
                    let _ = app.settings_store.update_patch(serde_json::json!({
                        "general": { "notchAlerts": desired_alerts }
                    }));
                    app.settings = app.settings_store.get();
                }
                app.render_frame();
                handled = true;
            }
            WM_APP_DOCK_SCENARIO => {
                let prof = match wparam.0 {
                    1 => "work",
                    2 => "gaming",
                    _ => "normal",
                };
                app.auto_gaming_prev_profile = None;
                app.apply_scenario_profile(prof, true);
                app.render_frame();
                handled = true;
            }
            windows::Win32::UI::WindowsAndMessaging::WM_COPYDATA => {
                use windows::Win32::System::DataExchange::COPYDATASTRUCT;
                let cds = lparam.0 as *const COPYDATASTRUCT;
                if !cds.is_null() && !(*cds).lpData.is_null() {
                    let bytes = std::slice::from_raw_parts(
                        (*cds).lpData as *const u8,
                        (*cds).cbData as usize,
                    );
                    match (*cds).dwData {
                        crate::services::activities::COPYDATA_TAG => {
                            if let Ok(m) = serde_json::from_slice(bytes) {
                                app.activities.apply(m, Instant::now());
                                app.render_frame();
                            }
                        }
                        crate::services::activities::COPYDATA_CMD_TAG => {
                            match crate::services::activities::parse_command_payload(bytes) {
                                Ok(cmd) => {
                                    app.bus.emit(AppEvent::from_command(cmd));
                                }
                                Err(e) => {
                                    crate::services::log::warn(
                                        "cli",
                                        format!("WM_COPYDATA command rejected: {e}"),
                                    );
                                }
                            }
                        }
                        _ => {}
                    }
                }
                handled = true;
            }
            crate::settings_window::WM_APP_OPEN_SETTINGS => {
                deferred = Some(Deferred::Settings(
                    Arc::clone(&app.settings_store),
                    app.bus.clone(),
                ));
                handled = true;
            }
            WM_APP_TRAY => {
                let tray_evt = (lparam.0 & 0xFFFF) as u32;
                if tray_evt == WM_RBUTTONUP {
                    let monitors = enumerate_monitors();
                    let auto = autostart::is_enabled();
                    if let Some(cmd) =
                        show_tray_context_menu(hwnd, &app.settings, &monitors, auto)
                    {
                        app.handle_tray_command(cmd);
                        app.render_frame();
                    }
                } else if tray_evt == WM_LBUTTONUP {
                    app.handle_tray_command(TrayCommand::ToggleExpand);
                    app.render_frame();
                }
                handled = true;
            }
            WM_TIMER => {
                match wparam.0 {
                    TIMER_ANIM => {
                        if app.last_render_end.elapsed() >= std::time::Duration::from_millis(24) {
                            app.tick_eyedropper();
                            app.render_frame();
                        }
                    }
                    TIMER_CLOCK => {
                        app.clock_ticks = app.clock_ticks.wrapping_add(1);
                        let theme_changed = if app.clock_ticks % 3 == 0 {
                            app.sync_windows_theme()
                        } else {
                            false
                        };
                        let ink_changed = app.sample_glass_backdrop();
                        let clock_changed = app.refresh_clock();
                        let had_timer = app
                            .activities
                            .primary(app.settings.general.live_activities)
                            .is_some();
                        let timer_fired = !app.activities.tick_timers(Instant::now()).is_empty();
                        if timer_fired {
                            app.chime();
                        }
                        let pruned = app.activities.prune(Instant::now());
                        if pruned {
                            app.sync_target_springs();
                        }
                        let peek_before = app.pages.peeks.len();
                        let quick_before = (
                            app.ocr_toast.is_some(),
                            app.clip_pill.is_some(),
                            app.shot_pill.is_some(),
                        );
                        let call_changed = app.tick_call();
                        if app.overlay_state.is_expanded() {
                            neux_dock::memory::in_use();
                        }
                        app.tick_pages();
                        app.tick_c2();
                        app.tick_quick();
                        app.tick_sys_pulse();
                        if app.dock.is_some() {
                            if app.settings.dock.widgets.sys_stats {
                                app.push_dock_sys_stats();
                            }
                            if clock_changed {
                                app.push_dock_prayer();
                            }
                            if app.media.has_session && app.media.playing {
                                app.push_dock_media();
                            }
                        }
                        let prev_trans = app.win_transparency;
                        if app.clock_ticks % 5 == 0 {
                            app.win_transparency = windows_transparency_enabled();
                        }
                        if app.settings.display.monitor_mode == "follow_cursor" {
                            app.reposition_and_resize();
                        }
                        let quick_after = (
                            app.ocr_toast.is_some(),
                            app.clip_pill.is_some(),
                            app.shot_pill.is_some(),
                        );
                        let needs_redraw = clock_changed
                            || theme_changed
                            || ink_changed
                            || had_timer
                            || timer_fired
                            || pruned
                            || app.pages.peeks.len() != peek_before
                            || quick_after != quick_before
                            || app.win_transparency != prev_trans
                            || app.pages.focus.timer.running
                            || app.media.playing
                            || app.overlay_state.is_expanded()
                            || call_changed
                            || app.call_since.is_some()
                            || app.settings.general.compact_sys_pulse;
                        if !app.anim_timer_active && needs_redraw {
                            app.render_frame();
                        }
                    }
                    TIMER_HOVER_OPEN => {
                        let _ = KillTimer(hwnd, TIMER_HOVER_OPEN);
                        if app.pointer_inside
                            && app.gesture.is_none()
                            && !app.settings.appearance.open_click
                            && app.hover_open_allowed()
                        {
                            app.set_expanded(true);
                            app.render_frame();
                        }
                    }
                    TIMER_HOVER_CLOSE => {
                        let _ = KillTimer(hwnd, TIMER_HOVER_CLOSE);
                        if !app.pointer_inside
                            && app.overlay_state.is_expanded()
                            && !app.overlay_state.is_input_focused()
                        {
                            app.set_expanded(false);
                            app.render_frame();
                        }
                    }
                    TIMER_HUD_DISMISS => {
                        let _ = KillTimer(hwnd, TIMER_HUD_DISMISS);
                        app.active_hud = None;
                        app.sync_island_visibility();
                        app.sync_target_springs();
                        app.render_frame();
                    }
                    TIMER_POPUP_DISMISS => {
                        let _ = KillTimer(hwnd, TIMER_POPUP_DISMISS);
                        app.active_popup = None;
                        app.sync_target_springs();
                        app.render_frame();
                    }
                    TIMER_GESTURE_HOLD => {
                        let _ = KillTimer(hwnd, TIMER_GESTURE_HOLD);
                        let fire = app.gesture.as_mut().is_some_and(|g| {
                            let ok = !g.hold_fired
                                && g.moved_max <= crate::render::gestures::HOLD_SLOP_PX;
                            g.hold_fired |= ok;
                            ok
                        });
                        if fire {
                            app.open_ask(None);
                        }
                    }
                    TIMER_DOCK_HOLD => {
                        let _ = KillTimer(hwnd, TIMER_DOCK_HOLD);
                        if app.indicator_hot
                            && app.overlay_state.is_expanded()
                            && app.ask.is_none()
                            && app.settings.appearance.page_icons
                        {
                            app.dock_open = true;
                            app.ensure_anim_timer();
                            app.render_frame();
                        }
                    }
                    _ => {}
                }
                handled = true;
            }
            WM_MOUSEMOVE => {
                neux_dock::memory::in_use();
                let px = (lparam.0 & 0xFFFF) as i16 as f32;
                let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                let lx = px / app.compositor.effective_scale;
                let ly = py / app.compositor.effective_scale;
                app.hover_logical = Some((lx, ly));
                app.update_indicator_hover();

                if app.seek_drag_ms.is_some() {
                    app.seek_drag_ms = Some(app.seek_ms_at(lx));
                    if !app.anim_timer_active {
                        app.render_frame();
                    }
                    handled = true;
                    return;
                }

                if app.call_drag.is_some() {
                    app.call_drag = Some(crate::render::call::balance_at(lx, app.call_hits.1));
                    if !app.anim_timer_active {
                        app.render_frame();
                    }
                    handled = true;
                    return;
                }

                if let Some(g) = app.gesture.as_mut() {
                    let (dx, dy) = (lx - g.x0, ly - g.y0);
                    g.dx = dx;
                    g.moved_max = g.moved_max.max((dx * dx + dy * dy).sqrt());
                    app.ensure_anim_timer();
                    if !app.anim_timer_active {
                        app.render_frame();
                    }
                    handled = true;
                    return;
                }

                if let Some((id, x0, y0)) = app.shelf_press.clone() {
                    if exceeds_drag_threshold(lx - x0, ly - y0, DRAG_THRESHOLD) {
                        app.shelf_press = None;
                        deferred = Some(Deferred::Drag(Arc::clone(&app.shelf), id));
                        release_capture = true;
                    }
                    handled = true;
                    return;
                }

                if !app.tracking_leave {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    app.tracking_leave = true;
                }

                let inside = app.current_pill_rect().contains_logical(lx, ly);
                if inside && !app.pointer_inside {
                    app.pointer_inside = true;
                    app.ensure_anim_timer(); // hover bump / happy eyes
                    let _ = KillTimer(hwnd, TIMER_HOVER_CLOSE);
                    if !app.overlay_state.is_expanded()
                        && !app.settings.appearance.open_click
                        && app.hover_open_allowed()
                    {
                        let delay = if app.settings.general.gestures {
                            HOVER_OPEN_DELAY_GESTURE_MS
                        } else {
                            HOVER_OPEN_DELAY_MS
                        };
                        let _ = SetTimer(hwnd, TIMER_HOVER_OPEN, delay, None);
                    }
                }

                if (app.overlay_state.is_expanded() || app.mode == 4 || app.call_since.is_some())
                    && !app.anim_timer_active {
                    app.render_frame();
                }
                handled = true;
            }
            WM_MOUSELEAVE => {
                app.tracking_leave = false;
                app.pointer_inside = false;
                app.hover_logical = None;
                app.reset_indicator_dock();
                app.ensure_anim_timer(); // bump / indicator hover settle back
                let _ = KillTimer(hwnd, TIMER_HOVER_OPEN);
                if app.overlay_state.is_expanded() {
                    let _ = SetTimer(hwnd, TIMER_HOVER_CLOSE, HOVER_CLOSE_DELAY_MS, None);
                }
                handled = true;
            }
            WM_LBUTTONDOWN => {
                let px = (lparam.0 & 0xFFFF) as i16 as f32;
                let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                let lx = px / app.compositor.effective_scale;
                let ly = py / app.compositor.effective_scale;
                // ---- D3 ---- round-control press scale until the button is released.
                app.press_logical = Some((lx, ly));
                app.ensure_anim_timer();
                if app.gestures_active() && app.current_pill_rect().contains_logical(lx, ly) {
                    app.gesture = Some(GesturePress {
                        x0: lx,
                        y0: ly,
                        t0: Instant::now(),
                        moved_max: 0.0,
                        hold_fired: false,
                        dx: 0.0,
                    });
                    let _ = KillTimer(hwnd, TIMER_HOVER_OPEN);
                    let _ = SetTimer(
                        hwnd,
                        TIMER_GESTURE_HOLD,
                        crate::render::gestures::HOLD_MS,
                        None,
                    );
                    let _ = SetCapture(hwnd);
                } else if app.begin_call_drag(lx, ly) || app.begin_seek(lx, ly) {
                    let _ = SetCapture(hwnd);
                } else if app.begin_shelf_press(lx, ly) {
                    let _ = SetCapture(hwnd);
                } else {
                    app.handle_left_click(lx, ly);
                    if let Some(url) = app.pending_url.take() {
                        deferred = Some(Deferred::OpenUrl(url));
                    }
                }
                handled = true;
            }
            WM_LBUTTONUP => {
                let px = (lparam.0 & 0xFFFF) as i16 as f32;
                let lx = px / app.compositor.effective_scale;
                let ly = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / app.compositor.effective_scale;
                app.press_logical = None; // ---- D3 ----
                app.ensure_anim_timer();
                if app.gesture.is_some() {
                    let _ = KillTimer(hwnd, TIMER_GESTURE_HOLD);
                    app.finish_gesture(lx, ly);
                    release_capture = true;
                } else if let Some((id, _, _)) = app.shelf_press.take() {
                    // Click without drag: open. ShellExecute may pump messages, so defer.
                    deferred = Some(Deferred::Open(Arc::clone(&app.shelf), id));
                    release_capture = true;
                } else if app.finish_call_drag(lx) || app.finish_seek(lx) {
                    // ReleaseCapture sends WM_CAPTURECHANGED synchronously (re-entrant
                    // borrow of APP), so it is called after the borrow ends.
                    release_capture = true;
                }
                handled = true;
            }
            WM_RBUTTONUP => {
                let px = (lparam.0 & 0xFFFF) as i16 as f32;
                let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                let lx = px / app.compositor.effective_scale;
                let ly = py / app.compositor.effective_scale;
                if app.call_hits.0.contains(lx, ly) {
                    app.call_duck.flip_mute();
                    app.call_warned = None;
                    app.render_frame();
                } else if app.settings.appearance.open_click
                    && app.can_toggle_compact_lyrics()
                    && app.current_pill_rect().contains_logical(lx, ly)
                {
                    app.toggle_compact_lyrics();
                }
                handled = true;
            }
            WM_CAPTURECHANGED => {
                // Capture lost mid-drag (alt-tab, etc.): cancel without seeking.
                app.shelf_press = None;
                if app.gesture.take().is_some() {
                    let _ = KillTimer(hwnd, TIMER_GESTURE_HOLD);
                    app.motion.spring("gesture_nx", 0.0, MotionPreset::Bump);
                    app.ensure_anim_timer();
                }
                if app.call_drag.take().is_some() | app.seek_drag_ms.take().is_some() {
                    app.render_frame();
                }
                handled = true;
            }
            WM_CHAR if app.overlay_state.is_input_focused() => {
                if let Some(a) = app.ask.as_mut() {
                    let fx = a.on_char(wparam.0 as u16);
                    app.apply_ask_effect(fx);
                } else if app.notes_focused {
                    if app.notes_input.push_utf16(wparam.0 as u16) {
                        app.render_frame();
                    }
                } else if app.pages.input.push_utf16(wparam.0 as u16) {
                    app.render_frame();
                }
                handled = true;
            }
            WM_KEYDOWN if app.overlay_state.is_input_focused() => {
                if let Some(a) = app.ask.as_mut() {
                    let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
                    let fx = a.on_key(wparam.0 as u32, ctrl);
                    app.apply_ask_effect(fx);
                } else {
                    app.handle_input_key(wparam.0 as u32);
                }
                handled = true;
            }
            WM_MOUSEWHEEL if app.ask.is_some() => {
                let notches = ((wparam.0 >> 16) as u16 as i16 as i32) / 120;
                if let Some(a) = app.ask.as_mut() {
                    let fx = a.on_wheel(notches);
                    app.apply_ask_effect(fx);
                }
                handled = true;
            }
            WM_MOUSEWHEEL if app.overlay_state.is_expanded() => {
                // ponytail: one page per wheel message; add delta accumulation if trackpads over-scroll.
                let delta = (wparam.0 >> 16) as u16 as i16;
                if delta != 0 {
                    // Over a list that overflows: scroll it (never jump pages from inside a list).
                    let over_list = app.expanded_hits.scroll_area.filter(|(r, max)| {
                        *max > 0 && app.hover_logical.is_some_and(|(x, y)| r.contains(x, y))
                    });
                    if let Some((_, max)) = over_list {
                        app.list_scroll = crate::render::pages::common::scroll_step(app.list_scroll, max, delta < 0);
                    } else {
                        app.end_input(true);
                        app.step_page(if delta < 0 { 1 } else { -1 });
                    }
                    app.render_frame();
                }
                handled = true;
            }
            // Middle click = play/pause also while expanded (hover-open must not swallow it).
            WM_MBUTTONUP if app.settings.general.gestures && app.ask.is_none() => {
                let px = (lparam.0 & 0xFFFF) as i16 as f32;
                let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                let s = app.compositor.effective_scale;
                if app.current_pill_rect().contains_logical(px / s, py / s) {
                    let _ = app.media_ctrl.toggle_play();
                }
                handled = true;
            }
            WM_MOUSEHWHEEL if app.settings.general.gestures && app.ask.is_none() => {
                let delta = (wparam.0 >> 16) as u16 as i16;
                if delta != 0 {
                    if app.overlay_state.is_expanded() {
                        app.end_input(true);
                        app.step_page(if delta > 0 { 1 } else { -1 });
                        app.render_frame();
                    } else if app.media.has_session {
                        let cur = app.live_position_ms();
                        let target = if delta > 0 {
                            cur.saturating_add(5000)
                        } else {
                            cur.saturating_sub(5000)
                        };
                        let target = if app.media.duration_ms > 0 {
                            target.min(app.media.duration_ms)
                        } else {
                            target
                        };
                        let _ = app.media_ctrl.seek(target);
                        app.media.position_ms = target;
                        app.media_snapshot_at = Instant::now();
                        app.render_frame();
                    }
                }
                handled = true;
            }
            WM_KILLFOCUS => {
                // Focus went elsewhere: drop input mode without stealing it back.
                app.end_input(false);
                handled = true;
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED => {
                app.reposition_and_resize();
                app.render_frame();
                handled = true;
            }
            WM_HOTKEY
                if wparam.0 as i32 == neux_dock::shell::EMERGENCY_RESTORE_HOTKEY_ID =>
            {
                app.bus.emit(AppEvent::DockEmergencyRestore);
                handled = true;
            }
            WM_HOTKEY if wparam.0 as i32 == HOTKEY_CUSTOM_SPOTLIGHT => {
                if !app.overlay_state.is_input_focused() {
                    if let Some(dock) = &app.dock {
                        dock.toggle_spotlight();
                    }
                }
                handled = true;
            }
            WM_ENDSESSION => {
                if wparam.0 != 0 {
                    app.call_duck.shutdown();
                    app.shutdown_dock_and_restore_shell();
                    let _ = KillTimer(hwnd, TIMER_ANIM);
                    let _ = KillTimer(hwnd, TIMER_CLOCK);
                    remove_tray_icon(hwnd);
                    PostQuitMessage(0);
                }
                handled = true;
            }
            WM_DESTROY => {
                app.shutdown_dock_and_restore_shell();
                let _ = KillTimer(hwnd, TIMER_ANIM);
                let _ = KillTimer(hwnd, TIMER_CLOCK);
                PostQuitMessage(0);
                handled = true;
            }
            _ => {}
        }
    });

    if release_capture {
        let _ = ReleaseCapture();
    }
    // Input focus mode switches (style change / SetForegroundWindow / SetFocus) re-enter
    // wnd_proc, so they run only now that APP is no longer borrowed.
    if let Some(req) = with_app(|a| a.pending_focus.take()).flatten() {
        apply_focus_req(hwnd, req);
    }
    match deferred {
        Some(Deferred::Open(shelf, id)) => {
            let _ = shelf.open_item(&id);
        }
        Some(Deferred::Drag(shelf, id)) => {
            // DoDragDrop pumps messages: APP must be unborrowed.
            set_dragging_out(true);
            let _ = shelf.start_drag_blocking(vec![id]);
            set_dragging_out(false);
        }
        Some(Deferred::Settings(store, bus)) => {
            let _ = crate::settings_window::open(store, bus);
        }
        Some(Deferred::OpenUrl(url)) => {
            let target = windows::core::HSTRING::from(url);
            windows::Win32::UI::Shell::ShellExecuteW(
                None,
                windows::core::w!("open"),
                &target,
                None,
                None,
                windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
            );
        }
        None => {}
    }
    if msg == WM_DESTROY {
        // DestroyWindow called re-entrantly from within `with_app` skips the `with_app` block
        // above; always post WM_QUIT so the message loop exits cleanly instead of hanging.
        PostQuitMessage(0);
        return LRESULT(0);
    }
    if handled {
        LRESULT(0)
    } else {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}
