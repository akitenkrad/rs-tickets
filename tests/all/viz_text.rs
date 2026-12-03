use chrono::NaiveDate;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::widgets::Paragraph;

use rs_tickets::viz::burndown::{BurndownPoint, render_burndown_text};
use rs_tickets::viz::gantt::{GanttItem, render_gantt_text};
use rs_tickets::viz::geometry::Window;
use rs_tickets::viz::progress::{ProgressCounts, render_progress_text};

fn day(value: &str) -> NaiveDate {
    NaiveDate::parse_from_str(value, "%Y-%m-%d").unwrap()
}

fn test_backend_text(text: &str, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| frame.render_widget(Paragraph::new(text), frame.area())).unwrap();
    let buffer = terminal.backend().buffer();
    (0..height)
        .map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn text_gantt_has_bars_points_clipping_and_today() {
    let items = [
        GanttItem {
            key: "A-1".into(),
            version: 1,
            start: Some(day("2026-08-01")),
            due: Some(day("2026-08-10")),
            category: "new".into(),
            is_epic: true,
        },
        GanttItem {
            key: "A-2".into(),
            version: 1,
            start: None,
            due: Some(day("2026-08-16")),
            category: "new".into(),
            is_epic: false,
        },
        GanttItem {
            key: "A-3".into(),
            version: 1,
            start: Some(day("2026-08-25")),
            due: Some(day("2026-09-10")),
            category: "done".into(),
            is_epic: false,
        },
    ];
    let lines = render_gantt_text(
        &items,
        Window {
            from: day("2026-08-01"),
            to: day("2026-08-30"),
        },
        day("2026-08-16"),
        30,
    );
    let rendered = test_backend_text(&lines.join("\n"), 30, 3);
    assert_eq!(rendered, lines.join("\n"));
    assert!(lines[0].contains('├') && lines[0].contains('┤'));
    let today_columns = lines
        .iter()
        .map(|line| line.chars().position(|character| character == '│').unwrap())
        .collect::<Vec<_>>();
    assert!(today_columns.windows(2).all(|columns| columns[0] == columns[1]));
}

#[test]
fn text_burndown_uses_actual_points_and_an_ideal_line() {
    let text = render_burndown_text(
        &[
            BurndownPoint::new(day("2026-08-01"), 10.0),
            BurndownPoint::new(day("2026-08-02"), 7.0),
            BurndownPoint::new(day("2026-08-03"), 4.0),
        ],
        40,
        10,
    );
    let rendered = test_backend_text(&text, 40, 10);
    assert_eq!(rendered.lines().count(), 10);
    assert_eq!(rendered.chars().filter(|character| *character == '•').count(), 4);
    assert!(rendered.contains('·'));
    assert!(rendered.contains("10"), "vertical-axis maximum: {rendered}");
    assert!(rendered.contains('0'), "vertical-axis zero: {rendered}");
    assert!(rendered.contains("08/01"), "daily horizontal-axis labels: {rendered}");
    assert!(rendered.contains("ideal") && rendered.contains("actual"), "legend: {rendered}");
}

#[test]
fn text_burndown_draws_single_actual_point() {
    let text = render_burndown_text(&[BurndownPoint::new(day("2026-12-03"), 1.0)], 20, 6);

    assert_eq!(
        text.chars().filter(|character| *character == '•').count(),
        2,
        "one legend bullet and one plotted actual point: {text}"
    );
}

#[test]
fn text_progress_uses_three_segments_and_exact_display_width() {
    let text = render_progress_text(
        ProgressCounts {
            done: 3,
            in_progress: 2,
            not_started: 5,
        },
        10,
    );
    assert_eq!(test_backend_text(&text, 10, 1), "███▓▓░░░░░");
    assert_eq!(unicode_width::UnicodeWidthStr::width(text.as_str()), 10);
    assert_eq!(render_progress_text(ProgressCounts::default(), 5), "░░░░░");
}
