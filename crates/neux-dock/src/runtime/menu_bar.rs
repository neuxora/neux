//! macOS-style menu bar: one full-width strip along the top of each Dock monitor. It has its own
//! tick, so it works with the Dock switched off.

use super::popups::WHOLE;
use super::*;
use crate::popups::calendar::format_clock_time;
use crate::popups::ControlCenterPage;
use crate::DockLiveNotch;

const MENU_BAR_H: f32 = 32.0;
const SIDE_PAD: f32 = 16.0;
const FONT_PX: f32 = 13.0;
const ICON_PX: f32 = 16.0;
/// Space between the Notch and the nearest item, and between the app name and the items.
const GAP: f32 = 8.0;
const ITEM_W: f32 = 32.0;
const BATTERY_W: f32 = 42.0;
/// Space around the clock text inside its capsule.
const CLOCK_PAD: f32 = 8.0;
const NAME_MAX_W: f32 = 320.0;
const NAME_MIN_W: f32 = 60.0;
const WIFI_PERIOD: Duration = Duration::from_secs(5);
/// How often the bar looks at the desktop behind it, the window order and the monitors.
const PERIOD: Duration = Duration::from_secs(1);
/// Stop asking Explorer for space after this many refusals in a row.
const MAX_RESERVE_TRIES: u32 = 10;

/// What the right side of the bar can hold, from left to right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BarItem {
    Tray,
    Battery,
    Wifi,
    Spotlight,
    ControlCenter,
    Clock,
}

/// Logical `[x, y, w, h]` of the app name and of every item that fits, from left to right.
/// `notch` is the `[left, right]` the Notch can cover on this monitor. Items next to it go first;
/// Control Center and the clock always stay.
fn bar_layout(
    width: f32,
    notch: Option<[f32; 2]>,
    wanted: &[BarItem],
    clock_w: f32,
) -> ([f32; 4], Vec<(BarItem, [f32; 4])>) {
    let min_x = notch.map_or(SIDE_PAD + NAME_MIN_W, |n| n[1]) + GAP;
    // The clock's text, not its capsule, lines up with the margin.
    let mut x = width - SIDE_PAD + CLOCK_PAD;
    let mut items = Vec::with_capacity(wanted.len());
    for &item in wanted.iter().rev() {
        let w = match item {
            BarItem::Clock => clock_w + CLOCK_PAD * 2.0,
            BarItem::Battery => BATTERY_W,
            _ => ITEM_W,
        };
        let stays = matches!(item, BarItem::Clock | BarItem::ControlCenter);
        if !stays && x - w < min_x {
            break;
        }
        x -= w;
        items.push((item, [x, 0.0, w, MENU_BAR_H]));
    }
    items.reverse();
    let room = |right: f32| right - GAP - SIDE_PAD;
    let name_w = notch
        .map_or(NAME_MAX_W, |n| room(n[0]).clamp(NAME_MIN_W, NAME_MAX_W))
        .min(room(x))
        .max(0.0);
    ([SIDE_PAD, 0.0, name_w, MENU_BAR_H], items)
}

/// The part of `mon` the Notch can cover, in logical pixels, when it is on that monitor.
fn notch_span(mon: &MonitorDescriptor, notch: DockLiveNotch) -> Option<[f32; 2]> {
    if notch.width <= 0 || !mon.bounds.contains_point(notch.center_x, notch.top) {
        return None;
    }
    let scale = mon.scale_factor.max(1.0);
    let center = (notch.center_x - mon.bounds.left) as f32 / scale;
    let half = notch.width as f32 / scale * 0.5;
    Some([center - half, center + half])
}

/// Everything a bar shows; it is drawn again when this changes.
#[derive(Clone, PartialEq)]
struct Content {
    app: String,
    clock: String,
    /// Charge in percent, and whether the PC is plugged in.
    battery: Option<(u8, bool)>,
    /// Signal bars, `None` without a Wi-Fi connection.
    wifi: Option<u8>,
    name_rect: [f32; 4],
    items: Vec<(BarItem, [f32; 4])>,
    hover: Option<BarItem>,
    open: Option<BarItem>,
}

