//! 2-column macOS Tahoe / Lucent-Obsidian Calendar & Agenda popup panel.
//!
//! Layout (`640x430`, `18px` outer padding, `16px` column gap):
//! - Left column (`304px`): Month title (`16px` SemiBold) + `<` / `Today` / `>` pill
//!   buttons, 7 weekday headers (`M T W T F S S`), 6x7 day grid (`40x40` cells,
//!   glowing accent circle on Today, soft ring on Selected day, event indicator dot).
//! - Right column (`284px`): Selected Date header + live clock badge, scrollable
//!   event cards (`rgba(255,255,255,0.065)` with left accent bar, time + title +
//!   location), and bottom Quick Add bar (`+ Quick event...` input + accent `Add`
//!   pill button).

use std::cell::RefCell;
use std::time::{Duration, Instant};

use chrono::{Datelike, Days, Local, NaiveDate, Timelike};
use neux_glass_wgpu::{quad_flags, UiQuad};
use serde::{Deserialize, Serialize};

use super::{on_color, type_scale,
    PopupAction, PopupDrawList, PopupKey, PopupTheme, Rect, TextAlign, TextDrawItem, TextWeight,
};

pub const CALENDAR_WIDTH: f32 = 640.0;
pub const CALENDAR_HEIGHT: f32 = 430.0;
pub const CALENDAR_GRID_CELLS: usize = 42;

const PANEL_PAD: f32 = 18.0;
const COLUMN_GAP: f32 = 16.0;
const LEFT_COL_WIDTH: f32 = 304.0;
const DAY_CELL_SIZE: f32 = 40.0;
const DAY_CELL_GAP_X: f32 = 4.0;
const DAY_CELL_GAP_Y: f32 = 8.0;
const EVENT_CARD_HEIGHT: f32 = 54.0;
const EVENT_CARD_GAP: f32 = 8.0;
const QUICK_ADD_HEIGHT: f32 = 38.0;

const WEEKDAY_HEADERS: [&str; 7] = ["M", "T", "W", "T", "F", "S", "S"];

const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

const MONTH_SHORT_NAMES: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

const WEEKDAY_FULL_NAMES: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

const DAY_LABELS: [&str; 32] = [
    "", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
    "17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31",
];

thread_local! {
    static CACHED_MONTH_GRID: RefCell<Option<((i32, u32, NaiveDate), [CalendarCell; CALENDAR_GRID_CELLS])>> =
        const { RefCell::new(None) };
    static CACHED_LOCAL_CLOCK: RefCell<Option<(Instant, bool, bool, String)>> =
        const { RefCell::new(None) };
}

fn cached_local_clock_string(use_24h: bool, show_seconds: bool) -> String {
    let now_inst = Instant::now();
    let ttl = if show_seconds {
        Duration::from_millis(250)
    } else {
        Duration::from_millis(1000)
    };
    CACHED_LOCAL_CLOCK.with(|slot| {
        let mut borrow = slot.borrow_mut();
        if let Some((ts, c24, csec, ref cached)) = *borrow {
            if c24 == use_24h && csec == show_seconds && now_inst.saturating_duration_since(ts) < ttl
            {
                return cached.clone();
            }
        }
        let now_local = Local::now();
        let formatted = format_clock_time(
            now_local.hour(),
            now_local.minute(),
            now_local.second(),
            use_24h,
            show_seconds,
        );
        *borrow = Some((now_inst, use_24h, show_seconds, formatted.clone()));
        formatted
    })
}

fn format_selected_date_header(date: NaiveDate) -> String {
    let wd = WEEKDAY_FULL_NAMES
        .get(date.weekday().num_days_from_monday() as usize)
        .copied()
        .unwrap_or("Day");
    let mo = MONTH_SHORT_NAMES
        .get(date.month0() as usize)
        .copied()
        .unwrap_or("Mon");
    format!("{wd}, {mo} {:02}", date.day())
}

/// Single day cell inside the 42-cell (6 rows x 7 cols) calendar month grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalendarCell {
    pub date: NaiveDate,
    pub in_current_month: bool,
    pub is_today: bool,
}

/// Agenda / iCal event entry rendered in the right column.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalendarEvent {
    pub id: String,
    pub title: String,
    pub date: NaiveDate,
    pub start_time: String,
    pub end_time: String,
    pub location: Option<String>,
    pub color_rgba: [f32; 4],
}

/// World clock city entry rendered in the right column footer or metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldClockEntry {
    pub label: String,
    /// Fixed UTC offset in minutes (e.g. `-300` for EST, `+540` for JST).
    pub utc_offset_minutes: i32,
}

/// Interactive hit targets inside the Calendar popup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalendarHitTarget {
    PrevMonth,
    NextMonth,
    TodayButton,
    DayCell(usize),
    QuickAddInput,
    QuickAddSubmit,
}

