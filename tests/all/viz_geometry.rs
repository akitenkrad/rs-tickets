use jiff::civil::{Date, Weekday};

use rs_tickets::viz::geometry::{
    BarKind, DateSpan, WbsGroup, WbsNode, assign_wbs, bar_rect, drag_days, epic_span, gantt_window, month_ticks, parse_day, shift_window, span_days,
    today_mark, validate_dates, week_ticks,
};

fn day(value: &str) -> Date {
    rs_tickets::time::parse_date(value).unwrap()
}

fn span(start: &str, due: &str) -> DateSpan {
    DateSpan::new((!start.is_empty()).then(|| day(start)), (!due.is_empty()).then(|| day(due)))
}

fn node(key: &str, start: &str, due: &str, children: Vec<WbsNode>) -> WbsNode {
    WbsNode::new(key, span(start, due), children)
}

fn close(left: f64, right: f64) {
    assert!((left - right).abs() < 1e-9, "{left} != {right}");
}

#[test]
fn parse_day_reads_a_calendar_day_and_rejects_invalid_input() {
    assert_eq!(parse_day("2026-08-03"), Some(day("2026-08-03")));
    assert_eq!(parse_day(""), None);
    assert_eq!(parse_day("not-a-date"), None);
    assert_eq!(parse_day("2026-8-3"), None);
}

#[test]
fn assign_wbs_numbers_epic_task_and_subtask() {
    let groups = vec![
        WbsGroup::new(
            "MYTASK-2681",
            DateSpan::default(),
            vec![
                node(
                    "MYTASK-2682",
                    "",
                    "",
                    vec![node("MYTASK-2700", "", "", vec![]), node("MYTASK-2701", "", "", vec![])],
                ),
                node("MYTASK-2683", "", "", vec![]),
            ],
        ),
        WbsGroup::new("MYTASK-2733", DateSpan::default(), vec![node("MYTASK-2734", "", "", vec![])]),
        WbsGroup::new("__none", DateSpan::default(), vec![node("MYTASK-9999", "", "", vec![])]),
    ];
    let numbers = assign_wbs(&groups);
    assert_eq!(numbers["MYTASK-2681"], "1");
    assert_eq!(numbers["MYTASK-2682"], "1.1");
    assert_eq!(numbers["MYTASK-2700"], "1.1.1");
    assert_eq!(numbers["MYTASK-2701"], "1.1.2");
    assert_eq!(numbers["MYTASK-2683"], "1.2");
    assert_eq!(numbers["MYTASK-2733"], "2");
    assert_eq!(numbers["MYTASK-2734"], "2.1");
    assert_eq!(numbers["__none"], "3");
    assert_eq!(numbers["MYTASK-9999"], "3.1");
}

#[test]
fn assign_wbs_skips_placeholder_keys_but_consumes_their_positions() {
    let groups = vec![WbsGroup::new(
        "E1",
        DateSpan::default(),
        vec![node("", "", "", vec![node("", "", "", vec![])]), node("T2", "", "", vec![])],
    )];
    let numbers = assign_wbs(&groups);
    assert_eq!(numbers.len(), 2);
    assert_eq!(numbers["E1"], "1");
    assert_eq!(numbers["T2"], "1.2");
}

#[test]
fn gantt_window_defaults_to_ninety_days_on_each_side() {
    let window = gantt_window("3m", day("2026-08-23"), &[]);
    assert_eq!(window.from, day("2026-05-25"));
    assert_eq!(window.to, day("2026-11-21"));
}

#[test]
fn gantt_window_all_has_seven_days_of_padding() {
    let items = vec![span("2026-08-03", "2026-08-09"), span("", "2027-07-18"), span("2025-10-14", "")];
    let window = gantt_window("all", day("2026-08-23"), &items);
    assert_eq!(window.from, day("2025-10-07"));
    assert_eq!(window.to, day("2027-07-25"));
}

#[test]
fn gantt_window_all_without_dates_falls_back_to_three_months() {
    assert_eq!(
        gantt_window("all", day("2026-08-23"), &[DateSpan::default()]),
        gantt_window("3m", day("2026-08-23"), &[])
    );
}

#[test]
fn bar_rect_includes_the_due_day_and_preserves_one_day_tasks() {
    let week = bar_rect(Some(day("2026-08-03")), Some(day("2026-08-09")), day("2026-08-01"), day("2026-08-31")).unwrap();
    assert_eq!(week.kind, BarKind::Bar);
    close(week.left, 2.0);
    close(week.width, 7.0);
    let one = bar_rect(Some(day("2026-08-05")), Some(day("2026-08-05")), day("2026-08-01"), day("2026-08-31")).unwrap();
    assert_eq!(one.kind, BarKind::Point);
    close(one.width, 1.0);
}