fn battery_quads(rect: [f32; 4], (pct, plugged): (u8, bool), ink: [f32; 4], k: f32) -> Vec<UiQuad> {
    let [w, h] = [23.0 * k, 12.0 * k];
    let x = (rect[0] + (rect[2] - w - 2.5 * k) * 0.5).round();
    let y = (rect[1] + (rect[3] - h) * 0.5).round();
    let pct = f32::from(pct.min(100)) / 100.0;
    let fill = if plugged {
        [0.20, 0.78, 0.35, 1.0]
    } else if pct <= 0.2 {
        [1.0, 0.27, 0.23, 1.0]
    } else {
        ink
    };
    let soft = [ink[0], ink[1], ink[2], ink[3] * 0.5];
    let pad = 2.0 * k;
    vec![
        UiQuad {
            border_width: k,
            border_color: soft,
            ..UiQuad::solid([x, y], [w, h], [ink[0], ink[1], ink[2], 0.0], 3.5 * k)
        },
        UiQuad::solid([x + w + k, y + h * 0.5 - 2.0 * k], [1.5 * k, 4.0 * k], soft, 0.75 * k),
        UiQuad::solid(
            [x + pad, y + pad],
            [((w - pad * 2.0) * pct).max(1.5 * k), h - pad * 2.0],
            fill,
            2.0 * k,
        ),
    ]
}

/// Signal bars of the connected Wi-Fi network, `None` without one.
fn wifi_bars() -> Option<u8> {
    #[cfg(windows)]
    {
        use windows::Networking::Connectivity::{NetworkConnectivityLevel, NetworkInformation};
        NetworkInformation::GetConnectionProfiles().ok()?.into_iter().find_map(|p| {
            let connected = p.IsWlanConnectionProfile().ok()?
                && p.GetNetworkConnectivityLevel().ok()? != NetworkConnectivityLevel::None;
            connected.then(|| p.GetSignalBars().and_then(|b| b.Value()).unwrap_or(5))
        })
    }
    #[cfg(not(windows))]
    None
}

/// Reports the Wi-Fi signal on its own thread, because the calls can block. The thread ends once
/// the receiver is gone.
fn watch_wifi() -> mpsc::Receiver<Option<u8>> {
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new().name("neux-bar-wifi".into()).spawn(move || {
        while tx.send(wifi_bars()).is_ok() {
            std::thread::sleep(WIFI_PERIOD);
        }
    });
    rx
}

struct MenuBarSurface {
    monitor: MonitorDescriptor,
    window: NativeWindow,
    surface_host: DCompSurfaceHost,
    surface_cfg: wgpu::SurfaceConfiguration,
    glass: GlassRenderer,
    ui: UiRenderer,
    backdrop: Option<DesktopBackdrop>,
    over_light: bool,
    fullscreen: bool,
    reserve_tries: u32,
    /// What is on screen; `None` forces a redraw.
    drawn: Option<Content>,
    items: Vec<(BarItem, [f32; 4])>,
    hover: Option<BarItem>,
    /// The clock text last measured and its logical width.
    clock_w: (String, f32),
}

#[derive(Default)]
pub(super) struct MenuBars {
    bars: Vec<MenuBarSurface>,
    /// Monitors the bars were built for, including any whose window could not be created.
    targets: Vec<MonitorDescriptor>,
    app: ForegroundApp,
    last_periodic: Option<Instant>,
    pub(super) notch: DockLiveNotch,
    wifi_rx: Option<mpsc::Receiver<Option<u8>>>,
    wifi: Option<u8>,
    /// The item whose popup is open, and its bar.
    open: Option<(BarItem, isize)>,
}

fn bar_rect(mon: &MonitorDescriptor) -> ScreenRect {
    let h = (MENU_BAR_H * mon.scale_factor).round().max(1.0) as i32;
    ScreenRect::new(mon.bounds.left, mon.bounds.top, mon.bounds.right, mon.bounds.top + h)
}

fn same_place(a: &MonitorDescriptor, b: &MonitorDescriptor) -> bool {
    a.id == b.id && a.bounds == b.bounds && a.scale_factor == b.scale_factor
}

