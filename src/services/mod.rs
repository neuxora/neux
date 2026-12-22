pub mod activities;
pub mod agenda;
pub mod ask;
pub mod backup;
pub mod currency;
pub mod day_tint;
pub mod dpapi;
pub mod focus;
pub mod gemini;
pub mod i18n;
pub mod ical;
pub(crate) mod kana_stream;
pub(crate) mod kanji_table;
pub mod log;
pub mod lrclib;
pub mod math;
pub mod mood;
pub mod notes;
pub mod smart_clip;
pub mod prayer_calc;
pub mod prayer_runtime;
pub mod qr_share;
pub mod romanize;
pub mod store;
pub mod sys_pulse;
pub mod todo;
pub mod translate;
pub mod updater;
pub mod water;
pub mod weather;
pub mod widgets;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use crate::platform::events::EventBus;
use crate::services::store::SettingsState;

pub use i18n::{
    active_language, language_from_json, language_from_settings, strings, text, Language, Strings,
};

/// Uniform lifecycle contract for background widget services.
pub trait WidgetService: Send + Sync {
    fn id(&self) -> &'static str;
    fn start(&self, bus: EventBus) -> Result<(), String>;
    fn stop(&self) -> Result<(), String>;
    fn is_enabled(&self, _settings: &SettingsState) -> bool {
        true
    }
    fn on_settings_changed(&self, _settings: &serde_json::Value) {}
}

/// Manages background widget services so disabled services consume zero resources.
pub struct ServiceRegistry {
    services: Mutex<Vec<Arc<dyn WidgetService>>>,
    running: Mutex<HashSet<&'static str>>,
    index: Mutex<HashMap<&'static str, usize>>,
}

impl Default for ServiceRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ServiceRegistry {
    pub fn new() -> Self {
        Self {
            services: Mutex::new(Vec::new()),
            running: Mutex::new(HashSet::new()),
            index: Mutex::new(HashMap::new()),
        }
    }

    pub fn register(&self, service: Arc<dyn WidgetService>) {
        let id = service.id();
        if let (Ok(mut list), Ok(mut idx)) = (self.services.lock(), self.index.lock()) {
            if !idx.contains_key(id) {
                let pos = list.len();
                list.push(service);
                idx.insert(id, pos);
            }
        }
    }

    /// Reconcile running services against the current settings state.
    pub fn sync_with_settings(&self, bus: &EventBus, settings: &SettingsState) {
        let services: Vec<Arc<dyn WidgetService>> = self
            .services
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        let settings_val = serde_json::to_value(settings).unwrap_or(serde_json::Value::Null);

        for svc in services {
            let id = svc.id();
            let should_run = svc.is_enabled(settings);
            let is_running = self
                .running
                .lock()
                .map(|g| g.contains(id))
                .unwrap_or(false);

            if should_run && !is_running {
                if svc.start(bus.clone()).is_ok() {
                    if let Ok(mut g) = self.running.lock() {
                        g.insert(id);
                    }
                    svc.on_settings_changed(&settings_val);
                }
            } else if !should_run && is_running {
                let _ = svc.stop();
                if let Ok(mut g) = self.running.lock() {
                    g.remove(id);
                }
            } else if should_run && is_running {
                svc.on_settings_changed(&settings_val);
            }
        }
    }

    pub fn stop_all(&self) {
        let services: Vec<Arc<dyn WidgetService>> = self
            .services
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        if let Ok(mut running) = self.running.lock() {
            for svc in services {
                if running.remove(svc.id()) {
                    let _ = svc.stop();
                }
            }
        }
    }
}