/// Pure computed geometry for the 2-column Calendar & Agenda popup.
#[derive(Debug, Clone)]
pub struct CalendarLayout {
    pub bounds: Rect,
    pub left_column: Rect,
    pub right_column: Rect,
    pub month_label: Rect,
    pub prev_btn: Rect,
    pub today_btn: Rect,
    pub next_btn: Rect,
    pub weekday_rects: Vec<Rect>,
    pub day_cells: Vec<(usize, Rect)>,
    pub clock_rect: Rect,
    pub agenda_header: Rect,
    pub agenda_viewport: Rect,
    pub agenda_rows: Vec<(usize, Rect)>,
    pub max_scroll: f32,
    pub quick_add_input: Rect,
    pub quick_add_btn: Rect,
}

impl CalendarLayout {
    pub fn hit_test(&self, x: f32, y: f32) -> Option<CalendarHitTarget> {
        if self.prev_btn.contains(x, y) {
            return Some(CalendarHitTarget::PrevMonth);
        }
        if self.today_btn.contains(x, y) {
            return Some(CalendarHitTarget::TodayButton);
        }
        if self.next_btn.contains(x, y) {
            return Some(CalendarHitTarget::NextMonth);
        }
        if self.quick_add_btn.contains(x, y) {
            return Some(CalendarHitTarget::QuickAddSubmit);
        }
        if self.quick_add_input.contains(x, y) {
            return Some(CalendarHitTarget::QuickAddInput);
        }
        for &(idx, rect) in &self.day_cells {
            if rect.contains(x, y) {
                return Some(CalendarHitTarget::DayCell(idx));
            }
        }
        None
    }
}

/// State model for the 2-column macOS Tahoe Calendar & Agenda popup.
#[derive(Debug, Clone)]
pub struct CalendarState {
    pub display_year: i32,
    pub display_month: u32,
    pub today: NaiveDate,
    pub selected_date: NaiveDate,
    pub use_24h: bool,
    pub show_seconds: bool,
    pub events: Vec<CalendarEvent>,
    pub world_clocks: Vec<WorldClockEntry>,
    pub hovered: Option<CalendarHitTarget>,
    pub scroll_offset: f32,
    pub scroll_target: f32,
    pub quick_add_text: String,
    pub quick_add_focused: bool,
}

impl Default for CalendarState {
    fn default() -> Self {
        let today = Local::now().date_naive();
        Self {
            display_year: today.year(),
            display_month: today.month(),
            today,
            selected_date: today,
            use_24h: false,
            show_seconds: false,
            events: Vec::new(),
            world_clocks: vec![
                WorldClockEntry {
                    label: "Cupertino".to_string(),
                    utc_offset_minutes: -420,
                },
                WorldClockEntry {
                    label: "London".to_string(),
                    utc_offset_minutes: 0,
                },
                WorldClockEntry {
                    label: "Tokyo".to_string(),
                    utc_offset_minutes: 540,
                },
            ],
            hovered: None,
            scroll_offset: 0.0,
            scroll_target: 0.0,
            quick_add_text: String::new(),
            quick_add_focused: false,
        }
    }
}

impl CalendarState {
    pub fn preferred_size(&self) -> [f32; 2] {
        [CALENDAR_WIDTH, CALENDAR_HEIGHT]
    }

    pub fn prev_month(&mut self) {
        if self.display_month == 1 {
            self.display_year -= 1;
            self.display_month = 12;
        } else {
            self.display_month -= 1;
        }
    }

    pub fn next_month(&mut self) {
        if self.display_month == 12 {
            self.display_year += 1;
            self.display_month = 1;
        } else {
            self.display_month += 1;
        }
    }

    pub fn jump_to_today(&mut self) {
        self.display_year = self.today.year();
        self.display_month = self.today.month();
        self.selected_date = self.today;
        self.scroll_offset = 0.0;
        self.scroll_target = 0.0;
    }

    /// Generate the 42 cells (6 weeks x 7 days, Monday-first) for the displayed month.
    /// Cached per `(display_year, display_month, today)` so 60fps open/close animations
    /// avoid recomputing date arithmetic every frame.
    pub fn month_grid(&self) -> [CalendarCell; CALENDAR_GRID_CELLS] {
        let key = (self.display_year, self.display_month, self.today);
        CACHED_MONTH_GRID.with(|slot| {
            let mut borrow = slot.borrow_mut();
            if let Some((cached_key, grid)) = *borrow {
                if cached_key == key {
                    return grid;
                }
            }
            let grid = build_month_grid(self.display_year, self.display_month, self.today);
            *borrow = Some((key, grid));
            grid
        })
    }

    /// Return agenda events scheduled on `self.selected_date`.
    pub fn events_for_selected_date(&self) -> Vec<&CalendarEvent> {
        self.events
            .iter()
            .filter(|ev| ev.date == self.selected_date)
            .collect()
    }