#[test]
fn bar_rect_draws_a_single_date_as_a_point() {
    let due = bar_rect(None, Some(day("2026-08-20")), day("2026-08-01"), day("2026-08-31")).unwrap();
    let start = bar_rect(Some(day("2026-08-20")), None, day("2026-08-01"), day("2026-08-31")).unwrap();
    assert_eq!(due, start);
    assert_eq!(due.kind, BarKind::Point);
    close(due.left, 19.0);
    assert!(bar_rect(None, None, day("2026-08-01"), day("2026-08-31")).is_none());
}

#[test]
fn bar_rect_clips_at_the_window_and_reports_both_continuations() {
    let over = bar_rect(Some(day("2026-07-01")), Some(day("2026-09-30")), day("2026-08-01"), day("2026-08-31")).unwrap();
    close(over.left, 0.0);
    close(over.width, 31.0);
    assert!(over.clip_left);
    assert!(over.clip_right);
    let inside = bar_rect(Some(day("2026-08-03")), Some(day("2026-08-09")), day("2026-08-01"), day("2026-08-31")).unwrap();
    assert!(!inside.clip_left && !inside.clip_right);
}

#[test]
fn bar_rect_excludes_outside_items_but_includes_window_boundaries() {
    let from = day("2026-08-01");
    let to = day("2026-08-31");
    assert!(bar_rect(Some(day("2026-06-01")), Some(day("2026-07-31")), from, to).is_none());
    assert!(bar_rect(Some(day("2026-09-01")), Some(day("2026-09-10")), from, to).is_none());
    assert!(bar_rect(Some(to), Some(to), from, to).is_some());
    assert!(bar_rect(Some(day("2026-07-31")), Some(from), from, to).is_some());
}

#[test]
fn bar_rect_turns_reversed_dates_into_a_point_at_the_start() {
    let rect = bar_rect(Some(day("2026-08-20")), Some(day("2026-08-10")), day("2026-08-01"), day("2026-08-31")).unwrap();
    close(rect.left, 19.0);
    close(rect.width, 1.0);
}

#[test]
fn today_mark_is_present_only_inside_the_window() {
    close(today_mark(day("2026-08-16"), day("2026-08-01"), day("2026-08-31")).unwrap(), 15.0);
    assert!(today_mark(day("2026-07-31"), day("2026-08-01"), day("2026-08-31")).is_none());
    assert!(today_mark(day("2026-09-01"), day("2026-08-01"), day("2026-08-31")).is_none());
}

#[test]
fn month_ticks_name_partial_and_complete_months() {
    let ticks = month_ticks(day("2026-08-15"), day("2026-10-10"));
    assert_eq!(
        ticks.iter().map(|tick| tick.label.as_str()).collect::<Vec<_>>(),
        ["2026/8", "2026/9", "2026/10"]
    );
    close(ticks[0].left, 0.0);
    assert!(ticks[0].partial);
    assert!(!ticks[1].partial);
    let exact = month_ticks(day("2026-08-01"), day("2026-09-30"));
    assert_eq!(exact.iter().map(|tick| tick.label.as_str()).collect::<Vec<_>>(), ["2026/8", "2026/9"]);
    assert!(!exact[0].partial);
    close(exact[0].left, 0.0);
}

#[test]
fn month_ticks_cross_years_in_order() {
    assert_eq!(
        month_ticks(day("2026-11-01"), day("2027-02-28"))
            .iter()
            .map(|tick| tick.label.as_str())
            .collect::<Vec<_>>(),
        ["2026/11", "2026/12", "2027/1", "2027/2"]
    );
}

#[test]
fn epic_span_prefers_complete_epic_dates() {
    let group = WbsGroup::new("E", span("2026-08-03", "2027-07-18"), vec![node("T", "2026-09-01", "2026-09-07", vec![])]);
    assert_eq!(epic_span(&group), span("2026-08-03", "2027-07-18"));
}

#[test]
fn epic_span_uses_descendant_dates_when_its_own_are_empty() {
    let group = WbsGroup::new(
        "E",
        DateSpan::default(),
        vec![
            node("T1", "2026-09-01", "2026-09-07", vec![node("S", "2026-08-25", "2026-08-31", vec![])]),
            node("T2", "2026-10-01", "2026-12-31", vec![]),
        ],
    );
    assert_eq!(epic_span(&group), span("2026-08-25", "2026-12-31"));
}

#[test]
fn epic_span_without_any_dates_is_empty() {
    assert_eq!(
        epic_span(&WbsGroup::new("E", DateSpan::default(), vec![node("T", "", "", vec![])])),
        DateSpan::default()
    );
}

