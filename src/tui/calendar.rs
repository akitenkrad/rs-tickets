//! Pure date and lane calculations for the calendar screen.

use std::cmp::Ordering;

use jiff::civil::Date;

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
    pub start: Date,
    pub due: Date,
}

impl CalendarIssue {
    pub(crate) fn from_dates(
        key: String,
        project: String,
        summary: String,
        status: String,
        category: String,
        start: Option<Date>,
        due: Option<Date>,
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

    pub(crate) fn overlaps(&self, from: Date, to: Date) -> bool {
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

pub(crate) fn first_of_month(day: Date) -> Date {
    day.first_of_month()
}

pub(crate) fn last_of_month(day: Date) -> Date {
    day.last_of_month()
}

pub(crate) fn week_start(day: Date) -> Date {
    crate::time::saturating_add_days(day, -i64::from(day.weekday().to_monday_zero_offset()))
}

pub(crate) fn month_range(day: Date) -> (Date, Date) {
    let from = week_start(first_of_month(day));
    let last = last_of_month(day);
    let to = crate::time::saturating_add_days(week_start(last), 6);
    (from, to)
}

pub(crate) fn shift_month(day: Date, months: i32) -> Date {
    let first = first_of_month(day);
    let shifted = crate::time::saturating_add_months(first, i64::from(months));
    let wanted = day.day().min(last_of_month(shifted).day());
    shifted.with().day(wanted).build().expect("day was clamped to the shifted month")
}

pub(crate) fn sorted_issue_indices(issues: &[CalendarIssue], from: Date, to: Date) -> Vec<usize> {
    let mut indices = issues
        .iter()
        .enumerate()
        .filter_map(|(index, issue)| issue.overlaps(from, to).then_some(index))
        .collect::<Vec<_>>();
    indices.sort_by(|&left, &right| {
        let left = &issues[left];
        let right = &issues[right];
        crate::time::days_between(left.due, left.start)
            .cmp(&crate::time::days_between(right.due, right.start))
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
pub(crate) fn place_week(issues: &[CalendarIssue], monday: Date) -> Vec<PlacedBand> {
    let sunday = crate::time::saturating_add_days(monday, 6);
    let mut lane_ends = Vec::<Date>::new();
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
            first_day: usize::try_from(crate::time::days_between(clipped_start, monday)).expect("day lies in week"),
            last_day: usize::try_from(crate::time::days_between(clipped_due, monday)).expect("day lies in week"),
            continues_before: issue.start < monday,
            continues_after: issue.due > sunday,
        });
    }
    placed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_date_helpers_stop_at_jiff_boundaries() {
        assert_eq!(week_start(Date::MIN), Date::MIN);
        assert_eq!(month_range(Date::MAX).1, Date::MAX);
        assert_eq!(shift_month(Date::MIN, -1), Date::MIN);
        assert_eq!(shift_month(Date::MAX, 1), Date::MAX);
        assert!(place_week(&[], Date::MAX).is_empty());
    }
}
