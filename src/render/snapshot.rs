//! Renders the Notch, Settings, onboarding and update windows to PNG without showing them.
//!
//! `cargo test --bin neux visual_qa -- --ignored` writes to `NEUX_VISUAL_QA_DIR` (default
//! `target/visual_qa_app`). `APPDATA` points at an empty folder, so no personal data is read.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;

use windows::core::{w, Interface};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::platform::events::EventBus;
use crate::platform::media::MediaState;
use crate::platform::notifications::NotificationItem;
use crate::platform::system_hud::{self, BatteryStatus, HudEventPayload, PopupEventPayload};
use crate::render::compositor::{Align, NativeCompositor, PillRect};
use crate::render::icons::Icon;
use crate::render::motion::Motion;
use crate::platform::audio_devices::AudioOutputDevice;
use crate::platform::webcam::MirrorStatus;
use crate::render::pages::common::Ui;
use crate::render::pages::notes::NotesView;
use crate::render::pages::prayer::PrayerView;
use crate::render::pages::runtime::PagesRuntime;
use crate::render::pages::shortcuts::ShortcutStates;
use crate::render::pages::today::TodayView;
use crate::render::pages::widgets::{WidgetContent, WidgetsView};
use crate::render::pages::{peek, Peek, PeekSource};
use crate::render::quick::ask::{self, AskUi, Status};
use crate::render::quick::ocr_toast::{self, OcrToast, ToastKind};
use crate::render::quick::{clip_pill, shot_pill};
use crate::render::text_input::TextBuffer;
use crate::render::tokens::{self, GlassStyle, PillGeometry};
use crate::render::ui_compact::{draw_compact_pill, put, CompactFx, CompactViewModel, FxInput};
use crate::render::ui_expanded::{draw_expanded_notch, ExpandedViewModel, LyricWindowLine, MirrorOverlayView};
use crate::services::agenda::AgendaLine;
use crate::services::notes::NotesStore;
use crate::services::qr_share::{encode_qr, ShareSession};
use crate::services::smart_clip::ClipSuggestion;
use crate::services::store::{SettingsState, SettingsStore};
use crate::services::sys_pulse::SystemPulse;
use crate::services::updater::ReleaseInfo;

thread_local! {
    /// Last presented frame as premultiplied BGRA.
    static LAST: RefCell<Option<(u32, u32, Vec<u8>)>> = const { RefCell::new(None) };
}

/// Keep a copy of the frame `ctx` just finished. Call between `EndDraw` and `Present`.
pub fn grab(ctx: &ID2D1DeviceContext) {
    unsafe {
        let src: ID2D1Bitmap1 = ctx.GetTarget().and_then(|t| t.cast()).expect("bitmap target");
        let size = src.GetPixelSize();
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            ..Default::default()
        };
        let copy = ctx.CreateBitmap(size, None, 0, &props).expect("readback bitmap");
        copy.CopyFromBitmap(None, &src, None).expect("copy frame");
        let map = copy.Map(D2D1_MAP_OPTIONS_READ).expect("map frame");
        let row = size.width as usize * 4;
        let mut px = Vec::with_capacity(row * size.height as usize);
        for y in 0..size.height as usize {
            px.extend_from_slice(std::slice::from_raw_parts(
                map.bits.add(y * map.pitch as usize),
                row,
            ));
        }
        let _ = copy.Unmap();
        LAST.with(|l| *l.borrow_mut() = Some((size.width, size.height, px)));
    }
}

fn out_dir() -> PathBuf {
    let dir = std::env::var_os("NEUX_VISUAL_QA_DIR").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/visual_qa_app"),
        PathBuf::from,
    );
    std::fs::create_dir_all(&dir).expect("output dir");
    dir
}

/// Write the last frame over a flat backdrop and check that something was drawn.
fn save(name: &str, backdrop: [u8; 3]) {
    save_over(name, |_| backdrop);
}

/// Like [`save`], with the backdrop color of every pixel.
fn save_over(name: &str, backdrop: impl Fn(usize) -> [u8; 3]) {
    let (w, h, bgra) = LAST.with(|l| l.borrow_mut().take()).expect("a rendered frame");
    let rgba: Vec<u8> = bgra
        .chunks_exact(4)
        .enumerate()
        .flat_map(|(i, p)| {
            let backdrop = backdrop(i);
            let over = |c: u8, b: u8| c.saturating_add((b as u32 * (255 - p[3] as u32) / 255) as u8);
            [over(p[2], backdrop[0]), over(p[1], backdrop[1]), over(p[0], backdrop[2]), 255]
        })
        .collect();
    assert!(rgba.chunks_exact(4).any(|p| p != &rgba[..4]), "{name} is blank");
    neux_dock::write_rgba_png(out_dir().join(format!("{name}.png")), w, h, &rgba).expect("png");
}

/// A busy desktop: a colorful wallpaper with a white window full of text on its right side, or
/// all over when `bright`. `NEUX_VISUAL_QA_SHOWCASE` leaves a calm wallpaper for README images.
fn desktop(w: usize, h: usize, bright: bool) -> Vec<[f32; 3]> {
    let showcase = std::env::var_os("NEUX_VISUAL_QA_SHOWCASE").is_some();
    (0..w * h)
        .map(|i| {
            let (x, y) = ((i % w) as f32 / w as f32, (i / w) as f32 / h as f32);
            if showcase {
                let glow = |cx: f32, cy: f32, k: f32| (-((x - cx).powi(2) + (y - cy).powi(2)) * k).exp();
                let (teal, coral) = (glow(0.2, 0.2, 6.0), glow(0.8, 0.45, 5.0));
                return [0.1 + 0.08 * x + 0.45 * coral, 0.12 + 0.3 * teal + 0.1 * coral, 0.3 + 0.28 * teal + 0.2 * coral];
            }
            if bright && (0.36..0.44).contains(&x) && y < 0.3 {
                return [0.95, 0.35, 0.3];
            }
            if bright || x > 0.6 && y > 0.12 {
                let line = (y * 40.0) as u32 % 3 == 0 && (x * 90.0) as u32 % 7 != 0;
                return if line { [0.12; 3] } else { [0.98; 3] };
            }
            let wave = |a: f32, b: f32, c: f32| 0.3 + 0.3 * (a * x + b * y + c).sin();
            [wave(9.0, 4.0, 0.0), wave(5.0, -6.0, 2.0) * 0.8, wave(-7.0, 5.0, 4.0)]
        })
        .collect()
}

