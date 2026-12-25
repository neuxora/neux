use crate::platform::events::{AppEvent, EventBus};
use crate::render::tokens::{NotchTheme, NotchThemeId, PILL_EXPANDED};
use crate::services::store::SettingsStore;
use std::path::PathBuf;

fn temp_store_path(tag: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("neux_theme_prop_{tag}_{}.json", std::process::id()));
    let _ = std::fs::remove_file(&p);
    p
}

#[test]
fn settings_changed_propagates_theme_accent_and_radius_scale() {
    let path = temp_store_path("propagate");
    let store = SettingsStore::open_at(path.clone());
    let bus = EventBus::new();

    for (theme_id, accent, expected_id, radius_scale) in [
        ("obsidian", "#60a5fa", NotchThemeId::Obsidian, 1.0_f32),
        ("frost", "#0a84ff", NotchThemeId::Frost, 0.75_f32),
        ("midnight", "#38bdf8", NotchThemeId::Midnight, 1.25_f32),
        ("custom", "#ff375f", NotchThemeId::Custom, 1.40_f32),
    ] {
        store
            .update_patch(serde_json::json!({
                "appearance": {
                    "themeId": theme_id,
                    "accentColor": accent,
                    "cornerRadiusScale": radius_scale,
                }
            }))
            .expect("patch appearance");
        bus.emit(AppEvent::SettingsChanged);

        let events = bus.drain();
        assert!(
            events.iter().any(|e| matches!(e, AppEvent::SettingsChanged)),
            "SettingsChanged must be queued for {theme_id}"
        );
        let s = store.get();
        assert_eq!(s.appearance.theme_id, theme_id);
        assert_eq!(s.appearance.accent_color, accent);
        assert!((s.appearance.corner_radius_scale - radius_scale).abs() < 1e-4);

        let resolved = NotchTheme::resolve(&s.appearance.theme_id, &s.appearance.accent_color);
        assert_eq!(resolved.id, expected_id);
        let scaled = PILL_EXPANDED
            .for_style(true)
            .with_radius_scale(s.appearance.corner_radius_scale);
        assert!(
            (scaled.corner_radius - (PILL_EXPANDED.for_style(true).corner_radius * radius_scale).clamp(2.0, scaled.height * 0.5)).abs() < 0.01
        );
    }

    let _ = std::fs::remove_file(&path);
}

#[test]
fn waiting_for_a_frame_ends_early_when_a_message_arrives() {
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::Threading::GetCurrentThreadId;
    use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_APP};

    let timer = super::lifecycle::FrameTimer::new();
    let t0 = Instant::now();
    timer.wait(Duration::from_millis(30));
    assert!(t0.elapsed() >= Duration::from_millis(29), "{:?}", t0.elapsed());

    unsafe { PostThreadMessageW(GetCurrentThreadId(), WM_APP, WPARAM(0), LPARAM(0)) }.unwrap();
    let t0 = Instant::now();
    timer.wait(Duration::from_secs(5));
    assert!(t0.elapsed() < Duration::from_secs(1), "{:?}", t0.elapsed());
}