#[cfg(windows)]
fn notch_hwnd() -> Option<isize> {
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    unsafe { FindWindowW(w!("NeuxOverlayWindow"), None) }
        .ok()
        .map(|h| h.0 as isize)
        .filter(|&h| h != 0)
}

#[cfg(not(windows))]
fn notch_hwnd() -> Option<isize> {
    None
}

impl Drop for MenuBarSurface {
    fn drop(&mut self) {
        shell::release_edge(self.window.hwnd());
    }
}

impl MenuBarSurface {
    fn create(
        gpu: &GpuContext,
        monitor: &MonitorDescriptor,
        config: &DockConfig,
    ) -> Result<Self, String> {
        let rect = bar_rect(monitor);
        let (w, h) = (rect.width().max(1) as u32, rect.height().max(1) as u32);
        // Taken before the window exists, so it is right even when captures would include it.
        let backdrop = capture_behind(monitor, config);
        let window = NativeWindow::create("Neux Menu Bar", rect.left, rect.top, w, h, true, false)?;
        let surface_host = unsafe { gpu.create_dcomp_surface_for_hwnd(window.hwnd()) }
            .map_err(|e| format!("composition surface: {e}"))?;
        apply_capture_affinity(window.hwnd(), config.hide_from_capture);
        let surface_cfg = surface_host
            .configure(gpu, w, h)
            .map_err(|e| format!("configure surface: {e}"))?;
        diag_log(&format!(
            "SURFACE menu_bar mon={} alpha_mode={:?} dcomp={}",
            monitor.name,
            surface_cfg.alpha_mode,
            surface_host.uses_direct_composition()
        ));
        let mut bar = Self {
            monitor: monitor.clone(),
            glass: GlassRenderer::new(gpu, surface_cfg.format),
            ui: UiRenderer::new(gpu, surface_cfg.format),
            window,
            surface_host,
            surface_cfg,
            backdrop: None,
            over_light: false,
            fullscreen: false,
            reserve_tries: 0,
            drawn: None,
            items: Vec::new(),
            hover: None,
            clock_w: Default::default(),
        };
        bar.set_backdrop(gpu, backdrop);
        bar.show();
        shell::reserve_top_edge(bar.window.hwnd(), rect);
        Ok(bar)
    }

    /// Ask for the space again if it is gone, for example after Explorer restarted.
    fn keep_space(&mut self, work_top: i32) {
        let rect = bar_rect(&self.monitor);
        if work_top >= rect.bottom {
            self.reserve_tries = 0;
        } else if self.reserve_tries < MAX_RESERVE_TRIES {
            self.reserve_tries += 1;
            diag_log(&format!("menu bar: reserving space again ({})", self.reserve_tries));
            shell::reserve_top_edge(self.window.hwnd(), rect);
        }
    }

    fn show(&self) {
        match notch_hwnd() {
            Some(notch) => self.window.show_below(notch),
            None => self.window.show_no_activate(),
        }
    }

    fn set_backdrop(&mut self, gpu: &GpuContext, seen: Option<DesktopBackdrop>) {
        if seen.is_none() || seen == self.backdrop {
            return;
        }
        if let Some(bd) = &seen {
            let (bw, bh, px) = bd.crop(0, 0, self.surface_cfg.width, self.surface_cfg.height);
            let ink = self.backdrop.is_some().then_some(self.over_light);
            self.over_light = themes::backdrop_is_light(&px, bw, bh, WHOLE, ink);
            self.glass.upload_backdrop_bgra(gpu, bw, bh, &px);
        }
        self.backdrop = seen;
        self.drawn = None;
    }