    /// Add the current `quick_add_text` as a real [`CalendarEvent`] on `self.selected_date`.
    /// Returns `true` when an event was created.
    pub fn commit_quick_add(&mut self) -> bool {
        let title = self.quick_add_text.trim().to_string();
        if title.is_empty() {
            return false;
        }
        let next_idx = self.events.len() + 1;
        self.events.push(CalendarEvent {
            id: format!("quick-{}-{next_idx}", self.selected_date),
            title,
            date: self.selected_date,
            start_time: "All day".to_string(),
            end_time: String::new(),
            location: None,
            color_rgba: [0.35, 0.78, 0.98, 1.0],
        });
        self.quick_add_text.clear();
        let max_scroll = self.build_layout().max_scroll;
        self.scroll_offset = max_scroll;
        self.scroll_target = max_scroll;
        true
    }

    pub fn build_layout(&self) -> CalendarLayout {
        let bounds = Rect::new(0.0, 0.0, CALENDAR_WIDTH, CALENDAR_HEIGHT);
        let col_h = CALENDAR_HEIGHT - PANEL_PAD * 2.0; // 394.0
        let left_column = Rect::new(PANEL_PAD, PANEL_PAD, LEFT_COL_WIDTH, col_h);
        let right_x = left_column.right() + COLUMN_GAP; // 338.0
        let right_w = CALENDAR_WIDTH - right_x - PANEL_PAD; // 284.0
        let right_column = Rect::new(right_x, PANEL_PAD, right_w, col_h);

        // Left column header: Month title (16px SemiBold) + < / Today / > pills
        let header_h = 30.0;
        let nav_btn_w = 28.0;
        let today_w = 54.0;
        let btn_gap = 5.0;
        let next_btn = Rect::new(
            left_column.right() - nav_btn_w,
            left_column.y,
            nav_btn_w,
            header_h,
        );
        let today_btn = Rect::new(
            next_btn.x - btn_gap - today_w,
            left_column.y,
            today_w,
            header_h,
        );
        let prev_btn = Rect::new(
            today_btn.x - btn_gap - nav_btn_w,
            left_column.y,
            nav_btn_w,
            header_h,
        );
        let month_label = Rect::new(
            left_column.x + 2.0,
            left_column.y,
            (prev_btn.x - left_column.x - 8.0).max(110.0),
            header_h,
        );

        // 7 Weekday headers (M T W T F S S) aligned with 40x40 day cells (7*40 + 6*4 = 304)
        let weekday_y = left_column.y + header_h + 16.0;
        let mut weekday_rects = Vec::with_capacity(7);
        for col in 0..7 {
            weekday_rects.push(Rect::new(
                left_column.x + col as f32 * (DAY_CELL_SIZE + DAY_CELL_GAP_X),
                weekday_y,
                DAY_CELL_SIZE,
                20.0,
            ));
        }

        // 6x7 day cells (40x40 each, 4px horizontal gap, 8px vertical gap -> 280px tall)
        let grid_y = weekday_y + 28.0;
        let mut day_cells = Vec::with_capacity(CALENDAR_GRID_CELLS);
        for idx in 0..CALENDAR_GRID_CELLS {
            let row = idx / 7;
            let col = idx % 7;
            day_cells.push((
                idx,
                Rect::new(
                    left_column.x + col as f32 * (DAY_CELL_SIZE + DAY_CELL_GAP_X),
                    grid_y + row as f32 * (DAY_CELL_SIZE + DAY_CELL_GAP_Y),
                    DAY_CELL_SIZE,
                    DAY_CELL_SIZE,
                ),
            ));
        }

        // Compact live clock footer under the calendar grid on the left column
        let grid_bottom = grid_y + 6.0 * DAY_CELL_SIZE + 5.0 * DAY_CELL_GAP_Y;
        let clock_rect = Rect::new(
            left_column.x,
            (grid_bottom + 10.0).min(left_column.bottom() - 28.0),
            left_column.width,
            28.0,
        );

        // Right column: Selected Date header + scrollable event cards + bottom Quick Add bar
        let agenda_header = Rect::new(right_column.x, right_column.y, right_column.width, 30.0);

        let quick_add_y = right_column.bottom() - QUICK_ADD_HEIGHT;
        let add_btn_w = 60.0;
        let add_gap = 8.0;
        let quick_add_input = Rect::new(
            right_column.x,
            quick_add_y,
            right_column.width - add_btn_w - add_gap,
            QUICK_ADD_HEIGHT,
        );
        let quick_add_btn = Rect::new(
            quick_add_input.right() + add_gap,
            quick_add_y,
            add_btn_w,
            QUICK_ADD_HEIGHT,
        );

        let agenda_top = agenda_header.bottom() + 12.0;
        let agenda_h = (quick_add_y - 12.0 - agenda_top).max(60.0);
        let agenda_viewport = Rect::new(right_column.x, agenda_top, right_column.width, agenda_h);

        let day_event_count = self
            .events
            .iter()
            .filter(|ev| ev.date == self.selected_date)
            .count();
        let total_events_h = if day_event_count == 0 {
            0.0
        } else {
            day_event_count as f32 * EVENT_CARD_HEIGHT
                + (day_event_count.saturating_sub(1)) as f32 * EVENT_CARD_GAP
        };
        let max_scroll = (total_events_h - agenda_viewport.height).max(0.0);
        let scroll = self.scroll_offset.clamp(0.0, max_scroll);

        let mut agenda_rows = Vec::with_capacity(day_event_count);
        for idx in 0..day_event_count {
            let ry = agenda_viewport.y + idx as f32 * (EVENT_CARD_HEIGHT + EVENT_CARD_GAP) - scroll;
            let row = Rect::new(
                agenda_viewport.x,
                ry,
                agenda_viewport.width,
                EVENT_CARD_HEIGHT,
            );
            if row.y >= agenda_viewport.y - 1.0 && row.bottom() <= agenda_viewport.bottom() + 1.0 {
                agenda_rows.push((idx, row));
            }
        }

        CalendarLayout {
            bounds,
            left_column,
            right_column,
            month_label,
            prev_btn,
            today_btn,
            next_btn,
            weekday_rects,
            day_cells,
            clock_rect,
            agenda_header,
            agenda_viewport,
            agenda_rows,
            max_scroll,
            quick_add_input,
            quick_add_btn,
        }
    }

