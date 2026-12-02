//! Ratatui rendering for the list, detail, and modal windows.

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};
use unicode_width::{UnicodeWidthChar as _, UnicodeWidthStr as _};

use crate::i18n::{self, Lang};

use super::app::{App, CreateField, DateField, Modal, Row, Screen};

pub fn draw(frame: &mut Frame<'_>, app: &App) {
    let [header, content, footer] = Layout::vertical([Constraint::Length(2), Constraint::Fill(1), Constraint::Length(2)]).areas(frame.area());
    draw_header(frame, app, header);
    match app.screen() {
        Screen::List => draw_list(frame, app, content),
        Screen::Detail => draw_detail(frame, app, content),
    }
    draw_footer(frame, app, footer);
    if let Some(modal) = &app.modal {
        draw_modal(frame, app.lang, modal);
    }
}

fn draw_header(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let labels = i18n::tui_labels(app.lang);
    let title = format!(" rs-tickets · {} ", labels.title);
    let query = truncate_display(&format!("{}: {}", labels.query, app.query()), usize::from(area.width));
    let count = format!("{} {}", app.rows().len(), labels.issues);
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(vec![
                Span::styled(title, Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
                Span::raw(count),
            ]),
            Line::styled(query, Style::new().fg(Color::DarkGray)),
        ]),
        area,
    );
}

fn draw_list(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let width = usize::from(area.width);
    let lines = if app.rows().is_empty() {
        vec![Line::styled(i18n::tui_labels(app.lang).no_items, Style::new().fg(Color::DarkGray))]
    } else {
        let selected = app
            .selected_key()
            .and_then(|key| app.rows().iter().position(|row| row.key == key))
            .unwrap_or(0);
        let height = usize::from(area.height);
        let offset = selected.saturating_sub(height.saturating_sub(1));
        app.rows()
            .iter()
            .skip(offset)
            .take(height)
            .map(|row| {
                let selected = app.selected_key() == Some(row.key.as_str());
                let text = truncate_display(&format_row(app, row, selected), width);
                let mut style = match row.due_state {
                    "overdue" => Style::new().fg(Color::Red),
                    "today" => Style::new().fg(Color::Yellow),
                    _ => category_style(&row.category),
                };
                if selected {
                    style = style.add_modifier(Modifier::REVERSED | Modifier::BOLD);
                }
                Line::styled(text, style)
            })
            .collect()
    };
    frame.render_widget(Paragraph::new(lines), area);
}

fn format_row(app: &App, row: &Row, selected: bool) -> String {
    const TYPE_WIDTH: usize = 9;
    const STATUS_WIDTH: usize = 13;
    const PRIORITY_WIDTH: usize = 7;
    const DUE_WIDTH: usize = 11;

    let cursor = if selected { ">" } else { " " };
    let branch = if row.expandable {
        if app.is_expanded(&row.key) { "▼" } else { "▶" }
    } else {
        "·"
    };
    let pinned = if row.pinned { "▶" } else { " " };
    let due_mark = match row.due_state {
        "overdue" => "!",
        "today" => "*",
        _ => " ",
    };
    let priority = row.priority.as_deref().unwrap_or("-");
    let due = row.due.as_deref().unwrap_or("-");
    let issue_type = fit_display(&row.issue_type, TYPE_WIDTH);
    let status = fit_display(&format!("{pinned}{}", row.status), STATUS_WIDTH);
    let priority = fit_display(priority, PRIORITY_WIDTH);
    let due = fit_display(&format!("{due_mark}{due}"), DUE_WIDTH);
    let progress = row
        .progress
        .filter(|(_, total)| *total > 0)
        .map_or_else(String::new, |(done, total)| format!(" {done}/{total}"));
    format!(
        "{cursor} {}{branch} {}  {issue_type} {status} {priority} {due}  {}{progress}",
        "  ".repeat(row.depth),
        row.key,
        row.summary
    )
}

fn category_style(category: &str) -> Style {
    match category {
        "done" => Style::new().fg(Color::Green),
        "indeterminate" => Style::new().fg(Color::Yellow),
        _ => Style::new().fg(Color::White),
    }
}

fn draw_detail(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let Some(issue) = app.detail() else { return };
    let labels = i18n::issue_labels(app.lang);
    let mut lines = vec![
        Line::styled(
            format!("{} · {}", issue.key, issue.summary),
            Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD),
        ),
        field(labels.issue_type, &issue.issue_type),
        field(labels.status, &format!("{}{}", if issue.pinned { "▶ " } else { "" }, issue.status)),
        field(labels.priority, issue.priority.as_deref().unwrap_or("-")),
        field(labels.start, issue.start.as_deref().unwrap_or("-")),
        field(labels.due, issue.due.as_deref().unwrap_or("-")),
        field(
            labels.points,
            &issue.story_points.map_or_else(|| "-".to_owned(), |value| value.to_string()),
        ),
        field(labels.labels, &issue.labels.join(", ")),
        field(labels.parent, issue.parent.as_deref().unwrap_or("-")),
        field(labels.created, &display_time(&issue.created)),
        field(labels.updated, &display_time(&issue.updated)),
        field(labels.resolved, &issue.resolved.as_deref().map_or_else(|| "-".to_owned(), display_time)),
        field(labels.version, &issue.version.to_string()),
        Line::raw(""),
        section(labels.description),
    ];
    if issue.description.is_empty() {
        lines.push(Line::styled("-", Style::new().fg(Color::DarkGray)));
    } else {
        lines.extend(issue.description.lines().map(markdown_line));
    }
    lines.push(Line::raw(""));
    lines.push(section(labels.comments));
    match &issue.comments {
        Some(comments) if !comments.is_empty() => {
            for comment in comments {
                lines.push(Line::styled(
                    format!("{} · {}", display_time(&comment.created), comment.source),
                    Style::new().fg(Color::DarkGray),
                ));
                lines.extend(comment.body.lines().map(|line| Line::raw(line.to_owned())));
            }
        }
        _ => lines.push(Line::styled("-", Style::new().fg(Color::DarkGray))),
    }
    lines.push(Line::raw(""));
    lines.push(section(labels.history));
    match &issue.history {
        Some(history) if !history.is_empty() => {
            for event in history {
                lines.push(Line::raw(format!(
                    "{}  {}  {}{}",
                    display_time(&event.at),
                    event.actor,
                    event.kind,
                    event.field.as_deref().map_or_else(String::new, |field| format!(" ({field})"))
                )));
            }
        }
        _ => lines.push(Line::styled("-", Style::new().fg(Color::DarkGray))),
    }
    frame.render_widget(
        Paragraph::new(lines)
            .block(Block::new().borders(Borders::ALL).title(format!(" {} ", issue.key)))
            .scroll((app.detail_scroll, 0))
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn field(label: &str, value: &str) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{label}: "), Style::new().fg(Color::DarkGray)),
        Span::raw(value.to_owned()),
    ])
}