#[test]
fn shift_window_rounds_to_whole_days_and_keeps_its_width() {
    let window = gantt_window("3m", day("2026-08-23"), &[]);
    let back = shift_window(window, -10.0);
    assert_eq!(back.from, day("2026-05-15"));
    assert_eq!(back.to, day("2026-11-11"));
    assert_eq!(
        rs_tickets::time::days_between(back.to, back.from),
        rs_tickets::time::days_between(window.to, window.from)
    );
    assert_eq!(shift_window(window, 2.4), shift_window(window, 2.0));
    assert_eq!(shift_window(window, 2.6), shift_window(window, 3.0));
    assert_eq!(shift_window(window, 0.0), window);
}

#[test]
fn drag_days_converts_pixels_with_rightward_drag_moving_to_the_past() {
    close(drag_days(155.0, 310.0, day("2026-08-01"), day("2026-08-31")), -15.5);
    close(drag_days(-155.0, 310.0, day("2026-08-01"), day("2026-08-31")), 15.5);
    close(drag_days(0.0, 310.0, day("2026-08-01"), day("2026-08-31")), 0.0);
}

#[test]
fn drag_days_returns_zero_for_unusable_dimensions() {
    let from = day("2026-08-01");
    let to = day("2026-08-31");
    close(drag_days(100.0, 0.0, from, to), 0.0);
    close(drag_days(100.0, f64::NAN, from, to), 0.0);
    close(drag_days(100.0, -5.0, from, to), 0.0);
    close(drag_days(100.0, 310.0, from, from.yesterday().unwrap()), 0.0);
}

#[test]
fn week_ticks_are_mondays() {
    let ticks = week_ticks(day("2026-08-01"), day("2026-08-31"), None);
    assert_eq!(
        ticks.iter().map(|tick| tick.label.as_str()).collect::<Vec<_>>(),
        ["8/3", "8/10", "8/17", "8/24", "8/31"]
    );
    assert!(ticks.iter().all(|tick| tick.date.weekday() == Weekday::Monday));
    assert!(ticks[0].left > 0.0 && ticks.last().unwrap().left < 31.0);
}

#[test]
fn week_ticks_include_a_monday_window_start() {
    let ticks = week_ticks(day("2026-08-03"), day("2026-08-16"), None);
    assert_eq!(ticks.iter().map(|tick| tick.label.as_str()).collect::<Vec<_>>(), ["8/3", "8/10"]);
    close(ticks[0].left, 0.0);
}

#[test]
fn week_tick_spacing_matches_a_weekly_task() {
    let from = day("2026-05-25");
    let to = day("2026-11-21");
    let ticks = week_ticks(from, to, None);
    let gap = ticks[1].left - ticks[0].left;
    close(gap, 7.0);
    let bar = bar_rect(Some(day("2026-08-03")), Some(day("2026-08-09")), from, to).unwrap();
    close(bar.width, gap);
    close(bar.left, ticks.iter().find(|tick| tick.label == "8/3").unwrap().left);
}

#[test]
fn week_ticks_keep_all_lines_but_thin_labels() {
    let ticks = week_ticks(day("2025-10-07"), day("2027-07-25"), None);
    assert!(ticks.len() > 90);
    let labels = ticks.iter().filter(|tick| tick.show_label).count();
    assert!((20..=26).contains(&labels));
    assert!(ticks[0].show_label);
    assert!(week_ticks(day("2026-05-25"), day("2026-11-21"), None).iter().all(|tick| tick.show_label));
}

#[test]
fn week_ticks_are_empty_for_an_invalid_window() {
    assert!(week_ticks(day("2026-08-01"), day("2026-07-01"), None).is_empty());
}

#[test]
fn validate_dates_rejects_start_after_due() {
    assert!(validate_dates("2026-08-03", "2026-08-09").is_ok());
    assert!(validate_dates("2026-08-09", "2026-08-09").is_ok());
    assert!(validate_dates("2026-08-10", "2026-08-09").unwrap_err().contains("2026-08-10"));
}

#[test]
fn validate_dates_allows_empty_sides() {
    assert!(validate_dates("", "").is_ok());
    assert!(validate_dates("2026-08-03", "").is_ok());
    assert!(validate_dates("", "2026-08-09").is_ok());
}

#[test]
fn validate_dates_rejects_malformed_dates() {
    assert!(validate_dates("2026-8-3", "").is_err());
    assert!(validate_dates("", "きのう").is_err());
    assert!(validate_dates("x", "").unwrap_err().contains("開始日"));
    assert!(validate_dates("", "x").unwrap_err().contains("期限"));
}

#[test]
fn span_days_counts_both_ends() {
    assert_eq!(span_days("2026-08-03", "2026-08-09"), Some(7));
    assert_eq!(span_days("2026-08-03", "2026-08-03"), Some(1));
    assert_eq!(span_days("2026-08-03", ""), None);
    assert_eq!(span_days("", "2026-08-09"), None);
}