    fn render(
        &mut self,
        gpu: &GpuContext,
        config: &DockConfig,
        mut rasterizer: Option<&mut TextRasterizer>,
        mut icons: Option<&mut SfIconRasterizer>,
        content: Content,
    ) {
        let scale = self.monitor.scale_factor.max(1.0);
        let res = [self.surface_cfg.width as f32, self.surface_cfg.height as f32];
        let frosted = self.backdrop.is_some() && themes::popup_uses_backdrop(config.glass.theme);
        let glass_cfg = config.glass.over(self.over_light && frosted);

        // The panel reaches past the window on three sides, so only its bottom edge shows.
        let bleed = 40.0 * scale;
        let (mut params, mut extra) = themes::popup_material(
            &glass_cfg,
            res,
            [-bleed, -bleed],
            [res[0] + bleed * 2.0, res[1] + bleed],
            0.0,
            scale,
            frosted,
            None,
        );
        params.shadow_strength = 0.0;
        extra.refraction_band = extra.refraction_band.min(8.0 * scale);

        // Old lines of text are never shown again.
        self.ui.clear_textures();
        let tokens = themes::contrast_tokens(&glass_cfg);
        let ink = tokens.text_primary;
        let px = |rect: [f32; 4]| rect.map(|v| v * scale);

        let mut quads = Vec::new();
        for &(item, rect) in &content.items {
            let [x, y, w, h] = px(rect);
            if [content.hover, content.open].contains(&Some(item)) {
                let inset = 4.0 * scale;
                quads.push(UiQuad::solid(
                    [x, y + inset],
                    [w, h - inset * 2.0],
                    tokens.tile_hover,
                    6.0 * scale,
                ));
            }
            if let (BarItem::Battery, Some(battery)) = (item, content.battery) {
                quads.extend(battery_quads([x, y, w, h], battery, ink, scale));
            }
        }
        let mut batches = vec![UiDrawBatch::solid(quads)];

        let mut text = |text: &str, rect: [f32; 4], weight, align| {
            let rect = px(rect);
            let style = bar_text(scale, weight)
                .align(align)
                .color(ink)
                .max_size(rect[2], rect[3])
                .ellipsis(true);
            let rasterizer = rasterizer.as_deref_mut();
            push_rasterized_text(gpu, &mut self.ui, rasterizer, text, &style, rect, align, &mut batches);
        };
        if content.name_rect[2] > 0.0 {
            text(&content.app, content.name_rect, FontWeight::SemiBold, TextAlign::Left);
        }
        if let Some((_, rect)) = content.items.iter().find(|(i, _)| *i == BarItem::Clock) {
            text(&content.clock, *rect, CLOCK_WEIGHT, TextAlign::Center);
        }

        for &(item, rect) in &content.items {
            let (icon, alpha) = match item {
                BarItem::Tray => (SfIconKind::ChevronUp, 1.0),
                BarItem::Wifi => match content.wifi {
                    None => (SfIconKind::Wifi, 0.35),
                    Some(0..=2) => (SfIconKind::WifiLow, 1.0),
                    Some(3) => (SfIconKind::WifiMedium, 1.0),
                    Some(_) => (SfIconKind::Wifi, 1.0),
                },
                BarItem::Spotlight => (SfIconKind::Search, 1.0),
                BarItem::ControlCenter => (SfIconKind::ControlCenter, 1.0),
                BarItem::Battery | BarItem::Clock => continue,
            };
            let color = [ink[0], ink[1], ink[2], ink[3] * alpha];
            let size = (ICON_PX * scale).round() as u32;
            let icons = icons.as_deref_mut();
            push_sf_icon_centered(gpu, &mut self.ui, icons, icon, size, color, px(rect), &mut batches);
        }

        let frame = match self.surface_host.surface().get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface_host.surface().configure(gpu.device(), &self.surface_cfg);
                self.surface_host.commit();
                return;
            }
            _ => return,
        };
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("neux_menu_bar_encoder"),
        });
        self.glass.render_extended(gpu, &mut encoder, &view, &params, &extra);
        self.ui.render_batches(gpu, &mut encoder, &view, res, &batches);
        gpu.queue().submit(std::iter::once(encoder.finish()));
        gpu.queue().present(frame);
        self.drawn = Some(content);
    }
}

const CLOCK_WEIGHT: FontWeight = FontWeight::Medium;

fn bar_text(scale: f32, weight: FontWeight) -> TextStyle {
    TextStyle::new(FONT_PX * scale).weight(weight).tabular(true)
}