fn section(label: &str) -> Line<'static> {
    Line::styled(
        label.to_owned(),
        Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
    )
}

fn markdown_line(line: &str) -> Line<'static> {
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') {
        Line::styled(line.to_owned(), Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD))
    } else if trimmed.starts_with("- ") || trimmed.starts_with("* ") {
        Line::styled(line.to_owned(), Style::new().fg(Color::Yellow))
    } else if trimmed.starts_with('`') || trimmed.starts_with("    ") {
        Line::styled(line.to_owned(), Style::new().fg(Color::Green))
    } else {
        Line::raw(line.to_owned())
    }
}

fn draw_footer(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let labels = i18n::tui_labels(app.lang);
    let help = match app.screen() {
        Screen::List => labels.list_help,
        Screen::Detail => labels.detail_help,
    };
    let status = app.status_message().unwrap_or("");
    frame.render_widget(
        Paragraph::new(vec![
            Line::styled(truncate_display(status, usize::from(area.width)), Style::new().fg(Color::Yellow)),
            Line::styled(truncate_display(help, usize::from(area.width)), Style::new().fg(Color::DarkGray)),
        ]),
        area,
    );
}

fn draw_modal(frame: &mut Frame<'_>, lang: Lang, modal: &Modal) {
    let labels = i18n::tui_labels(lang);
    let (title, lines, height) = match modal {
        Modal::Help => (labels.key_help, labels.help_body.lines().map(Line::raw).collect::<Vec<_>>(), 12),
        Modal::Status { options, selected, .. } => (
            labels.status,
            options
                .iter()
                .enumerate()
                .map(|(index, option)| Line::raw(format!("{} {option}", if index == *selected { ">" } else { " " })))
                .collect(),
            (options.len() as u16 + 2).clamp(4, 14),
        ),
        Modal::Dates { start, due, field, .. } => (
            labels.dates,
            vec![
                Line::raw(format!(
                    "{} {}: {start}",
                    if matches!(field, DateField::Start) { ">" } else { " " },
                    i18n::issue_labels(lang).start
                )),
                Line::raw(format!(
                    "{} {}: {due}",
                    if matches!(field, DateField::Due) { ">" } else { " " },
                    i18n::issue_labels(lang).due
                )),
                Line::styled(labels.dates_hint, Style::new().fg(Color::DarkGray)),
            ],
            5,
        ),
        Modal::Search { value } => (
            labels.search,
            vec![Line::raw(value), Line::styled(labels.search_hint, Style::new().fg(Color::DarkGray))],
            4,
        ),
        Modal::Create {
            issue_type,
            summary,
            parent,
            start,
            due,
            field,
            ..
        } => (
            labels.create,
            vec![
                modal_field(labels.summary, summary, matches!(field, CreateField::Summary)),
                modal_field(i18n::issue_labels(lang).issue_type, issue_type, matches!(field, CreateField::Type)),
                modal_field(labels.parent, parent, matches!(field, CreateField::Parent)),
                modal_field(i18n::issue_labels(lang).start, start, matches!(field, CreateField::Start)),
                modal_field(i18n::issue_labels(lang).due, due, matches!(field, CreateField::Due)),
                Line::styled(labels.create_hint, Style::new().fg(Color::DarkGray)),
            ],
            8,
        ),
    };
    let area = centered(frame.area(), 64, height);
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(lines)
            .block(Block::new().borders(Borders::ALL).title(format!(" {title} ")))
            .alignment(Alignment::Left),
        area,
    );
}

fn modal_field<'a>(label: &'a str, value: &'a str, active: bool) -> Line<'a> {
    Line::raw(format!("{} {label}: {value}", if active { ">" } else { " " }))
}

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect::new(
        area.x + area.width.saturating_sub(width) / 2,
        area.y + area.height.saturating_sub(height) / 2,
        width,
        height,
    )
}

fn truncate_display(value: &str, width: usize) -> String {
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

fn fit_display(value: &str, width: usize) -> String {
    let value = truncate_display(value, width);
    let padding = width.saturating_sub(value.width());
    format!("{value}{}", " ".repeat(padding))
}

fn display_time(value: &str) -> String {
    crate::output::local_time(value).unwrap_or_else(|_| value.to_owned())
}
