//! Pure date and lane calculations for the calendar screen.

use std::cmp::Ordering;

use chrono::{Datelike as _, Days, Months, NaiveDate};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CalendarMode {
    Month,
    Week,
}

#[derive(Clone, Debug)]
pub(crate) struct CalendarIssue {
    pub key: String,
    pub project: String,
    pub summary: String,
    pub status: String,
    pub category: String,
    pub start: NaiveDate,
    pub due: NaiveDate,
}

impl CalendarIssue {
    pub(crate) fn from_dates(
        key: String,
        project: String,
        summary: String,
        status: String,
        category: String,
        start: Option<NaiveDate>,
        due: Option<NaiveDate>,
    ) -> Option<Self> {
        let (start, due) = match (start, due) {
            (None, None) => return None,
            (Some(day), None) | (None, Some(day)) => (day, day),
            (Some(start), Some(due)) if start > due => (due, due),
            (Some(start), Some(due)) => (start, due),
        };
        Some(Self {
            key,
            project,
            summary,
            status,
            category,
            start,
            due,
        })
    }

    pub(crate) fn overlaps(&self, from: NaiveDate, to: NaiveDate) -> bool {
        self.start <= to && self.due >= from
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PlacedBand {
    pub issue: usize,
    pub lane: usize,
    pub first_day: usize,
    pub last_day: usize,
    pub continues_before: bool,
    pub continues_after: bool,
}

pub(crate) fn first_of_month(day: NaiveDate) -> NaiveDate {
    day.with_day(1).expect("a month has a first day")
}

pub(crate) fn last_of_month(day: NaiveDate) -> NaiveDate {
    first_of_month(day)
        .checked_add_months(Months::new(1))
        .and_then(|next| next.checked_sub_days(Days::new(1)))
        .expect("calendar month range")
}

pub(crate) fn week_start(day: NaiveDate) -> NaiveDate {
    day.checked_sub_days(Days::new(u64::from(day.weekday().num_days_from_monday())))
        .expect("calendar week range")
}

pub(crate) fn month_range(day: NaiveDate) -> (NaiveDate, NaiveDate) {
    let from = week_start(first_of_month(day));
    let last = last_of_month(day);
    let to = week_start(last).checked_add_days(Days::new(6)).expect("calendar month range");
    (from, to)
}

pub(crate) fn shift_month(day: NaiveDate, months: i32) -> NaiveDate {
    let first = first_of_month(day);
    let shifted = if months >= 0 {
        first.checked_add_months(Months::new(months.unsigned_abs()))
    } else {
        first.checked_sub_months(Months::new(months.unsigned_abs()))
    }
    .expect("calendar month range");
    let wanted = day.day().min(last_of_month(shifted).day());
    shifted.with_day(wanted).expect("day was clamped to the shifted month")
}

pub(crate) fn sorted_issue_indices(issues: &[CalendarIssue], from: NaiveDate, to: NaiveDate) -> Vec<usize> {
    let mut indices = issues
        .iter()
        .enumerate()
        .filter_map(|(index, issue)| issue.overlaps(from, to).then_some(index))
        .collect::<Vec<_>>();
    indices.sort_by(|&left, &right| {
        let left = &issues[left];
        let right = &issues[right];
        (left.due - left.start)
            .num_days()
            .cmp(&(right.due - right.start).num_days())
            .then_with(|| left.due.cmp(&right.due))
            .then_with(|| left.start.cmp(&right.start))
            .then_with(|| natural_key_cmp(left, right))
    });
    indices
}

fn natural_key_cmp(left: &CalendarIssue, right: &CalendarIssue) -> Ordering {
    let (left_ledger, left_key) = left.key.split_once(':').unwrap_or(("", &left.key));
    let (right_ledger, right_key) = right.key.split_once(':').unwrap_or(("", &right.key));
    left_ledger
        .cmp(right_ledger)
        .then_with(|| left.project.cmp(&right.project))
        .then_with(|| numeric_suffix(left_key).cmp(&numeric_suffix(right_key)))
        .then_with(|| left_key.cmp(right_key))
}

fn numeric_suffix(key: &str) -> Option<u64> {
    key.rsplit_once('-').and_then(|(_, number)| number.parse().ok())
}

/// Assigns each issue that overlaps one week to the first lane whose previous band ends before it.
pub(crate) fn place_week(issues: &[CalendarIssue], monday: NaiveDate) -> Vec<PlacedBand> {
    let sunday = monday.checked_add_days(Days::new(6)).expect("calendar week range");
    let mut lane_ends = Vec::<NaiveDate>::new();
    let mut placed = Vec::new();
    for issue_index in sorted_issue_indices(issues, monday, sunday) {
        let issue = &issues[issue_index];
        let clipped_start = issue.start.max(monday);
        let clipped_due = issue.due.min(sunday);
        let lane = lane_ends.iter().position(|end| *end < clipped_start).unwrap_or(lane_ends.len());
        if lane == lane_ends.len() {
            lane_ends.push(clipped_due);
        } else {
            lane_ends[lane] = clipped_due;
        }
        placed.push(PlacedBand {
            issue: issue_index,
            lane,
            first_day: usize::try_from((clipped_start - monday).num_days()).expect("day lies in week"),
            last_day: usize::try_from((clipped_due - monday).num_days()).expect("day lies in week"),
            continues_before: issue.start < monday,
            continues_after: issue.due > sunday,
        });
    }
    placed
}
