//! PNG export with optional TrueType headings and atomic replacement.

use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, MetadataProvider as _};
use term_graphics::graphics::CellPixels;
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, PixmapPaint, Transform};

use crate::config;
use crate::error::{AppError, AppResult};
use crate::file;
use crate::i18n::{self, Lang};
use crate::store::Store;

use super::burndown::{BurndownPoint, maximum, point_x, point_y, render_burndown};
use super::gantt::{GanttItem, render_gantt};
use super::geometry::{DateSpan, Window, gantt_window, month_ticks, parse_day};
use super::palette;

#[derive(Debug, Eq, PartialEq)]
pub struct FontSelection {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Eq, PartialEq)]
pub enum FontSelectionError {
    ConfiguredFont { path: PathBuf, reason: String },
    NoUsableCandidates { tried: Vec<PathBuf> },
}

impl FontSelectionError {
    pub fn localized_message(&self, lang: Lang) -> String {
        match self {
            Self::ConfiguredFont { path, reason } => i18n::render_configured_font_error(lang, &path.display().to_string(), reason),
            Self::NoUsableCandidates { tried } => {
                let tried = tried.iter().map(|path| path.display().to_string()).collect::<Vec<_>>().join(", ");
                i18n::render_no_font_error(lang, &tried)
            }
        }
    }
}

pub fn default_font_candidates() -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        [
            "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
            "/System/Library/Fonts/Hiragino Sans GB.ttc",
            "/Library/Fonts/Arial Unicode.ttf",
            "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect()
    } else if cfg!(target_os = "windows") {
        let windows = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| OsString::from(r"C:\Windows")));
        ["YuGothM.ttc", "meiryo.ttc", "msgothic.ttc", "arial.ttf"]
            .into_iter()
            .map(|name| windows.join("Fonts").join(name))
            .collect()
    } else {
        [
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/opentype/ipafont-gothic/ipagp.ttf",
            "/usr/share/fonts/truetype/fonts-japanese-gothic.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect()
    }
}

pub fn select_font<E>(
    configured: Option<&Path>,
    candidates: &[PathBuf],
    exists: impl Fn(&Path) -> bool,
    mut loader: impl FnMut(&Path) -> Result<Vec<u8>, E>,
) -> Result<FontSelection, FontSelectionError>
where
    E: fmt::Display,
{
    if let Some(path) = configured {
        if !exists(path) {
            return Err(FontSelectionError::ConfiguredFont {
                path: path.to_owned(),
                reason: "file does not exist".to_owned(),
            });
        }
        return loader(path)
            .map(|bytes| FontSelection {
                path: path.to_owned(),
                bytes,
            })
            .map_err(|error| FontSelectionError::ConfiguredFont {
                path: path.to_owned(),
                reason: error.to_string(),
            });
    }

    for path in candidates {
        if !exists(path) {
            continue;
        }
        if let Ok(bytes) = loader(path) {
            return Ok(FontSelection { path: path.clone(), bytes });
        }
    }
    Err(FontSelectionError::NoUsableCandidates { tried: candidates.to_vec() })
}

pub struct RenderOutcome {
    pub message: String,
    pub warning: Option<String>,
}

pub struct WbsRenderOptions<'a> {
    pub out: &'a Path,
    pub jql: &'a str,
    pub from: Option<&'a str>,
    pub to: Option<&'a str>,
    pub all: bool,
    pub width: u32,
}