fn capture_behind(monitor: &MonitorDescriptor, config: &DockConfig) -> Option<DesktopBackdrop> {
    let theme = config.glass.theme;
    themes::popup_uses_backdrop(theme)
        .then(|| DesktopBackdrop::capture(bar_rect(monitor), themes::backdrop_shrink(theme)))
        .flatten()
}

impl MenuBars {
    pub(super) fn create(
        &mut self,
        gpu: &GpuContext,
        monitors: &[MonitorDescriptor],
        config: &DockConfig,
    ) {
        self.targets = monitors.to_vec();
        self.wifi_rx = Some(watch_wifi());
        for mon in monitors {
            match MenuBarSurface::create(gpu, mon, config) {
                Ok(bar) => self.bars.push(bar),
                Err(e) => diag_log(&format!("menu bar on {} failed: {e}", mon.name)),
            }
        }
    }

    pub(super) fn clear(&mut self) {
        self.bars.clear();
        self.targets.clear();
        self.wifi_rx = None;
        self.open = None;
    }

    pub(super) fn owns(&self, hwnd: isize) -> bool {
        self.bars.iter().any(|b| b.window.hwnd() == hwnd)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.targets.is_empty()
    }

    pub(super) fn monitors(&self) -> impl Iterator<Item = &MonitorDescriptor> {
        self.bars.iter().map(|b| &b.monitor)
    }

    /// Theme, font or clock format may have changed.
    pub(super) fn redraw(&mut self) {
        for bar in &mut self.bars {
            bar.drawn = None;
            bar.clock_w.0.clear();
        }
    }

    pub(super) fn set_capture_affinity(&self, hide_from_capture: bool) {
        for bar in &self.bars {
            apply_capture_affinity(bar.window.hwnd(), hide_from_capture);
        }
    }
}

impl DockApp {
    pub(super) fn handle_menu_bar_event(&mut self, event: NativeEvent) {
        let hwnd = event.hwnd();
        let Some(bar) = self.menu_bars.bars.iter_mut().find(|b| b.window.hwnd() == hwnd) else {
            return;
        };
        match event {
            NativeEvent::CursorMoved { x_px, .. } => {
                let x = x_px / bar.monitor.scale_factor.max(1.0);
                let over = bar.items.iter().find(|(_, r)| x >= r[0] && x < r[0] + r[2]);
                bar.hover = over.map(|(item, _)| *item);
            }
            NativeEvent::CursorLeft { .. } => bar.hover = None,
            NativeEvent::MouseUp { button: NativeMouseButton::Left, .. } => {
                let hit = bar.hover.and_then(|h| bar.items.iter().find(|(i, _)| *i == h).copied());
                let mon = bar.monitor.clone();
                self.click_menu_bar(hwnd, mon, hit);
            }
            _ => {}
        }
    }

    fn click_menu_bar(&mut self, hwnd: isize, mon: MonitorDescriptor, hit: Option<(BarItem, [f32; 4])>) {
        let was_open = self.menu_bars.open.take().filter(|_| self.popup_from_bar());
        let Some((item, [x, y, w, h])) = hit.filter(|(i, _)| was_open != Some((*i, hwnd))) else {
            // The same item again, or an empty spot.
            if was_open.is_some() {
                self.popups.close_at(Instant::now());
            }
            return;
        };
        diag_log(&format!("CLICK menu_bar item={item:?}"));
        let at = PopupAt { edge: DockEdge::Top, mon, anchor: PopupRect::new(x, y, w, h) };
        match item {
            BarItem::Tray => {
                let cmd = self.widgets.dispatch_action("tray_apps", &WidgetAction::Click);
                self.execute_widget_command(cmd, Some(at));
            }
            BarItem::Battery => {
                self.popups.close_at(Instant::now());
                // Starting Settings can take a second, and the bar should not wait for it.
                std::thread::spawn(|| os_actions::open_ms_settings("ms-settings:powersleep"));
            }
            BarItem::Wifi => self.toggle_control_center(ControlCenterPage::Wifi, at),
            BarItem::Spotlight => self.toggle_spotlight(at),
            BarItem::ControlCenter => self.toggle_control_center(ControlCenterPage::Main, at),
            BarItem::Clock => self.toggle_popup(PopupKind::Calendar, at),
        }
        if self.popup_from_bar() {
            self.menu_bars.open = Some((item, hwnd));
        }
    }

