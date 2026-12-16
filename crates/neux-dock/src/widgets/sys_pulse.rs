//! Live CPU / RAM / Network sparkline telemetry, storage drives, and top processes widget.

use std::collections::VecDeque;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{
    push_pill_chrome, DockWidget, PopupButton, PopupItem, PopupSection, WidgetAction,
    WidgetCommand, WidgetPopupModel, WidgetRect,
};
use crate::os_actions::{
    list_storage_drives, list_top_memory_processes, DriveUsage, ProcessMemInfo,
};
use crate::{DockWidgetsConfig, UiQuad};

const MAX_HISTORY_SAMPLES: usize = 24;
const TOP_PROCESS_LIMIT: usize = 5;
const OS_SNAPSHOT_REFRESH_SECS: f32 = 10.0;

/// Instantaneous host telemetry sample.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct SysPulseSample {
    pub cpu_pct: f32,
    pub ram_pct: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub net_down_mbps: f32,
    pub net_up_mbps: f32,
}

/// Compact CPU / RAM / Network + Storage + Top Processes widget.
pub struct SysPulseWidget {
    pub latest: SysPulseSample,
    pub cpu_history: VecDeque<f32>,
    pub ram_history: VecDeque<f32>,
    pub net_history: VecDeque<f32>,
    pub battery_percent: Option<u8>,
    pub on_ac_power: bool,
    pub drives: Vec<DriveUsage>,
    pub top_processes: Vec<ProcessMemInfo>,
    refresh_accum_secs: f32,
}

impl Default for SysPulseWidget {
    fn default() -> Self {
        let mut w = Self {
            latest: SysPulseSample {
                cpu_pct: 14.0,
                ram_pct: 42.0,
                ram_used_gb: 13.4,
                ram_total_gb: 32.0,
                net_down_mbps: 1.2,
                net_up_mbps: 0.3,
            },
            cpu_history: VecDeque::with_capacity(MAX_HISTORY_SAMPLES),
            ram_history: VecDeque::with_capacity(MAX_HISTORY_SAMPLES),
            net_history: VecDeque::with_capacity(MAX_HISTORY_SAMPLES),
            battery_percent: None,
            on_ac_power: true,
            drives: Vec::new(),
            top_processes: Vec::new(),
            refresh_accum_secs: 0.0,
        };
        w.push_sample(w.latest);
        w.refresh_os_snapshot();
        w
    }
}

impl SysPulseWidget {
    pub fn push_sample(&mut self, sample: SysPulseSample) {
        self.latest = sample;
        push_bounded(&mut self.cpu_history, (sample.cpu_pct / 100.0).clamp(0.0, 1.0));
        push_bounded(&mut self.ram_history, (sample.ram_pct / 100.0).clamp(0.0, 1.0));
        let net_norm = ((sample.net_down_mbps + sample.net_up_mbps) / 100.0).clamp(0.0, 1.0);
        push_bounded(&mut self.net_history, net_norm);
    }

    /// Refresh live Windows storage drive usage and top memory-consuming processes.
    pub fn refresh_os_snapshot(&mut self) {
        self.drives = list_storage_drives();
        self.top_processes = list_top_memory_processes(TOP_PROCESS_LIMIT);
        self.refresh_accum_secs = 0.0;
    }
}

fn push_bounded(buf: &mut VecDeque<f32>, value: f32) {
    if buf.len() >= MAX_HISTORY_SAMPLES {
        buf.pop_front();
    }
    buf.push_back(value);
}