    pub fn handle_pointer_move(&mut self, x: f32, y: f32) {
        let layout = self.build_layout();
        self.hovered = layout.hit_test(x, y);
    }

    pub fn handle_scroll(&mut self, delta_y: f32) {
        let layout = self.build_layout();
        self.scroll_target = (self.scroll_target - delta_y * 40.0).clamp(0.0, layout.max_scroll);
    }

    /// Advance smooth inertia scrolling toward `scroll_target`.
    /// Returns `true` while still gliding.
    pub fn step_scroll(&mut self, dt: f32) -> bool {
        let diff = self.scroll_target - self.scroll_offset;
        if diff.abs() < 0.25 {
            self.scroll_offset = self.scroll_target;
            return false;
        }
        let dt = dt.clamp(0.001, 0.1);
        let alpha = 1.0 - (-16.0 * dt).exp();
        self.scroll_offset += diff * alpha;
        true
    }

    pub fn handle_click(&mut self, x: f32, y: f32) -> PopupAction {
        let layout = self.build_layout();
        match layout.hit_test(x, y) {
            Some(CalendarHitTarget::PrevMonth) => {
                self.quick_add_focused = false;
                self.prev_month();
                PopupAction::None
            }
            Some(CalendarHitTarget::NextMonth) => {
                self.quick_add_focused = false;
                self.next_month();
                PopupAction::None
            }
            Some(CalendarHitTarget::TodayButton) => {
                self.quick_add_focused = false;
                self.jump_to_today();
                PopupAction::SelectCalendarDate {
                    year: self.selected_date.year(),
                    month: self.selected_date.month(),
                    day: self.selected_date.day(),
                }
            }
            Some(CalendarHitTarget::DayCell(idx)) => {
                self.quick_add_focused = false;
                let grid = self.month_grid();
                if let Some(cell) = grid.get(idx) {
                    self.selected_date = cell.date;
                    self.display_year = cell.date.year();
                    self.display_month = cell.date.month();
                    self.scroll_offset = 0.0;
                    self.scroll_target = 0.0;
                    return PopupAction::SelectCalendarDate {
                        year: cell.date.year(),
                        month: cell.date.month(),
                        day: cell.date.day(),
                    };
                }
                PopupAction::None
            }
            Some(CalendarHitTarget::QuickAddInput) => {
                self.quick_add_focused = true;
                PopupAction::None
            }
            Some(CalendarHitTarget::QuickAddSubmit) => {
                self.commit_quick_add();
                PopupAction::None
            }
            None => {
                self.quick_add_focused = false;
                PopupAction::None
            }
        }
    }

    pub fn handle_key(&mut self, key: PopupKey) -> PopupAction {
        match key {
            PopupKey::Escape => {
                if !self.quick_add_text.is_empty() {
                    self.quick_add_text.clear();
                    self.quick_add_focused = false;
                    PopupAction::None
                } else {
                    self.quick_add_focused = false;
                    PopupAction::ClosePopup
                }
            }
            PopupKey::Enter => {
                if !self.quick_add_text.trim().is_empty() {
                    self.commit_quick_add();
                }
                PopupAction::None
            }
            PopupKey::Backspace => {
                self.quick_add_text.pop();
                PopupAction::None
            }
            PopupKey::Char(ch) if !ch.is_control() => {
                self.quick_add_focused = true;
                if self.quick_add_text.len() < 80 {
                    self.quick_add_text.push(ch);
                }
                PopupAction::None
            }
            PopupKey::Left if !self.quick_add_focused => {
                self.prev_month();
                PopupAction::None
            }
            PopupKey::Right if !self.quick_add_focused => {
                self.next_month();
                PopupAction::None
            }
            _ => PopupAction::None,
        }
    }

