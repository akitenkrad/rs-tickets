//! Burndown rendering in pixels and terminal characters.

use chrono::{Datelike as _, NaiveDate};
use tiny_skia::{FillRule, LineCap, Paint, PathBuilder, Pixmap, Stroke, Transform};

use super::palette;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BurndownPoint {
    pub date: NaiveDate,
    pub remaining: f64,
}

impl BurndownPoint {
    pub const fn new(date: NaiveDate, remaining: f64) -> Self {
        Self { date, remaining }
    }
}

/// Draws the plot only. Labels belong outside this image so TUI labels remain terminal text.
pub fn render_burndown(points: &[BurndownPoint], width: u32, height: u32) -> Pixmap {
    let mut pixmap = Pixmap::new(width.max(1), height.max(1)).expect("non-zero burndown pixmap");
    pixmap.fill(color(palette::BACKGROUND));
    let right = width.saturating_sub(1) as f32;
    let bottom = height.saturating_sub(1) as f32;
    if points.is_empty() {
        draw_axes(&mut pixmap, right, bottom);
        return pixmap;
    }
    let max = maximum(points);
    let x = |index: usize| point_x(index, points.len(), right);
    let y = |remaining: f64| point_y(remaining, max, bottom);

    for tick in 0..=max.ceil() as usize {
        horizontal(&mut pixmap, y(tick as f64), right, palette::GRID, 1.0);
    }
    dashed_line(&mut pixmap, 0.0, 0.0, right, bottom, palette::IDEAL, 2.0);

    let mut actual = PathBuilder::new();
    actual.move_to(x(0), y(points[0].remaining));
    for (index, point) in points.iter().enumerate().skip(1) {
        actual.line_to(x(index), y(point.remaining));
    }
    if let Some(path) = actual.finish() {
        stroke(&mut pixmap, &path, palette::ACTUAL, 2.5);
    }
    for (index, point) in points.iter().enumerate() {
        let mut marker = PathBuilder::new();
        marker.push_circle(x(index), y(point.remaining), 3.5);
        if let Some(path) = marker.finish() {
            let mut paint = Paint::default();
            paint.set_color(color(palette::ACTUAL));
            paint.anti_alias = true;
            pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
        }
    }
    draw_axes(&mut pixmap, right, bottom);
    pixmap
}

pub fn render_burndown_text(points: &[BurndownPoint], width: usize, height: usize) -> String {
    render_burndown_text_with_labels(points, width, height, "ideal", "actual")
}

pub fn render_burndown_text_with_labels(points: &[BurndownPoint], width: usize, height: usize, ideal_label: &str, actual_label: &str) -> String {
    if width == 0 || height == 0 {
        return String::new();
    }
    let mut cells = vec![vec![' '; width]; height];
    put(&mut cells[0], 0, &format!("· {ideal_label}  • {actual_label}"));
    if height < 4 || width < 8 || points.is_empty() {
        return rows(cells);
    }
    let max = maximum(points).ceil() as usize;
    let label_width = max.to_string().len().max(1);
    let left = (label_width + 1).min(width.saturating_sub(2));
    let top = 1_usize;
    let bottom = height - 2;
    let right = width - 1;
    let plot_height = bottom - top;
    let plot_width = right - left;
    let x = |index: usize| left + point_x(index, points.len(), plot_width as f32).round() as usize;
    let y = |remaining: f64| top + point_y(remaining, max.max(1) as f64, plot_height as f32).round() as usize;

    for tick in 0..=max {
        let row = y(tick as f64).min(bottom);
        let label = tick.to_string();
        put(&mut cells[row], label_width.saturating_sub(label.len()), &label);
        cells[row][left] = '┤';
    }
    for row in cells.iter_mut().take(bottom).skip(top) {
        row[left] = '│';
    }
    cells[bottom][left] = '└';
    for cell in cells[bottom].iter_mut().take(right + 1).skip(left + 1) {
        *cell = '─';
    }

    for (relative, column) in (left + 1..right).enumerate() {
        let row = top + (relative + 1) * plot_height / plot_width.max(1);
        if cells[row][column] == ' ' {
            cells[row][column] = '·';
        }
    }
    for (index, point) in points.iter().enumerate() {
        let column = x(index).min(right);
        let row = y(point.remaining).min(bottom);
        cells[row][column] = '•';
        let label = if index == 0 {
            format!("{:02}/{:02}", point.date.month(), point.date.day())
        } else {
            format!("{:02}", point.date.day())
        };
        let label_start = if index == 0 {
            left.saturating_sub(1)
        } else {
            column.saturating_sub(1).min(width.saturating_sub(label.len()))
        };
        put(&mut cells[height - 1], label_start, &label);
    }
    rows(cells)
}

