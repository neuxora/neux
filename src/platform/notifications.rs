use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use crate::platform::events::{AppEvent, EventBus};

use crate::services::store::SettingsState;
use crate::services::WidgetService;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NotificationItem {
    pub id: String,
    pub app_name: String,
    pub title: String,
    pub body: String,
    pub timestamp: i64,
}

pub const ACCESS_UNKNOWN: u8 = 0;
pub const ACCESS_ALLOWED: u8 = 1;
/// Denied by Windows, or the listener is unavailable (unpackaged app).
pub const ACCESS_DENIED: u8 = 2;

/// Privacy redaction: with previews off only the app name is kept (title/body hidden).
pub fn redact(item: &NotificationItem, show_preview: bool) -> NotificationItem {
    if show_preview {
        return item.clone();
    }
    NotificationItem {
        title: item.app_name.clone(),
        body: String::new(),
        ..item.clone()
    }
}

/// Windows Notification Listener bridge implementing `WidgetService`.
/// Gracefully degrades to an empty feed if unpackaged or if Windows denies access.
pub struct NotificationService {
    access: Arc<AtomicU8>,
    items: Arc<Mutex<Vec<NotificationItem>>>,
    dismissed_ids: Arc<Mutex<HashSet<String>>>,
    running: Arc<AtomicBool>,
    show_preview: Arc<AtomicBool>,
    bus: Arc<Mutex<Option<EventBus>>>,
}

impl Default for NotificationService {
    fn default() -> Self {
        Self::new()
    }
}

impl NotificationService {
    pub fn new() -> Self {
        Self {
            access: Arc::new(AtomicU8::new(ACCESS_UNKNOWN)),
            items: Arc::new(Mutex::new(Vec::new())),
            dismissed_ids: Arc::new(Mutex::new(HashSet::new())),
            running: Arc::new(AtomicBool::new(false)),
            show_preview: Arc::new(AtomicBool::new(true)),
            bus: Arc::new(Mutex::new(None)),
        }
    }

    pub fn list(&self) -> Vec<NotificationItem> {
        let preview = self.show_preview.load(Ordering::Relaxed);
        let items = self.items.lock().map(|g| g.clone()).unwrap_or_default();
        items.iter().map(|i| redact(i, preview)).collect()
    }

    /// Listener access: `ACCESS_UNKNOWN` until the first request completes.
    pub fn access(&self) -> u8 {
        self.access.load(Ordering::Relaxed)
    }

    pub fn clear(&self, bus: &EventBus) -> Vec<NotificationItem> {
        if let (Ok(mut items), Ok(mut dismissed)) = (self.items.lock(), self.dismissed_ids.lock()) {
            for item in items.iter() {
                dismissed.insert(item.id.clone());
            }
            items.clear();
        }
        let empty = Vec::new();
        bus.emit(AppEvent::NotificationsUpdated(empty.clone()));
        empty
    }
}

impl WidgetService for NotificationService {
    fn id(&self) -> &'static str {
        "notifications"
    }

    fn is_enabled(&self, settings: &SettingsState) -> bool {
        settings.today.notifications
    }

    fn on_settings_changed(&self, settings: &serde_json::Value) {
        if let Some(today) = settings.get("today") {
            if let Some(preview) = today.get("notificationPreview").and_then(|v| v.as_bool()) {
                self.show_preview.store(preview, Ordering::Relaxed);
            }
        }
    }

    fn start(&self, bus: EventBus) -> Result<(), String> {
        if let Ok(mut guard) = self.bus.lock() {
            *guard = Some(bus);
        }
        if self.running.swap(true, Ordering::SeqCst) {
            return Ok(());
        }

        let running = Arc::clone(&self.running);
        let items = Arc::clone(&self.items);
        let dismissed = Arc::clone(&self.dismissed_ids);
        let access = Arc::clone(&self.access);
        let bus_ref = Arc::clone(&self.bus);

        std::thread::Builder::new()
            .name("xarr-notifications".to_string())
            .spawn(move || {
                watch_notifications_loop(running, items, dismissed, access, bus_ref);
            })
            .map_err(|e| format!("failed to spawn notifications thread: {e}"))?;

        Ok(())
    }

    fn stop(&self) -> Result<(), String> {
        self.running.store(false, Ordering::SeqCst);
        Ok(())
    }
}

