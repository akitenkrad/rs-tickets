use chrono::NaiveDate;
use term_graphics::graphics::{CellPixels, GraphicsDetection, GraphicsMode, GraphicsReason};

use rs_tickets::viz::burndown::{BurndownPoint, render_burndown};
use rs_tickets::viz::cache::{ChartImageCache, TERMINAL_IMAGE_BUDGET_BYTES};
use rs_tickets::viz::gantt::{GanttItem, bar_vertical_range, render_gantt};
use rs_tickets::viz::geometry::Window;
use rs_tickets::viz::palette;
use rs_tickets::viz::progress::ProgressCounts;

fn day(value: &str) -> NaiveDate {
    NaiveDate::parse_from_str(value, "%Y-%m-%d").unwrap()
}

fn rgba(pixmap: &tiny_skia::Pixmap, x: u32, y: u32) -> [u8; 4] {
    let pixel = pixmap.pixel(x, y).unwrap();
    [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()]
}

fn item(key: &str, version: i64, start: &str, due: &str, category: &str) -> GanttItem {
    GanttItem {
        key: key.into(),
        version,
        start: Some(day(start)),
        due: Some(day(due)),
        category: category.into(),
        is_epic: false,
    }
}

#[test]
fn gantt_pixels_keep_fractional_day_edges_and_row_cell_height() {
    let cell = CellPixels::new(10, 20);
    let window = Window {
        from: day("2026-08-01"),
        to: day("2026-08-30"),
    };
    let pixmap = render_gantt(
        &[item("A-1", 1, "2026-08-02", "2026-08-03", "indeterminate")],
        window,
        day("2026-08-01"),
        300,
        cell,
    );
    assert_eq!((pixmap.width(), pixmap.height()), (300, 20));
    let (top, bottom) = bar_vertical_range(0, cell);
    assert_eq!((top, bottom), (4.0, 16.0));
    assert_eq!(rgba(&pixmap, 9, 10), palette::WEEKEND);
    assert_eq!(rgba(&pixmap, 10, 10), palette::IN_PROGRESS);
    assert_eq!(rgba(&pixmap, 29, 10), palette::IN_PROGRESS);
    assert_ne!(rgba(&pixmap, 30, 10), palette::IN_PROGRESS);
    assert_ne!(rgba(&pixmap, 15, 3), palette::IN_PROGRESS);
    assert_ne!(rgba(&pixmap, 15, 16), palette::IN_PROGRESS);
}

#[test]
fn gantt_pixels_draw_today_weekends_week_boundaries_and_overdue() {
    let cell = CellPixels::new(10, 20);
    let pixmap = render_gantt(
        &[item("A-1", 1, "2026-08-03", "2026-08-04", "new")],
        Window {
            from: day("2026-08-01"),
            to: day("2026-08-30"),
        },
        day("2026-08-15"),
        300,
        cell,
    );
    assert_eq!(rgba(&pixmap, 140, 1), palette::TODAY);
    assert_eq!(rgba(&pixmap, 1, 1), palette::WEEKEND);
    assert_eq!(rgba(&pixmap, 20, 1), palette::WEEK_GRID);
    assert_eq!(rgba(&pixmap, 25, 10), palette::OVERDUE);
}

#[test]
fn gantt_pixels_draw_day_boundaries_only_when_days_are_at_least_two_cells_wide() {
    let cell = CellPixels::new(10, 20);
    let close = render_gantt(
        &[],
        Window {
            from: day("2026-01-01"),
            to: day("2026-01-14"),
        },
        day("2025-12-31"),
        280,
        cell,
    );
    assert_eq!(rgba(&close, 100, 0), palette::GRID, "Tuesday boundary should use the day grid colour");

    let distant = render_gantt(
        &[],
        Window {
            from: day("2026-01-01"),
            to: day("2026-06-29"),
        },
        day("2025-12-31"),
        280,
        cell,
    );
    assert!(
        (0..distant.width()).all(|x| rgba(&distant, x, 0) != palette::GRID),
        "180-day charts must not draw daily grid lines"
    );
}