pub fn maximum(points: &[BurndownPoint]) -> f64 {
    points.iter().map(|point| point.remaining).fold(0.0_f64, f64::max).max(1.0)
}

pub fn point_x(index: usize, count: usize, right: f32) -> f32 {
    if count <= 1 {
        0.0
    } else {
        index as f32 * right / count.saturating_sub(1) as f32
    }
}

pub fn point_y(remaining: f64, max: f64, bottom: f32) -> f32 {
    ((1.0 - remaining / max) as f32 * bottom).clamp(0.0, bottom)
}

fn rows(cells: Vec<Vec<char>>) -> String {
    cells
        .into_iter()
        .map(|row| row.into_iter().collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

fn put(row: &mut [char], start: usize, value: &str) {
    for (offset, character) in value.chars().enumerate() {
        if let Some(cell) = row.get_mut(start + offset) {
            *cell = character;
        }
    }
}

fn draw_axes(pixmap: &mut Pixmap, right: f32, bottom: f32) {
    vertical(pixmap, 0.0, bottom, palette::AXIS, 2.0);
    horizontal(pixmap, bottom, right, palette::AXIS, 2.0);
}

fn horizontal(pixmap: &mut Pixmap, y: f32, right: f32, rgba: [u8; 4], width: f32) {
    let mut builder = PathBuilder::new();
    builder.move_to(0.0, y);
    builder.line_to(right, y);
    if let Some(path) = builder.finish() {
        stroke(pixmap, &path, rgba, width);
    }
}

fn vertical(pixmap: &mut Pixmap, x: f32, bottom: f32, rgba: [u8; 4], width: f32) {
    let mut builder = PathBuilder::new();
    builder.move_to(x, 0.0);
    builder.line_to(x, bottom);
    if let Some(path) = builder.finish() {
        stroke(pixmap, &path, rgba, width);
    }
}

fn dashed_line(pixmap: &mut Pixmap, x0: f32, y0: f32, x1: f32, y1: f32, rgba: [u8; 4], width: f32) {
    let distance = (x1 - x0).hypot(y1 - y0);
    if distance <= 0.0 {
        return;
    }
    let mut position = 0.0_f32;
    while position < distance {
        let end = (position + 6.0).min(distance);
        let start_ratio = position / distance;
        let end_ratio = end / distance;
        let mut builder = PathBuilder::new();
        builder.move_to(x0 + (x1 - x0) * start_ratio, y0 + (y1 - y0) * start_ratio);
        builder.line_to(x0 + (x1 - x0) * end_ratio, y0 + (y1 - y0) * end_ratio);
        if let Some(path) = builder.finish() {
            stroke(pixmap, &path, rgba, width);
        }
        position += 10.0;
    }
}

fn stroke(pixmap: &mut Pixmap, path: &tiny_skia::Path, rgba: [u8; 4], width: f32) {
    let mut paint = Paint::default();
    paint.set_color(color(rgba));
    paint.anti_alias = false;
    let stroke = Stroke {
        width,
        line_cap: LineCap::Round,
        ..Stroke::default()
    };
    pixmap.stroke_path(path, &paint, &stroke, Transform::identity(), None);
}

fn color(rgba: [u8; 4]) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba8(rgba[0], rgba[1], rgba[2], rgba[3])
}