pub fn render_wbs(store: &Store, options: WbsRenderOptions<'_>, lang: Lang) -> AppResult<RenderOutcome> {
    let WbsRenderOptions {
        out,
        jql,
        from,
        to,
        all,
        width,
    } = options;
    if width == 0 {
        return Err(AppError::Invalid("PNG width must be greater than zero".to_owned()));
    }
    let tree = store.issue_tree(jql, None, false)?;
    let mut issues = Vec::new();
    let mut numbers = Vec::new();
    for (group_index, group) in tree.groups.into_iter().enumerate() {
        let top = (group_index + 1).to_string();
        if let Some(mut epic) = group.epic {
            let dates = group
                .tasks
                .iter()
                .flat_map(|task| std::iter::once(&task.issue).chain(task.subtasks.iter()))
                .flat_map(|issue| [issue.start.as_deref(), issue.due.as_deref()])
                .flatten()
                .filter_map(parse_day)
                .collect::<Vec<_>>();
            if epic.start.is_none() {
                epic.start = dates.iter().min().map(ToString::to_string);
            }
            if epic.due.is_none() {
                epic.due = dates.iter().max().map(ToString::to_string);
            }
            issues.push(epic);
            numbers.push(top.clone());
        }
        for (task_index, task) in group.tasks.into_iter().enumerate() {
            let middle = format!("{top}.{}", task_index + 1);
            issues.push(task.issue);
            numbers.push(middle.clone());
            for (subtask_index, subtask) in task.subtasks.into_iter().enumerate() {
                issues.push(subtask);
                numbers.push(format!("{middle}.{}", subtask_index + 1));
            }
        }
    }
    let items = issues
        .iter()
        .map(|issue| GanttItem {
            key: issue.key.clone(),
            version: issue.version,
            start: issue.start.as_deref().and_then(parse_day),
            due: issue.due.as_deref().and_then(parse_day),
            category: issue.category.clone(),
            is_epic: issue.hierarchy == 1,
        })
        .collect::<Vec<_>>();
    let today = crate::clock::today()?;
    let window = match (from, to) {
        (Some(from), Some(to)) => Window {
            from: parse_day(from).ok_or_else(|| AppError::Invalid(format!("invalid date {from}")))?,
            to: parse_day(to).ok_or_else(|| AppError::Invalid(format!("invalid date {to}")))?,
        },
        (None, None) => {
            let spans = items.iter().map(|item| DateSpan::new(item.start, item.due)).collect::<Vec<_>>();
            gantt_window(if all { "all" } else { "3m" }, today, &spans)
        }
        _ => return Err(AppError::Invalid("both --from and --to are required".to_owned())),
    };
    if window.to < window.from {
        return Err(AppError::Invalid("--from must not be after --to".to_owned()));
    }

    let left_width = (width / 3).clamp(180, 420).min(width.saturating_sub(1));
    let chart_width = width.saturating_sub(left_width).max(1);
    let row_height = 24_u32;
    let header = 64_u32;
    let footer = 32_u32;
    let rows = u32::try_from(items.len()).unwrap_or(u32::MAX).max(1);
    let height = header.saturating_add(rows.saturating_mul(row_height)).saturating_add(footer);
    let mut pixmap = Pixmap::new(width, height).ok_or_else(|| AppError::Internal("PNG dimensions are too large".to_owned()))?;
    pixmap.fill(color(palette::BACKGROUND));
    let chart = render_gantt(&items, window, today, chart_width, CellPixels::new(8, row_height as u16));
    pixmap.draw_pixmap(
        left_width as i32,
        header as i32,
        chart.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );

    let (font, warning) = font_for_database(store.path(), lang)?;
    if let Some(font) = font.as_ref() {
        draw_text(&mut pixmap, font, i18n::render_wbs_title(lang), 16.0, 35.0, 24.0, palette::DONE);
        for tick in month_ticks(window.from, window.to) {
            let span = crate::time::days_between(window.to, window.from) as f32 + 1.0;
            let x = left_width as f32 + tick.left as f32 * chart_width as f32 / span;
            draw_text(&mut pixmap, font, &tick.label, x + 2.0, 58.0, 13.0, palette::IDEAL);
        }
        for (index, issue) in issues.iter().enumerate() {
            let baseline = header as f32 + index as f32 * row_height as f32 + 17.0;
            draw_text(
                &mut pixmap,
                font,
                &format!("{}  {}  {}", numbers[index], issue.key, issue.summary),
                12.0,
                baseline,
                14.0,
                palette::IDEAL,
            );
        }
        draw_text(
            &mut pixmap,
            font,
            &format!("{} — {}", window.from, window.to),
            left_width as f32 + 4.0,
            height as f32 - 9.0,
            13.0,
            palette::IDEAL,
        );
    }
    write_png_atomic(out, &pixmap)?;
    Ok(RenderOutcome {
        message: i18n::render_written(lang, &out.display().to_string()),
        warning,
    })
}