#[test]
fn gantt_rows_use_exactly_one_cell_height_each() {
    let cell = CellPixels::new(10, 20);
    let pixmap = render_gantt(
        &[
            item("A-1", 1, "2026-08-02", "2026-08-03", "done"),
            item("A-2", 1, "2026-08-04", "2026-08-05", "indeterminate"),
            item("A-3", 1, "2026-08-06", "2026-08-07", "new"),
            item("A-4", 1, "2026-08-08", "2026-08-09", "new"),
        ],
        Window {
            from: day("2026-08-01"),
            to: day("2026-08-30"),
        },
        day("2026-08-05"),
        300,
        cell,
    );
    assert_eq!(pixmap.height(), 80);
    assert_eq!(rgba(&pixmap, 15, 10), palette::DONE);
    assert_eq!(rgba(&pixmap, 35, 30), palette::IN_PROGRESS);
    assert_eq!(rgba(&pixmap, 55, 50), palette::NOT_STARTED);
    assert_ne!(rgba(&pixmap, 55, 30), palette::NOT_STARTED);
}

#[test]
fn burndown_pixels_include_ideal_endpoints_and_actual_points() {
    let points = [
        BurndownPoint::new(day("2026-08-01"), 10.0),
        BurndownPoint::new(day("2026-08-02"), 7.0),
        BurndownPoint::new(day("2026-08-03"), 4.0),
    ];
    let pixmap = render_burndown(&points, 101, 101);
    assert_eq!(rgba(&pixmap, 0, 0), palette::ACTUAL);
    assert_eq!(rgba(&pixmap, 100, 100), palette::AXIS);
    assert_eq!(rgba(&pixmap, 50, 30), palette::ACTUAL);
    assert_eq!(
        rgba(&pixmap, 52, 30),
        palette::ACTUAL,
        "actual marker radius must be at least three pixels"
    );
    assert_eq!(rgba(&pixmap, 25, 14), palette::ACTUAL, "actual line must be at least two pixels wide");
    assert_eq!(rgba(&pixmap, 10, 10), palette::IDEAL);
    assert_ne!(rgba(&pixmap, 12, 12), palette::IDEAL, "ideal line must have visible gaps");
}

#[test]
fn burndown_pixels_draw_single_actual_point_over_ideal_and_axes() {
    let pixmap = render_burndown(&[BurndownPoint::new(day("2026-12-03"), 1.0)], 101, 101);

    assert_eq!(rgba(&pixmap, 0, 0), palette::ACTUAL);
    assert_eq!(
        rgba(&pixmap, 2, 0),
        palette::ACTUAL,
        "single actual marker radius must be at least three pixels"
    );
}

#[test]
fn gantt_pixels_draw_epics_as_thin_brackets_keep_undated_rows_empty_and_overlay_today() {
    let cell = CellPixels::new(10, 20);
    let window = Window {
        from: day("2026-08-01"),
        to: day("2026-08-30"),
    };
    let items = [
        GanttItem {
            key: "A-1".into(),
            version: 1,
            start: Some(day("2026-08-02")),
            due: Some(day("2026-08-05")),
            category: "indeterminate".into(),
            is_epic: true,
        },
        GanttItem {
            key: "A-2".into(),
            version: 1,
            start: None,
            due: None,
            category: "new".into(),
            is_epic: false,
        },
    ];
    let pixmap = render_gantt(&items, window, day("2026-08-03"), 300, cell);
    assert_eq!(rgba(&pixmap, 15, 10), palette::IN_PROGRESS);
    assert_ne!(rgba(&pixmap, 15, 5), palette::IN_PROGRESS, "epic bracket must not be a full-height bar");
    assert_eq!(rgba(&pixmap, 20, 10), palette::TODAY, "today must overlay the epic bracket");
    assert_eq!(rgba(&pixmap, 20, 30), palette::TODAY, "today must cross undated rows");
    assert_ne!(rgba(&pixmap, 100, 30), palette::NOT_STARTED, "undated rows must not contain a task mark");
}