/// What the live backdrop brush makes of `desktop`: blur, saturation, veil.
fn through_glass(desktop: &[[f32; 3]], w: usize, h: usize, style: GlassStyle, light: bool) -> Vec<[f32; 3]> {
    let (sigma, saturation) = style.backdrop_blur();
    let r = (sigma * 2.5) as isize;
    let kernel: Vec<f32> = (-r..=r).map(|d| (-(d * d) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let total: f32 = kernel.iter().sum();
    let blur = |src: &[[f32; 3]], dx: isize, dy: isize| -> Vec<[f32; 3]> {
        (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as isize, (i / w) as isize);
                let mut sum = [0.0; 3];
                for (k, d) in kernel.iter().zip(-r..=r) {
                    let sx = (x + d * dx).clamp(0, w as isize - 1) as usize;
                    let sy = (y + d * dy).clamp(0, h as isize - 1) as usize;
                    for (s, c) in sum.iter_mut().zip(src[sy * w + sx]) {
                        *s += c * k / total;
                    }
                }
                sum
            })
            .collect()
    };
    blur(&blur(desktop, 1, 0), 0, 1)
        .into_iter()
        .map(|c| {
            let luma = 0.213 * c[0] + 0.715 * c[1] + 0.072 * c[2];
            let vivid = c.map(|v| (luma + (v - luma) * saturation).clamp(0.0, 1.0));
            tokens::liquid_glass::through_veil(vivid, light)
        })
        .collect()
}

/// Point every settings and data path at an empty folder.
fn isolate_app_data(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("neux-visual-qa-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp app data");
    std::env::set_var("APPDATA", &dir);
    std::env::set_var("LOCALAPPDATA", &dir);
    dir
}

const THEMES: [(&str, &str, [u8; 3]); 2] =
    [("dark", "", [44, 46, 54]), ("light", "frost", [226, 228, 234])];

fn settings_for(theme_id: &str) -> SettingsState {
    let mut s = SettingsState::default();
    s.appearance.reduced_motion = true;
    s.general.follow_windows_theme = false;
    if !theme_id.is_empty() {
        s.appearance.theme_id = theme_id.into();
    }
    s
}

