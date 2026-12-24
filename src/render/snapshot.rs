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
use crate::platform::system_hud::{BatteryStatus, HudEventPayload};
use crate::render::compositor::{NativeCompositor, PillRect};
use crate::render::icons::Icon;
use crate::render::motion::Motion;
use crate::render::pages::notes::NotesView;
use crate::render::pages::prayer::PrayerView;
use crate::render::pages::runtime::PagesRuntime;
use crate::render::pages::shortcuts::ShortcutStates;
use crate::render::pages::today::TodayView;
use crate::render::pages::widgets::{WidgetContent, WidgetsView};
use crate::render::text_input::TextBuffer;
use crate::render::tokens::{self, GlassStyle, NotchTheme, PillGeometry};
use crate::render::ui_compact::{draw_compact_pill, CompactFx, CompactViewModel, FxInput};
use crate::render::ui_expanded::{draw_expanded_notch, ExpandedViewModel, LyricWindowLine};
use crate::services::agenda::AgendaLine;
use crate::services::notes::NotesStore;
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
    let (w, h, bgra) = LAST.with(|l| l.borrow_mut().take()).expect("a rendered frame");
    let rgba: Vec<u8> = bgra
        .chunks_exact(4)
        .flat_map(|p| {
            let over = |c: u8, b: u8| c.saturating_add((b as u32 * (255 - p[3] as u32) / 255) as u8);
            [over(p[2], backdrop[0]), over(p[1], backdrop[1]), over(p[0], backdrop[2]), 255]
        })
        .collect();
    assert!(rgba.chunks_exact(4).any(|p| p != &rgba[..4]), "{name} is blank");
    neux_dock::write_rgba_png(out_dir().join(format!("{name}.png")), w, h, &rgba).expect("png");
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

#[test]
#[ignore = "writes PNGs for visual review"]
fn visual_qa_notch() {
    let dir = isolate_app_data("notch");
    const SCALE: f32 = 1.5;
    let (w, h) = ((740.0 * SCALE) as u32, (320.0 * SCALE) as u32);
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
    let comp = NativeCompositor::new(hwnd, w, h, SCALE).expect("compositor");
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

    for (theme_name, theme_id, backdrop) in THEMES {
        let settings = settings_for(theme_id);
        let theme = NotchTheme::resolve(&settings.appearance.theme_id, &settings.appearance.accent_color);
        let mut rt = PagesRuntime::new(&settings);
        if rt.todo.progress_today(now).1 == 0 {
            for t in ["Kirim laporan mingguan 15:00", "Telepon tukang ledeng", "Perpanjang domain"] {
                rt.todo.add(t, now);
            }
        }
        let shell = |geom: PillGeometry| {
            let g = geom.for_style(true);
            let pill = PillRect::centered(g.width, g.height, g.corner_radius, 0.0, true);
            comp.begin_frame();
            comp.draw_pill_shell(&pill, false, GlassStyle::parse(""), 0, &theme, None, true);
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
        for (name, geom, playing, active_hud) in [
            ("compact_idle", tokens::PILL_COMPACT_IDLE, false, None),
            ("compact_music", tokens::PILL_COMPACT_MEDIA, true, None),
            ("compact_volume", tokens::PILL_HUD, false, Some(&hud)),
        ] {
            let media = MediaState { playing, has_session: playing, ..media.clone() };
            let mut motion = Motion::new();
            motion.configure(true, false);
            let fx = CompactFx::compute(
                &mut motion,
                &FxInput {
                    hud: active_hud.is_some(),
                    popup: false,
                    music: playing,
                    minimal: false,
                    playing,
                    display: "",
                    t: 1.0,
                    art_accent: Some(theme.accent),
                    pulse: None,
                },
            );
            let pill = shell(geom);
            let vm = CompactViewModel {
                settings: &settings,
                media: &media,
                battery: &battery,
                active_hud,
                active_popup: None,
                hud_level_anim: 0.62,
                synced_lyric_line: Some(&media.title),
                clock_text: "17:20",
                date_text: "Rab 16 Des",
                anim_time_secs: 1.0,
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
            draw_compact_pill(&comp, &pill, &vm, None);
            comp.end_frame().expect("frame");
            save(&format!("notch_{theme_name}_{name}"), backdrop);
        }

        for (idx, id) in pages.iter().enumerate() {
            let lyrics = id == "music";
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
                hover_logical: None,
                opacity: 1.0,
                outgoing: None,
                dot_stretch: &dots,
                indicator_hover: 0.0,
                dock_t: 0.0,
                dock_icons: &vec![0.0; pages.len()],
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
                audio_picker_open: false,
                audio_devices: &[],
                mirror_overlay: None,
                qr_overlay: None,
                shortcut_states: ShortcutStates::default(),
            };
            draw_expanded_notch(&comp, &pill, &vm, None);
            comp.end_frame().expect("frame");
            save(&format!("notch_{theme_name}_{id}"), backdrop);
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