#[test]
fn image_cache_key_reuses_unchanged_issues_and_changes_for_version_or_today() {
    let detection = GraphicsDetection {
        mode: GraphicsMode::Kitty,
        cell_pixels: Some(CellPixels::new(10, 20)),
        reason: GraphicsReason::Explicit(GraphicsMode::Kitty),
    };
    let mut cache = ChartImageCache::new();
    let window = Window {
        from: day("2026-08-01"),
        to: day("2026-08-30"),
    };
    let mut items = vec![item("A-1", 1, "2026-08-02", "2026-08-03", "new")];
    assert!(cache.gantt_protocol(&detection, &items, window, day("2026-08-15"), 30, 1).is_some());
    assert_eq!(cache.build_count(), 1);
    assert!(cache.gantt_protocol(&detection, &items, window, day("2026-08-15"), 30, 1).is_some());
    assert_eq!(cache.build_count(), 1);
    items[0].version = 2;
    assert!(cache.gantt_protocol(&detection, &items, window, day("2026-08-15"), 30, 1).is_some());
    assert_eq!(cache.build_count(), 2);
    assert!(cache.gantt_protocol(&detection, &items, window, day("2026-08-16"), 30, 1).is_some());
    assert_eq!(cache.build_count(), 3);
}

#[test]
fn progress_images_for_a_full_screen_are_built_once_and_reused_on_the_next_frame() {
    // One progress bar per row of a tall list. A cache smaller than the screen
    // used to drop everything when full, so every frame rebuilt and resent all
    // images, which made the bars flicker.
    let detection = GraphicsDetection {
        mode: GraphicsMode::Kitty,
        cell_pixels: Some(CellPixels::new(10, 20)),
        reason: GraphicsReason::Explicit(GraphicsMode::Kitty),
    };
    let mut cache = ChartImageCache::new();
    let counts = ProgressCounts {
        done: 1,
        in_progress: 1,
        not_started: 1,
    };
    let rows = 120;
    for _frame in 0..3 {
        for row in 0..rows {
            assert!(
                cache
                    .progress_protocol(&detection, (format!("A-{row}"), 1), counts, day("2026-08-15"), 10)
                    .is_some()
            );
        }
    }
    assert_eq!(cache.build_count(), rows);
}

#[test]
fn image_cache_purges_after_the_terminal_image_budget_and_rebuilds_old_keys() {
    let detection = GraphicsDetection {
        mode: GraphicsMode::Iterm2,
        cell_pixels: Some(CellPixels::new(100, 100)),
        reason: GraphicsReason::Explicit(GraphicsMode::Iterm2),
    };
    let mut cache = ChartImageCache::new();
    let counts = ProgressCounts {
        done: 1,
        in_progress: 1,
        not_started: 1,
    };
    let bytes_per_image = 100_u64 * 100 * 100 * 4;
    let images_within_budget = TERMINAL_IMAGE_BUDGET_BYTES / bytes_per_image;

    for index in 0..images_within_budget {
        assert!(
            cache
                .progress_protocol(&detection, (format!("A-{index}"), 1), counts, day("2026-08-15"), 100,)
                .is_some()
        );
    }
    assert!(!cache.needs_purge(), "the exact budget boundary must remain usable");

    let first_over_budget = images_within_budget;
    assert!(
        cache
            .progress_protocol(&detection, (format!("A-{first_over_budget}"), 1), counts, day("2026-08-15"), 100,)
            .is_some()
    );
    assert!(cache.needs_purge());
    let builds_before_purge = cache.build_count();

    cache.purge();
    assert!(!cache.needs_purge());
    assert!(
        cache
            .progress_protocol(&detection, ("A-0".into(), 1), counts, day("2026-08-15"), 100)
            .is_some()
    );
    assert_eq!(cache.build_count(), builds_before_purge + 1, "purged keys must be rebuilt");
}

#[test]
fn graphics_off_never_builds_an_image() {
    let detection = GraphicsDetection {
        mode: GraphicsMode::Off,
        cell_pixels: Some(CellPixels::new(10, 20)),
        reason: GraphicsReason::Disabled,
    };
    let mut cache = ChartImageCache::new();
    assert!(
        cache
            .gantt_protocol(
                &detection,
                &[item("A-1", 1, "2026-08-02", "2026-08-03", "new")],
                Window {
                    from: day("2026-08-01"),
                    to: day("2026-08-30"),
                },
                day("2026-08-15"),
                30,
                1,
            )
            .is_none()
    );
    assert_eq!(cache.build_count(), 0);
}