/// The real thing: the live backdrop brush over a window painted with a desktop, read back from
/// the screen. Shows two small windows for a few seconds.
#[test]
#[ignore = "shows windows and writes PNGs for visual review"]
fn visual_qa_glass_live() {
    use windows::Win32::Graphics::Gdi::*;
    isolate_app_data("glass-live");
    // Screen reads need real pixels.
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    let (x, y, w, h) = (200, 500, 740i32, 170i32);
    let window = |ex: WINDOW_EX_STYLE| unsafe {
        CreateWindowExW(
            ex | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("STATIC"),
            w!("Neux glass QA"),
            WS_POPUP,
            x,
            y,
            w,
            h,
            None,
            None,
            None,
            None,
        )
        .expect("window")
    };
    let settle = |ms: u64| unsafe {
        let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        while std::time::Instant::now() < end {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    let (back, front) = (window(WINDOW_EX_STYLE(0)), window(WS_EX_NOREDIRECTIONBITMAP));
    let mut comp = NativeCompositor::new(front, w as u32, h as u32, 1.0).expect("compositor");
    comp.reduced_motion.set(true);
    let (wu, hu) = (w as usize, h as usize);
    // A colourful photo whose brightness is in the middle, where light glass is easily too white.
    let photo: Vec<[f32; 3]> = desktop(wu, hu, false)
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let (x, y) = ((i % wu) as f32 / w as f32, (i / wu) as f32 / h as f32);
            let wave = |a: f32, b: f32, c: f32| 0.62 + 0.32 * (a * x + b * y + c).sin();
            [wave(9.0, 3.0, 0.0), wave(6.0, -4.0, 2.0), wave(-8.0, 3.0, 4.0)]
        })
        .collect();
    // Eleven greys, 40 px each, to compare the system compositor with `through_veil`.
    let greys: Vec<[f32; 3]> = (0..wu * hu)
        .map(|i| [(((i % wu) as f32 - 150.0) / 40.0).floor().clamp(0.0, 10.0) / 10.0; 3])
        .collect();
    let desktops = [
        ("page", desktop(wu, hu, true)),
        ("photo", photo),
        ("dusk", desktop(wu, hu, false)),
        ("greys_light", greys.clone()),
        ("greys_dark", greys),
    ];
    unsafe {
        let _ = ShowWindow(back, SW_SHOWNOACTIVATE);
        let _ = ShowWindow(front, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(front, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    settle(300);
    for (name, wallpaper) in &desktops {
        let bgra: Vec<u8> = wallpaper
            .iter()
            .flat_map(|c| [c[2], c[1], c[0], 1.0].map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8))
            .collect();
        unsafe {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let dc = GetDC(back);
            let px = bgra.as_ptr().cast();
            StretchDIBits(dc, 0, 0, w, h, 0, 0, w, h, Some(px), &info, DIB_RGB_COLORS, SRCCOPY);
            ReleaseDC(back, dc);
        }
        let over_light =
            neux_dock::themes::backdrop_is_light(&bgra, w as u32, h as u32, [0.2, 0.0, 0.6, 0.7], None);
        let over_light = if name.starts_with("greys") { *name == "greys_light" } else { over_light };
        comp.glass_over_light.set(Some(over_light));
        let theme = comp.notch_theme(&settings_for("").appearance);
        let pill = PillRect::centered(440.0, 120.0, 26.0, 0.0, true);
        for (style, tint) in [(GlassStyle::Regular, 85), (GlassStyle::Clear, 0), (GlassStyle::Clear, 100)] {
            assert!(comp.update_glass_backdrop(&pill, true, style, theme.is_light), "glass brush");
            comp.begin_frame();
            comp.draw_pill_shell(&pill, true, style, tint, &theme, None, true);
            comp.end_frame().expect("frame");
            settle(250);
            let (sw, sh, px) = neux_dock::preview::capture_screen_region_bgra(x, y, w, h, 1).expect("screen");
            let rgba: Vec<u8> = px.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
            if name.starts_with("greys") && tint == 0 {
                for step in 0..=10 {
                    let grey = step as f32 / 10.0;
                    let [veiled, ..] = tokens::liquid_glass::through_veil([grey; 3], theme.is_light);
                    let want = veiled + (1.0 - veiled) * theme.frost_alpha_clear;
                    let seen = px[(80 * wu + 170 + step * 40) * 4] as f32 / 255.0;
                    assert!((seen - want).abs() < 0.03, "{name} {grey}: {seen:.3}, not {want:.3}");
                }
            }
            let file = format!("live_{name}_{}_{tint}.png", style.as_str());
            neux_dock::write_rgba_png(out_dir().join(file), sw, sh, &rgba).expect("png");
        }
    }
    drop(comp);
    unsafe {
        let _ = DestroyWindow(front);
        let _ = DestroyWindow(back);
    }
}
#[test]
#[ignore = "writes PNGs for visual review"]
fn visual_qa_notch() {
    let dir = isolate_app_data("notch");
    // `NEUX_VISUAL_QA_SCALE=1` renders at 100% DPI.
    let scale: f32 =
        std::env::var("NEUX_VISUAL_QA_SCALE").ok().and_then(|s| s.parse().ok()).unwrap_or(1.5);
    let (w, h) = ((740.0 * scale) as u32, (320.0 * scale) as u32);
    let hwnd: HWND = unsafe {
        CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!("Neux visual QA"),
            WS_POPUP,
            0,
            0,
            w as i32,
            h as i32,
            None,
            None,
            None,
            None,
        )
    }
    .expect("hidden window");
    let mut comp = NativeCompositor::new(hwnd, w, h, scale).expect("compositor");
    comp.reduced_motion.set(true);

    let media = MediaState {
        title: "Midnight City".into(),
        artist: "M83".into(),
        album: "Hurry Up, We're Dreaming".into(),
        playing: true,
        position_ms: 102_000,
        duration_ms: 235_000,
        has_session: true,
        ..Default::default()
    };
    let battery = BatteryStatus { percent: 82, has_battery: true, ..Default::default() };
    let now = chrono::Local::now().naive_local().and_utc().timestamp();
    let mut notes = NotesStore::default();
    for text in ["Beli kopi dan roti untuk rapat besok pagi", "Ide: tema musim hujan", "Nomor resi JX-2041"] {
        notes.add(text.into());
    }
    let pages: Vec<String> =
        ["music", "shortcuts", "shelf", "notes", "pomodoro", "todo", "water", "today", "widgets", "prayer"]
            .map(String::from)
            .to_vec();

    let qr = ShareSession {
        url: "http://192.168.1.20:8080/s/a1b2c3".into(),
        qr: encode_qr("http://192.168.1.20:8080/s/a1b2c3").expect("qr"),
        filename: "Laporan penjualan Desember.pdf".into(),
        file_size: 1_200_000,
        expires_at: std::time::Instant::now() + std::time::Duration::from_secs(600),
        stop_tx: None,
    };
    let outputs = [("Speakers (Realtek Audio)", true), ("AirPods Pro", false), ("DELL U2723QE", false)]
        .map(|(n, d)| AudioOutputDevice { id: n.into(), name: n.into(), is_default: d });

    // The live blur runs in the system compositor; make sure it accepts the effect graph.
    let pill = PillRect::centered(300.0, 40.0, 18.0, 0.0, true);
    for style in [GlassStyle::Regular, GlassStyle::Clear] {
        assert!(comp.update_glass_backdrop(&pill, true, style, false), "{style:?} glass brush");
    }
    let comp = comp;

    // The same theme over a dark and a bright desktop: the glass picks its own ink.
    let glass_themes = [("glass", "", [0; 3]), ("glass_light", "", [0; 3])];
    // `NEUX_VISUAL_QA_THEME` renders one theme, so the four can run side by side.
    let only = std::env::var("NEUX_VISUAL_QA_THEME").ok();
    let wanted = |t: &(&str, &str, [u8; 3])| only.as_deref().is_none_or(|o| o == t.0);
    for (theme_name, theme_id, backdrop) in THEMES.into_iter().chain(glass_themes).filter(wanted) {
        let settings = settings_for(theme_id);
        let glass = theme_name.starts_with("glass");
        let wallpaper = desktop(w as usize, h as usize, theme_name == "glass_light");
        comp.glass_over_light.set(glass.then(|| {
            let bgra: Vec<u8> = wallpaper
                .iter()
                .flat_map(|c| [c[2], c[1], c[0], 1.0].map(|v| (v * 255.0) as u8))
                .collect();
            // The part behind the expanded card.
            neux_dock::themes::backdrop_is_light(&bgra, w, h, [0.15, 0.0, 0.7, 0.7], None)
        }));
        let theme = comp.notch_theme(&settings.appearance);
        assert_eq!(theme.is_light, theme_name.ends_with("light"), "{theme_name} ink");
        let style = GlassStyle::parse(&settings.appearance.glass_style);
        let behind = if glass {
            through_glass(&wallpaper, w as usize, h as usize, style, theme.is_light)
        } else {
            Vec::new()
        };
        // Coverage of the shell, where the desktop is seen through the glass.
        let mask = RefCell::new(Vec::new());
        let save = |name: &str| {
            if !glass {
                return save(name, backdrop);
            }
            let mask = mask.borrow();
            save_over(name, |i| {
                let m = mask[i];
                std::array::from_fn(|c| ((wallpaper[i][c] * (1.0 - m) + behind[i][c] * m) * 255.0) as u8)
            });
        };
        let mut rt = PagesRuntime::new(&settings);
        if rt.todo.progress_today(now).1 == 0 {
            for t in ["Kirim laporan mingguan 15:00", "Telepon tukang ledeng", "Perpanjang domain"] {
                rt.todo.add(t, now);
            }
        }
        let shell = |geom: PillGeometry| {
            let g = geom.for_style(true);
            let pill = PillRect::centered(g.width, g.height, g.corner_radius, 0.0, true);
            if glass {
                comp.begin_frame();
                comp.draw_pill_shell(&pill, false, style, 0, &theme, None, true);
                comp.end_frame().expect("mask");
                let (_, _, px) = LAST.with(|l| l.borrow_mut().take()).expect("mask frame");
                *mask.borrow_mut() = px.chunks_exact(4).map(|p| p[3] as f32 / 255.0).collect();
            }
            comp.begin_frame();
            comp.draw_pill_shell(&pill, glass, style, settings.appearance.glass_tint, &theme, None, true);
            pill
        };

        let hud = HudEventPayload {
            kind: "volume".into(),
            value: 0.62,
            muted: None,
            active: None,
            label: None,
            at_bound: None,
        };
        let popup = |kind: &str, title: &str, subtitle: &str, level, state: &str| PopupEventPayload {
            kind: kind.into(),
            title: title.into(),
            subtitle: subtitle.into(),
            level,
            state: state.into(),
        };
        let prayer = system_hud::prayer_card_payload("Maghrib", "18:05", true);
        let charging = system_hud::preview_charging_card(82);
        let buds = popup("bluetooth", "AirPods Pro", "Connected", Some(64), "connected");
        let wifi = popup("wifi", "Wi-Fi", "Rumah 5G", None, "connected");
        let noon = system_hud::prayer_card_payload("Dzuhur", "11:50", false);
        let bell = popup("notification", "Mail", "Rapat dipindah", None, "mail");
        let states = [
            ("compact_idle", tokens::PILL_COMPACT_IDLE, false, None, None),
            ("compact_music", tokens::PILL_COMPACT_MEDIA, true, None, None),
            ("compact_volume", tokens::PILL_HUD, false, Some(&hud), None),
            ("popup_prayer", tokens::PILL_POPUP_CARD, false, None, Some(&prayer)),
            ("popup_charging", tokens::PILL_POPUP_CARD, false, None, Some(&charging)),
            ("popup_bluetooth", tokens::PILL_POPUP_CARD, false, None, Some(&buds)),
            ("popup_wifi", tokens::PILL_POPUP, false, None, Some(&wifi)),
            ("popup_noon", tokens::PILL_POPUP_CARD, false, None, Some(&noon)),
            ("popup_bell", tokens::PILL_POPUP, false, None, Some(&bell)),
        ];
        // Every state at rest, then the alert cards at a few moments of their animation.
        let moments: &[f32] =
            if std::env::var_os("NEUX_VISUAL_QA_STILL").is_some() { &[] } else { &[0.1, 0.25, 0.45, 0.8, 1.3, 2.5] };
        let moving = states.iter().filter(|s| s.4.is_some());
        let frames = states
            .iter()
            .map(|s| (*s, None))
            .chain(moving.flat_map(|s| moments.iter().map(|m| (*s, Some(*m)))));
        let mut clock = 0.0;
        for ((name, geom, playing, active_hud, active_popup), moment) in frames {
            comp.reduced_motion.set(moment.is_none());
            clock += 10.0;
            let media = MediaState { playing, has_session: playing, ..media.clone() };
            let mut motion = Motion::new();
            motion.configure(moment.is_none(), false);
            let input = |popup| FxInput {
                hud: active_hud.is_some(),
                popup,
                music: playing,
                minimal: false,
                playing,
                display: "",
                t: 1.0,
                art_accent: Some(theme.accent),
                pulse: None,
            };
            let mut fx = CompactFx::compute(&mut motion, &input(active_popup.is_some() && moment.is_none()));
            if let Some(m) = moment {
                CompactFx::compute(&mut motion, &input(true));
                (0..(m * 100.0) as u32).for_each(|_| motion.step(0.01));
                fx = CompactFx::compute(&mut motion, &input(true));
            }
            let mut vm = CompactViewModel {
                settings: &settings,
                media: &media,
                battery: &battery,
                active_hud,
                active_popup,
                hud_level_anim: 62.0,
                synced_lyric_line: Some(&media.title),
                clock_text: "17:20",
                date_text: "Rab 16 Des",
                anim_time_secs: clock,
                opacity: 1.0,
                ring_progress: None,
                focus_label: None,
                idle_progress: None,
                sys_pulse_text: None,
                mood_w: None,
                caffeine_active: false,
                mascot_idle: false,
                pointer_inside: false,
                mascot_gaze: (0.0, 0.0),
                mascot_reaction: None,
                fx: &fx,
            };
            // Frames up to the moment keep the card's clock running; only the last one is kept.
            let end = clock + moment.unwrap_or(0.0);
            while vm.anim_time_secs < end - 0.01 {
                draw_compact_pill(&comp, &shell(geom), &vm, None);
                comp.end_frame().expect("frame");
                vm.anim_time_secs = (vm.anim_time_secs + 0.2).min(end);
            }
            draw_compact_pill(&comp, &shell(geom), &vm, None);
            comp.end_frame().expect("frame");
            save(&match moment {
                Some(m) => format!("anim_{theme_name}_{name}_{:03}", (m * 100.0) as u32),
                None => format!("notch_{theme_name}_{name}"),
            });
        }
        comp.reduced_motion.set(true);

        {
            let peek = Peek {
                source: PeekSource::Task(1, crate::services::todo::ReminderKind::Start),
                title: "Kirim laporan mingguan".into(),
                subtitle: "15:00".into(),
                shown_at: None,
                url: None,
            };
            let pill = shell(tokens::PILL_PEEK);
            let mut motion = Motion::new();
            motion.configure(true, false);
            comp.with_light_ink_remap(theme.is_light, || peek::draw(&comp, &mut motion, &pill, &peek, None, 1.0));
            comp.end_frame().expect("frame");
            save(&format!("notch_{theme_name}_peek"));
            comp.reduced_motion.set(false);
            for &m in moments {
                let shown_at = std::time::Instant::now().checked_sub(std::time::Duration::from_secs_f32(m));
                let peek = Peek { shown_at, ..peek.clone() };
                shell(tokens::PILL_PEEK);
                comp.with_light_ink_remap(theme.is_light, || peek::draw(&comp, &mut motion, &pill, &peek, None, 1.0));
                comp.end_frame().expect("frame");
                save(&format!("anim_{theme_name}_peek_{:03}", (m * 100.0) as u32));
            }
            // Sliding out through the top edge, and the overshoot on the way back.
            for hide in [0.0, 0.25, 0.5, 0.7, -0.05].into_iter().filter(|_| !glass && !moments.is_empty()) {
                let pill = pill.tucked(hide);
                comp.begin_frame();
                comp.draw_pill_shell(&pill, false, style, settings.appearance.glass_tint, &theme, None, true);
                let peek = Peek { shown_at: None, ..peek.clone() };
                comp.with_light_ink_remap(theme.is_light, || peek::draw(&comp, &mut motion, &pill, &peek, None, (1.0 - hide).min(1.0)));
                comp.end_frame().expect("frame");
                save(&format!("anim_{theme_name}_hide_{:03}", (hide * 100.0) as i32));
            }
            comp.reduced_motion.set(true);

            use crate::render::call::{self, CallView};
            for (name, geom, muted, warning) in [
                ("live", tokens::PILL_CALL, false, None),
                ("muted", tokens::PILL_CALL, true, None),
                ("warning", tokens::PILL_CALL, true, Some(("Kamu masih mute", 1.0))),
                ("strip", tokens::PILL_EXPANDED, false, None),
            ] {
                let pill = shell(geom);
                let mut motion = Motion::new();
                motion.configure(true, false);
                let view = CallView { secs: 754, muted, warning, balance: Some(60) };
                comp.with_light_ink_remap(theme.is_light, || {
                    if name == "strip" {
                        call::draw_strip(&comp, &mut motion, &pill, &view, None, 1.0);
                    } else {
                        let mut beside = pill;
                        beside.width -= call::MIC_SLOT;
                        call::draw_mic(&comp, &mut motion, &pill, muted, None, 1.0);
                        call::draw_compact(&comp, &beside, &view, 1.0);
                    }
                });
                comp.end_frame().expect("frame");
                save(&format!("notch_{theme_name}_call_{name}"));
            }

            // The other small cards that carry buttons, and symbols inside a line of text.
            let card = |name: &str, draw: &mut dyn FnMut(&PillRect, &mut Motion)| {
                let pill = shell(tokens::PILL_PEEK);
                let mut motion = Motion::new();
                motion.configure(true, false);
                comp.with_light_ink_remap(theme.is_light, || draw(&pill, &mut motion));
                comp.end_frame().expect("frame");
                save(&format!("notch_{theme_name}_card_{name}"));
            };
            for (name, source, url) in [
                ("water", PeekSource::Water, None),
                ("meeting", PeekSource::Meeting, Some("https://example.invalid".to_string())),
                ("focus", PeekSource::Focus, None),
                ("summary", PeekSource::FocusSummary, None),
                ("call", PeekSource::CallSummary, None),
            ] {
                let peek = Peek { source, title: peek::header_for(source).into(), url, ..peek.clone() };
                let mut over = None;
                card(name, &mut |pill, m| {
                    let r = peek::draw(&comp, m, pill, &peek, None, 1.0)[0].1;
                    over = Some(((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5));
                });
                // The pointer rests on the first button, which shows its hint.
                card(&format!("{name}_hint"), &mut |pill, m| {
                    peek::draw(&comp, m, pill, &peek, over, 1.0);
                });
            }
            for (name, sugg) in [
                ("clip_url", ClipSuggestion::Url("https://github.com".into())),
                ("clip_rate", ClipSuggestion::Currency { amount: 100.0, from: "USD".into(), to: "IDR".into() }),
                ("clip_todo", ClipSuggestion::Todo("Call @14:30".into())),
            ] {
                let mut clip = clip_pill::ClipPill::new(1, sugg);
                card(name, &mut |pill, m| clip_pill::draw(&comp, m, pill, &mut clip, None, 1.0));
            }
            let toast = OcrToast::new(ToastKind::Done { text: "Rapat jam tiga sore".into() });
            card("ocr", &mut |pill, m| {
                ocr_toast::draw(&comp, m, pill, &toast, None, 1.0);
            });
            let img = shot_pill::ShotImage { bgra: Arc::new([200, 140, 60, 255].repeat(32 * 18)), w: 32, h: 18 };
            let mut shot = shot_pill::ShotPill::new(img);
            card("shot", &mut |pill, m| shot_pill::draw(&comp, m, pill, &mut shot, None, 1.0));
            card("symbols", &mut |pill, _| {
                let cy = pill.top + pill.height * 0.5;
                let span = (pill.left + 12.0, pill.right() - 12.0);
                let ink = tokens::colors::TEXT_PRIMARY;
                put(&comp, "\u{266A}", tokens::TextStyle::Compact, span, cy, ink, 1.0, Align::Leading, false);
                put(&comp, "CPU 18% \u{00B7} \u{2193}1.2 MB/s", tokens::TextStyle::Caption, span, cy, ink, 1.0, Align::Center, true);
            });
        }
        for (name, translate, text, status) in [
            ("ask", false, "", Status::Idle),
            ("ask_reply", false, "", Status::Reply("Kopi tubruk diseduh langsung di cangkir. Tuang air panas, aduk, lalu tunggu empat menit sampai ampasnya turun.".into())),
            ("ask_translate", true, "Selamat pagi, apa kabar?", Status::Reply("Good morning, how are you?".into())),
        ] {
            let mut a = AskUi::new(None, "id", "en");
            a.translate = translate;
            text.chars().for_each(|c| {
                a.input.insert(c);
            });
            a.status = status;
            let pill = shell(PillGeometry { height: tokens::ASK_PANEL_H, ..tokens::PILL_EXPANDED });
            let fx = RefCell::new(Motion::new());
            fx.borrow_mut().configure(true, false);
            let ui = Ui { fx: &fx, hover: None, press: None };
            comp.with_light_ink_remap(theme.is_light, || unsafe {
                ask::draw(&comp, &pill, &a, true, &ui, 1.0, 1.0, theme.accent)
            });
            comp.end_frame().expect("frame");
            save(&format!("notch_{theme_name}_{name}"));
        }

        // Every page, then the overlays that cover a page.
        let overlays = [(0, "over_audio"), (0, "over_mirror"), (0, "over_qr"), (7, "over_dock")];
        let shots = pages.iter().map(String::as_str).enumerate().chain(overlays);
        for (idx, shot) in shots {
            let id = &pages[idx];
            let lyrics = id == "music" && !shot.starts_with("over");
            let dock = if shot == "over_dock" { 1.0 } else { 0.0 };
            let pill = shell(PillGeometry {
                width: if lyrics { tokens::PILL_EXPANDED_LYRICS_W } else { tokens::PILL_EXPANDED.width },
                height: tokens::page_height(id),
                ..tokens::PILL_EXPANDED
            });
            let line = |primary| Some(LyricWindowLine { primary, secondary: None });
            let fx = RefCell::new(Motion::new());
            fx.borrow_mut().configure(true, false);
            let input = TextBuffer::default();
            let dots: Vec<f32> = (0..pages.len()).map(|i| (i == idx) as u8 as f32).collect();
            let vm = ExpandedViewModel {
                settings: &settings,
                media: &media,
                position_ms: media.position_ms,
                lyric_lines: [
                    line("Waiting for a ride in the dark"),
                    line("The night city grows"),
                    line("Look and see her eyes, they glow"),
                ],
                plain_lyrics: Vec::new(),
                visible_pages: &pages,
                active_page_idx: idx,
                // Resting on an icon also shows its name.
                hover_logical: (dock > 0.0).then(|| (pill.left + pill.width * 0.5 + 72.0, pill.bottom() - 16.0)),
                opacity: 1.0,
                outgoing: None,
                dot_stretch: &dots,
                indicator_hover: 0.0,
                dock_t: dock,
                dock_icons: &vec![dock; pages.len()],
                play_morph: 1.0,
                shelf_items: &[],
                clip_items: &[],
                shelf_tab: 0,
                clipboard_enabled: true,
                drop_active: false,
                pages: &rt.view(false),
                today_view: (id == "today").then(|| TodayView {
                    notifications: vec![NotificationItem {
                        id: "1".into(),
                        app_name: "Mail".into(),
                        title: "Tim Desain".into(),
                        body: "Rapat dipindah ke jam empat sore".into(),
                        timestamp: now,
                    }],
                    feed_enabled: true,
                    access_denied: false,
                    agenda: vec![AgendaLine {
                        day: "Hari ini".into(),
                        time: "16:00".into(),
                        title: "Tinjau rilis".into(),
                    }],
                }),
                widgets_view: (id == "widgets").then(|| WidgetsView {
                    slots: [
                        WidgetContent {
                            title: "Weather",
                            big: "29\u{00B0}".into(),
                            sub: "Cerah berawan".into(),
                            glow: None,
                            icon: Icon::Sparkle,
                        },
                        WidgetContent {
                            title: "Focus",
                            big: "50 min".into(),
                            sub: "2 sesi".into(),
                            glow: None,
                            icon: Icon::Timer,
                        },
                    ],
                    sys_pulse: SystemPulse {
                        cpu_pct: 22.0,
                        ram_pct: 58.0,
                        ram_used_gb: 9.2,
                        ram_total_gb: 16.0,
                        net_down_kbps: 1200.0,
                        net_up_kbps: 90.0,
                    },
                }),
                prayer_view: (id == "prayer").then(|| PrayerView {
                    enabled: true,
                    header: "Jakarta - KEMENAG".into(),
                    rows: [
                        ("Subuh", "04:10"),
                        ("Dzuhur", "11:50"),
                        ("Ashar", "15:15"),
                        ("Maghrib", "18:05"),
                        ("Isya", "19:20"),
                    ]
                    .map(|(n, t)| (n.to_string(), t.to_string())),
                    highlight: Some(3),
                    countdown: "45m".into(),
                    past_until: 3,
                    next_name: "Maghrib".into(),
                    next_in: "45m".into(),
                }),
                icons: &comp.icon_bitmaps,
                fx: &fx,
                press: None,
                accent: theme.accent,
                lyric_t: 1.0,
                time_secs: 1.0,
                marquee_secs: 0.0,
                list_scroll: 0,
                battery: &battery,
                clock_text: "17:20",
                header_date: "Rab 16 Des 2026",
                music_lyrics_open: lyrics,
                music_muted: false,
                notes_view: (id == "notes").then(|| NotesView {
                    items: notes.items(),
                    selected_idx: 0,
                    input: &input,
                    input_focused: false,
                }),
                audio_picker_open: shot == "over_audio",
                audio_devices: &outputs,
                mirror_overlay: (shot == "over_mirror").then_some(MirrorOverlayView {
                    status: &MirrorStatus::Starting,
                    frame_bmp: None,
                    frame_size: None,
                }),
                qr_overlay: (shot == "over_qr").then_some(&qr),
                shortcut_states: ShortcutStates::default(),
            };
            draw_expanded_notch(&comp, &pill, &vm, None);
            comp.end_frame().expect("frame");
            save(&format!("notch_{theme_name}_{shot}"));
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
#[ignore = "writes PNGs for visual review"]
fn visual_qa_windows() {
    let dir = isolate_app_data("windows");
    for (theme_name, theme_id, backdrop) in THEMES {
        let path = dir.join(format!("{theme_name}.json"));
        std::fs::write(&path, serde_json::to_vec(&settings_for(theme_id)).unwrap()).unwrap();
        // Windows are thread-local singletons, so each theme gets its own thread.
        std::thread::spawn(move || {
            // The app does this at startup; the logo decoder needs it.
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            let store = Arc::new(SettingsStore::open_at(path));
            crate::settings_window::open(store.clone(), EventBus::new()).expect("settings");
            crate::settings_window::render_sections_for_test(|s| {
                save(&format!("settings_{theme_name}_{}", s.to_lowercase()), backdrop)
            });
            crate::onboarding::open(store.clone(), EventBus::new(), None).expect("onboarding");
            crate::onboarding::render_steps_for_test(|s| {
                save(&format!("onboarding_{theme_name}_{s}"), backdrop)
            });
            let release = ReleaseInfo {
                version: "9.9.9".into(),
                tag_name: "v9.9.9".into(),
                html_url: "https://example.invalid".into(),
                installer_url: None,
                installer_sha256: None,
                portable_url: None,
                portable_sha256: None,
                prerelease: false,
                body: "## New\n- One glass material for every popup\n- Readable light themes".into(),
            };
            crate::update_popup::open_or_focus(release, store, EventBus::new());
            crate::update_popup::render_for_test();
            save(&format!("update_{theme_name}"), backdrop);
        })
        .join()
        .expect("window render");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Raw RGBA frames into numbered PNGs. ffmpeg compresses them; our own writer only stores.
fn png_sequence(dir: PathBuf, w: u32, h: u32, first: usize) -> std::process::Child {
    std::fs::create_dir_all(&dir).expect("sequence dir");
    std::process::Command::new("ffmpeg")
        .args(["-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgba", "-framerate", "60"])
        .args(["-s", &format!("{w}x{h}"), "-i", "-", "-start_number", &first.to_string()])
        .arg(dir.join("%04d.png"))
        .stdin(std::process::Stdio::piped())
        .spawn()
        .expect("ffmpeg on PATH")
}

/// The Notch for the promo video: the frame recipe of `render_frame` on a fixed clock, with alpha.
/// `NEUX_PROMO_DIR` holds `notch-{dark,light}.bgra` (the wallpaper behind the canvas) and `cover.png`.
#[test]
#[ignore = "writes the promo video's Notch frames"]
fn promo_frames() {
    use crate::render::compositor::LayerFx;
    use crate::render::motion::{liquid_offsets, MotionPreset, LIQUID_BLUR};
    use crate::render::spring::{NotchSprings, SpringPreset};
    use crate::render::ui_compact::{album_accent, compact_lyric_display, COMPACT_LYRIC_CHROME_W};
    use std::io::Write;

    let Some(io) = std::env::var_os("NEUX_PROMO_DIR").map(PathBuf::from) else { return };
    let dir = isolate_app_data("promo");
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    const FPS: usize = 60;
    const DT: f32 = 1.0 / FPS as f32;
    let scale = 3.0f32;
    let (w, h) = ((740.0 * scale) as u32, (320.0 * scale) as u32);
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW, w!("STATIC"), w!("Neux promo"), WS_POPUP,
            0, 0, w as i32, h as i32, None, None, None, None,
        )
    }
    .expect("hidden window");
    let mut comp = NativeCompositor::new(hwnd, w, h, scale).expect("compositor");

    let mut settings = settings_for("");
    settings.appearance.reduced_motion = false;
    settings.music.show_lyrics = true;
    settings.music.compact_lyrics = true;
    let style = GlassStyle::parse(&settings.appearance.glass_style);
    let cover = std::fs::read(io.join("cover.png")).expect("cover.png");
    let art = comp.resolve_album_art(Some("promo"), Some(&cover));
    assert!(art.is_some(), "cover decodes");
    let accent = album_accent(&comp, Some("promo"), Some(&cover));

    let lyrics = [
        "Lampu kota mulai menyala",
        "Kita pulang lewat jalan lama",
        "Hujan reda, jendela terbuka",
        "Malam ini belum mau selesai",
        "Pelan-pelan, tak usah tergesa",
        "Masih ada satu lagu lagi",
    ];
    // Seconds at which each line starts; the soundtrack runs at 120 BPM.
    let cues = [3.5f32, 5.5, 7.0, 8.5, 10.0, 12.0, 14.0, 16.0, 18.0, 20.0, 22.0, 24.0, 26.0];
    let file = crate::platform::shelf::ShelfItem {
        id: "1".into(), kind: "file".into(), name: "Menu Kafe.pdf".into(), path: "Menu Kafe.pdf".into(),
        size_bytes: 1_840_000, icon_hash: None, preview: None, added_at: 0,
    };
    let url = "http://192.168.1.20:8080/s/k7m2/Menu%20Kafe.pdf";
    let qr = ShareSession {
        url: url.into(), qr: encode_qr(url).expect("qr"), filename: "Menu Kafe.pdf".into(), file_size: 1_840_000,
        expires_at: std::time::Instant::now() + std::time::Duration::from_secs(36_000), stop_tx: None,
    };
    let battery = BatteryStatus { percent: 82, has_battery: true, ..Default::default() };
    let pages: Vec<String> =
        ["music", "shortcuts", "shelf", "notes", "pomodoro", "todo", "water", "today", "widgets", "prayer"]
            .map(String::from).to_vec();
    let rt = PagesRuntime::new(&settings);

    for (name, light, first, last) in [("dark", false, 0.0f32, 24.8f32), ("light", true, 23.4, 27.6)] {
        comp.glass_over_light.set(Some(light));
        let theme = comp.notch_theme(&settings.appearance);
        assert_eq!(theme.is_light, light);
        let bgra = std::fs::read(io.join(format!("notch-{name}.bgra"))).expect("wallpaper");
        assert_eq!(bgra.len(), (w * h * 4) as usize);
        let desk: Vec<[f32; 3]> =
            bgra.chunks_exact(4).map(|p| [p[2], p[1], p[0]].map(|v| v as f32 / 255.0)).collect();
        let behind = through_glass(&desk, w as usize, h as usize, style, light);
        let accent = accent.unwrap_or(theme.accent);
        let mut out = png_sequence(io.join(format!("notch-{name}")), w, h, (first * FPS as f32).round() as usize);
        let mut sink = out.stdin.take().expect("ffmpeg stdin");
        let mut rgba = vec![0u8; (w * h * 4) as usize];

        let idle = tokens::PILL_COMPACT_IDLE.for_style(true);
        let mut springs = NotchSprings::new(idle, 0.0);
        let mut motion = Motion::new();
        motion.snap("hide", 1.0);
        let ctl = RefCell::new(Motion::new());
        let (mut mode, mut target_w, mut target_h) = (1u8, idle.width, idle.height);
        let (mut layout_key, mut lyric_key) = (1u8, usize::MAX);
        let mut printed = false;

        for f in 0..(last * FPS as f32).round() as usize {
            let t = f as f32 * DT;
            let within = |a: f32, b: f32| (a..b).contains(&t);
            let playing = t >= 3.0;
            let music_open = within(5.0, 9.8);
            let shelf_open = within(11.2, 16.0);
            let expanded = music_open || shelf_open;
            let drop_active = within(11.2, 12.0);
            let has_file = t >= 12.0;
            let sharing = within(12.9, 16.0);
            let page = if t < 10.5 { 0 } else { 2 };
            let line = cues.iter().rposition(|c| t >= *c);
            let words = |i: usize| lyrics[i % lyrics.len()];

            let media = MediaState {
                title: "Lampu Kota".into(), artist: "Nara Hilir".into(), album: "Jalan Malam".into(),
                playing, has_session: playing, duration_ms: 214_000,
                position_ms: 48_000 + ((t - 3.0).max(0.0) * 1000.0) as u64,
                ..Default::default()
            };
            let shown = compact_lyric_display(true, true, line.map(words), &media.title);

            // `compute_target_mode_and_pill` for the states this film visits.
            let geom = if expanded {
                PillGeometry {
                    width: if page == 0 { tokens::PILL_EXPANDED_LYRICS_W } else { tokens::PILL_EXPANDED.width },
                    height: if sharing { 212.0 } else { tokens::page_height(&pages[page]) },
                    ..tokens::PILL_EXPANDED
                }
            } else if playing {
                let text = comp.measure_text(shown, tokens::TextStyle::Compact, false);
                PillGeometry {
                    width: tokens::lyric_mode_width(text, COMPACT_LYRIC_CHROME_W),
                    ..tokens::PILL_COMPACT_LYRICS
                }
            } else {
                tokens::PILL_COMPACT_IDLE
            }
            .for_style(true);
            let next = if expanded { 6 } else if playing { 0 } else { 1 };
            if next != mode || (geom.width - target_w).abs() > 0.5 || (geom.height - target_h).abs() > 0.5 {
                springs.transition_to(geom, next == 6, 0.0, SpringPreset::for_transition(mode, next));
                (mode, target_w, target_h) = (next, geom.width, geom.height);
            }
            springs.step(DT, false, false);
            motion.configure(false, false);
            comp.reduced_motion.set(false);
            let key = if expanded { u8::MAX } else { next };
            if key != layout_key {
                motion.snap("liquid", if key != u8::MAX && layout_key != u8::MAX { 0.0 } else { 1.0 });
                layout_key = key;
            }
            motion.spring("hide", if within(1.0, 26.7) { 0.0 } else { 1.0 }, if t < 26.7 { MotionPreset::Bump } else { MotionPreset::Page });
            let liquid = motion.spring("liquid", 1.0, MotionPreset::Content).clamp(0.0, 1.0);
            motion.step(DT);
            ctl.borrow_mut().configure(false, false);
            ctl.borrow_mut().step(DT);
            let bump = motion.spring("bump", within(4.75, 5.0) as u8 as f32, MotionPreset::Bump);

            let hide = motion.value("hide");
            let (ldw, ldh) = if expanded { (0.0, 0.0) } else { liquid_offsets(liquid) };
            let pill = PillRect::centered(
                springs.width.value * (1.0 + ldw) + tokens::BUMP_DW * bump,
                springs.height.value * (1.0 + ldh) + tokens::BUMP_DH * bump,
                springs.corner_radius.value,
                springs.top_offset.value,
                true,
            )
            .tucked(hide);
            let present = (1.0 - hide).clamp(0.0, 1.0);
            let expand_t = springs.expand_t();
            let compact_a = (1.0 - expand_t * 1.8).clamp(0.0, 1.0) * present;
            let expanded_a = ((expand_t - 0.35) / 0.65).clamp(0.0, 1.0) * present;

            comp.begin_frame();
            comp.draw_pill_shell(&pill, false, style, 0, &theme, None, false);
            comp.end_frame().expect("mask");
            let (_, _, mask) = LAST.with(|l| l.borrow_mut().take()).expect("mask");

            comp.begin_frame();
            comp.draw_pill_shell(&pill, true, style, settings.appearance.glass_tint, &theme, None, false);
            let glow = if page == 0 && expanded_a > 0.05 { expanded_a } else if playing { compact_a } else { 0.0 };
            if playing && glow > 0.01 {
                comp.draw_pill_ambient_glow(&pill, accent, tokens::AMBIENT_GLOW_ALPHA * glow);
            }
            let musical = playing && !(expanded && page == 2);
            comp.draw_pill_rim_glow(&pill, if musical { accent.with_alpha(0.30) } else { theme.neutral_rim });
            let cx = pill.left + pill.width * 0.5;
            if compact_a > 0.02 {
                let fx = CompactFx::compute(&mut motion, &FxInput {
                    hud: false, popup: false, music: playing, minimal: false, playing,
                    display: if playing { shown } else { "" }, t, art_accent: Some(accent), pulse: None,
                });
                let vm = CompactViewModel {
                    settings: &settings, media: &media, battery: &battery, active_hud: None, active_popup: None,
                    hud_level_anim: 0.0, synced_lyric_line: Some(shown), clock_text: "19:20",
                    date_text: "Sab 26 Des", anim_time_secs: t, opacity: compact_a, ring_progress: None,
                    focus_label: None,
                    idle_progress: playing.then(|| (media.position_ms as f32 / media.duration_ms as f32, accent)),
                    sys_pulse_text: None, mood_w: None, caffeine_active: false, mascot_idle: false,
                    pointer_inside: false, mascot_gaze: (0.0, 0.0), mascot_reaction: None, fx: &fx,
                };
                let (e, lq) = (1.0 - compact_a, 1.0 - liquid);
                let layer = LayerFx::new(1.0 - 0.5 * lq, 1.0 - 0.08 * e, (0.0, 0.0), LIQUID_BLUR * e.max(lq),
                    (cx, pill.top + pill.height * 0.5));
                comp.with_layer(layer, |c| draw_compact_pill(c, &pill, &vm, art.as_ref()));
            }
            if expanded_a > 0.05 {
                if line != (lyric_key != usize::MAX).then_some(lyric_key) {
                    lyric_key = line.unwrap_or(usize::MAX);
                    ctl.borrow_mut().snap("lyric", 0.0);
                }
                let lyric_t = ctl.borrow_mut().spring("lyric", 1.0, MotionPreset::Content);
                let row = |i: Option<usize>| i.map(|i| LyricWindowLine { primary: words(i), secondary: None });
                let dots: Vec<f32> = (0..pages.len()).map(|i| (i == page) as u8 as f32).collect();
                // The pointer rests on "QR Share", then presses it.
                let button = (cx + 151.0, 47.0);
                let vm = ExpandedViewModel {
                    settings: &settings, media: &media, position_ms: media.position_ms,
                    lyric_lines: [row(line.and_then(|i| i.checked_sub(1))), row(line), row(line.map(|i| i + 1))],
                    plain_lyrics: Vec::new(), visible_pages: &pages, active_page_idx: page,
                    hover_logical: within(12.5, 12.95).then_some(button),
                    opacity: expanded_a, outgoing: None, dot_stretch: &dots, indicator_hover: 0.0,
                    dock_t: 0.0, dock_icons: &vec![0.0; pages.len()], play_morph: 1.0,
                    shelf_items: if has_file { std::slice::from_ref(&file) } else { &[] },
                    clip_items: &[], shelf_tab: 0, clipboard_enabled: true, drop_active,
                    pages: &rt.view(false), today_view: None, widgets_view: None, prayer_view: None,
                    icons: &comp.icon_bitmaps, fx: &ctl, press: within(12.78, 12.9).then_some(button),
                    accent, lyric_t, time_secs: t, marquee_secs: 0.0, list_scroll: 0, battery: &battery,
                    clock_text: "19:20", header_date: "Sab 26 Des 2026", music_lyrics_open: page == 0,
                    music_muted: false, notes_view: None, audio_picker_open: false, audio_devices: &[],
                    mirror_overlay: None, qr_overlay: sharing.then_some(&qr),
                    shortcut_states: ShortcutStates::default(),
                };
                let e = expanded_a;
                let layer = LayerFx::new(e, 0.88 + 0.12 * e, (0.0, 0.0), 10.0 * (1.0 - e), (cx, pill.top));
                let hits = comp.with_layer(layer, |c| draw_expanded_notch(c, &pill, &vm, art.as_ref()));
                if has_file && t > 12.4 && !printed {
                    printed = true;
                    let r = hits.shelf_qr_btn;
                    println!("QR Share: {:?}, pill left {}", (r.left, r.top, r.right, r.bottom), pill.left);
                    assert!(r.contains(button.0, button.1), "the pointer misses QR Share");
                }
            }
            comp.end_frame().expect("frame");
            let (_, _, px) = LAST.with(|l| l.borrow_mut().take()).expect("frame");
            if f < (first * FPS as f32).round() as usize {
                continue;
            }
            for (i, o) in rgba.chunks_exact_mut(4).enumerate() {
                let (c, m) = (&px[i * 4..i * 4 + 4], mask[i * 4 + 3] as f32 / 255.0);
                if c[3] == 0 && m == 0.0 {
                    o.fill(0);
                    continue;
                }
                let under = m * (1.0 - c[3] as f32 / 255.0);
                let a = c[3] as f32 / 255.0 + under;
                for k in 0..3 {
                    let v = c[2 - k] as f32 / 255.0 + behind[i][k] * under;
                    o[k] = (v / a.max(1e-4) * 255.0 + 0.5).min(255.0) as u8;
                }
                o[3] = (a * 255.0 + 0.5).min(255.0) as u8;
            }
            sink.write_all(&rgba).expect("frame to ffmpeg");
        }
        drop(sink);
        assert!(out.wait().expect("ffmpeg").success());
    }
    let _ = std::fs::remove_dir_all(dir);
}