    pub fn build_draw_list(&self, theme: &PopupTheme) -> PopupDrawList {
        let layout = self.build_layout();
        let grid = self.month_grid();
        let mut dl = PopupDrawList::new(CALENDAR_WIDTH, CALENDAR_HEIGHT);
        dl.quads.reserve(64);
        dl.texts.reserve(64);

        // Precompute a 42-bit mask of which calendar cells have events in O(N) instead of O(42*N)
        let mut event_days_mask: u64 = 0;
        if !self.events.is_empty() {
            let first_date = grid[0].date;
            let last_date = grid[CALENDAR_GRID_CELLS - 1].date;
            for ev in &self.events {
                if ev.date >= first_date && ev.date <= last_date {
                    let offset = (ev.date - first_date).num_days();
                    if (0..CALENDAR_GRID_CELLS as i64).contains(&offset) {
                        event_days_mask |= 1u64 << (offset as u32);
                    }
                }
            }
        }

        // Translucent smoked obsidian shell with single razor-thin 1.0px outer rim
        dl.push_bordered(
            layout.bounds,
            theme.surface_bg,
            theme.border_color,
            1.0,
            theme.corner_radius,
        );

        // Subtle vertical column divider
        dl.push_solid(
            Rect::new(
                layout.left_column.right() + COLUMN_GAP * 0.5,
                PANEL_PAD + 4.0,
                1.0,
                CALENDAR_HEIGHT - PANEL_PAD * 2.0 - 8.0,
            ),
            theme.divider_color,
            0.5,
        );

        // Left column header: Month & year (16px SemiBold)
        let month_name = MONTH_NAMES
            .get((self.display_month.saturating_sub(1)) as usize)
            .copied()
            .unwrap_or("Month");
        dl.push_text(TextDrawItem::new(
            layout.month_label,
            format!("{month_name} {}", self.display_year),
            type_scale::TITLE,
            theme.text_primary,
            TextAlign::Left,
            TextWeight::SemiBold,
        ));

        for (target, rect, label) in [
            (CalendarHitTarget::PrevMonth, layout.prev_btn, "<"),
            (CalendarHitTarget::TodayButton, layout.today_btn, "Today"),
            (CalendarHitTarget::NextMonth, layout.next_btn, ">"),
        ] {
            let hov = self.hovered == Some(target);
            dl.push_solid(
                rect,
                if hov {
                    theme.card_hover_bg
                } else {
                    theme.card_bg
                },
                rect.height * 0.5,
            );
            dl.push_text(TextDrawItem::new(
                rect,
                label,
                type_scale::BODY,
                theme.text_primary,
                TextAlign::Center,
                TextWeight::SemiBold,
            ));
        }

        // 7 Weekday headers (M T W T F S S)
        for (col, rect) in layout.weekday_rects.iter().enumerate() {
            dl.push_text(TextDrawItem::new(
                *rect,
                WEEKDAY_HEADERS[col],
                type_scale::CAPTION,
                theme.text_muted,
                TextAlign::Center,
                TextWeight::SemiBold,
            ));
        }

        // 42 day cells (40x40 each)
        for &(idx, rect) in &layout.day_cells {
            let cell = grid[idx];
            let is_selected = cell.date == self.selected_date;
            let is_hovered = self.hovered == Some(CalendarHitTarget::DayCell(idx));
            let circle_rect = rect.inset(2.0, 2.0); // 36x36 circle inside 40x40 cell

            if cell.is_today {
                let mut q = UiQuad::solid(
                    [circle_rect.x, circle_rect.y],
                    [circle_rect.width, circle_rect.height],
                    theme.accent,
                    circle_rect.width * 0.5,
                );
                q.glow_strength = 0.45;
                dl.push_quad(q);
            } else if is_selected {
                dl.push_solid(circle_rect, theme.accent_soft, circle_rect.width * 0.5);
            } else if is_hovered {
                dl.push_solid(circle_rect, theme.card_hover_bg, circle_rect.width * 0.5);
            }

            let text_color = if cell.is_today {
                on_color(theme.accent)
            } else if cell.in_current_month {
                theme.text_primary
            } else {
                [theme.text_muted[0], theme.text_muted[1], theme.text_muted[2], 0.50]
            };
            let has_events = (event_days_mask & (1u64 << idx)) != 0;
            let day_text_rect = Rect::new(
                circle_rect.x,
                circle_rect.y + if has_events { 2.5 } else { 4.5 },
                circle_rect.width,
                22.0,
            );
            let day_label = DAY_LABELS
                .get(cell.date.day() as usize)
                .copied()
                .unwrap_or("");
            dl.push_text(TextDrawItem::new(
                day_text_rect,
                day_label,
                type_scale::LABEL,
                text_color,
                TextAlign::Center,
                if cell.is_today || is_selected {
                    TextWeight::Bold
                } else {
                    TextWeight::Medium
                },
            ));

            if has_events {
                let dot_color = if cell.is_today {
                    on_color(theme.accent)
                } else {
                    theme.accent
                };
                dl.push_circle(circle_rect.center_x(), circle_rect.bottom() - 4.5, 2.0, dot_color);
            }
        }

        // Compact live local clock strip below the 6x7 grid (cached across animation frames)
        let formatted_now = cached_local_clock_string(self.use_24h, self.show_seconds);
        dl.push_solid(layout.clock_rect, theme.card_bg, 10.0);
        dl.push_text(TextDrawItem::new(
            Rect::new(layout.clock_rect.x + 10.0, layout.clock_rect.y, 120.0, layout.clock_rect.height),
            "Local Time",
            type_scale::CAPTION,
            theme.text_muted,
            TextAlign::Left,
            TextWeight::SemiBold,
        ));
        dl.push_text(TextDrawItem::new(
            Rect::new(
                layout.clock_rect.right() - 120.0,
                layout.clock_rect.y,
                110.0,
                layout.clock_rect.height,
            ),
            formatted_now,
            type_scale::BODY,
            theme.text_primary,
            TextAlign::Right,
            TextWeight::SemiBold,
        ));

        // Right column: Selected Date header ("Wednesday, Dec 16") without chrono format-string parsing
        let selected_header_text = format_selected_date_header(self.selected_date);
        dl.push_text(TextDrawItem::new(
            layout.agenda_header,
            selected_header_text,
            type_scale::TITLE,
            theme.text_primary,
            TextAlign::Left,
            TextWeight::SemiBold,
        ));

        // Scrollable event cards
        let day_events = self.events_for_selected_date();
        if day_events.is_empty() {
            let empty_card = Rect::new(
                layout.agenda_viewport.x,
                layout.agenda_viewport.y,
                layout.agenda_viewport.width,
                64.0,
            );
            dl.push_solid(empty_card, theme.card_bg, 12.0);
            dl.push_text(TextDrawItem::new(
                Rect::new(empty_card.x + 14.0, empty_card.y + 12.0, empty_card.width - 28.0, 18.0),
                "No scheduled events",
                type_scale::LABEL,
                theme.text_secondary,
                TextAlign::Left,
                TextWeight::Medium,
            ));
            dl.push_text(TextDrawItem::new(
                Rect::new(empty_card.x + 14.0, empty_card.y + 34.0, empty_card.width - 28.0, 16.0),
                "Type below to quick-add an event",
                type_scale::CAPTION,
                theme.text_muted,
                TextAlign::Left,
                TextWeight::Regular,
            ));
        } else {
            for &(ev_idx, row) in &layout.agenda_rows {
                if let Some(ev) = day_events.get(ev_idx) {
                    dl.push_solid(row, theme.card_bg, 12.0);
                    // Left accent bar
                    dl.push_solid(
                        Rect::new(row.x + 8.0, row.y + 10.0, 3.5, row.height - 20.0),
                        ev.color_rgba,
                        1.75,
                    );
                    dl.push_text(TextDrawItem::new(
                        Rect::new(row.x + 20.0, row.y + 9.0, row.width - 30.0, 18.0),
                        ev.title.clone(),
                        type_scale::LABEL,
                        theme.text_primary,
                        TextAlign::Left,
                        TextWeight::SemiBold,
                    ));
                    let time_part = if ev.end_time.is_empty() {
                        ev.start_time.clone()
                    } else {
                        format!("{} - {}", ev.start_time, ev.end_time)
                    };
                    let subtitle = match &ev.location {
                        Some(loc) if !loc.is_empty() => format!("{time_part} · {loc}"),
                        _ => time_part,
                    };
                    dl.push_text(TextDrawItem::new(
                        Rect::new(row.x + 20.0, row.y + 29.0, row.width - 30.0, 16.0),
                        subtitle,
                        type_scale::CAPTION,
                        theme.text_secondary,
                        TextAlign::Left,
                        TextWeight::Regular,
                    ));
                }
            }
        }

        // Bottom Quick Add bar: "+ Quick event..." borderless text input + accent "Add" pill
        let input_hovered = self.hovered == Some(CalendarHitTarget::QuickAddInput);
        let input_bg = if self.quick_add_focused {
            theme.card_hover_bg
        } else if input_hovered {
            theme.fill(0.07)
        } else {
            theme.input_bg
        };
        dl.push_solid(layout.quick_add_input, input_bg, 12.0);
        let (input_label, input_color) = if self.quick_add_text.is_empty() {
            ("+ Quick event...".to_string(), theme.text_muted)
        } else if self.quick_add_focused {
            (format!("{}|", self.quick_add_text), theme.text_primary)
        } else {
            (self.quick_add_text.clone(), theme.text_primary)
        };
        dl.push_text(TextDrawItem::new(
            layout.quick_add_input.inset(12.0, 0.0),
            input_label,
            type_scale::BODY,
            input_color,
            TextAlign::Left,
            TextWeight::Regular,
        ));

        let add_hovered = self.hovered == Some(CalendarHitTarget::QuickAddSubmit);
        let add_enabled = !self.quick_add_text.trim().is_empty();
        let add_bg = if add_hovered {
            [theme.accent[0], theme.accent[1], theme.accent[2], 0.95]
        } else if add_enabled {
            [theme.accent[0], theme.accent[1], theme.accent[2], 0.80]
        } else {
            [theme.accent[0], theme.accent[1], theme.accent[2], 0.32]
        };
        let mut add_quad = UiQuad {
            pos: [layout.quick_add_btn.x, layout.quick_add_btn.y],
            size: [layout.quick_add_btn.width, layout.quick_add_btn.height],
            color: add_bg,
            corner_radius: 12.0,
            border_width: 0.0,
            border_color: [0.0; 4],
            glow_strength: if add_enabled { 0.30 } else { 0.0 },
            flags: quad_flags::SOLID,
            ..UiQuad::default()
        };
        if add_hovered {
            add_quad.glow_strength = 0.45;
        }
        dl.push_quad(add_quad);
        dl.push_text(TextDrawItem::new(
            layout.quick_add_btn,
            "Add",
            type_scale::BODY,
            if add_enabled || add_hovered {
                on_color(theme.accent)
            } else {
                theme.text_primary
            },
            TextAlign::Center,
            TextWeight::SemiBold,
        ));

        dl
    }
}

