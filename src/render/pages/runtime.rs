//! Runtime state for pages 3-5 (focus timer, tasks, water, calendar, reminder queue).
//! Win32-free so `main.rs` only forwards ticks / clicks and applies the returned effects.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use chrono::{Local, Timelike};

use crate::platform::events::{AppEvent, EventBus};
use crate::render::pages::peek::header_for;
use crate::render::pages::water::fmt_litres;
use crate::render::pages::{
    CalView, CalendarUi, PageAction, PagesVm, Peek, PeekAction, PeekSource,
};
use crate::render::text_input::TextBuffer;
use crate::render::tokens::{colors, peek_layout as kl, Rgba};
use crate::services::agenda::{due_stage, meeting_text, parse_ical_start, Stage};
use crate::render::ui_expanded::HitRect;
use crate::services::focus::{fmt_mmss, FocusService, Phase};
use crate::services::ical::{fetch_ical_urls, IcalEvent};
use crate::services::store::SettingsState;
use crate::services::todo::{date_of, now_naive, shift_anchor, TodoService};
use crate::services::water::{goal_ml, WaterService};

/// An unanswered reminder peek disappears after this long (the task stays un-snoozed).
const PEEK_TTL: Duration = Duration::from_secs(30);
/// Longest tick gap counted as timer time (a sleeping PC must not finish a phase).
const MAX_TICK_MS: u128 = 10_000;
const ICAL_REFRESH: Duration = Duration::from_secs(30 * 60);

pub fn today_str() -> String {
    Local::now().format("%Y-%m-%d").to_string()
}

/// What `main.rs` must do after a page click.
#[derive(Debug, PartialEq, Eq)]
pub enum PageEffect {
    None,
    /// Enter text-input focus mode (Win32 side).
    FocusInput,
    /// Calendar view toggled; persist `todo.calendarWeek`.
    CalViewChanged { week: bool },
}

pub struct PagesRuntime {
    pub focus: FocusService,
    pub todo: TodoService,
    pub water: WaterService,
    pub ical: Vec<IcalEvent>,
    ical_url: String,
    ical_fetched: Option<Instant>,
    pub cal: CalendarUi,
    pub input: TextBuffer,
    pub peeks: VecDeque<Peek>,
    pub peek_hits: Vec<(PeekAction, HitRect)>,
    last_tick: Instant,
    /// G4: stages already shown per event (key = title + start).
    meeting_fired: HashMap<String, Vec<Stage>>,
}

impl PagesRuntime {
    pub fn new(s: &SettingsState) -> Self {
        let today = today_str();
        let now = date_of(now_naive());
        Self {
            focus: FocusService::open_default(&s.pomodoro, &today),
            todo: TodoService::open_default(),
            water: WaterService::open_default(&today),
            ical: Vec::new(),
            ical_url: String::new(),
            ical_fetched: None,
            cal: CalendarUi {
                view: if s.todo.calendar_week { CalView::Week } else { CalView::Month },
                anchor: now,
                selected: now,
            },
            input: TextBuffer::default(),
            peeks: VecDeque::new(),
            peek_hits: Vec::new(),
            last_tick: Instant::now(),
            meeting_fired: HashMap::new(),
        }
    }