pub fn render_sprint_burndown(store: &Store, sprint_id: i64, out: &Path, width: u32, lang: Lang) -> AppResult<RenderOutcome> {
    if width == 0 {
        return Err(AppError::Invalid("PNG width must be greater than zero".to_owned()));
    }
    let report = store.burndown(sprint_id)?;
    let points = report
        .days
        .iter()
        .map(|day| {
            Ok(BurndownPoint::new(
                parse_day(&day.date).ok_or_else(|| AppError::Internal(format!("invalid stored date {}", day.date)))?,
                day.remaining as f64,
            ))
        })
        .collect::<AppResult<Vec<_>>>()?;
    let header = 88_u32;
    let footer = 64_u32;
    let left_margin = 64_u32.min(width.saturating_sub(1));
    let right_margin = 24_u32.min(width.saturating_sub(left_margin).saturating_sub(1));
    let chart_width = width.saturating_sub(left_margin).saturating_sub(right_margin).max(1);
    let chart_height = (chart_width * 3 / 8).clamp(180, 480);
    let height = header + chart_height + footer;
    let mut pixmap = Pixmap::new(width, height).ok_or_else(|| AppError::Internal("PNG dimensions are too large".to_owned()))?;
    pixmap.fill(color(palette::BACKGROUND));
    let chart = render_burndown(&points, chart_width, chart_height);
    pixmap.draw_pixmap(
        left_margin as i32,
        header as i32,
        chart.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
    let (font, warning) = font_for_database(store.path(), lang)?;
    if let Some(font) = font.as_ref() {
        draw_text(
            &mut pixmap,
            font,
            &format!("{} — {}", report.sprint.name, i18n::render_burndown_title(lang)),
            16.0,
            36.0,
            24.0,
            palette::DONE,
        );
        let (ideal, actual, count) = match lang {
            Lang::En => ("Ideal", "Actual", "Count"),
            Lang::Ja => ("理想", "実績", "件数"),
        };
        draw_text(&mut pixmap, font, &format!("· {ideal}"), 16.0, 68.0, 14.0, palette::IDEAL);
        draw_text(&mut pixmap, font, &format!("● {actual}"), 112.0, 68.0, 14.0, palette::ACTUAL);
        draw_text(&mut pixmap, font, count, 8.0, header as f32 - 4.0, 13.0, palette::AXIS);
        let max = maximum(&points).ceil() as usize;
        for tick in 0..=max {
            let y = header as f32 + point_y(tick as f64, max.max(1) as f64, chart_height.saturating_sub(1) as f32);
            draw_text(&mut pixmap, font, &tick.to_string(), 12.0, y + 5.0, 13.0, palette::AXIS);
        }
        for (index, point) in points.iter().enumerate() {
            let x = left_margin as f32 + point_x(index, points.len(), chart_width.saturating_sub(1) as f32);
            draw_text(
                &mut pixmap,
                font,
                &point.date.strftime("%m/%d").to_string(),
                (x - 16.0).max(0.0),
                header as f32 + chart_height as f32 + 20.0,
                12.0,
                palette::AXIS,
            );
        }
    }
    write_png_atomic(out, &pixmap)?;
    Ok(RenderOutcome {
        message: i18n::render_written(lang, &out.display().to_string()),
        warning,
    })
}

fn font_for_database(database: &Path, lang: Lang) -> AppResult<(Option<Vec<u8>>, Option<String>)> {
    let configured = config::load(database)?.render.font;
    let candidates = default_font_candidates();
    let selection = select_font(configured.as_deref().map(Path::new), &candidates, Path::exists, |path| {
        let bytes = fs::read(path).map_err(|error| error.to_string())?;
        FontRef::from_index(&bytes, 0).map_err(|error| error.to_string())?;
        Ok::<_, String>(bytes)
    })
    .map_err(|error| AppError::Invalid(error.localized_message(lang)))?;
    Ok((Some(selection.bytes), None))
}

fn write_png_atomic(path: &Path, pixmap: &Pixmap) -> AppResult<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let name = path.file_name().and_then(|name| name.to_str()).unwrap_or("chart.png");
    let temporary = parent.join(format!(".{name}.tmp-{}", std::process::id()));
    let result = image::save_buffer_with_format(
        &temporary,
        pixmap.data(),
        pixmap.width(),
        pixmap.height(),
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .map_err(|error| AppError::Internal(format!("PNG: {error}")))
    .and_then(|()| file::replace(&temporary, path).map_err(AppError::from));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn draw_text(pixmap: &mut Pixmap, bytes: &[u8], text: &str, mut x: f32, baseline: f32, pixels: f32, rgba: [u8; 4]) {
    let Ok(font) = FontRef::from_index(bytes, 0) else { return };
    let location = LocationRef::default();
    let metrics = font.metrics(Size::unscaled(), location);
    let glyph_metrics = font.glyph_metrics(Size::unscaled(), location);
    let charmap = font.charmap();
    let outlines = font.outline_glyphs();
    let scale = pixels / f32::from(metrics.units_per_em);
    for character in text.chars() {
        let Some(glyph) = charmap.map(character) else {
            x += pixels * 0.55;
            continue;
        };
        let mut builder = GlyphBuilder {
            path: PathBuilder::new(),
            x,
            baseline,
            scale,
        };
        if outlines
            .get(glyph)
            .is_some_and(|outline| outline.draw(DrawSettings::unhinted(Size::unscaled(), location), &mut builder).is_ok())
            && let Some(path) = builder.path.finish()
        {
            let mut paint = Paint::default();
            paint.set_color(color(rgba));
            paint.anti_alias = true;
            pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
        }
        x += glyph_metrics.advance_width(glyph).unwrap_or_else(|| f32::from(metrics.units_per_em / 2)) * scale;
    }
}

struct GlyphBuilder {
    path: PathBuilder,
    x: f32,
    baseline: f32,
    scale: f32,
}

impl OutlinePen for GlyphBuilder {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to(self.x + x * self.scale, self.baseline - y * self.scale);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to(self.x + x * self.scale, self.baseline - y * self.scale);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.path.quad_to(
            self.x + x1 * self.scale,
            self.baseline - y1 * self.scale,
            self.x + x * self.scale,
            self.baseline - y * self.scale,
        );
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.path.cubic_to(
            self.x + x1 * self.scale,
            self.baseline - y1 * self.scale,
            self.x + x2 * self.scale,
            self.baseline - y2 * self.scale,
            self.x + x * self.scale,
            self.baseline - y * self.scale,
        );
    }

    fn close(&mut self) {
        self.path.close();
    }
}

fn color(rgba: [u8; 4]) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba8(rgba[0], rgba[1], rgba[2], rgba[3])
}

