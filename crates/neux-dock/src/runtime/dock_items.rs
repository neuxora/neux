use super::*;

impl DockApp {
    pub(super) fn build_dock_items(&self) -> Vec<DockItemInput> {
        let mut items = Vec::with_capacity(24);
        let slot = (self.config.bar_size - 12.0).clamp(28.0, 80.0);

        // Section 0: Launchpad + Spotlight
        items.push(DockItemInput {
            id: "sys:launchpad".to_string(),
            label: "Launchpad".to_string(),
            kind: DockItemKind::Launchpad,
            base_main_span: slot,
            magnifiable: true,
        });
        if self.config.widgets.spotlight {
            items.push(DockItemInput {
                id: "sys:spotlight".to_string(),
                label: "Spotlight".to_string(),
                kind: DockItemKind::Spotlight,
                base_main_span: slot,
                magnifiable: true,
            });
        }

        // Section 1: Pinned + Running Apps
        for grp in self.app_tracker.groups() {
            items.push(DockItemInput {
                id: format!("app:{}", grp.app_id),
                label: grp.display_name.clone(),
                kind: DockItemKind::App {
                    app_id: grp.app_id.clone(),
                    pinned: grp.pinned,
                    running: grp.is_running(),
                    focused: grp.is_focused,
                    window_count: grp.window_count(),
                },
                base_main_span: slot,
                magnifiable: true,
            });
        }

        // Section 2: Active Modular Widgets — sorted by user widget_order, with Photo/GIF Dock bar ratio
        let mut visible_widgets: Vec<&dyn crate::widgets::DockWidget> =
            self.widgets.visible_widgets(&self.config.widgets);
        if !self.config.widget_order.is_empty() {
            let order = &self.config.widget_order;
            visible_widgets.sort_by_key(|w| {
                order
                    .iter()
                    .position(|id| id == w.id())
                    .unwrap_or(usize::MAX)
            });
        }
        let photo_aspect_ratio = self
            .widgets
            .photo_gif_frame()
            .map(|(_, pw, ph, _)| (pw.max(1) as f32 / ph.max(1) as f32).clamp(0.85, 2.2))
            .unwrap_or(1.0);
        for w in visible_widgets {
            let kind = match w.id() {
                "media" => DockItemKind::MediaPill,
                "shelf" => DockItemKind::FileShelf,
                other => DockItemKind::Widget {
                    widget_id: other.to_string(),
                },
            };
            let span = if w.id() == "photo_gif" {
                let mult = match self.config.widgets.photo_gif_aspect.as_str() {
                    "square" => 1.0,
                    "wide43" => 1.35,
                    "wide169" => 1.78,
                    _ => photo_aspect_ratio,
                };
                (slot * mult).round().max(slot)
            } else {
                slot
            };
            items.push(DockItemInput {
                id: format!("widget:{}", w.id()),
                label: w.label().to_string(),
                kind,
                base_main_span: span,
                magnifiable: true,
            });
        }

        // Section 3: Control Center + Calendar/Clock (uniform macOS squircle icons)
        if self.config.widgets.control_center {
            items.push(DockItemInput {
                id: "sys:control_center".to_string(),
                label: "Control Center".to_string(),
                kind: DockItemKind::ControlCenter,
                base_main_span: slot,
                magnifiable: true,
            });
        }
        if self.config.widgets.calendar {
            let clock_str = chrono::Local::now().format("%b %d").to_string();
            items.push(DockItemInput {
                id: "sys:clock".to_string(),
                label: clock_str,
                kind: DockItemKind::Clock,
                base_main_span: slot,
                magnifiable: true,
            });
        }

        // Locked 3-zone ordering: Left (Launchpad/Spotlight) | Center (Apps) | Right (Widgets/Control Center/Clock).
        // Within each zone, user drag order is preserved and newly opened apps always append inside the Center zone.
        sort_dock_items_by_zone(&mut items, &self.config.item_order);

        items
    }

    pub(super) fn process_drop_events(&mut self) {
        let mut all_events = Vec::new();
        for ms in self.surfaces.values() {
            all_events.extend(ms.drop_sink.drain_events());
        }
        if all_events.is_empty() {
            return;
        }
        let mut pinned_changed = false;
        for ev in all_events {
            match ev {
                DockDropEvent::PinItems {
                    paths,
                    insertion_index,
                } => {
                    let mut idx = insertion_index.min(self.config.pinned_apps.len());
                    for p in paths {
                        let s = p.to_string_lossy().to_string();
                        if !self.config.pinned_apps.contains(&s) {
                            self.config.pinned_apps.insert(idx, s);
                            idx += 1;
                            pinned_changed = true;
                        }
                    }
                }
                DockDropEvent::ReorderPinned {
                    from_index,
                    to_index,
                } => {
                    if crate::dnd::reorder_vec(&mut self.config.pinned_apps, from_index, to_index) {
                        pinned_changed = true;
                    }
                }
                DockDropEvent::AddToShelf { paths } => {
                    let _ = self
                        .widgets
                        .dispatch_action("shelf", &WidgetAction::DropFiles(paths));
                }
            }
        }
        if pinned_changed {
            self.app_tracker
                .set_pinned_apps(self.config.pinned_apps.clone());
            if let Ok(mut guard) = self.shared_config.write() {
                guard.pinned_apps = self.config.pinned_apps.clone();
            }
            if let Some(cb) = &self.callbacks.on_config_changed {
                cb(self.config.clone());
            }
        }
    }
}

/// Locked 3-zone Dock partition:
/// - `0`: Left system icons (`sys:launchpad`, `sys:spotlight`)
/// - `1`: Center applications (`app:*`)
/// - `2`: Right widgets, Control Center, and Clock (`widget:*`, `sys:control_center`, `sys:clock`)
pub(super) fn dock_zone_for_id(id: &str) -> u8 {
    if matches!(id, "sys:launchpad" | "sys:spotlight") {
        0
    } else if id.starts_with("app:") {
        1
    } else {
        2
    }
}

/// Apply saved `item_order` strictly within each of the 3 locked Dock zones so newly opened
/// apps always land at the end of the center Apps zone instead of jumping past widgets/clock.
pub(super) fn sort_dock_items_by_zone(items: &mut [DockItemInput], item_order: &[String]) {
    if item_order.is_empty() {
        items.sort_by_key(|it| dock_zone_for_id(&it.id));
        return;
    }
    items.sort_by_key(|it| {
        let zone = dock_zone_for_id(&it.id);
        let pos = item_order
            .iter()
            .position(|id| id == &it.id)
            .unwrap_or(usize::MAX);
        (zone, pos)
    });
}
