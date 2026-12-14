//! Gantt rendering in pixels and terminal characters.

use jiff::civil::{Date, Weekday};
use term_graphics::graphics::CellPixels;
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Rect, Transform};

use super::geometry::{BarKind, Window, bar_rect, timeline_day_width, timeline_position, today_mark};
use super::palette;

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct GanttItem {
    pub key: String,
    pub version: i64,
    pub start: Option<Date>,
    pub due: Option<Date>,
    pub category: String,
    pub is_epic: bool,
}

pub fn bar_vertical_range(row: usize, cell: CellPixels) -> (f32, f32) {
    let row_top = row as f32 * f32::from(cell.height);
    let inset = f32::from(cell.height) * 0.2;
    (row_top + inset, row_top + f32::from(cell.height) - inset)
}

pub fn render_gantt(items: &[GanttItem], window: Window, today: Date, width_pixels: u32, cell: CellPixels) -> Pixmap {
    let height = u32::from(cell.height)
        .saturating_mul(u32::try_from(items.len()).unwrap_or(u32::MAX))
        .max(1);
    let mut pixmap = Pixmap::new(width_pixels.max(1), height).expect("non-zero Gantt pixmap");
    pixmap.fill(color(palette::BACKGROUND));
    let span = crate::time::days_between(window.to, window.from) as f32 + 1.0;
    if span <= 0.0 {
        return pixmap;
    }
    let pixels_per_day = width_pixels as f32 / span;
    let draw_day_grid = timeline_day_width(window, f64::from(width_pixels)) >= 2.0 * f64::from(cell.width);

    for offset in 0..span as i64 {
        let Ok(date) = crate::time::checked_add_days(window.from, offset) else {
            continue;
        };
        if matches!(date.weekday(), Weekday::Saturday | Weekday::Sunday) {
            fill(
                &mut pixmap,
                offset as f32 * pixels_per_day,
                0.0,
                (offset + 1) as f32 * pixels_per_day,
                height as f32,
                palette::WEEKEND,
            );
        }
        if draw_day_grid {
            let x = timeline_position(date, window, f64::from(width_pixels)).unwrap_or_default() as f32;
            fill(&mut pixmap, x, 0.0, x + 1.0, height as f32, palette::GRID);
        }
        if date.weekday() == Weekday::Monday {
            fill(
                &mut pixmap,
                offset as f32 * pixels_per_day,
                0.0,
                offset as f32 * pixels_per_day + 2.0,
                height as f32,
                palette::WEEK_GRID,
            );
        }
    }

    for (row, item) in items.iter().enumerate() {
        let Some(rect) = bar_rect(item.start, item.due, window.from, window.to) else {
            continue;
        };
        let (top, bottom) = bar_vertical_range(row, cell);
        let rgba = if item.category != "done" && item.due.is_some_and(|due| due < today) {
            palette::OVERDUE
        } else {
            match item.category.as_str() {
                "done" => palette::DONE,
                "indeterminate" => palette::IN_PROGRESS,
                _ => palette::NOT_STARTED,
            }
        };
        let left = rect.left as f32 * pixels_per_day;
        let right = (rect.left + rect.width) as f32 * pixels_per_day;
        if item.is_epic {
            draw_epic_bracket(&mut pixmap, left, right, top, bottom, rgba);
        } else if rect.kind == BarKind::Point {
            fill_diamond(
                &mut pixmap,
                (left + right) / 2.0,
                (top + bottom) / 2.0,
                ((right - left) / 2.0).max(2.0),
                (bottom - top) / 2.0,
                rgba,
            );
        } else {
            fill(&mut pixmap, left, top, right, bottom, rgba);
            if rect.clip_left {
                fill_continuation(&mut pixmap, 0.0, top, bottom, true, rgba);
            }
            if rect.clip_right {
                fill_continuation(&mut pixmap, width_pixels as f32, top, bottom, false, rgba);
            }
        }
    }

    if let Some(left) = today_mark(today, window.from, window.to) {
        let x = left as f32 * pixels_per_day;
        fill(&mut pixmap, x, 0.0, x + 2.0, height as f32, palette::TODAY);
    }
    pixmap
}