    /// The items the settings and this PC ask for, from left to right.
    fn wanted_bar_items(&self) -> Vec<BarItem> {
        let cfg = &self.config.menu_bar;
        let has_battery = self.popups.state().control_center.telemetry.battery_percent.is_some();
        [
            (BarItem::Tray, cfg.show_tray),
            (BarItem::Battery, cfg.show_battery && has_battery),
            (BarItem::Wifi, cfg.show_wifi),
            (BarItem::Spotlight, cfg.show_spotlight),
            (BarItem::ControlCenter, true),
            (BarItem::Clock, true),
        ]
        .into_iter()
        .filter_map(|(item, shown)| shown.then_some(item))
        .collect()
    }

    pub(super) fn tick_menu_bars(&mut self) {
        if self.menu_bars.is_empty() {
            return;
        }
        let periodic = self.menu_bars.last_periodic.is_none_or(|t| t.elapsed() >= PERIOD);
        if periodic {
            self.menu_bars.last_periodic = Some(Instant::now());
            let monitors = self.target_monitors();
            let targets = &self.menu_bars.targets;
            if targets.len() != monitors.len()
                || !targets.iter().zip(&monitors).all(|(a, b)| same_place(a, b))
            {
                self.needs_rebuild_windows = true;
                return;
            }
            for bar in &mut self.menu_bars.bars {
                if let Some(mon) = monitors.iter().find(|m| m.id == bar.monitor.id) {
                    bar.keep_space(mon.work_area.top);
                }
            }
        }

        let Some(gpu) = self.gpu.clone() else {
            return;
        };
        let now = chrono::Local::now();
        let widgets = &self.config.widgets;
        let clock = {
            use chrono::Timelike;
            let time = format_clock_time(
                now.hour(),
                now.minute(),
                now.second(),
                widgets.clock_24h,
                widgets.clock_seconds,
            );
            format!("{}  {time}", now.format("%a %b %-d"))
        };
        let app = self.menu_bars.app.poll(periodic).to_string();
        let wanted = self.wanted_bar_items();
        let telemetry = &self.popups.state().control_center.telemetry;
        let battery = telemetry.battery_percent.map(|pct| (pct, telemetry.on_ac_power));
        if let Some(wifi) = self.menu_bars.wifi_rx.as_ref().and_then(|rx| rx.try_iter().last()) {
            self.menu_bars.wifi = wifi;
        }
        let wifi = self.menu_bars.wifi;
        if !self.popup_from_bar() {
            self.menu_bars.open = None;
        }
        let open = self.menu_bars.open;
        let notch_space = self.menu_bars.notch;
        // Without capture exclusion the bar would see itself, so it keeps its first look.
        let resample = periodic && excluded_from_capture(self.config.hide_from_capture);
        let notch = if periodic { notch_hwnd() } else { None };

        for bar in &mut self.menu_bars.bars {
            if periodic {
                let fullscreen = shell::is_monitor_fullscreen(&bar.monitor, &[]);
                if fullscreen != bar.fullscreen {
                    bar.fullscreen = fullscreen;
                    if fullscreen {
                        bar.window.hide();
                        bar.glass.release_transient_textures();
                        bar.ui.clear_textures();
                        bar.backdrop = None;
                    } else {
                        // Still hidden, so this look is clean whatever the capture setting.
                        bar.set_backdrop(&gpu, capture_behind(&bar.monitor, &self.config));
                        bar.show();
                    }
                    bar.drawn = None;
                } else if !fullscreen && notch.is_some_and(|n| bar.window.is_above(n)) {
                    bar.show();
                }
            }
            if bar.fullscreen {
                continue;
            }
            if resample {
                bar.set_backdrop(&gpu, capture_behind(&bar.monitor, &self.config));
            }
            let scale = bar.monitor.scale_factor.max(1.0);
            if bar.clock_w.0 != clock {
                let style = bar_text(scale, CLOCK_WEIGHT);
                let w = self.text_rasterizer.as_mut().map_or(0.0, |r| r.measure(&clock, &style).0);
                bar.clock_w = (clock.clone(), (w / scale).ceil());
            }
            let width = bar.surface_cfg.width as f32 / scale;
            let notch = notch_span(&bar.monitor, notch_space);
            let (name_rect, items) = bar_layout(width, notch, &wanted, bar.clock_w.1);
            bar.items.clone_from(&items);
            let content = Content {
                app: app.clone(),
                clock: clock.clone(),
                battery,
                wifi,
                name_rect,
                items,
                hover: bar.hover,
                open: open.filter(|o| o.1 == bar.window.hwnd()).map(|o| o.0),
            };
            if bar.drawn.as_ref() != Some(&content) {
                let (text, icons) = (self.text_rasterizer.as_mut(), self.icon_rasterizer.as_mut());
                bar.render(&gpu, &self.config, text, icons, content);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [BarItem; 6] = [
        BarItem::Tray,
        BarItem::Battery,
        BarItem::Wifi,
        BarItem::Spotlight,
        BarItem::ControlCenter,
        BarItem::Clock,
    ];

    fn kinds(items: &[(BarItem, [f32; 4])]) -> Vec<BarItem> {
        items.iter().map(|(i, _)| *i).collect()
    }

    #[test]
    fn items_and_name_clear_the_notch_and_each_other() {
        for width in [1280.0, 1920.0, 3840.0] {
            let notch = [width * 0.5 - 240.0, width * 0.5 + 240.0];
            let (name, items) = bar_layout(width, Some(notch), &ALL, 130.0);
            assert_eq!(kinds(&items), ALL);
            assert!(name[0] + name[2] <= notch[0] - GAP);
            assert!(items[0].1[0] >= notch[1] + GAP);
            assert!(items.windows(2).all(|p| p[0].1[0] + p[0].1[2] <= p[1].1[0]));
            let clock = items[5].1;
            assert_eq!(clock[0] + clock[2] - CLOCK_PAD, width - SIDE_PAD);
        }
    }

    #[test]
    fn items_next_to_the_notch_give_way_first() {
        // 1024 wide leaves 256 right of the Notch: the tray and the battery go.
        let (_, items) = bar_layout(1024.0, Some([272.0, 752.0]), &ALL, 130.0);
        assert_eq!(kinds(&items), ALL[2..]);
        // Off-center Notch near the right edge: only what always stays.
        let (_, items) = bar_layout(1024.0, Some([500.0, 980.0]), &ALL, 130.0);
        assert_eq!(kinds(&items), ALL[4..]);
    }

    #[test]
    fn a_monitor_without_the_notch_has_no_gap() {
        let (name, items) = bar_layout(480.0, None, &ALL, 130.0);
        assert_eq!(kinds(&items), ALL);
        // A long app name stops before the first item instead.
        assert!(name[2] >= NAME_MIN_W && name[0] + name[2] <= items[0].1[0] - GAP);
        let (name, _) = bar_layout(1920.0, None, &ALL, 130.0);
        assert_eq!(name[2], NAME_MAX_W);
    }

    #[test]
    fn the_notch_only_takes_space_on_its_own_monitor() {
        let mon = |left: i32, right: i32| MonitorDescriptor {
            id: String::new(),
            handle: 0,
            name: String::new(),
            is_primary: false,
            bounds: ScreenRect::new(left, 0, right, 1440),
            work_area: ScreenRect::new(left, 0, right, 1440),
            dpi: 120,
            scale_factor: 1.25,
        };
        let notch = DockLiveNotch { center_x: 2560 + 1380, top: 0, width: 600 };
        assert_eq!(notch_span(&mon(0, 2560), notch), None);
        assert_eq!(notch_span(&mon(2560, 5120), notch), Some([864.0, 1344.0]));
        assert_eq!(notch_span(&mon(2560, 5120), DockLiveNotch { width: 0, ..notch }), None);
    }
}
