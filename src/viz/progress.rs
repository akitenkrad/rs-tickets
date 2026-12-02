//! Three-state epic progress bars.

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProgressCounts {
    pub done: usize,
    pub in_progress: usize,
    pub not_started: usize,
}

pub fn render_progress_text(counts: ProgressCounts, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    let total = counts.done + counts.in_progress + counts.not_started;
    if total == 0 {
        return "░".repeat(width);
    }
    let done = width * counts.done / total;
    let in_progress = width * counts.in_progress / total;
    let not_started = width - done - in_progress;
    format!("{}{}{}", "█".repeat(done), "▓".repeat(in_progress), "░".repeat(not_started))
}

pub fn render_progress(counts: ProgressCounts, width: u32, height: u32) -> tiny_skia::Pixmap {
    let mut pixmap = tiny_skia::Pixmap::new(width.max(1), height.max(1)).expect("non-zero progress pixmap");
    pixmap.fill(tiny_skia::Color::from_rgba8(
        super::palette::BACKGROUND[0],
        super::palette::BACKGROUND[1],
        super::palette::BACKGROUND[2],
        255,
    ));
    let text = render_progress_text(counts, width as usize);
    let mut left = 0_u32;
    for (character, rgba) in [
        ('█', super::palette::DONE),
        ('▓', super::palette::IN_PROGRESS),
        ('░', super::palette::NOT_STARTED),
    ] {
        let count = text.chars().filter(|value| *value == character).count() as u32;
        if count == 0 {
            continue;
        }
        let rect = tiny_skia::Rect::from_xywh(left as f32, 0.0, count as f32, height.max(1) as f32).expect("positive progress segment");
        let mut paint = tiny_skia::Paint::default();
        paint.set_color(tiny_skia::Color::from_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]));
        pixmap.fill_rect(rect, &paint, tiny_skia::Transform::identity(), None);
        left += count;
    }
    pixmap
}
