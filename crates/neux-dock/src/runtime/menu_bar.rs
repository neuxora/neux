//! macOS-style menu bar: one full-width strip along the top of each Dock monitor. It has its own
//! tick, so it works with the Dock switched off.

use super::overlays::system_animations_enabled;
use super::popups::WHOLE;
use super::*;
use crate::popups::calendar::format_clock_time;
use crate::popups::context_menu::{app_menu, logo_menu, window_menu, CONTEXT_MENU_WIDTH};
use crate::popups::ControlCenterPage;
use crate::DockLiveNotch;

const MENU_BAR_H: f32 = 32.0;
const SIDE_PAD: f32 = 16.0;
const FONT_PX: f32 = 13.0;
const ICON_PX: f32 = 16.0;
const LOGO_PX: f32 = 20.0;
/// Icons of apps are read at this size and scaled down on the GPU.
const APP_ICON_PX: u32 = 48;
const WINDOW_LABEL: &str = "Window";
/// Space between the Notch and the nearest item, and between the app name and the items.
const GAP: f32 = 8.0;
const ITEM_W: f32 = 32.0;
const BATTERY_W: f32 = 42.0;
/// Space around a text inside its capsule.
const TEXT_PAD: f32 = 8.0;
const NAME_MAX_W: f32 = 320.0;
const NAME_MIN_W: f32 = 60.0;
const WIFI_PERIOD: Duration = Duration::from_secs(5);
/// How often the bar looks at the desktop behind it, the window order and the monitors.
const PERIOD: Duration = Duration::from_secs(1);
/// Stop asking Explorer for space after this many refusals in a row.
const MAX_RESERVE_TRIES: u32 = 10;

/// What the bar can hold, from left to right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BarItem {
    Logo,
    /// Name of the active app.
    App,
    Window,
    Tray,
    Battery,
    Wifi,
    Spotlight,
    ControlCenter,
    Clock,
}

impl BarItem {
    fn on_left(self) -> bool {
        matches!(self, Self::Logo | Self::App | Self::Window)
    }

    /// Whether it opens a panel that follows the pointer to the next item.
    fn follows_pointer(self) -> bool {
        !matches!(self, Self::Spotlight)
    }
}

/// Logical widths of the texts in the bar.
#[derive(Clone, Copy)]
struct TextWidths {
    app: f32,
    window: f32,
    clock: f32,
}

/// Logical `[x, y, w, h]` of every item in `wanted` that fits, from left to right. `notch` is the
/// `[left, right]` the Notch can cover on this monitor. Items next to it go first; the logo, the
/// app name, Control Center and the clock always stay.
fn bar_layout(
    width: f32,
    notch: Option<[f32; 2]>,
    wanted: &[BarItem],
    text: TextWidths,
) -> Vec<(BarItem, [f32; 4])> {
    // Texts and icons, not their capsules, line up with the margins.
    let start = SIDE_PAD - TEXT_PAD;
    let min_x = notch.map_or(start + ITEM_W + NAME_MIN_W, |n| n[1]) + GAP;
    let mut right = width - start;
    let mut items = Vec::with_capacity(wanted.len());
    for &item in wanted.iter().rev().filter(|i| !i.on_left()) {
        let w = match item {
            BarItem::Clock => text.clock + TEXT_PAD * 2.0,
            BarItem::Battery => BATTERY_W,
            _ => ITEM_W,
        };
        let stays = matches!(item, BarItem::Clock | BarItem::ControlCenter);
        if !stays && right - w < min_x {
            break;
        }
        right -= w;
        items.push((item, [right, 0.0, w, MENU_BAR_H]));
    }
    items.reverse();

    let limit = notch.map_or(right, |n| n[0].min(right)) - GAP;
    let mut x = start;
    let mut left = Vec::with_capacity(3);
    for &item in wanted.iter().filter(|i| i.on_left()) {
        let w = match item {
            BarItem::App => (text.app + TEXT_PAD * 2.0)
                .min(NAME_MAX_W)
                .min((limit - x).max(NAME_MIN_W))
                .min(right - GAP - x)
                .max(0.0),
            BarItem::Window => text.window + TEXT_PAD * 2.0,
            _ => ITEM_W,
        };
        if item == BarItem::Window && x + w > limit {
            break;
        }
        left.push((item, [x, 0.0, w, MENU_BAR_H]));
        x += w;
    }
    left.append(&mut items);
    left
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
    /// Texture of the active app's icon, `None` for the Neux mark.
    logo: Option<u64>,
    clock: String,
    /// Charge in percent, and whether the PC is plugged in.
    battery: Option<(u8, bool)>,
    /// Signal bars, `None` without a Wi-Fi connection.
    wifi: Option<u8>,
    items: Vec<(BarItem, [f32; 4])>,
    hover: Option<BarItem>,
    /// How far each item that is open, opening or closing is open, from 0 to 1.
    opened: Vec<(BarItem, f32)>,
    /// How far the bar is moved up out of the screen, in physical pixels.
    lift: f32,
}

