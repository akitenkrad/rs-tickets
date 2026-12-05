//! Calendar-day geometry for WBS and Gantt charts.
//!
//! Values on the horizontal axis are returned as fractional days from the inclusive left edge of
//! the window. Pixel conversion belongs to the renderer so no calendar boundary is rounded early.

use std::collections::HashMap;

use chrono::{Datelike as _, Days, NaiveDate, Weekday};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DateSpan {
    pub start: Option<NaiveDate>,
    pub due: Option<NaiveDate>,
}

impl DateSpan {
    pub const fn new(start: Option<NaiveDate>, due: Option<NaiveDate>) -> Self {
        Self { start, due }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WbsNode {
    pub key: String,
    pub dates: DateSpan,
    pub children: Vec<Self>,
}

impl WbsNode {
    pub fn new(key: impl Into<String>, dates: DateSpan, children: Vec<Self>) -> Self {
        Self {
            key: key.into(),
            dates,
            children,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WbsGroup {
    pub key: String,
    pub dates: DateSpan,
    pub tasks: Vec<WbsNode>,
}

impl WbsGroup {
    pub fn new(key: impl Into<String>, dates: DateSpan, tasks: Vec<WbsNode>) -> Self {
        Self {
            key: key.into(),
            dates,
            tasks,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Window {
    pub from: NaiveDate,
    pub to: NaiveDate,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BarKind {
    Bar,
    Point,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarRect {
    pub kind: BarKind,
    pub left: f64,
    pub width: f64,
    pub clip_left: bool,
    pub clip_right: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MonthTick {
    pub date: NaiveDate,
    pub left: f64,
    pub label: String,
    pub partial: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WeekTick {
    pub date: NaiveDate,
    pub left: f64,
    pub label: String,
    pub show_label: bool,
}

pub fn parse_day(value: &str) -> Option<NaiveDate> {
    if value.len() != 10 {
        return None;
    }
    NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()
}

pub fn assign_wbs(groups: &[WbsGroup]) -> HashMap<String, String> {
    let mut output = HashMap::new();
    for (group_index, group) in groups.iter().enumerate() {
        let top = (group_index + 1).to_string();
        if !group.key.is_empty() {
            output.insert(group.key.clone(), top.clone());
        }
        for (task_index, task) in group.tasks.iter().enumerate() {
            let middle = format!("{top}.{}", task_index + 1);
            if !task.key.is_empty() {
                output.insert(task.key.clone(), middle.clone());
            }
            for (subtask_index, subtask) in task.children.iter().enumerate() {
                if !subtask.key.is_empty() {
                    output.insert(subtask.key.clone(), format!("{middle}.{}", subtask_index + 1));
                }
            }
        }
    }
    output
}

pub fn gantt_window(mode: &str, today: NaiveDate, items: &[DateSpan]) -> Window {
    let fallback = Window {
        from: add_days(today, -90),
        to: add_days(today, 90),
    };
    if mode != "all" {
        return fallback;
    }
    let mut dates = items.iter().flat_map(|item| [item.start, item.due]).flatten();
    let Some(first) = dates.next() else { return fallback };
    let (mut earliest, mut latest) = (first, first);
    for date in dates {
        earliest = earliest.min(date);
        latest = latest.max(date);
    }
    Window {
        from: add_days(earliest, -7),
        to: add_days(latest, 7),
    }
}

pub fn bar_rect(start: Option<NaiveDate>, due: Option<NaiveDate>, from: NaiveDate, to: NaiveDate) -> Option<BarRect> {
    let (bar_from, mut bar_due) = match (start, due) {
        (None, None) => return None,
        (Some(start), None) => (start, start),
        (None, Some(due)) => (due, due),
        (Some(start), Some(due)) => (start, due),
    };
    let kind = if start.is_some() && due.is_some() && start != due {
        BarKind::Bar
    } else {
        BarKind::Point
    };
    if bar_due < bar_from {
        bar_due = bar_from;
    }
    if to < from {
        return None;
    }
    let window_days = (to - from).num_days() as f64 + 1.0;
    let bar_end = add_days(bar_due, 1);
    let window_end = add_days(to, 1);
    if bar_end <= from || bar_from >= window_end {
        return None;
    }
    let clipped_from = bar_from.max(from);
    let clipped_end = bar_end.min(window_end);
    let left = (clipped_from - from).num_days() as f64;
    let width = (clipped_end - clipped_from).num_days() as f64;
    Some(BarRect {
        kind,
        left: left.min(window_days),
        width: width.min(window_days),
        clip_left: bar_from < from,
        clip_right: bar_end > window_end,
    })
}

pub fn shift_window(window: Window, days: f64) -> Window {
    let days = if days.is_finite() { days.round() as i64 } else { 0 };
    Window {
        from: add_days(window.from, days),
        to: add_days(window.to, days),
    }
}

pub fn drag_days(dx: f64, width_pixels: f64, from: NaiveDate, to: NaiveDate) -> f64 {
    if !width_pixels.is_finite() || width_pixels <= 0.0 || to < from {
        return 0.0;
    }
    let span = (to - from).num_days() as f64 + 1.0;
    -(dx / width_pixels) * span
}

pub fn today_mark(today: NaiveDate, from: NaiveDate, to: NaiveDate) -> Option<f64> {
    if to < from || today < from || today > to {
        return None;
    }
    Some((today - from).num_days() as f64)
}

pub fn timeline_day_width(window: Window, width: f64) -> f64 {
    if !width.is_finite() || width <= 0.0 || window.to < window.from {
        return 0.0;
    }
    width / ((window.to - window.from).num_days() as f64 + 1.0)
}

pub fn timeline_position(date: NaiveDate, window: Window, width: f64) -> Option<f64> {
    if date < window.from || date > window.to {
        return None;
    }
    let day_width = timeline_day_width(window, width);
    (day_width > 0.0).then(|| (date - window.from).num_days() as f64 * day_width)
}

pub fn month_ticks(from: NaiveDate, to: NaiveDate) -> Vec<MonthTick> {
    if to < from {
        return Vec::new();
    }
    let mut output = Vec::new();
    let partial = from.day() != 1;
    if partial {
        output.push(MonthTick {
            date: from,
            left: 0.0,
            label: format!("{}/{}", from.year(), from.month()),
            partial: true,
        });
    }
    let mut current = if partial { first_of_next_month(from) } else { from };
    while current <= to {
        output.push(MonthTick {
            date: current,
            left: (current - from).num_days() as f64,
            label: format!("{}/{}", current.year(), current.month()),
            partial: false,
        });
        current = first_of_next_month(current);
    }
    output
}

pub fn week_ticks(from: NaiveDate, to: NaiveDate, max_labels: Option<usize>) -> Vec<WeekTick> {
    if to < from {
        return Vec::new();
    }
    let days_to_monday = match from.weekday() {
        Weekday::Mon => 0,
        weekday => i64::from(7 - weekday.num_days_from_monday()),
    };
    let mut current = add_days(from, days_to_monday);
    let mut output = Vec::new();
    while current <= to {
        output.push(WeekTick {
            date: current,
            left: (current - from).num_days() as f64,
            label: format!("{}/{}", current.month(), current.day()),
            show_label: false,
        });
        current = add_days(current, 7);
    }
    let cap = max_labels.filter(|cap| *cap > 0).unwrap_or(26);
    let every = output.len().div_ceil(cap).max(1);
    for (index, tick) in output.iter_mut().enumerate() {
        tick.show_label = index % every == 0;
    }
    output
}

pub fn epic_span(group: &WbsGroup) -> DateSpan {
    if group.dates.start.is_some() && group.dates.due.is_some() {
        return group.dates;
    }
    let mut earliest = group.dates.start.or(group.dates.due);
    let mut latest = group.dates.due.or(group.dates.start);
    fn visit(node: &WbsNode, earliest: &mut Option<NaiveDate>, latest: &mut Option<NaiveDate>) {
        for date in [node.dates.start, node.dates.due].into_iter().flatten() {
            *earliest = Some(earliest.map_or(date, |value| value.min(date)));
            *latest = Some(latest.map_or(date, |value| value.max(date)));
        }
        for child in &node.children {
            visit(child, earliest, latest);
        }
    }
    for task in &group.tasks {
        visit(task, &mut earliest, &mut latest);
    }
    DateSpan::new(earliest, latest)
}

pub fn validate_dates(start: &str, due: &str) -> Result<(), String> {
    let start_date = if start.is_empty() {
        None
    } else {
        Some(parse_day(start).ok_or_else(|| "開始日の形式が正しくありません (YYYY-MM-DD)．".to_owned())?)
    };
    let due_date = if due.is_empty() {
        None
    } else {
        Some(parse_day(due).ok_or_else(|| "期限の形式が正しくありません (YYYY-MM-DD)．".to_owned())?)
    };
    if let (Some(start_date), Some(due_date)) = (start_date, due_date)
        && start_date > due_date
    {
        return Err(format!("開始日 ({start}) が期限 ({due}) より後になっています．"));
    }
    Ok(())
}

pub fn span_days(start: &str, due: &str) -> Option<i64> {
    Some((parse_day(due)? - parse_day(start)?).num_days() + 1)
}

fn add_days(date: NaiveDate, days: i64) -> NaiveDate {
    if days >= 0 {
        date.checked_add_days(Days::new(days.unsigned_abs())).expect("calendar day range")
    } else {
        date.checked_sub_days(Days::new(days.unsigned_abs())).expect("calendar day range")
    }
}

fn first_of_next_month(date: NaiveDate) -> NaiveDate {
    let (year, month) = if date.month() == 12 {
        (date.year() + 1, 1)
    } else {
        (date.year(), date.month() + 1)
    };
    NaiveDate::from_ymd_opt(year, month, 1).expect("valid first day of month")
}