    pub fn view<'a>(&'a self, input_focused: bool) -> PagesVm<'a> {
        let now_secs = now_naive();
        PagesVm {
            focus: &self.focus,
            todo: &self.todo,
            water: &self.water,
            ical: &self.ical,
            cal: &self.cal,
            input: &self.input,
            input_focused,
            now_secs,
            today: date_of(now_secs),
        }
    }

    /// 1 Hz drive: timers, reminder detection, peek expiry. Returns `(chime, peeks_changed)`.
    pub fn tick(&mut self, s: &SettingsState, expanded: bool) -> (bool, bool) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_millis().min(MAX_TICK_MS) as u64;
        self.last_tick = now;
        let (today, secs, hour) = (today_str(), now_naive(), Local::now().hour());
        let peeks_before = self.peeks.len();
        let mut chime = false;

        if self.focus.tick(dt, &today, &s.pomodoro).is_some() {
            chime = true;
        }
        self.water.roll_day(&today);

        for (id, kind) in self.todo.take_due(secs, s.todo.remind_start, s.todo.remind_end) {
            if let Some(t) = self.todo.find(id) {
                let source = PeekSource::Task(id, kind);
                self.peeks.push_back(Peek {
                    source,
                    title: t.title.clone(),
                    subtitle: header_for(source).to_string(),
                    shown_at: None,
                    url: None,
                });
                chime = true;
            }
        }
        if s.todo.meeting_countdown {
            chime |= self.queue_meeting_peeks();
        }
        if self.water.take_due(&s.water, secs, hour)
            && !self.peeks.iter().any(|p| p.source == PeekSource::Water)
        {
            self.peeks.push_back(Peek {
                source: PeekSource::Water,
                title: "Time to drink water".to_string(),
                subtitle: format!("{} of {}", fmt_litres(self.water.log.intake_ml), fmt_litres(goal_ml(&s.water))),
                shown_at: None,
                url: None,
            });
            chime = true;
        }

        // Expiry only counts while the peek is actually visible (collapsed island).
        if !expanded {
            if let Some(front) = self.peeks.front_mut() {
                match front.shown_at {
                    None => front.shown_at = Some(now),
                    Some(t) if t.elapsed() >= PEEK_TTL => {
                        self.peeks.pop_front();
                    }
                    _ => {}
                }
            }
        }
        (chime, self.peeks.len() != peeks_before)
    }

    /// G4: peek for timed ICS events 5 min before / at start, once per event+stage. True if any queued.
    fn queue_meeting_peeks(&mut self) -> bool {
        let now = Local::now().naive_local();
        let mut queued = false;
        for ev in self.ical.iter().filter(|e| !e.all_day) {
            let Some(start) = parse_ical_start(&ev.start) else { continue };
            // Cheap reject: only events within the window of interest.
            if (start - now).num_minutes() > 5 || (now - start).num_minutes() > 2 {
                continue;
            }
            let key = format!("{}{}", ev.summary, ev.start);
            let fired = self.meeting_fired.entry(key).or_default();
            let Some(stage) = due_stage(now, start, fired) else { continue };
            fired.push(stage);
            self.peeks.push_back(Peek {
                source: PeekSource::Meeting,
                title: meeting_text(&ev.summary, stage, kl::TITLE_MAX_CHARS),
                subtitle: header_for(PeekSource::Meeting).to_string(),
                shown_at: None,
                url: ev.join_url.clone(),
            });
            queued = true;
        }
        queued
    }

    /// G5: queue the end-of-focus muted-notification summary.
    pub fn push_focus_summary(&mut self, title: String) {
        self.peeks.push_back(Peek {
            source: PeekSource::FocusSummary,
            title,
            subtitle: header_for(PeekSource::FocusSummary).to_string(),
            shown_at: None,
            url: None,
        });
    }

    /// F1: queue the "Start a focus session?" nudge (one at a time).
    pub fn push_focus_nudge(&mut self) {
        if self.peeks.iter().any(|p| p.source == PeekSource::Focus) {
            return;
        }
        self.peeks.push_back(Peek {
            source: PeekSource::Focus,
            title: "Start a focus session?".to_string(),
            subtitle: header_for(PeekSource::Focus).to_string(),
            shown_at: None,
            url: None,
        });
    }

    /// Fetch the iCal feed when the URL changed or the cache window passed.
    pub fn maybe_fetch_ical(&mut self, s: &SettingsState, bus: &EventBus, rt: &tokio::runtime::Runtime) {
        let url = s.todo.calendar_ics_url.trim().to_string();
        if url.is_empty() {
            self.ical.clear();
            self.ical_url.clear();
            self.ical_fetched = None;
            return;
        }
        let stale = self.ical_fetched.is_none_or(|t| t.elapsed() > ICAL_REFRESH);
        if url == self.ical_url && !stale {
            return;
        }
        self.ical_url = url.clone();
        self.ical_fetched = Some(Instant::now());
        let bus = bus.clone();
        rt.spawn(async move {
            if let Ok(events) = fetch_ical_urls(vec![url]).await {
                bus.emit(AppEvent::CalendarUpdated(events));
            }
        });
    }

    pub fn page_action(&mut self, a: PageAction, s: &SettingsState) -> PageEffect {
        let (now, hour) = (now_naive(), Local::now().hour());
        match a {
            PageAction::FocusToggle => self.focus.toggle(),
            PageAction::FocusReset => self.focus.reset(&s.pomodoro),
            PageAction::FocusSkip => self.focus.skip(&s.pomodoro),
            PageAction::TodoField => return PageEffect::FocusInput,
            PageAction::TodoToggle(id) => {
                self.todo.toggle(id, s.todo.ordered, now);
            }
            PageAction::TodoDelete(id) => self.todo.delete(id),
            PageAction::CalMonth | PageAction::CalWeek => {
                let week = a == PageAction::CalWeek;
                self.cal.view = if week { CalView::Week } else { CalView::Month };
                return PageEffect::CalViewChanged { week };
            }
            PageAction::CalPrev | PageAction::CalNext => {
                let dir = if a == PageAction::CalPrev { -1 } else { 1 };
                self.cal.anchor = shift_anchor(self.cal.anchor, self.cal.view == CalView::Week, dir);
            }
            PageAction::CalDay(d) => {
                self.cal.selected = d;
                // Clicking a spill-over day in month view moves to its month.
                if self.cal.view == CalView::Month {
                    self.cal.anchor = d;
                }
            }
            PageAction::WaterDrink => self.water.drink(&s.water, now, hour),
            PageAction::WaterRefill => self.water.refill(),
            PageAction::WaterSnooze => self.water.snooze(now),
            PageAction::NoteSelect(_)
            | PageAction::NoteDelete(_)
            | PageAction::NoteCopy(_)
            | PageAction::NoteAsk(_)
            | PageAction::NoteField
            | PageAction::NoteAdd => {}
        }
        PageEffect::None
    }

    /// Enter pressed in the task field.
    pub fn submit_input(&mut self) {
        let text = self.input.take();
        if text.is_empty() {
            return;
        }
        if let Some(id) = self.todo.add(&text, now_naive()) {
            if let Some(start) = self.todo.find(id).and_then(|t| t.start) {
                self.cal.selected = date_of(start);
                self.cal.anchor = self.cal.selected;
            }
        }
    }

    /// Button on the front reminder peek. The peek is consumed.
    /// Returns a URL to open (meeting Join).
    pub fn peek_action(&mut self, act: PeekAction, s: &SettingsState) -> Option<String> {
        let p = self.peeks.pop_front()?;
        let (now, hour) = (now_naive(), Local::now().hour());
        match (p.source, act) {
            (PeekSource::Task(id, kind), PeekAction::Snooze(m)) => self.todo.snooze(id, kind, now, m),
            (PeekSource::Water, PeekAction::Snooze(_)) => self.water.snooze(now),
            (PeekSource::Water, PeekAction::Drink) => self.water.drink(&s.water, now, hour),
            (PeekSource::Focus, PeekAction::StartFocus) => {
                if !self.focus.timer.running {
                    self.focus.toggle();
                }
            }
            (PeekSource::Meeting, PeekAction::Join) => return p.url,
            _ => {}
        }
        None
    }

    /// Status-ring feed for "water" / "tasks" (None = use the battery ring).
    pub fn ring_progress(&self, s: &SettingsState) -> Option<(f32, Rgba)> {
        match s.general.status_ring.as_str() {
            "water" => Some((self.water.log.fraction(&s.water), colors::WATER_FILL)),
            "tasks" => {
                let (done, total) = self.todo.progress_today(now_naive());
                let f = if total == 0 { 0.0 } else { done as f32 / total as f32 };
                Some((f, colors::ACCENT_GREEN))
            }
            _ => None,
        }
    }

    /// Compact-pill label while the focus timer runs.
    pub fn focus_label(&self) -> Option<String> {
        let t = &self.focus.timer;
        t.running.then(|| {
            let what = if t.phase == Phase::Focus { "Focus" } else { "Break" };
            format!("{what} {}", fmt_mmss(t.remaining_ms))
        })
    }
}
