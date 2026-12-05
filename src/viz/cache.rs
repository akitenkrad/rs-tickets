//! Terminal protocol cache for chart images.

use chrono::NaiveDate;
use ratatui::layout::Size;
use ratatui_image::protocol::Protocol;
use term_graphics::graphics::{CellPixels, GraphicsDetection};
use term_graphics::image_cache::ImageCache;

use super::burndown::{BurndownPoint, render_burndown};
use super::gantt::{GanttItem, render_gantt};
use super::geometry::Window;
use super::progress::{ProgressCounts, render_progress};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum ChartKind {
    Gantt,
    Burndown,
    Progress,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct ChartKey {
    kind: ChartKind,
    from: NaiveDate,
    to: NaiveDate,
    columns: u16,
    rows: u16,
    cell_pixels: CellPixels,
    issues: Vec<(String, i64)>,
    today: NaiveDate,
    data_hash: u64,
}

pub struct ChartImageCache {
    images: ImageCache<ChartKey>,
    terminal_image_bytes: u64,
}

impl Default for ChartImageCache {
    fn default() -> Self {
        Self::new()
    }
}

/// Enough images for one progress bar per row of a tall terminal plus the
/// charts. `ImageCache` drops every entry once it is full, so a limit below the
/// number of images on screen rebuilds and resends all of them on every frame.
const IMAGE_LIMIT: usize = 512;
pub const TERMINAL_IMAGE_BUDGET_BYTES: u64 = 96 * 1024 * 1024;

impl ChartImageCache {
    pub fn new() -> Self {
        Self {
            images: ImageCache::new(IMAGE_LIMIT),
            terminal_image_bytes: 0,
        }
    }

    pub fn build_count(&self) -> usize {
        self.images.build_count()
    }

    pub fn needs_purge(&self) -> bool {
        self.terminal_image_bytes > TERMINAL_IMAGE_BUDGET_BYTES
    }

    pub fn purge(&mut self) {
        self.images.clear();
        self.terminal_image_bytes = 0;
    }

    pub fn gantt_protocol(
        &mut self,
        detection: &GraphicsDetection,
        items: &[GanttItem],
        window: Window,
        today: NaiveDate,
        columns: u16,
        rows: u16,
    ) -> Option<&Protocol> {
        let cell_pixels = self.images.prepare(detection)?.cell_pixels;
        let key = ChartKey {
            kind: ChartKind::Gantt,
            from: window.from,
            to: window.to,
            columns,
            rows,
            cell_pixels,
            issues: items.iter().map(|item| (item.key.clone(), item.version)).collect(),
            today,
            data_hash: 0,
        };
        let width = u32::from(columns) * u32::from(cell_pixels.width);
        let height = u32::from(cell_pixels.height)
            .saturating_mul(u32::try_from(items.len()).unwrap_or(u32::MAX))
            .max(1);
        if !self.images.contains(&key) {
            self.record_image(width, height);
        }
        self.images
            .get_or_build(key, Size::new(columns, rows), || render_gantt(items, window, today, width, cell_pixels))
    }

    pub fn burndown_protocol(
        &mut self,
        detection: &GraphicsDetection,
        points: &[BurndownPoint],
        issues: &[(String, i64)],
        today: NaiveDate,
        columns: u16,
        rows: u16,
    ) -> Option<&Protocol> {
        let cell_pixels = self.images.prepare(detection)?.cell_pixels;
        let from = points.first().map_or(today, |point| point.date);
        let to = points.last().map_or(today, |point| point.date);
        let data_hash = hash_debug(points);
        let key = ChartKey {
            kind: ChartKind::Burndown,
            from,
            to,
            columns,
            rows,
            cell_pixels,
            issues: issues.to_vec(),
            today,
            data_hash,
        };
        let width = u32::from(columns) * u32::from(cell_pixels.width);
        let height = u32::from(rows) * u32::from(cell_pixels.height);
        if !self.images.contains(&key) {
            self.record_image(width, height);
        }
        self.images
            .get_or_build(key, Size::new(columns, rows), || render_burndown(points, width, height))
    }

    pub fn progress_protocol(
        &mut self,
        detection: &GraphicsDetection,
        issue: (String, i64),
        counts: ProgressCounts,
        today: NaiveDate,
        columns: u16,
    ) -> Option<&Protocol> {
        let cell_pixels = self.images.prepare(detection)?.cell_pixels;
        let key = ChartKey {
            kind: ChartKind::Progress,
            from: today,
            to: today,
            columns,
            rows: 1,
            cell_pixels,
            issues: vec![issue],
            today,
            data_hash: hash_debug(&counts),
        };
        let width = u32::from(columns) * u32::from(cell_pixels.width);
        if !self.images.contains(&key) {
            self.record_image(width, u32::from(cell_pixels.height));
        }
        self.images.get_or_build(key, Size::new(columns, 1), || {
            render_progress(counts, width, u32::from(cell_pixels.height))
        })
    }

    fn record_image(&mut self, width: u32, height: u32) {
        let bytes = u64::from(width).saturating_mul(u64::from(height)).saturating_mul(4);
        self.terminal_image_bytes = self.terminal_image_bytes.saturating_add(bytes);
    }
}

fn hash_debug<T: std::fmt::Debug + ?Sized>(value: &T) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    format!("{value:?}").hash(&mut hasher);
    hasher.finish()
}