#[cfg(windows)]
fn watch_notifications_loop(
    running: Arc<AtomicBool>,
    items: Arc<Mutex<Vec<NotificationItem>>>,
    dismissed: Arc<Mutex<HashSet<String>>>,
    access_state: Arc<AtomicU8>,
    app_handle: Arc<Mutex<Option<EventBus>>>,
) {
    use std::time::Duration;

    // Mark denied and wake the UI so the Today page can show a message.
    let deny = |running: &AtomicBool| {
        access_state.store(ACCESS_DENIED, Ordering::SeqCst);
        running.store(false, Ordering::SeqCst);
        if let Ok(g) = app_handle.lock() {
            if let Some(bus) = g.as_ref() {
                bus.emit(AppEvent::DataRefreshed);
            }
        }
    };
    use windows::UI::Notifications::Management::{
        UserNotificationListener, UserNotificationListenerAccessStatus,
    };
    use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds};

    // Attempt to acquire UserNotificationListener. Unpackaged Win32 apps or denied
    // permissions fail gracefully here without crashing the app.
    let listener = match UserNotificationListener::Current() {
        Ok(l) => l,
        Err(_) => {
            deny(&running);
            return;
        }
    };

    let access = match listener.RequestAccessAsync().and_then(|op| op.get()) {
        Ok(status) => status,
        Err(_) => {
            deny(&running);
            return;
        }
    };

    if access != UserNotificationListenerAccessStatus::Allowed {
        deny(&running);
        return;
    }
    access_state.store(ACCESS_ALLOWED, Ordering::SeqCst);

    let mut last_snapshot: Vec<NotificationItem> = Vec::new();

    while running.load(Ordering::Relaxed) {
        if let Ok(op) = listener.GetNotificationsAsync(NotificationKinds::Toast) {
            if let Ok(list) = op.get() {
                let count = list.Size().unwrap_or(0);
                let dismissed_set = dismissed.lock().map(|g| g.clone()).unwrap_or_default();
                let mut current = Vec::new();

                for idx in 0..count {
                    let Ok(notif) = list.GetAt(idx) else {
                        continue;
                    };
                    let id = notif.Id().map(|v| v.to_string()).unwrap_or_default();
                    if id.is_empty() || dismissed_set.contains(&id) {
                        continue;
                    }

                    let app_name = notif
                        .AppInfo()
                        .and_then(|a| a.DisplayInfo())
                        .and_then(|d| d.DisplayName())
                        .map(|s| s.to_string())
                        .unwrap_or_else(|_| "Windows".to_string());

                    let mut title = String::new();
                    let mut body = String::new();

                    if let Ok(binding_name) = KnownNotificationBindings::ToastGeneric() {
                        if let Ok(visual) = notif.Notification().and_then(|n| n.Visual()) {
                            if let Ok(binding) = visual.GetBinding(&binding_name) {
                                if let Ok(texts) = binding.GetTextElements() {
                                    let t_count = texts.Size().unwrap_or(0);
                                    if t_count > 0 {
                                        if let Ok(el) = texts.GetAt(0) {
                                            title = el.Text().map(|s| s.to_string()).unwrap_or_default();
                                        }
                                    }
                                    if t_count > 1 {
                                        let mut parts = Vec::new();
                                        for ti in 1..t_count {
                                            if let Ok(el) = texts.GetAt(ti) {
                                                if let Ok(t) = el.Text() {
                                                    let s = t.to_string();
                                                    if !s.trim().is_empty() {
                                                        parts.push(s);
                                                    }
                                                }
                                            }
                                        }
                                        body = parts.join(" ");
                                    }
                                }
                            }
                        }
                    }

                    // CreationTime is Windows FILETIME (100ns intervals since 1601-01-01).
                    let timestamp = notif
                        .CreationTime()
                        .map(|dt| {
                            const EPOCH_DIFF_100NS: i64 = 116_444_736_000_000_000;
                            let unix_100ns = dt.UniversalTime.saturating_sub(EPOCH_DIFF_100NS);
                            unix_100ns / 10_000
                        })
                        .unwrap_or_else(|_| Utc::now().timestamp_millis());

                    current.push(NotificationItem {
                        id,
                        app_name,
                        title: if title.is_empty() {
                            "Notification".to_string()
                        } else {
                            title
                        },
                        body,
                        timestamp,
                    });
                }

                current.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
                current.truncate(25);

                if current != last_snapshot {
                    last_snapshot = current.clone();
                    if let Ok(mut guard) = items.lock() {
                        *guard = current.clone();
                    }
                    // Raw items: the UI applies privacy redaction at render time so the
                    // toggle takes effect immediately.
                    if let Ok(app_guard) = app_handle.lock() {
                        if let Some(ref bus) = *app_guard {
                            bus.emit(AppEvent::NotificationsUpdated(current));
                        }
                    }
                }
            }
        }

        std::thread::sleep(Duration::from_secs(3));
    }
}

#[cfg(not(windows))]
fn watch_notifications_loop(
    running: Arc<AtomicBool>,
    _items: Arc<Mutex<Vec<NotificationItem>>>,
    _dismissed: Arc<Mutex<HashSet<String>>>,
    _access: Arc<AtomicU8>,
    _app_handle: Arc<Mutex<Option<EventBus>>>,
) {
    running.store(false, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privacy_redaction_keeps_only_app_name() {
        let item = NotificationItem {
            id: "1".into(),
            app_name: "Signal".into(),
            title: "Alice".into(),
            body: "secret text".into(),
            timestamp: 5,
        };
        assert_eq!(redact(&item, true), item);
        let r = redact(&item, false);
        assert_eq!((r.title.as_str(), r.body.as_str(), r.id.as_str()), ("Signal", "", "1"));
    }
}
