//! Expanded pages 3-5 (Pomodoro, To-do & Calendar, Water) and the reminder peek pill.
//! Each module draws its page and reports click targets as `PageAction`s; `ui_expanded` only
//! dispatches by page id and `main.rs` applies the actions.

pub mod common;
pub mod notes;
pub mod peek;
pub mod pomodoro;
pub mod prayer;
pub mod runtime;
pub mod shortcuts;
pub mod today;
pub mod todo;
pub mod water;
pub mod widgets;

use std::time::Instant;

use chrono::NaiveDate;

use crate::render::text_input::TextBuffer;
use crate::services::focus::FocusService;
use crate::services::ical::IcalEvent;
use crate::services::todo::{ReminderKind, TodoService};
use crate::services::water::WaterService;

/// Clickable things on pages 3-5.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PageAction {
    FocusToggle,
    FocusReset,
    FocusSkip,
    TodoField,
    TodoToggle(u64),
    TodoDelete(u64),
    CalMonth,
    CalWeek,
    CalPrev,
    CalNext,
    CalDay(NaiveDate),
    WaterDrink,
    WaterRefill,
    WaterSnooze,
    NoteSelect(usize),
    NoteDelete(usize),
    NoteCopy(usize),
    NoteAsk(usize),
    NoteField,
    NoteAdd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalView {
    Month,
    Week,
}

/// Calendar navigation state (UI only).
#[derive(Debug, Clone, Copy)]
pub struct CalendarUi {
    pub view: CalView,
    /// Any date inside the month / week being shown.
    pub anchor: NaiveDate,
    pub selected: NaiveDate,
}

/// Buttons on the reminder peek pill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeekAction {
    Snooze(u32),
    Dismiss,
    Drink,
    /// F1 nudge: start the Pomodoro.
    StartFocus,
    /// G4: open the meeting's join link.
    Join,
    /// G5: open the expanded island on the Today page.
    Show,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeekSource {
    /// G5 "Focus done · N notifications".
    FocusSummary,
    /// Notifications held back during a Discord call.
    CallSummary,
    Task(u64, ReminderKind),
    Water,
    /// G4 meeting countdown.
    Meeting,
    /// F1 "Start a focus session?" nudge.
    Focus,
}

/// A queued reminder; the front of the queue is shown as the peek pill while collapsed.
#[derive(Debug, Clone)]
pub struct Peek {
    pub source: PeekSource,
    pub title: String,
    pub subtitle: String,
    /// Set when it first became visible (drives the auto-dismiss).
    pub shown_at: Option<Instant>,
    /// Meeting join link (G4).
    pub url: Option<String>,
}

impl Peek {
    /// Buttons with the hint shown while the pointer is on them.
    pub fn buttons(&self) -> Vec<(&'static str, PeekAction)> {
        match self.source {
            PeekSource::Task(..) => vec![
                ("In 5 min", PeekAction::Snooze(5)),
                ("In 10 min", PeekAction::Snooze(10)),
                ("In 15 min", PeekAction::Snooze(15)),
                ("OK", PeekAction::Dismiss),
            ],
            PeekSource::Water => vec![
                ("Drink", PeekAction::Drink),
                ("In 15 min", PeekAction::Snooze(15)),
                ("OK", PeekAction::Dismiss),
            ],
            PeekSource::Meeting if self.url.is_some() => vec![
                ("Join", PeekAction::Join),
                ("Later", PeekAction::Dismiss),
            ],
            PeekSource::Meeting => vec![("OK", PeekAction::Dismiss)],
            PeekSource::FocusSummary | PeekSource::CallSummary => vec![
                ("Show", PeekAction::Show),
                ("OK", PeekAction::Dismiss),
            ],
            PeekSource::Focus => vec![
                ("Start", PeekAction::StartFocus),
                ("Later", PeekAction::Dismiss),
            ],
        }
    }
}

/// Runtime data the pages need each frame.
pub struct PagesVm<'a> {
    pub focus: &'a FocusService,
    pub todo: &'a TodoService,
    pub water: &'a WaterService,
    pub ical: &'a [IcalEvent],
    pub cal: &'a CalendarUi,
    pub input: &'a TextBuffer,
    pub input_focused: bool,
    /// Naive-local "now" seconds and its date.
    pub now_secs: i64,
    pub today: NaiveDate,
}