/// Build an exact 42-cell (6 rows x 7 columns, Monday-first) calendar grid for `(year, month)`.
pub fn build_month_grid(
    year: i32,
    month: u32,
    today: NaiveDate,
) -> [CalendarCell; CALENDAR_GRID_CELLS] {
    let clamped_month = month.clamp(1, 12);
    let first = NaiveDate::from_ymd_opt(year, clamped_month, 1)
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(2026, 1, 1).unwrap_or(NaiveDate::MIN));
    let leading_days = u64::from(first.weekday().num_days_from_monday());
    let grid_start = first.checked_sub_days(Days::new(leading_days)).unwrap_or(first);

    std::array::from_fn(|i| {
        let date = grid_start
            .checked_add_days(Days::new(i as u64))
            .unwrap_or(grid_start);
        CalendarCell {
            date,
            in_current_month: date.year() == year && date.month() == clamped_month,
            is_today: date == today,
        }
    })
}

/// Format wall-clock time according to `use_24h` and `show_seconds`.
pub fn format_clock_time(
    hour: u32,
    minute: u32,
    second: u32,
    use_24h: bool,
    show_seconds: bool,
) -> String {
    let h = hour % 24;
    let m = minute % 60;
    let s = second % 60;
    if use_24h {
        if show_seconds {
            format!("{h:02}:{m:02}:{s:02}")
        } else {
            format!("{h:02}:{m:02}")
        }
    } else {
        let period = if h < 12 { "AM" } else { "PM" };
        let h12 = match h % 12 {
            0 => 12,
            v => v,
        };
        if show_seconds {
            format!("{h12}:{m:02}:{s:02} {period}")
        } else {
            format!("{h12}:{m:02} {period}")
        }
    }
}