#[cfg(test)]
mod tests {
    use image::ImageEncoder as _;

    use super::*;

    const DEMO_TTF: &[u8] = &[
        0x00, 0x01, 0x00, 0x00, 0x00, 0x07, 0x00, 0x40, 0x00, 0x02, 0x00, 0x30, 0x63, 0x6d, 0x61, 0x70, 0x00, 0x09, 0x00, 0x76, 0x00, 0x00, 0x01,
        0x00, 0x00, 0x00, 0x00, 0x2c, 0x67, 0x6c, 0x79, 0x66, 0xf1, 0xcb, 0x66, 0x98, 0x00, 0x00, 0x01, 0x34, 0x00, 0x00, 0x00, 0x5c, 0x68, 0x65,
        0x61, 0x64, 0xf2, 0x35, 0xdd, 0xf8, 0x00, 0x00, 0x00, 0x7c, 0x00, 0x00, 0x00, 0x36, 0x68, 0x68, 0x65, 0x61, 0x06, 0x61, 0x00, 0xca, 0x00,
        0x00, 0x00, 0xb4, 0x00, 0x00, 0x00, 0x24, 0x68, 0x6d, 0x74, 0x78, 0x04, 0x74, 0x00, 0x6a, 0x00, 0x00, 0x00, 0xf8, 0x00, 0x00, 0x00, 0x08,
        0x6c, 0x6f, 0x63, 0x61, 0x00, 0x2e, 0x00, 0x14, 0x00, 0x00, 0x01, 0x2c, 0x00, 0x00, 0x00, 0x06, 0x6d, 0x61, 0x78, 0x70, 0x00, 0x05, 0x00,
        0x0b, 0x00, 0x00, 0x00, 0xd8, 0x00, 0x00, 0x00, 0x20, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0xf5, 0x9c, 0x29, 0x44, 0x5f, 0x0f,
        0x3c, 0xf5, 0x00, 0x02, 0x03, 0xe8, 0x00, 0x00, 0x00, 0x00, 0xb4, 0x92, 0xf4, 0x00, 0x00, 0x00, 0x00, 0x00, 0xdc, 0x2f, 0xa6, 0x5c, 0x00,
        0x06, 0x00, 0x00, 0x02, 0x58, 0x02, 0xbc, 0x00, 0x00, 0x00, 0x03, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
        0x04, 0x00, 0xfe, 0x70, 0x00, 0x00, 0x02, 0x58, 0x00, 0x06, 0xff, 0xff, 0x02, 0x58, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x01, 0x00, 0x00, 0x00, 0x02, 0x00, 0x0b, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x58, 0x00, 0x64, 0x02, 0x1c, 0x00,
        0x06, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x0c, 0x00, 0x04, 0x00, 0x20, 0x00, 0x00, 0x00, 0x04, 0x00, 0x04,
        0x00, 0x01, 0x00, 0x00, 0x00, 0x41, 0xff, 0xff, 0x00, 0x00, 0x00, 0x41, 0xff, 0xff, 0xff, 0xc0, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x14, 0x00, 0x2e, 0x00, 0x00, 0x00, 0x02, 0x00, 0x64, 0x00, 0x00, 0x02, 0x58, 0x02, 0xbc, 0x00, 0x03, 0x00, 0x07, 0x00, 0x00,
        0x33, 0x11, 0x21, 0x11, 0x25, 0x21, 0x11, 0x21, 0x64, 0x01, 0xf4, 0xfe, 0x34, 0x01, 0xa4, 0xfe, 0x5c, 0x02, 0xbc, 0xfd, 0x44, 0x28, 0x02,
        0x6c, 0x00, 0x02, 0x00, 0x06, 0x00, 0x00, 0x02, 0x1d, 0x02, 0x90, 0x00, 0x02, 0x00, 0x0a, 0x00, 0x00, 0x13, 0x33, 0x03, 0x01, 0x13, 0x33,
        0x13, 0x23, 0x27, 0x23, 0x07, 0xad, 0xc4, 0x63, 0xfe, 0xf8, 0xda, 0x60, 0xdd, 0x59, 0x3e, 0xef, 0x42, 0x01, 0x0b, 0x01, 0x40, 0xfd, 0xb5,
        0x02, 0x90, 0xfd, 0x70, 0xc8, 0xc8, 0x00,
    ];

    #[test]
    fn fixed_font_png_bytes_are_stable() {
        let mut pixmap = Pixmap::new(48, 48).unwrap();
        pixmap.fill(color(palette::BACKGROUND));
        draw_text(&mut pixmap, DEMO_TTF, "A?A", 4.0, 36.0, 32.0, palette::DONE);
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(pixmap.data(), pixmap.width(), pixmap.height(), image::ExtendedColorType::Rgba8)
            .unwrap();
        let hash = png.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3)
        });
        assert_eq!(hash, 13_904_142_133_090_919_355);
    }
}