impl DockWidget for SysPulseWidget {
    fn id(&self) -> &'static str {
        "sys_pulse"
    }

    fn label(&self) -> &'static str {
        "System Monitor"
    }

    fn bar_width_logical(&self, bar_height: f32) -> f32 {
        (bar_height * 1.38).clamp(68.0, 90.0)
    }

    fn is_visible(&self, config: &DockWidgetsConfig) -> bool {
        config.sys_stats
    }

    fn tick(&mut self, dt_secs: f32) -> bool {
        self.refresh_accum_secs += dt_secs.max(0.0);
        if self.refresh_accum_secs >= OS_SNAPSHOT_REFRESH_SECS {
            self.refresh_os_snapshot();
            return true;
        }
        false
    }

    fn build_bar_quads(
        &self,
        bounds: WidgetRect,
        hovered: bool,
        pressed: bool,
        out: &mut Vec<UiQuad>,
    ) {
        let accent = if self.latest.cpu_pct >= 85.0 {
            [1.0, 0.34, 0.34, 1.0]
        } else {
            [0.24, 0.86, 0.62, 1.0]
        };
        push_pill_chrome(bounds, hovered, pressed, accent, out);
    }

    fn build_popup_model(&self) -> Option<WidgetPopupModel> {
        let mut model = WidgetPopupModel::new(self.id(), "System Monitor");
        model.subtitle = Some(match self.battery_percent {
            Some(pct) => format!(
                "Battery {}% · {}",
                pct,
                if self.on_ac_power { "Charging" } else { "On Battery" }
            ),
            None => "AC Power · Live Telemetry".into(),
        });
        model.accent_rgba = [0.24, 0.86, 0.62, 1.0];
        model.width_logical = 440.0;
        model.max_height_logical = 520.0;

        let mut cpu = PopupItem::new("cpu", "CPU Load", WidgetAction::SelectItem("cpu".into()));
        cpu.value = Some(format!("{:.0}%", self.latest.cpu_pct));
        cpu.progress = Some((self.latest.cpu_pct / 100.0).clamp(0.0, 1.0));
        cpu.sparkline = self.cpu_history.iter().copied().collect();

        let mut ram = PopupItem::new("ram", "Memory", WidgetAction::SelectItem("ram".into()));
        ram.value = Some(format!(
            "{:.1} / {:.0} GB ({:.0}%)",
            self.latest.ram_used_gb, self.latest.ram_total_gb, self.latest.ram_pct
        ));
        ram.progress = Some((self.latest.ram_pct / 100.0).clamp(0.0, 1.0));
        ram.sparkline = self.ram_history.iter().copied().collect();

        let net_norm = ((self.latest.net_down_mbps + self.latest.net_up_mbps) / 100.0).clamp(0.0, 1.0);
        let mut net = PopupItem::new("net", "Network", WidgetAction::SelectItem("net".into()));
        net.value = Some(format!(
            "↓ {:.1} · ↑ {:.1} Mb/s",
            self.latest.net_down_mbps, self.latest.net_up_mbps
        ));
        net.progress = Some(net_norm);
        net.sparkline = self.net_history.iter().copied().collect();

        let drive_items: Vec<PopupItem> = self
            .drives
            .iter()
            .filter(|d| d.total_gb >= 1.0)
            .enumerate()
            .map(|(i, d)| {
                let mut item = PopupItem::new(
                    format!("drive_{i}"),
                    d.letter.clone(),
                    WidgetAction::SelectItem(format!("drive:{}", d.letter)),
                );
                item.value = Some(format!("{:.0} / {:.0} GB", d.used_gb, d.total_gb));
                item.progress = Some((d.used_pct / 100.0).clamp(0.0, 1.0));
                item.accent_rgba = Some(if d.used_pct >= 90.0 {
                    [1.0, 0.34, 0.34, 1.0]
                } else if d.used_pct >= 75.0 {
                    [1.0, 0.72, 0.24, 1.0]
                } else {
                    [0.32, 0.76, 1.0, 1.0]
                });
                item
            })
            .collect();

        let proc_items: Vec<PopupItem> = self
            .top_processes
            .iter()
            .take(TOP_PROCESS_LIMIT)
            .enumerate()
            .map(|(i, p)| {
                let mut item = PopupItem::new(
                    format!("proc_{i}"),
                    p.name.clone(),
                    WidgetAction::SelectItem(format!("proc:{}", p.pid)),
                );
                item.subtitle = p.exe_path.clone();
                item.value = Some(format!("{:.0} MB", p.ram_mb));
                item
            })
            .collect();

        model.sections = vec![
            PopupSection::new(Some("TELEMETRY"), vec![cpu, ram, net]),
            PopupSection::new(Some("STORAGE"), drive_items),
            PopupSection::new(Some("TOP PROCESSES"), proc_items),
        ];
        model.footer_actions = vec![
            PopupButton::primary("Clear RAM", WidgetAction::Trigger("clear_ram".into())),
            PopupButton::new("Refresh", WidgetAction::Trigger("refresh".into())),
        ];
        Some(model)
    }

    fn handle_action(&mut self, action: &WidgetAction) -> WidgetCommand {
        match action {
            WidgetAction::Click => {
                self.refresh_os_snapshot();
                WidgetCommand::OpenPopup(self.id())
            }
            WidgetAction::SelectItem(item) => {
                if let Some(drive) = item.strip_prefix("drive:") {
                    WidgetCommand::OpenPath(PathBuf::from(drive))
                } else {
                    WidgetCommand::LaunchExecutable {
                        path: PathBuf::from("taskmgr.exe"),
                        args: Vec::new(),
                    }
                }
            }
            WidgetAction::Trigger(cmd) if cmd == "clear_ram" => {
                self.refresh_os_snapshot();
                WidgetCommand::ClearRam
            }
            WidgetAction::Trigger(cmd) if cmd == "refresh" => {
                self.refresh_os_snapshot();
                WidgetCommand::Redraw
            }
            WidgetAction::Trigger(cmd) if cmd == "taskmgr" => WidgetCommand::LaunchExecutable {
                path: PathBuf::from("taskmgr.exe"),
                args: Vec::new(),
            },
            _ => WidgetCommand::None,
        }
    }

    fn on_live_data(&mut self, data: &crate::DockLiveData) {
        if let Some(s) = data.sys_stats {
            self.battery_percent = s.battery_percent;
            self.on_ac_power = s.on_ac_power;
            self.push_sample(SysPulseSample {
                cpu_pct: s.cpu_pct,
                ram_pct: s.ram_pct,
                ram_used_gb: s.ram_used_gb,
                ram_total_gb: s.ram_total_gb,
                net_down_mbps: s.net_down_mbps,
                net_up_mbps: s.net_up_mbps,
            });
        }
    }

    fn bar_pill_text(&self) -> Option<String> {
        Some(format!("{:.0}%", self.latest.cpu_pct))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sys_pulse_bounds_history_and_emits_structured_sections() {
        let mut sp = SysPulseWidget::default();
        for i in 0..40 {
            sp.push_sample(SysPulseSample {
                cpu_pct: (i as f32 * 2.0) % 100.0,
                ram_pct: 50.0,
                ram_used_gb: 16.0,
                ram_total_gb: 32.0,
                net_down_mbps: 12.0,
                net_up_mbps: 3.0,
            });
        }
        assert_eq!(sp.cpu_history.len(), MAX_HISTORY_SAMPLES);

        let mut quads = Vec::new();
        sp.build_bar_quads(WidgetRect::new(0.0, 0.0, 100.0, 44.0), false, false, &mut quads);
        assert_eq!(quads.len(), 1);

        let popup = sp.build_popup_model().expect("popup");
        assert_eq!(popup.sections.len(), 3);
        assert_eq!(popup.sections[0].title.as_deref(), Some("TELEMETRY"));
        assert_eq!(popup.sections[1].title.as_deref(), Some("STORAGE"));
        assert_eq!(popup.sections[2].title.as_deref(), Some("TOP PROCESSES"));
        assert_eq!(popup.sections[0].items[0].sparkline.len(), MAX_HISTORY_SAMPLES);
        assert!(popup.sections[0].items[2].progress.is_some());

        assert_eq!(
            sp.handle_action(&WidgetAction::Trigger("clear_ram".into())),
            WidgetCommand::ClearRam
        );
        assert_eq!(
            sp.handle_action(&WidgetAction::Trigger("refresh".into())),
            WidgetCommand::Redraw
        );
    }
}
