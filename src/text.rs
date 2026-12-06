//! Display-cell aware text fitting shared by terminal and human-readable output.

use unicode_width::{UnicodeWidthChar as _, UnicodeWidthStr as _};

/// Formats story points while normalizing IEEE-754 negative zero for display.
pub fn format_points(value: f64) -> String {
    if value == 0.0 { "0".to_owned() } else { value.to_string() }
}

/// Formats a one-decimal points value without exposing negative zero.
pub fn format_points_one_decimal(value: f64) -> String {
    if value == 0.0 { "0.0".to_owned() } else { format!("{value:.1}") }
}

/// Truncates a string to at most `width` terminal cells and adds an ellipsis when needed.
pub fn truncate_to_width(value: &str, width: usize) -> String {
    if value.width() <= width {
        return value.to_owned();
    }
    if width == 0 {
        return String::new();
    }
    let target = width.saturating_sub(1);
    let mut used = 0;
    let mut output = String::new();
    for character in value.chars() {
        let character_width = character.width().unwrap_or(0);
        if used + character_width > target {
            break;
        }
        used += character_width;
        output.push(character);
    }
    output.push('…');
    output
}

/// Truncates or right-pads a string to exactly `width` terminal cells.
pub fn pad_to_width(value: &str, width: usize) -> String {
    let value = truncate_to_width(value, width);
    let padding = width.saturating_sub(value.width());
    format!("{value}{}", " ".repeat(padding))
}

/// Truncates or left-pads a string to exactly `width` terminal cells.
pub fn pad_left_to_width(value: &str, width: usize) -> String {
    let value = truncate_to_width(value, width);
    let padding = width.saturating_sub(value.width());
    format!("{}{value}", " ".repeat(padding))
}

/// Formats rows as a display-cell aligned, pipe-separated table.
pub fn format_table(rows: &[Vec<String>]) -> Vec<String> {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut widths = vec![0; columns];
    for row in rows {
        for (index, value) in row.iter().enumerate() {
            widths[index] = widths[index].max(value.width());
        }
    }
    rows.iter()
        .map(|row| {
            row.iter()
                .enumerate()
                .map(|(index, value)| {
                    if index + 1 == row.len() {
                        value.clone()
                    } else {
                        pad_to_width(value, widths[index])
                    }
                })
                .collect::<Vec<_>>()
                .join(" | ")
        })
        .collect()
}