/// Format a UTC clock shifted by `offset_minutes`, returning `(formatted_time, day_delta)`.
pub fn format_world_clock(
    utc_hour: u32,
    utc_minute: u32,
    utc_second: u32,
    offset_minutes: i32,
    use_24h: bool,
    show_seconds: bool,
) -> (String, i32) {
    let total_minutes = (utc_hour as i32) * 60 + (utc_minute as i32) + offset_minutes;
    let day_delta = total_minutes.div_euclid(1440);
    let wrapped = total_minutes.rem_euclid(1440);
    let hour = (wrapped / 60) as u32;
    let minute = (wrapped % 60) as u32;
    (
        format_clock_time(hour, minute, utc_second, use_24h, show_seconds),
        day_delta,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn month_grid_has_42_cells_monday_first_and_marks_today() {
        let today = NaiveDate::from_ymd_opt(2026, 3, 15).unwrap();
        let grid = build_month_grid(2026, 3, today);
        assert_eq!(grid.len(), 42);
        // March 1, 2026 is a Sunday -> Monday-first index 6 is 2026-03-01
        assert_eq!(grid[6].date, NaiveDate::from_ymd_opt(2026, 3, 1).unwrap());
        assert!(!grid[0].in_current_month);
        assert!(grid[6].in_current_month);
        assert!(grid[20].is_today);
        assert!(!grid[37].in_current_month);
    }

    #[test]
    fn clock_formatting_supports_12h_24h_and_seconds() {
        assert_eq!(format_clock_time(0, 5, 9, false, false), "12:05 AM");
        assert_eq!(format_clock_time(13, 45, 7, false, true), "1:45:07 PM");
        assert_eq!(format_clock_time(13, 45, 7, true, false), "13:45");
        assert_eq!(format_clock_time(13, 45, 7, true, true), "13:45:07");

        let (tokyo, delta) = format_world_clock(20, 30, 0, 540, true, false);
        assert_eq!(tokyo, "05:30");
        assert_eq!(delta, 1);
    }

    #[test]
    fn calendar_lucent_layout_dimensions_and_hit_testing() {
        let today = NaiveDate::from_ymd_opt(2026, 1, 10).unwrap();
        let mut cal = CalendarState {
            display_year: 2026,
            display_month: 1,
            today,
            selected_date: today,
            ..CalendarState::default()
        };
        let layout = cal.build_layout();
        assert_eq!(layout.bounds.width, 640.0);
        assert_eq!(layout.bounds.height, 430.0);
        assert_eq!(layout.left_column.width, 304.0);
        assert_eq!(layout.right_column.width, 284.0);
        assert_eq!(layout.day_cells.len(), 42);
        assert_eq!(layout.day_cells[0].1.width, 40.0);
        assert_eq!(layout.day_cells[0].1.height, 40.0);

        // Prev month wraps Jan 2026 -> Dec 2025
        cal.handle_click(layout.prev_btn.center_x(), layout.prev_btn.center_y());
        assert_eq!((cal.display_year, cal.display_month), (2025, 12));

        // Next month returns to Jan 2026
        cal.handle_click(layout.next_btn.center_x(), layout.next_btn.center_y());
        assert_eq!((cal.display_year, cal.display_month), (2026, 1));

        // Clicking a cell selects its date
        let target_rect = layout.day_cells[10].1;
        let action = cal.handle_click(target_rect.center_x(), target_rect.center_y());
        assert!(matches!(action, PopupAction::SelectCalendarDate { .. }));
    }

    #[test]
    fn calendar_quick_add_creates_event_via_click_and_enter() {
        let today = NaiveDate::from_ymd_opt(2026, 4, 16).unwrap();
        let mut cal = CalendarState {
            display_year: 2026,
            display_month: 4,
            today,
            selected_date: today,
            ..CalendarState::default()
        };
        let layout = cal.build_layout();

        // Click input, type, and press Enter
        cal.handle_click(
            layout.quick_add_input.center_x(),
            layout.quick_add_input.center_y(),
        );
        assert!(cal.quick_add_focused);
        for ch in "Design Review".chars() {
            cal.handle_key(PopupKey::Char(ch));
        }
        cal.handle_key(PopupKey::Enter);
        assert_eq!(cal.events_for_selected_date().len(), 1);
        assert_eq!(cal.events_for_selected_date()[0].title, "Design Review");
        assert!(cal.quick_add_text.is_empty());

        // Type another and click Add pill button
        for ch in "Team Sync".chars() {
            cal.handle_key(PopupKey::Char(ch));
        }
        cal.handle_click(
            layout.quick_add_btn.center_x(),
            layout.quick_add_btn.center_y(),
        );
        assert_eq!(cal.events_for_selected_date().len(), 2);
        assert_eq!(cal.events_for_selected_date()[1].title, "Team Sync");

        let dl = cal.build_draw_list(&PopupTheme::default());
        assert!(dl.texts.iter().any(|t| t.text == "Design Review"));
        assert!(dl.texts.iter().any(|t| t.text == "Team Sync"));
    }

    #[test]
    fn calendar_smooth_inertia_scroll_glides_and_settles() {
        let today = NaiveDate::from_ymd_opt(2026, 4, 16).unwrap();
        let mut cal = CalendarState {
            display_year: 2026,
            display_month: 4,
            today,
            selected_date: today,
            ..CalendarState::default()
        };
        for i in 0..8 {
            cal.events.push(CalendarEvent {
                id: format!("ev-{i}"),
                title: format!("Event {i}"),
                date: today,
                start_time: "09:00".to_string(),
                end_time: "10:00".to_string(),
                location: None,
                color_rgba: [0.3, 0.7, 1.0, 1.0],
            });
        }
        cal.handle_scroll(-2.0);
        assert!(cal.scroll_target > 0.0);
        assert_eq!(cal.scroll_offset, 0.0);
        assert!(cal.step_scroll(0.016));
        assert!(cal.scroll_offset > 0.0 && cal.scroll_offset < cal.scroll_target);
        for _ in 0..80 {
            if !cal.step_scroll(0.016) {
                break;
            }
        }
        assert!((cal.scroll_offset - cal.scroll_target).abs() < 0.01);
        assert!(!cal.step_scroll(0.016));
    }

    #[test]
    fn month_grid_out_of_range_year_falls_back_without_panicking() {
        let today = NaiveDate::from_ymd_opt(2026, 1, 10).unwrap();
        let grid = build_month_grid(400_000, 1, today);
        assert_eq!(grid.len(), 42);
        // 2026-01-01 is a Thursday -> Monday-first index 3.
        assert_eq!(grid[3].date, NaiveDate::from_ymd_opt(2026, 1, 1).unwrap());
        assert!(grid.iter().all(|cell| !cell.in_current_month));
    }
}