pub fn render_gantt_text(items: &[GanttItem], window: Window, today: Date, width: usize) -> Vec<String> {
    if width == 0 || window.to < window.from {
        return vec![String::new(); items.len()];
    }
    let span = crate::time::days_between(window.to, window.from) as f64 + 1.0;
    let column = |days: f64| ((days / span) * width as f64).floor().clamp(0.0, width.saturating_sub(1) as f64) as usize;
    items
        .iter()
        .map(|item| {
            let mut chars = vec![' '; width];
            if let Some(rect) = bar_rect(item.start, item.due, window.from, window.to) {
                let left = column(rect.left);
                if item.is_epic {
                    let right = (((rect.left + rect.width) / span) * width as f64).ceil().clamp(1.0, width as f64) as usize;
                    let end = right.saturating_sub(1).max(left);
                    for character in chars.iter_mut().take(end).skip(left.saturating_add(1)) {
                        *character = '─';
                    }
                    chars[left] = '├';
                    chars[end] = '┤';
                } else if rect.kind == BarKind::Point {
                    chars[left] = '◆';
                } else {
                    let right = (((rect.left + rect.width) / span) * width as f64).ceil().clamp(1.0, width as f64) as usize;
                    for character in chars.iter_mut().take(right).skip(left) {
                        *character = '█';
                    }
                    if left == 0 {
                        chars[left] = '▕';
                    }
                    if rect.clip_right {
                        chars[right.saturating_sub(1)] = '▏';
                    }
                }
            }
            if let Some(mark) = today_mark(today, window.from, window.to) {
                chars[column(mark)] = '│';
            }
            chars.into_iter().collect()
        })
        .collect()
}

fn draw_epic_bracket(pixmap: &mut Pixmap, left: f32, right: f32, top: f32, bottom: f32, rgba: [u8; 4]) {
    let middle = (top + bottom) / 2.0;
    let cap = ((bottom - top) / 4.0).max(2.0);
    let line = 2.0;
    fill(pixmap, left, middle - line / 2.0, right, middle + line / 2.0, rgba);
    fill(pixmap, left, middle - cap, left + line, middle + cap, rgba);
    fill(pixmap, (right - line).max(left), middle - cap, right, middle + cap, rgba);
}

fn fill(pixmap: &mut Pixmap, left: f32, top: f32, right: f32, bottom: f32, rgba: [u8; 4]) {
    if let Some(rect) = Rect::from_ltrb(left, top, right, bottom) {
        let mut paint = Paint::default();
        paint.set_color(color(rgba));
        paint.anti_alias = false;
        pixmap.fill_rect(rect, &paint, Transform::identity(), None);
    }
}

fn fill_diamond(pixmap: &mut Pixmap, center_x: f32, center_y: f32, radius_x: f32, radius_y: f32, rgba: [u8; 4]) {
    let mut builder = PathBuilder::new();
    builder.move_to(center_x, center_y - radius_y);
    builder.line_to(center_x + radius_x, center_y);
    builder.line_to(center_x, center_y + radius_y);
    builder.line_to(center_x - radius_x, center_y);
    builder.close();
    fill_path(pixmap, builder, rgba);
}

fn fill_continuation(pixmap: &mut Pixmap, edge: f32, top: f32, bottom: f32, points_right: bool, rgba: [u8; 4]) {
    let middle = (top + bottom) / 2.0;
    let depth = ((bottom - top) / 2.0).max(2.0);
    let inside = if points_right { edge + depth } else { edge - depth };
    let mut builder = PathBuilder::new();
    builder.move_to(edge, top);
    builder.line_to(inside, middle);
    builder.line_to(edge, bottom);
    builder.close();
    fill_path(pixmap, builder, rgba);
}

fn fill_path(pixmap: &mut Pixmap, builder: PathBuilder, rgba: [u8; 4]) {
    let Some(path) = builder.finish() else { return };
    let mut paint = Paint::default();
    paint.set_color(color(rgba));
    paint.anti_alias = true;
    pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
}

fn color(rgba: [u8; 4]) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba8(rgba[0], rgba[1], rgba[2], rgba[3])
}