/// Size of an icon that is `t` open: it swells on the way and rests at its own size.
fn pop_scale(t: f32) -> f32 {
    1.0 + 0.22 * (t.clamp(0.0, 1.0) * std::f32::consts::PI).sin()
}

/// Scale `q` around `center`. A negative `sy` turns it upside down.
fn scale_quad(q: &mut UiQuad, center: [f32; 2], sx: f32, sy: f32) {
    let mid_y = center[1] + (q.pos[1] + q.size[1] * 0.5 - center[1]) * sy;
    q.size = [q.size[0] * sx, (q.size[1] * sy.abs()).max(1.0)];
    q.pos = [center[0] + (q.pos[0] - center[0]) * sx, mid_y - q.size[1] * 0.5];
    q.corner_radius *= sx;
    if sy < 0.0 {
        std::mem::swap(&mut q.uv_min[1], &mut q.uv_max[1]);
    }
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

/// A spring between 0 and 1 that moves like the Notch. For a bar 1 is out of sight; for an item
/// 1 is open.
#[derive(Default)]
struct Slide {
    at: f32,
    vel: f32,
}

impl Slide {
    /// One step, or all the way when `dt` is infinite.
    fn advance(&mut self, to_one: bool, dt: f32) {
        if !dt.is_finite() {
            *self = Self { at: if to_one { 1.0 } else { 0.0 }, vel: 0.0 };
        } else if self.is_moving(to_one) {
            self.step(to_one, dt);
        }
    }

    fn is_moving(&self, hide: bool) -> bool {
        self.at != if hide { 1.0 } else { 0.0 }
    }

    fn step(&mut self, hide: bool, dt: f32) {
        // The Notch leaves with `MotionPreset::Page` and returns with `MotionPreset::Bump`.
        let (to, k, zeta) = if hide { (1.0, 260.0_f32, 0.9) } else { (0.0, 400.0, 0.7) };
        let mut rem = dt.clamp(0.0, 0.05);
        while rem > 0.0 {
            let step = rem.min(0.004);
            self.vel += (k * (to - self.at) - 2.0 * zeta * k.sqrt() * self.vel) * step;
            self.at += self.vel * step;
            rem -= step;
        }
        let gone = hide && self.at >= 1.0;
        if gone || ((to - self.at).abs() < 0.002 && self.vel.abs() < 0.05) {
            *self = Self { at: to, vel: 0.0 };
        }
    }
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
    slide: Slide,
    /// The item whose popup is open.
    open: Option<BarItem>,
    opening: Vec<(BarItem, Slide)>,
    reserve_tries: u32,
    /// What is on screen; `None` forces a redraw.
    drawn: Option<Content>,
    items: Vec<(BarItem, [f32; 4])>,
    hover: Option<BarItem>,
    /// The texts last measured, by item, and their logical widths.
    measured: Vec<(BarItem, String, f32)>,
}

#[derive(Default)]
pub(super) struct MenuBars {
    bars: Vec<MenuBarSurface>,
    /// Monitors the bars were built for, including any whose window could not be created.
    targets: Vec<MonitorDescriptor>,
    app: ForegroundApp,
    last_periodic: Option<Instant>,
    last_tick: Option<Instant>,
    pub(super) notch: DockLiveNotch,
    wifi_rx: Option<mpsc::Receiver<Option<u8>>>,
    wifi: Option<u8>,
    /// The item whose popup is open, and its bar.
    open: Option<(BarItem, isize)>,
    /// Where the active app's icon was read from, and the icon if it has one.
    app_icon: Option<(String, Option<IconRgba>)>,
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
            slide: Slide::default(),
            open: None,
            opening: Vec::new(),
            reserve_tries: 0,
            drawn: None,
            items: Vec::new(),
            hover: None,
            measured: Vec::new(),
        };
        bar.set_backdrop(gpu, backdrop);
        bar.show();
        shell::reserve_top_edge(bar.window.hwnd(), rect);
        Ok(bar)
    }

    /// Move the items toward `open`. `dt` is infinite when nothing may animate.
    fn step_opening(&mut self, open: Option<BarItem>, dt: f32) {
        self.open = open;
        if let Some(item) = open.filter(|o| self.opening.iter().all(|(i, _)| i != o)) {
            self.opening.push((item, Slide::default()));
        }
        for (item, s) in &mut self.opening {
            s.advance(open == Some(*item), dt);
        }
        self.opening.retain(|(i, s)| open == Some(*i) || s.is_moving(false));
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

    /// Logical width of the text `item` shows, measured again only when it changes.
    fn text_width(&mut self, item: BarItem, text: &str, rast: Option<&mut TextRasterizer>) -> f32 {
        if let Some((_, _, w)) = self.measured.iter().find(|(i, t, _)| *i == item && t == text) {
            return *w;
        }
        let scale = self.monitor.scale_factor.max(1.0);
        let w = rast.map_or(0.0, |r| r.measure(text, &bar_text(scale, item)).0);
        let w = (w / scale).ceil();
        self.measured.retain(|(i, _, _)| *i != item);
        self.measured.push((item, text.to_string(), w));
        w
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
        app_icon: Option<&IconRgba>,
        content: Content,
    ) {
        let scale = self.monitor.scale_factor.max(1.0);
        let res = [self.surface_cfg.width as f32, self.surface_cfg.height as f32];
        let glass_cfg = config.menu_bar_glass();
        let frosted = self.backdrop.is_some() && themes::popup_uses_backdrop(glass_cfg.theme);
        let glass_cfg = glass_cfg.over(self.over_light && frosted);

        // The panel reaches past the window on three sides, so only its bottom edge shows.
        let bleed = 40.0 * scale;
        let (mut params, mut extra) = themes::popup_material(
            &glass_cfg,
            res,
            [-bleed, -bleed - content.lift],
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
        let px = |rect: [f32; 4]| {
            let [x, y, w, h] = rect.map(|v| v * scale);
            [x, y - content.lift, w, h]
        };

        let opened =
            |item| content.opened.iter().find(|(i, _)| *i == item).map_or(0.0, |(_, t)| *t);

        let mut quads = Vec::new();
        for &(item, rect) in &content.items {
            let [x, y, w, h] = px(rect);
            let t = opened(item);
            let lit = if content.hover == Some(item) { 1.0 } else { t.clamp(0.0, 1.0) };
            if lit > 0.0 {
                let inset = 4.0 * scale;
                let [r, g, b, a] = tokens.tile_hover;
                quads.push(UiQuad::solid(
                    [x, y + inset],
                    [w, h - inset * 2.0],
                    [r, g, b, a * lit],
                    6.0 * scale,
                ));
            }
            if let (BarItem::Battery, Some(battery)) = (item, content.battery) {
                let mut parts = battery_quads([x, y, w, h], battery, ink, scale);
                for q in &mut parts {
                    scale_quad(q, [x + w * 0.5, y + h * 0.5], pop_scale(t), pop_scale(t));
                }
                quads.extend(parts);
            }
        }
        let mut batches = vec![UiDrawBatch::solid(quads)];

        for &(item, [x, y, w, h]) in &content.items {
            let text = match item {
                BarItem::App => content.app.as_str(),
                BarItem::Window => WINDOW_LABEL,
                BarItem::Clock => content.clock.as_str(),
                _ => continue,
            };
            // A little wider than the measured text, so rounding never cuts it.
            let pad = TEXT_PAD - 2.0;
            let rect = px([x + pad, y, w - pad * 2.0, h]);
            if rect[2] <= 0.0 {
                continue;
            }
            let align = TextAlign::Center;
            let style = bar_text(scale, item)
                .align(align)
                .color(ink)
                .max_size(rect[2], rect[3])
                .ellipsis(true);
            let rasterizer = rasterizer.as_deref_mut();
            push_rasterized_text(gpu, &mut self.ui, rasterizer, text, &style, rect, align, &mut batches);
        }

        for &(item, rect) in &content.items {
            let (icon, alpha) = match item {
                BarItem::Logo => (SfIconKind::NeuxMark, 1.0),
                BarItem::Tray => (SfIconKind::ChevronUp, 1.0),
                BarItem::Wifi => match content.wifi {
                    None => (SfIconKind::Wifi, 0.35),
                    Some(0..=2) => (SfIconKind::WifiLow, 1.0),
                    Some(3) => (SfIconKind::WifiMedium, 1.0),
                    Some(_) => (SfIconKind::Wifi, 1.0),
                },
                BarItem::Spotlight => (SfIconKind::Search, 1.0),
                BarItem::ControlCenter => (SfIconKind::ControlCenter, 1.0),
                BarItem::App | BarItem::Window | BarItem::Battery | BarItem::Clock => continue,
            };
            let color = [ink[0], ink[1], ink[2], ink[3] * alpha];
            let size = if item == BarItem::Logo { LOGO_PX } else { ICON_PX };
            let size = (size * scale).round() as u32;
            let first = batches.len();
            if let (BarItem::Logo, Some(tex), Some(app)) = (item, content.logo, app_icon) {
                self.ui.upload_texture_bgra(gpu, tex, app.width, app.height, &app.pixels);
                let ([x, y, w, h], size) = (px(rect), size as f32);
                let at = [(x + (w - size) * 0.5).round(), (y + (h - size) * 0.5).round()];
                let quad = UiQuad::textured(at, [size, size], [0.0, 0.0], [1.0, 1.0], 0.0);
                batches.push(UiDrawBatch::textured(tex, vec![quad]));
            } else {
                let icons = icons.as_deref_mut();
                push_sf_icon_centered(gpu, &mut self.ui, icons, icon, size, color, px(rect), &mut batches);
            }
            let t = opened(item);
            let pop = pop_scale(t);
            // The arrow of the tray turns over: up while closed, down while open.
            let flip = if item == BarItem::Tray { 1.0 - 2.0 * t.clamp(0.0, 1.0) } else { 1.0 };
            for q in batches[first..].iter_mut().flat_map(|b| &mut b.quads) {
                let center = [q.pos[0] + q.size[0] * 0.5, q.pos[1] + q.size[1] * 0.5];
                scale_quad(q, center, pop, pop * flip);
            }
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

fn bar_text(scale: f32, item: BarItem) -> TextStyle {
    let weight = if item == BarItem::App { FontWeight::SemiBold } else { FontWeight::Medium };
    TextStyle::new(FONT_PX * scale).weight(weight).tabular(true)
}

/// Taken for solid themes too: a bar that captures would include cannot look again once the theme
/// changes to glass.
fn capture_behind(monitor: &MonitorDescriptor, config: &DockConfig) -> Option<DesktopBackdrop> {
    let shrink = themes::backdrop_shrink(config.menu_bar_glass().theme);
    DesktopBackdrop::capture(bar_rect(monitor), shrink)
}

impl MenuBars {
    pub(super) fn is_sliding(&self) -> bool {
        self.bars.iter().any(|b| {
            b.slide.is_moving(b.fullscreen)
                || b.opening.iter().any(|(i, s)| s.is_moving(b.open == Some(*i)))
        })
    }

    /// Where the middle of the open item is, in logical pixels from the left of its monitor.
    pub(super) fn open_center(&self) -> Option<f32> {
        let (item, hwnd) = self.open?;
        let bar = self.bars.iter().find(|b| b.window.hwnd() == hwnd)?;
        let (_, [x, _, w, _]) = bar.items.iter().find(|(i, _)| *i == item)?;
        Some(x + w * 0.5)
    }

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
            bar.measured.clear();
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
        let has_window = self.menu_bars.app.has_window();
        match event {
            NativeEvent::CursorMoved { x_px, .. } => {
                let x = x_px / bar.monitor.scale_factor.max(1.0);
                let over = bar
                    .items
                    .iter()
                    .find(|(i, r)| x >= r[0] && x < r[0] + r[2] && (*i != BarItem::App || has_window))
                    .copied();
                let entered = over.filter(|(item, _)| bar.hover != Some(*item));
                bar.hover = over.map(|(item, _)| item);
                let mon = bar.monitor.clone();
                if let Some((item, rect)) = entered {
                    self.follow_pointer(hwnd, mon, item, rect);
                }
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

    /// While one item is open, the pointer entering another opens that one instead.
    fn follow_pointer(&mut self, hwnd: isize, mon: MonitorDescriptor, item: BarItem, rect: [f32; 4]) {
        let open = self.menu_bars.open.filter(|_| self.popup_from_bar());
        if open.is_some_and(|(o, h)| {
            (o, h) != (item, hwnd) && o.follows_pointer() && item.follows_pointer()
        }) {
            self.open_bar_item(hwnd, mon, item, rect);
        }
    }

    fn click_menu_bar(&mut self, hwnd: isize, mon: MonitorDescriptor, hit: Option<(BarItem, [f32; 4])>) {
        let was_open = self.menu_bars.open.take().filter(|_| self.popup_from_bar());
        match hit.filter(|(i, _)| was_open != Some((*i, hwnd))) {
            Some((item, rect)) => self.open_bar_item(hwnd, mon, item, rect),
            // The same item again, or an empty spot.
            None if was_open.is_some() => {
                self.popups.close_at(Instant::now());
            }
            None => {}
        }
    }

    /// Open one of the text menus, lined up with the left end of its item.
    fn open_bar_menu(&mut self, items: Vec<crate::popups::ContextMenuItem>, mut at: PopupAt) {
        if items.is_empty() {
            self.popups.close_at(Instant::now());
            return;
        }
        at.anchor.width = CONTEXT_MENU_WIDTH;
        self.popups.state_mut().context_menu.open_with(items);
        self.toggle_popup(PopupKind::ContextMenu, at);
    }

    fn open_bar_item(&mut self, hwnd: isize, mon: MonitorDescriptor, item: BarItem, rect: [f32; 4]) {
        let [x, y, w, h] = rect;
        diag_log(&format!("OPEN menu_bar item={item:?}"));
        let at = PopupAt { edge: DockEdge::Top, mon, anchor: PopupRect::new(x, y, w, h) };
        match item {
            BarItem::Logo => self.open_bar_menu(logo_menu(), at),
            BarItem::App => {
                let windows = self.menu_bars.app.windows();
                let name = self.menu_bars.app.poll(false).to_string();
                let items = if windows.is_empty() { Vec::new() } else { app_menu(&name, &windows) };
                self.open_bar_menu(items, at);
            }
            BarItem::Window => {
                let windows = self.menu_bars.app.windows();
                let maximized = windows.first().and_then(|w| crate::apps::maximized(w.hwnd));
                self.open_bar_menu(window_menu(&windows, maximized), at);
            }
            BarItem::Tray => {
                let cmd = self.widgets.dispatch_action("tray_apps", &WidgetAction::Click);
                self.execute_widget_command(cmd, Some(at));
            }
            BarItem::Battery => {
                self.execute_widget_command(WidgetCommand::OpenPopup("battery"), Some(at));
            }
            BarItem::Wifi => self.toggle_control_center(ControlCenterPage::Wifi, at),
            BarItem::Spotlight => self.toggle_spotlight(at),
            BarItem::ControlCenter => self.toggle_control_center(ControlCenterPage::Main, at),
            BarItem::Clock => self.toggle_popup(PopupKind::Calendar, at),
        }
        self.menu_bars.open = self.popup_from_bar().then_some((item, hwnd));
    }

    /// The items the settings and this PC ask for, from left to right.
    fn wanted_bar_items(&self) -> Vec<BarItem> {
        let cfg = &self.config.menu_bar;
        let has_battery = self.popups.state().control_center.telemetry.battery_percent.is_some();
        [
            (BarItem::Logo, true),
            (BarItem::App, true),
            (BarItem::Window, self.menu_bars.app.has_window()),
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

    /// Read the icon of the active app when that is another one than before.
    fn update_bar_app_icon(&mut self) {
        let bars = &mut self.menu_bars;
        let Some((hwnd, path)) = bars.app.icon_source() else {
            bars.app_icon = None;
            return;
        };
        // A program that hides its path still has a window icon.
        let key = if path.is_empty() { format!("bar:{hwnd}") } else { format!("bar:{path}") };
        if bars.app_icon.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        let icon = self.icon_cache.get(&key).or_else(|| {
            let icon = icons::extract_app_icon_hires(path, Some(hwnd), APP_ICON_PX)?;
            self.icon_cache.insert(key.clone(), icon.clone());
            Some(icon)
        });
        bars.app_icon = Some((key, icon));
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
        self.update_bar_app_icon();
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
        let resample = periodic
            && excluded_from_capture(self.config.hide_from_capture)
            && themes::popup_uses_backdrop(self.config.menu_bar_glass().theme);
        let notch = if periodic { notch_hwnd() } else { None };

        // The first frame of a slide comes after a long sleep, so a step is at most one frame.
        let tick = Instant::now();
        let dt = self.menu_bars.last_tick.replace(tick).map_or(0.0, |t| (tick - t).as_secs_f32());
        let dt = if system_animations_enabled() { dt.min(0.017) } else { f32::INFINITY };

        let app_icon = match &self.menu_bars.app_icon {
            Some((key, Some(icon))) => Some((hash_str_u64(key), icon)),
            _ => None,
        };
        for bar in &mut self.menu_bars.bars {
            let fullscreen = shell::is_monitor_fullscreen(&bar.monitor, &[]);
            if fullscreen != bar.fullscreen {
                diag_log(&format!("MENU_BAR {}", if fullscreen { "hide" } else { "reveal" }));
                bar.fullscreen = fullscreen;
                if fullscreen {
                    bar.hover = None;
                    if open.is_some_and(|o| o.1 == bar.window.hwnd()) {
                        self.popups.close_at(tick);
                    }
                } else if bar.slide.at >= 1.0 {
                    // Still hidden, so this look is clean whatever the capture setting.
                    bar.set_backdrop(&gpu, capture_behind(&bar.monitor, &self.config));
                    bar.drawn = None;
                    bar.show();
                }
            } else if !fullscreen && notch.is_some_and(|n| bar.window.is_above(n)) {
                bar.show();
            }
            bar.step_opening(open.filter(|o| o.1 == bar.window.hwnd()).map(|o| o.0), dt);
            if bar.slide.is_moving(fullscreen) {
                bar.slide.advance(fullscreen, dt);
                if bar.slide.at >= 1.0 && fullscreen {
                    bar.window.hide();
                    bar.glass.release_transient_textures();
                    bar.ui.clear_textures();
                    bar.backdrop = None;
                    bar.drawn = None;
                }
            }
            if bar.slide.at >= 1.0 {
                continue;
            }
            if resample && !bar.slide.is_moving(false) {
                bar.set_backdrop(&gpu, capture_behind(&bar.monitor, &self.config));
            }
            let scale = bar.monitor.scale_factor.max(1.0);
            let text = TextWidths {
                app: bar.text_width(BarItem::App, &app, self.text_rasterizer.as_mut()),
                window: bar.text_width(BarItem::Window, WINDOW_LABEL, self.text_rasterizer.as_mut()),
                clock: bar.text_width(BarItem::Clock, &clock, self.text_rasterizer.as_mut()),
            };
            let width = bar.surface_cfg.width as f32 / scale;
            let notch = notch_span(&bar.monitor, notch_space);
            let items = bar_layout(width, notch, &wanted, text);
            bar.items.clone_from(&items);
            let content = Content {
                app: app.clone(),
                logo: app_icon.map(|(tex, _)| tex),
                clock: clock.clone(),
                battery,
                wifi,
                items,
                hover: bar.hover,
                opened: bar.opening.iter().map(|(i, s)| (*i, s.at)).collect(),
                // A little further than its height, to take the lit bottom edge along. Coming back
                // it stops at the edge of the screen instead of overshooting.
                lift: bar.slide.at.max(0.0) * (bar.surface_cfg.height as f32 + 4.0 * scale),
            };
            if bar.drawn.as_ref() != Some(&content) {
                let (text, icons) = (self.text_rasterizer.as_mut(), self.icon_rasterizer.as_mut());
                bar.render(&gpu, &self.config, text, icons, app_icon.map(|(_, i)| i), content);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [BarItem; 9] = [
        BarItem::Logo,
        BarItem::App,
        BarItem::Window,
        BarItem::Tray,
        BarItem::Battery,
        BarItem::Wifi,
        BarItem::Spotlight,
        BarItem::ControlCenter,
        BarItem::Clock,
    ];
    const TEXT: TextWidths = TextWidths { app: 100.0, window: 50.0, clock: 130.0 };

    fn kinds(items: &[(BarItem, [f32; 4])]) -> Vec<BarItem> {
        items.iter().map(|(i, _)| *i).collect()
    }

    fn assert_no_overlap(items: &[(BarItem, [f32; 4])]) {
        assert!(items.windows(2).all(|p| p[0].1[0] + p[0].1[2] <= p[1].1[0]), "{items:?}");
    }

    #[test]
    fn items_clear_the_notch_and_each_other() {
        for width in [1280.0, 1920.0, 3840.0] {
            let notch = [width * 0.5 - 240.0, width * 0.5 + 240.0];
            for app in [40.0, 100.0, 900.0] {
                let items = bar_layout(width, Some(notch), &ALL, TextWidths { app, ..TEXT });
                assert_no_overlap(&items);
                for (item, r) in &items {
                    if item.on_left() {
                        assert!(r[0] + r[2] <= notch[0] - GAP);
                    } else {
                        assert!(r[0] >= notch[1] + GAP);
                    }
                }
                let clock = items.last().unwrap().1;
                assert_eq!(clock[0] + clock[2] - TEXT_PAD, width - SIDE_PAD);
            }
            assert_eq!(kinds(&bar_layout(width, Some(notch), &ALL, TEXT)), ALL);
        }
    }

    #[test]
    fn items_next_to_the_notch_give_way_first() {
        // 1024 wide leaves 256 right of the Notch: the tray and the battery go.
        let items = bar_layout(1024.0, Some([272.0, 752.0]), &ALL, TEXT);
        assert_eq!(kinds(&items), [&ALL[..3], &ALL[5..]].concat());
        // Off-center Notch near the right edge: only what always stays.
        let items = bar_layout(1024.0, Some([500.0, 980.0]), &ALL, TEXT);
        assert_eq!(kinds(&items), [&ALL[..3], &ALL[7..]].concat());
        // Near the left edge the Window menu goes and the name keeps a readable width.
        let items = bar_layout(1024.0, Some([90.0, 570.0]), &ALL, TEXT);
        assert_eq!(kinds(&items), [&ALL[..2], &ALL[3..]].concat());
        assert_eq!(items[1].1[2], NAME_MIN_W);
    }

    #[test]
    fn a_monitor_without_the_notch_has_no_gap() {
        // A long app name stops before the first item on the right instead.
        let long = TextWidths { app: 900.0, ..TEXT };
        let items = bar_layout(480.0, None, &ALL, long);
        assert_eq!(kinds(&items), [&ALL[..2], &ALL[3..]].concat());
        assert_no_overlap(&items);
        assert!(items[1].1[2] >= NAME_MIN_W);
        assert_eq!(bar_layout(1920.0, None, &ALL, long)[1].1[2], NAME_MAX_W);
    }

    #[test]
    fn the_bar_slides_out_and_back_and_can_turn_around() {
        let mut s = Slide::default();
        let mut run = |hide: bool, frames: usize| {
            for _ in 0..frames {
                if s.is_moving(hide) {
                    s.step(hide, 0.008);
                }
            }
            s.at
        };
        let part = run(true, 8);
        assert!(part > 0.05 && part < 0.95, "{part}");
        assert_eq!(run(false, 125), 0.0);
        assert_eq!(run(true, 125), 1.0);
        assert_eq!(run(false, 125), 0.0);
    }

    #[test]
    fn an_open_arrow_is_the_closed_one_upside_down() {
        let icon = || UiQuad::textured([10.0, 20.0], [16.0, 16.0], [0.0, 0.0], [1.0, 1.0], 0.0);
        let center = [18.0, 28.0];
        assert!((pop_scale(0.0) - 1.0).abs() < 1e-5 && (pop_scale(1.0) - 1.0).abs() < 1e-5);

        let mut open = icon();
        scale_quad(&mut open, center, 1.0, -1.0);
        assert_eq!((open.pos, open.size), ([10.0, 20.0], [16.0, 16.0]));
        assert_eq!((open.uv_min, open.uv_max), ([0.0, 1.0], [1.0, 0.0]));

        // Halfway it is a flat line through the middle.
        let mut half = icon();
        scale_quad(&mut half, center, 1.0, 0.0);
        assert_eq!((half.pos[1] + half.size[1] * 0.5, half.size[1]), (28.0, 1.0));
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
