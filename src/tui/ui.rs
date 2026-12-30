//! Ratatui rendering for the list, detail, and modal windows.

use crate::i18n::{self, Lang};
use crate::text::{pad_left_to_width, pad_to_width, truncate_to_width};
use jiff::civil::{Date, Weekday};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Borders, Clear, Paragraph as RatatuiParagraph, Widget, Wrap};
use term_graphics::image_cache::{ImageRegions, place_image};
use unicode_width::{UnicodeWidthChar as _, UnicodeWidthStr as _};

use super::app::sprint_group_dialog::{Dialog as GroupDialog, Retry as GroupRetry};
use super::app::{
    App, CreateDialog, CreateField, CreateView, DateField, DueFilter, FilterEditor, FilterField, HelpDialog, HelpPage, ListSortField, Modal,
    ObsidianSettingField, PlanningFocus, PropertyEditor, Row, Screen, SettingsItem, SortEditor, SprintChoiceKind, SprintCreateField, command_screen,
    parent_choice_indices,
};
use super::calendar::{self, CalendarIssue, CalendarMode, PlacedBand};
use super::command::{self, CommandId, CommandSpec};
use super::editor::EditorCommandSource;
use super::planning::{BacklogRow, Sort as PlanningSort};

const TREE_WIDTH: usize = 20;
const TYPE_WIDTH: usize = 9;
const STATUS_WIDTH: usize = 13;
const PRIORITY_WIDTH: usize = 8;
/// The priority column grows to fit the longest priority on the list (`できればやる`), up to this.
const PRIORITY_MAX_WIDTH: usize = 12;

/// Width of the list's priority column: the longest priority among the rows, within
/// `PRIORITY_WIDTH..=PRIORITY_MAX_WIDTH`, so the column does not shift while scrolling.
fn priority_width(app: &App) -> usize {
    app.rows()
        .iter()
        .filter_map(|row| row.priority.as_deref())
        .map(unicode_width::UnicodeWidthStr::width)
        .max()
        .unwrap_or(0)
        .clamp(PRIORITY_WIDTH, PRIORITY_MAX_WIDTH)
}
const DUE_WIDTH: usize = 11;
const PROGRESS_IMAGE_COLUMNS: u16 = 10;

/// Builds every paragraph from terminal-safe text without changing the values held by `App`.
struct Paragraph<'a>(RatatuiParagraph<'a>);

impl<'a> Paragraph<'a> {
    fn new<T>(text: T) -> Self
    where
        T: Into<Text<'a>>,
    {
        Self(RatatuiParagraph::new(terminal_text(text.into())))
    }

    fn block(self, block: Block<'a>) -> Self {
        Self(self.0.block(block))
    }

    fn style(self, style: Style) -> Self {
        Self(self.0.style(style))
    }

    fn alignment(self, alignment: Alignment) -> Self {
        Self(self.0.alignment(alignment))
    }

    fn scroll(self, offset: (u16, u16)) -> Self {
        Self(self.0.scroll(offset))
    }

    fn wrap(self, wrap: Wrap) -> Self {
        Self(self.0.wrap(wrap))
    }
}

impl Widget for Paragraph<'_> {
    fn render(self, area: Rect, buffer: &mut Buffer) {
        self.0.render(area, buffer);
    }
}

fn terminal_text(mut text: Text<'_>) -> Text<'_> {
    for line in &mut text.lines {
        for span in &mut line.spans {
            span.content = crate::output::sanitize_terminal_text(span.content.as_ref()).into();
        }
    }
    text
}

fn terminal_title(value: impl AsRef<str>) -> String {
    crate::output::sanitize_terminal_text(value.as_ref())
}

#[cfg(test)]
mod terminal_sanitize_tests {
    use super::*;

    #[test]
    fn display_helpers_escape_controls_before_building_tui_text() {
        let hostile = "a\u{1b}[31m\rb\u{9b}c";
        let text = terminal_text(Text::from(Line::from(vec![Span::styled(hostile, Style::default())])));
        assert_eq!(text.lines[0].to_string(), r"a\u{1b}[31m\u{d}b\u{9b}c");
        assert_eq!(terminal_title(hostile), r"a\u{1b}[31m\u{d}b\u{9b}c");
    }
}

pub fn draw(frame: &mut Frame<'_>, app: &App) {
    app.terminal_columns.set(usize::from(frame.area().width));
    let labels = i18n::tui_labels(app.lang);
    let short = frame.area().height < 20;
    let planning_search = app.screen() == Screen::Planning && app.planning_backlog().editing();
    let suggestion_status = u16::from(app.point_suggestion_status().is_some());
    let footer_height = match app.command_line() {
        _ if planning_search => 1 + suggestion_status,
        Some(line) => u16::try_from(line.candidates.len().min(8) + 1).unwrap_or(9) + suggestion_status,
        None => match app.footer_mode() {
            crate::config::FooterMode::Full if short => 3,
            crate::config::FooterMode::Full => 2 + u16::try_from(screen_help_groups(app, &labels).len()).unwrap_or(0),
            crate::config::FooterMode::Compact => 2,
            crate::config::FooterMode::Hidden => 1,
        },
    };
    let header_height = if app.screen() == Screen::List && app.list_summary().is_some() {
        3
    } else {
        2
    };
    let [header, content, footer] =
        Layout::vertical([Constraint::Length(header_height), Constraint::Fill(1), Constraint::Length(footer_height)]).areas(frame.area());
    draw_header(frame, app, header);
    match app.screen() {
        Screen::List => draw_list(frame, app, content),
        Screen::Detail => draw_detail(frame, app, content),
        Screen::Sprint => draw_sprint(frame, app, content),
        Screen::Planning => draw_planning(frame, app, content),
        Screen::Wbs => draw_wbs(frame, app, content),
        Screen::Calendar => draw_calendar(frame, app, content),
        Screen::Settings => draw_settings(frame, app, content),
    }
    if planning_search {
        let [status, search] = Layout::vertical([Constraint::Length(suggestion_status), Constraint::Length(1)]).areas(footer);
        if suggestion_status > 0 {
            frame.render_widget(Paragraph::new(status_line(app, usize::from(status.width), false)), status);
        }
        draw_planning_search(frame, app, &labels, search);
    } else {
        draw_footer(frame, app, &labels, footer, short);
    }
    if let Some(modal) = &app.modal {
        draw_modal(frame, app, modal);
    }
}

fn draw_header(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let labels = i18n::tui_labels(app.lang);
    let query = if app.screen() == Screen::Calendar {
        truncate_to_width(&app.calendar_heading(), usize::from(area.width))
    } else {
        truncate_to_width(&format!("{}: {}", labels.query, app.query()), usize::from(area.width))
    };
    let tab_line = header_tab_line(app, &labels, usize::from(area.width));
    let query_line = if app.is_backlog() {
        let marker = format!("{}  ", labels.backlog);
        let marker_width = unicode_width::UnicodeWidthStr::width(marker.as_str());
        let query = truncate_to_width(&query, usize::from(area.width).saturating_sub(marker_width));
        Line::from(vec![
            Span::styled(marker, Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
            Span::styled(query, Style::new().fg(Color::DarkGray)),
        ])
    } else {
        Line::styled(query, Style::new().fg(Color::DarkGray))
    };
    let mut lines = vec![tab_line, query_line];
    if app.screen() == Screen::List
        && let Some(summary) = app.list_summary()
    {
        lines.push(Line::styled(
            truncate_to_width(&summary, usize::from(area.width)),
            Style::new().fg(Color::Cyan),
        ));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

/// The tab row: the six screens in the order of the work, the current one marked (the list for
/// the details), and at the right the issue count and the ledger shown. On a narrow terminal the
/// `Tab switch` hint goes first, then the count, then the name of the program and the room between
/// the tabs; the ledger stays while anything at the right does.
fn header_tab_line(app: &App, labels: &i18n::TuiLabels, width: usize) -> Line<'static> {
    let count = format!("{} {}", app.issue_count(), labels.issues);
    let ledger = app.ledger_label();
    let hint = format!("  {}", labels.tab_switch);
    // (hint, count, ledger)
    let rights: &[(bool, bool, bool)] = if ledger.is_some() {
        &[(true, true, true), (false, true, true), (false, false, true)]
    } else {
        &[(true, true, false), (false, true, false)]
    };
    let layouts = [(true, 3), (true, 2), (false, 2), (false, 1)];
    for (brand, gap) in layouts {
        let left = header_tab_spans(app, labels, brand, gap);
        let left_width = spans_width(&left);
        for &(show_hint, show_count, show_ledger) in rights {
            let mut right = Vec::new();
            if show_count {
                right.push(Span::raw(count.clone()));
            }
            if show_ledger && let Some(ledger) = &ledger {
                if !right.is_empty() {
                    right.push(Span::raw("  "));
                }
                right.push(Span::styled(ledger.clone(), Style::new().fg(Color::Green).add_modifier(Modifier::BOLD)));
            }
            let hint_width = if show_hint {
                unicode_width::UnicodeWidthStr::width(hint.as_str())
            } else {
                0
            };
            let right_width = spans_width(&right);
            let available = width.saturating_sub(hint_width + 1 + right_width);
            if left_width <= available || (brand && left_width - (gap - 1) <= available) {
                // Keep the same right-hand information when the extra brand gap makes
                // the previous layout too wide. Narrow every gap together.
                let mut spans = if left_width <= available {
                    left
                } else {
                    header_tab_spans(app, labels, brand, gap - 1)
                };
                let left_width = spans_width(&spans);
                if show_hint {
                    spans.push(Span::styled(hint.clone(), Style::new().fg(Color::DarkGray)));
                }
                spans.push(Span::raw(" ".repeat(width - left_width - hint_width - right_width)));
                spans.extend(right);
                return Line::from(spans);
            }
        }
    }
    Line::from(header_tab_spans(app, labels, false, 1))
}

fn header_tab_spans(app: &App, labels: &i18n::TuiLabels, brand: bool, gap: usize) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    if brand {
        spans.push(Span::styled(" rs-tickets", Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD)));
    }
    for (index, screen) in Screen::TABS.into_iter().enumerate() {
        if brand || index > 0 {
            spans.push(Span::raw(" ".repeat(gap)));
        }
        let label = match screen {
            Screen::Sprint => labels.tab_sprint,
            Screen::Planning => labels.tab_planning,
            Screen::Wbs => labels.tab_wbs,
            Screen::Calendar => labels.tab_calendar,
            Screen::Settings => labels.tab_settings,
            Screen::List | Screen::Detail => labels.tab_issues,
        };
        let text = format!("{} {label}", index + 1);
        let style = if app.tab_screen() == screen {
            Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
        } else {
            Style::new().fg(Color::Cyan)
        };
        spans.push(Span::styled(text, style));
    }
    spans
}

fn spans_width(spans: &[Span<'_>]) -> usize {
    spans
        .iter()
        .map(|span| unicode_width::UnicodeWidthStr::width(span.content.as_ref()))
        .sum()
}

fn draw_calendar(frame: &mut Frame<'_>, app: &App, area: Rect) {
    match app.calendar_mode() {
        CalendarMode::Month => draw_calendar_month(frame, app, area),
        CalendarMode::Week => draw_calendar_week(frame, app, area),
    }
}

fn draw_calendar_month(frame: &mut Frame<'_>, app: &App, area: Rect) {
    if area.height == 0 {
        return;
    }
    let [weekday_area, grid_area] = Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(area);
    draw_calendar_weekdays(frame, app, weekday_area);
    let (from, to) = calendar::month_range(app.calendar_date());
    let weeks = usize::try_from(crate::time::days_between(to, from) / 7 + 1).expect("month has a finite number of weeks");
    if weeks == 0 || grid_area.height == 0 {
        return;
    }
    let base_height = usize::from(grid_area.height) / weeks;
    let extra = usize::from(grid_area.height) % weeks;
    let mut y = grid_area.y;
    let mut max_lanes = 0;
    for week in 0..weeks {
        let height = base_height + usize::from(week < extra);
        let height = u16::try_from(height).unwrap_or(u16::MAX);
        if height == 0 {
            continue;
        }
        let monday = crate::time::saturating_add_days(from, i64::try_from(week * 7).expect("calendar week offset"));
        let week_area = Rect::new(grid_area.x, y, grid_area.width, height);
        let lanes = usize::from(height.saturating_sub(1));
        max_lanes = max_lanes.max(lanes);
        let placed = calendar::place_week(app.calendar_issues(), monday);
        draw_calendar_dates(frame, app, week_area, monday, Some(&placed), lanes, false);
        for band in placed.iter().filter(|band| band.lane < lanes) {
            draw_calendar_band(frame, app, week_area, band, band.lane + 1, false);
        }
        y = y.saturating_add(height);
    }
    app.set_page_rows(max_lanes.max(1));
}

fn draw_calendar_weekdays(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let labels = i18n::tui_labels(app.lang);
    for (day, weekday) in labels.calendar_weekdays.iter().enumerate() {
        let rect = day_rect(area, day, 0);
        frame.render_widget(Paragraph::new(truncate_to_width(weekday, usize::from(rect.width))), rect);
    }
}

fn draw_calendar_week(frame: &mut Frame<'_>, app: &App, area: Rect) {
    if area.height == 0 {
        return;
    }
    let monday = calendar::week_start(app.calendar_date());
    draw_calendar_dates(frame, app, area, monday, None, 0, true);
    let indices = app.calendar_week_indices();
    let visible = usize::from(area.height.saturating_sub(1)).max(1);
    app.set_page_rows(visible);
    let selected = app.calendar_selected().min(indices.len().saturating_sub(1));
    let offset = selected
        .saturating_sub(visible.saturating_sub(1))
        .min(indices.len().saturating_sub(visible));
    for (line, issue_index) in indices.iter().skip(offset).take(visible).enumerate() {
        let issue = &app.calendar_issues()[*issue_index];
        let sunday = crate::time::saturating_add_days(monday, 6);
        let clipped_start = issue.start.max(monday);
        let clipped_due = issue.due.min(sunday);
        let band = PlacedBand {
            issue: *issue_index,
            lane: line,
            first_day: usize::try_from(crate::time::days_between(clipped_start, monday)).expect("day lies in week"),
            last_day: usize::try_from(crate::time::days_between(clipped_due, monday)).expect("day lies in week"),
            continues_before: issue.start < monday,
            continues_after: issue.due > sunday,
        };
        draw_calendar_band(frame, app, area, &band, line + 1, offset + line == selected);
    }
}

fn draw_calendar_dates(
    frame: &mut Frame<'_>,
    app: &App,
    area: Rect,
    monday: Date,
    placed: Option<&[PlacedBand]>,
    visible_lanes: usize,
    show_weekday: bool,
) {
    let labels = i18n::tui_labels(app.lang);
    for (day_index, weekday) in labels.calendar_weekdays.iter().enumerate() {
        let day = crate::time::saturating_add_days(monday, i64::try_from(day_index).expect("calendar day offset"));
        let overflow = placed.map_or(0, |bands| {
            bands
                .iter()
                .filter(|band| band.lane >= visible_lanes && band.first_day <= day_index && day_index <= band.last_day)
                .count()
        });
        let text = if show_weekday {
            format!("{weekday} {}", day.day())
        } else if overflow > 0 {
            format!("{} +{overflow}", day.day())
        } else {
            day.day().to_string()
        };
        let mut style = Style::new();
        if day.month() != app.calendar_date().month() {
            style = style.add_modifier(Modifier::DIM);
        }
        if day == app.today() {
            style = style.fg(Color::Yellow).add_modifier(Modifier::BOLD);
        }
        if day == app.calendar_date() {
            style = style.add_modifier(Modifier::REVERSED);
        }
        frame.render_widget(
            Paragraph::new(truncate_to_width(&text, usize::from(day_rect(area, day_index, 0).width))).style(style),
            day_rect(area, day_index, 0),
        );
    }
}

fn draw_calendar_band(frame: &mut Frame<'_>, app: &App, area: Rect, band: &PlacedBand, row: usize, selected: bool) {
    let start = day_rect(area, band.first_day, row);
    let end = day_rect(area, band.last_day, row);
    if start.width == 0 || end.width == 0 || start.y >= area.bottom() {
        return;
    }
    let rect = Rect::new(start.x, start.y, end.right().saturating_sub(start.x), 1);
    let issue = &app.calendar_issues()[band.issue];
    let mut style = calendar_issue_style(issue, app.today());
    if selected {
        style = style.add_modifier(Modifier::REVERSED | Modifier::BOLD);
    }
    let text = calendar_band_text(issue, band, usize::from(rect.width));
    frame.render_widget(Paragraph::new(text).style(style), rect);
}

fn day_rect(area: Rect, day: usize, row: usize) -> Rect {
    let width = usize::from(area.width);
    let left = width.saturating_mul(day) / 7;
    let right = width.saturating_mul(day + 1) / 7;
    Rect::new(
        area.x.saturating_add(u16::try_from(left).unwrap_or(u16::MAX)),
        area.y.saturating_add(u16::try_from(row).unwrap_or(u16::MAX)),
        u16::try_from(right.saturating_sub(left)).unwrap_or(u16::MAX),
        1,
    )
}

fn calendar_band_text(issue: &CalendarIssue, band: &PlacedBand, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    let left = if band.continues_before { "‹" } else { "" };
    let right = if band.continues_after { "›" } else { "" };
    if width == 1 {
        return if band.continues_before {
            left.to_owned()
        } else if band.continues_after {
            right.to_owned()
        } else {
            "─".to_owned()
        };
    }
    let marker_width = usize::from(band.continues_before) + usize::from(band.continues_after);
    let middle_width = width.saturating_sub(marker_width);
    let label = truncate_to_width(&format!("{} {}", issue.key, issue.summary), middle_width);
    let label_width = unicode_width::UnicodeWidthStr::width(label.as_str());
    format!("{left}{label}{}{right}", "─".repeat(middle_width.saturating_sub(label_width)))
}

fn calendar_issue_style(issue: &CalendarIssue, today: Date) -> Style {
    let mut style = if issue.category != "done" && issue.due < today {
        Style::new().fg(Color::Red)
    } else {
        category_style(&issue.category)
    };
    if issue.category == "done" {
        style = style.add_modifier(Modifier::DIM);
    }
    style
}

fn draw_settings(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let labels = i18n::tui_labels(app.lang);
    let choice = app.editor_setting();
    let source = match choice.source {
        EditorCommandSource::Config => labels.source_config,
        EditorCommandSource::Visual => labels.source_visual,
        EditorCommandSource::Editor => labels.source_editor,
        EditorCommandSource::Default => labels.source_default,
    };
    let obsidian = app.obsidian_setting();
    let vault_name = obsidian.vault_name.as_deref().unwrap_or("-");
    let vault_path = obsidian.vault_path.as_deref().unwrap_or("-");
    let frontmatter_keys = obsidian.frontmatter_keys.join(", ");
    let footer = match app.footer_mode() {
        crate::config::FooterMode::Full => labels.footer_full,
        crate::config::FooterMode::Compact => labels.footer_compact,
        crate::config::FooterMode::Hidden => labels.footer_hidden,
    };
    let create = app.create_setting();
    let settings_items = app.settings_items();
    let items = settings_items
        .iter()
        .cloned()
        .map(|item| match item {
            SettingsItem::Editor => (labels.editor.to_owned(), choice.command.clone(), source.to_owned()),
            SettingsItem::Footer => (labels.key_guide.to_owned(), footer.to_owned(), String::new()),
            SettingsItem::Obsidian(field) => match (app.lang, field) {
                (Lang::En, ObsidianSettingField::VaultName) => ("Vault name".into(), vault_name.to_owned(), String::new()),
                (Lang::En, ObsidianSettingField::VaultPath) => ("Vault path".into(), vault_path.to_owned(), String::new()),
                (Lang::En, ObsidianSettingField::FrontmatterKeys) => ("Frontmatter keys".into(), frontmatter_keys.clone(), String::new()),
                (Lang::Ja, ObsidianSettingField::VaultName) => ("Vault 名".into(), vault_name.to_owned(), String::new()),
                (Lang::Ja, ObsidianSettingField::VaultPath) => ("Vault パス".into(), vault_path.to_owned(), String::new()),
                (Lang::Ja, ObsidianSettingField::FrontmatterKeys) => ("frontmatter キー".into(), frontmatter_keys.clone(), String::new()),
            },
            SettingsItem::CreateDestination => (
                if app.lang == Lang::Ja {
                    "起票設定の保存先"
                } else {
                    "Save create settings to"
                }
                .into(),
                match (app.lang, app.create_settings_target()) {
                    (Lang::En, crate::config::CreateConfigTarget::Shared) => "Shared".into(),
                    (Lang::En, crate::config::CreateConfigTarget::Ledger) => "This ledger".into(),
                    (Lang::Ja, crate::config::CreateConfigTarget::Shared) => "共有".into(),
                    (Lang::Ja, crate::config::CreateConfigTarget::Ledger) => "この台帳".into(),
                },
                String::new(),
            ),
            SettingsItem::DefaultStart => (
                if app.lang == Lang::Ja { "既定の開始日" } else { "Default start" }.into(),
                create.effective_start().as_str(),
                create_source_label(app.lang, create.start_source()),
            ),
            SettingsItem::DefaultDue => (
                if app.lang == Lang::Ja { "既定の期限" } else { "Default due" }.into(),
                create.effective_due().as_str(),
                create_source_label(app.lang, create.due_source()),
            ),
            SettingsItem::DescriptionTemplate(issue_type) => (
                match app.lang {
                    Lang::En => format!("Description template ({issue_type})"),
                    Lang::Ja => format!("Description テンプレート（{issue_type}）"),
                },
                create
                    .template(&issue_type)
                    .map(|template| match app.lang {
                        Lang::En => format!("{} line(s)", template.lines().count().max(1)),
                        Lang::Ja => format!("{} 行", template.lines().count().max(1)),
                    })
                    .unwrap_or_else(|| if app.lang == Lang::Ja { "未設定".into() } else { "not set".into() }),
                create_source_label(app.lang, create.template_source(&issue_type)),
            ),
        })
        .collect::<Vec<_>>();
    let description_rows = if area.height >= 16 {
        3
    } else if area.height >= 10 {
        1
    } else {
        0
    };
    let visible = usize::from(area.height.saturating_sub(3 + description_rows));
    let offset = choice_offset(app.settings_selected(), items.len(), visible.max(1));
    let lines = items
        .iter()
        .enumerate()
        .skip(offset)
        .take(visible)
        .map(|(index, (name, value, source))| {
            let mark = if index == app.settings_selected() { ">" } else { " " };
            let line = Line::raw(format!("{mark} {name}   {value}   {source}"));
            if index == app.settings_selected() {
                line.style(Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD))
            } else {
                line
            }
        })
        .collect::<Vec<_>>();
    app.set_page_rows(visible);
    frame.render_widget(
        Block::new().borders(Borders::ALL).title(terminal_title(format!(" {} ", labels.settings))),
        area,
    );
    if visible > 0 {
        let rows_area = Rect::new(
            area.x.saturating_add(1),
            area.y.saturating_add(1),
            area.width.saturating_sub(2),
            u16::try_from(visible).unwrap_or(u16::MAX),
        );
        frame.render_widget(Paragraph::new(lines), rows_area);
    }
    if area.height > 2 {
        let path_area = Rect::new(area.x.saturating_add(1), area.bottom().saturating_sub(2), area.width.saturating_sub(2), 1);
        let path = format!("{}: {}", labels.config_path, app.config_path().display());
        frame.render_widget(
            Paragraph::new(truncate_to_width(&path, usize::from(path_area.width))).style(Style::new().fg(Color::DarkGray)),
            path_area,
        );
    }
    if description_rows > 0
        && let Some(item) = settings_items.get(app.settings_selected())
    {
        let description_area = Rect::new(
            area.x.saturating_add(1),
            area.bottom().saturating_sub(2 + description_rows),
            area.width.saturating_sub(2),
            description_rows,
        );
        frame.render_widget(
            Paragraph::new(settings_item_description(app, item))
                .style(Style::new().fg(Color::DarkGray))
                .wrap(Wrap { trim: true }),
            description_area,
        );
    }
}

fn create_source_label(lang: Lang, source: crate::config::CreateValueSource) -> String {
    match (lang, source) {
        (Lang::En, crate::config::CreateValueSource::Ledger) => "(this ledger)".into(),
        (Lang::En, crate::config::CreateValueSource::Shared) => "(shared)".into(),
        (Lang::En, crate::config::CreateValueSource::Default) => "(default)".into(),
        (Lang::Ja, crate::config::CreateValueSource::Ledger) => "（この台帳）".into(),
        (Lang::Ja, crate::config::CreateValueSource::Shared) => "（共有）".into(),
        (Lang::Ja, crate::config::CreateValueSource::Default) => "（既定）".into(),
    }
}

fn settings_item_description(app: &App, item: &SettingsItem) -> String {
    match (app.lang, item) {
        (Lang::En, SettingsItem::Editor) => {
            "Editor command used for descriptions, comments, and templates; config overrides $VISUAL and $EDITOR.".into()
        }
        (Lang::Ja, SettingsItem::Editor) => {
            "Description，コメント，テンプレートに使うエディタです．設定は $VISUAL，$EDITOR より優先されます．".into()
        }
        (Lang::En, SettingsItem::Footer) => "Choose whether the key guide is full, one line, or hidden.".into(),
        (Lang::Ja, SettingsItem::Footer) => "キー案内をすべて表示するか，1 行にするか，隠すかを選びます．".into(),
        (Lang::En, SettingsItem::Obsidian(ObsidianSettingField::VaultName)) => "Name of the Obsidian vault used to find linked notes.".into(),
        (Lang::Ja, SettingsItem::Obsidian(ObsidianSettingField::VaultName)) => "関連ノートを探す Obsidian Vault の名前です．".into(),
        (Lang::En, SettingsItem::Obsidian(ObsidianSettingField::VaultPath)) => {
            "Optional path of the Obsidian vault used to find linked notes.".into()
        }
        (Lang::Ja, SettingsItem::Obsidian(ObsidianSettingField::VaultPath)) => "関連ノートを探す Obsidian Vault の任意のパスです．".into(),
        (Lang::En, SettingsItem::Obsidian(ObsidianSettingField::FrontmatterKeys)) => {
            "Comma-separated frontmatter keys that link notes to issue keys.".into()
        }
        (Lang::Ja, SettingsItem::Obsidian(ObsidianSettingField::FrontmatterKeys)) => {
            "ノートと課題キーを結び付ける frontmatter キーをカンマ区切りで指定します．".into()
        }
        (Lang::En, SettingsItem::CreateDestination) => format!(
            "Each value resolves This ledger → Shared → Default. Enter switches the save destination. Current destination: {}",
            app.create_settings_path().display()
        ),
        (Lang::Ja, SettingsItem::CreateDestination) => format!(
            "値ごとに この台帳 → 共有 → 既定 の順で決めます．Enter で保存先を切り替えます．現在の保存先: {}",
            app.create_settings_path().display()
        ),
        (Lang::En, SettingsItem::DefaultStart) => {
            "Accepts today, +Nd, or none; built-in is today. Empty removes this layer and reveals the lower layer.".into()
        }
        (Lang::Ja, SettingsItem::DefaultStart) => {
            "today，+Nd，none を受け付け，組み込み既定は today です．空で保存するとこの層を消し，下位層へ戻ります．".into()
        }
        (Lang::En, SettingsItem::DefaultDue) => {
            "Accepts +Nd or none; counted from Start (today if empty); built-in is +7d. Empty reveals the lower layer.".into()
        }
        (Lang::Ja, SettingsItem::DefaultDue) => {
            "+Nd，none を受け付け，Start (空なら今日) から数えます．組み込み既定は +7d です．空で保存すると下位層へ戻ります．".into()
        }
        (Lang::En, SettingsItem::DescriptionTemplate(issue_type)) => format!(
            "Inserted into Description when creating {issue_type}; Enter/e edits externally. Empty reveals the lower layer. To mask only here: config set --ledger create.templates.{issue_type} \"\""
        ),
        (Lang::Ja, SettingsItem::DescriptionTemplate(issue_type)) => format!(
            "{issue_type} の起票時に Description へ入ります．Enter/e で外部編集し，空なら下位層へ戻ります．この台帳だけ打ち消すには config set --ledger create.templates.{issue_type} \"\" を使います．"
        ),
    }
}

fn draw_sprint(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let labels = i18n::tui_labels(app.lang);
    let ledger_card = app.ledger_sprint_view().map(|view| ledger_sprint_card(app.lang, view, false, area.width));
    let height = ledger_card.as_ref().map_or(6, |lines| lines.len() as u16 + 2);
    let [card, body] = Layout::vertical([Constraint::Length(height), Constraint::Fill(1)]).areas(area);
    let (table, chart) = if app.is_all_stores() {
        (body, Rect::default())
    } else if body.width >= 100 {
        let [table, chart] = Layout::horizontal([Constraint::Percentage(66), Constraint::Fill(1)]).areas(body);
        (table, chart)
    } else {
        let [table, chart] = Layout::vertical([Constraint::Fill(1), Constraint::Length(8)]).areas(body);
        (table, chart)
    };
    let card_width = usize::from(card.width.saturating_sub(2));
    let card_lines = ledger_card.unwrap_or_else(|| {
        app.selected_sprint()
            .map_or_else(
                || vec![Line::styled(labels.no_navigable_sprints, Style::new().fg(Color::DarkGray))],
                |sprint| {
                    let (done, total) = app.selected_sprint_progress();
                    let search_marker = if app.sprint_selected_from_search() {
                        format!(" · {}", labels.viewed_from_search)
                    } else {
                        String::new()
                    };
                    vec![
                        Line::styled(
                            format!(
                                "{} · {} · {}{}",
                                sprint_title(&sprint.name, sprint.provisional_id.as_deref()),
                                i18n::sprint_state(app.lang, &sprint.state),
                                sprint.project,
                                search_marker
                            ),
                            Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD),
                        ),
                        Line::raw(format!(
                            "{}: {} — {}    {}: {}",
                            labels.period,
                            sprint.start.as_deref().unwrap_or("-"),
                            sprint.end.as_deref().unwrap_or("-"),
                            labels.remaining,
                            sprint.days_left.map_or_else(|| "-".to_owned(), |days| days.to_string())
                        )),
                        Line::raw(format!("{}: {}", labels.goal, sprint.goal)),
                        Line::raw(format!("{}: {done}/{total}", labels.done_total)),
                    ]
                },
            )
            .into_iter()
            .map(|line| Line::from(truncate_to_width(&line.to_string(), card_width)))
            .collect::<Vec<_>>()
    });
    frame.render_widget(Paragraph::new(card_lines).block(Block::new().borders(Borders::ALL)), card);

    let table_block = Block::new().borders(Borders::ALL);
    let table_inner = table_block.inner(table);
    frame.render_widget(table_block, table);
    let header_height = table_inner.height.min(1);
    let header_area = Rect::new(table_inner.x, table_inner.y, table_inner.width, header_height);
    let rows_area = Rect::new(
        table_inner.x,
        table_inner.y.saturating_add(header_height),
        table_inner.width,
        table_inner.height.saturating_sub(header_height),
    );
    let key_width = if app.is_all_stores() {
        app.sprint_rows().iter().map(|issue| issue.key.width()).max().unwrap_or(12).max(12)
    } else {
        12
    };
    frame.render_widget(
        Paragraph::new(Line::styled(
            format!(
                "   {} {} {} {}",
                pad_to_width(i18n::query_labels(app.lang).key, key_width),
                pad_to_width(i18n::issue_labels(app.lang).status, 14),
                pad_to_width(i18n::issue_labels(app.lang).due, 10),
                labels.summary
            ),
            Style::new().fg(Color::DarkGray),
        )),
        header_area,
    );
    let mut table_lines = Vec::new();
    let mut selected_line = 0;
    let mut previous_parent = None::<Option<&str>>;
    for (index, issue) in app.sprint_rows().iter().enumerate() {
        if !issue.pinned && previous_parent != Some(issue.parent.as_deref()) {
            previous_parent = Some(issue.parent.as_deref());
            let epic = issue
                .parent
                .as_deref()
                .and_then(|key| {
                    app.issue_summary(key)
                        .map(|summary| format!("{key} · {summary}"))
                        .or_else(|| app.is_all_stores().then(|| key.to_owned()))
                })
                .unwrap_or_else(|| i18n::query_labels(app.lang).no_epic.to_owned());
            table_lines.push(Line::styled(
                truncate_to_width(&format!("── {epic} "), usize::from(rows_area.width)),
                Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD),
            ));
        }
        let mark = if index == app.sprint_selected() { ">" } else { " " };
        let pinned = if issue.pinned { "▶" } else { " " };
        let text = truncate_to_width(
            &format!(
                "{mark}{pinned} {} {} {} {}",
                pad_to_width(&issue.key, key_width),
                pad_to_width(&issue.status, 14),
                pad_to_width(issue.due.as_deref().unwrap_or("-"), 10),
                issue.summary
            ),
            usize::from(rows_area.width),
        );
        let style = if index == app.sprint_selected() {
            Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD)
        } else {
            status_style(&issue.category, issue.pinned)
        };
        if index == app.sprint_selected() {
            selected_line = table_lines.len();
        }
        table_lines.push(Line::styled(text, style));
    }
    if table_lines.is_empty() {
        let empty = if app.selected_sprint().is_some() {
            labels.no_items
        } else {
            labels.no_navigable_sprints
        };
        table_lines.push(Line::styled(empty, Style::new().fg(Color::DarkGray)));
    }
    let visible_height = usize::from(rows_area.height);
    app.set_page_rows(visible_height);
    let offset = selected_line.saturating_sub(visible_height.saturating_sub(1));
    frame.render_widget(
        Paragraph::new(table_lines.into_iter().skip(offset).take(visible_height).collect::<Vec<_>>()),
        rows_area,
    );

    let points = app.burndown_points();
    let inner = Rect::new(
        chart.x.saturating_add(1),
        chart.y.saturating_add(1),
        chart.width.saturating_sub(2),
        chart.height.saturating_sub(2),
    );
    frame.render_widget(
        Block::new().borders(Borders::ALL).title(terminal_title(format!(" {} ", labels.burndown))),
        chart,
    );
    let versions = app
        .sprint_rows()
        .iter()
        .map(|issue| (issue.key.clone(), issue.version))
        .collect::<Vec<_>>();
    let (ideal_label, actual_label) = match app.lang {
        Lang::En => ("Ideal", "Actual"),
        Lang::Ja => ("理想", "実績"),
    };
    let max = crate::viz::burndown::maximum(&points).ceil() as usize;
    let axis_width = u16::try_from(max.to_string().len()).unwrap_or(u16::MAX).saturating_add(1).max(3);
    let plot = Rect::new(
        inner.x.saturating_add(axis_width),
        inner.y.saturating_add(1),
        inner.width.saturating_sub(axis_width),
        inner.height.saturating_sub(2),
    );
    let mut cache = app.chart_images.borrow_mut();
    if plot.width > 1
        && plot.height > 1
        && let Some(protocol) = cache.burndown_protocol(
            &app.graphics_detection,
            &points,
            &versions,
            crate::clock::today().unwrap_or_else(|_| points.first().map_or(Date::MIN, |point| point.date)),
            plot.width,
            plot.height,
        )
    {
        frame.render_widget(
            Paragraph::new(format!("· {ideal_label}  • {actual_label}")),
            Rect::new(inner.x, inner.y, inner.width, 1),
        );
        draw_burndown_terminal_axes(frame, &points, inner, plot, max);
        let mut regions = ImageRegions::new();
        regions.push(place_image(frame.buffer_mut(), protocol, plot));
        debug_assert!(regions.intersects(plot));
    } else {
        let chart_text = crate::viz::burndown::render_burndown_text_with_labels(
            &points,
            usize::from(inner.width),
            usize::from(inner.height),
            ideal_label,
            actual_label,
        );
        frame.render_widget(Paragraph::new(chart_text), inner);
    }
}

fn ledger_sprint_card(lang: Lang, view: &super::app::ledger_sprints::View, planning: bool, width: u16) -> Vec<Line<'static>> {
    use i18n::{LedgerSprintText as Text, ledger_sprint_text as text};

    let Some(group) = view.selected() else {
        return vec![Line::raw(text(lang, Text::NoSprint))];
    };
    let labels = i18n::tui_labels(lang);
    let width = usize::from(width.saturating_sub(2));
    let fmt = crate::text::format_points;
    let mut lines = Vec::new();
    let states = group.members.keys().map(|name| {
        let state = group.sides.iter().find(|side| &side.store == name).map_or_else(
            || text(lang, Text::Unavailable),
            |side| i18n::sprint_state(lang, &side.sprint.state).to_owned(),
        );
        let name = truncate_to_width(name, width.saturating_sub(state.width() + 1));
        format!("{name} {state}")
    });
    push_card_fields(&mut lines, states, width);
    let first = &group.sides[0].sprint;
    let matches = group.sides.iter().all(|side| {
        let sprint = &side.sprint;
        (&sprint.name, &sprint.start, &sprint.end) == (&first.name, &first.start, &first.end)
    });
    let period =
        |sprint: &crate::store::sprints::SprintData| format!("{} – {}", sprint.start.as_deref().unwrap_or("—"), sprint.end.as_deref().unwrap_or("—"));
    if matches {
        push_card_fields(&mut lines, [group.title(), period(first)], width);
    } else {
        for side in &group.sides {
            push_card_fields(
                &mut lines,
                [format!("{} {}", side.store, period(&side.sprint)), side.sprint.name.clone()],
                width,
            );
        }
    }
    if planning {
        let planned = view.totals.values().map(|total| total.points).sum::<f64>();
        let plan = match lang {
            Lang::En => format!("Planned {} pt", fmt(planned)),
            Lang::Ja => format!("計画ポイント {}", fmt(planned)),
        };
        let sides = view
            .totals
            .iter()
            .map(|(name, total)| format!("{name} {} pt / {} {}", fmt(total.points), labels.planning_unestimated, total.unestimated));
        push_card_fields(&mut lines, std::iter::once(plan).chain(sides), width);
        let missing = view
            .totals
            .iter()
            .filter(|(_, total)| total.velocity.is_none())
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>();
        if missing.is_empty() {
            let velocity = view.totals.values().filter_map(|total| total.velocity).sum::<f64>();
            let mut load = format!("velocity {}", crate::text::format_points_one_decimal(velocity));
            if velocity > 0.0 {
                let percent = if planned == 0.0 { 0.0 } else { planned / velocity * 100.0 };
                load.push_str(&format!(" · {} {percent:.0}%", labels.planning_load));
            }
            push_card_fields(&mut lines, [load], width);
        } else {
            push_card_fields(
                &mut lines,
                [format!("{} {}", text(lang, Text::MissingVelocity), missing.join(", "))],
                width,
            );
        }
    } else {
        let done = view.totals.values().map(|total| total.complete).sum::<usize>();
        let count = view.totals.values().map(|total| total.count).sum::<usize>();
        let sides = view
            .totals
            .iter()
            .map(|(name, total)| format!("{name} {}/{}", total.complete, total.count));
        push_card_fields(
            &mut lines,
            std::iter::once(format!("{} {done}/{count}", labels.done_total)).chain(sides),
            width,
        );
        if view.from_search && width >= 100 {
            push_card_fields(&mut lines, [labels.viewed_from_search.to_owned()], width);
        }
    }
    lines
}

fn push_card_fields(lines: &mut Vec<Line<'static>>, fields: impl IntoIterator<Item = String>, width: usize) {
    let mut line = String::new();
    for field in fields {
        let field = truncate_to_width(&terminal_title(&field), width);
        if !line.is_empty() && line.width() + 3 + field.width() > width {
            lines.push(Line::raw(std::mem::take(&mut line)));
        }
        if !line.is_empty() {
            line.push_str(" · ");
        }
        line.push_str(&field);
    }
    if !line.is_empty() {
        lines.push(Line::raw(line));
    }
}

fn draw_planning(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let lang = app.lang;
    let labels = i18n::tui_labels(lang);
    let selected = app.selected_sprint();
    let planned = app.planning_sprint().iter().filter_map(|issue| issue.story_points).sum::<f64>();
    let done = app
        .planning_sprint()
        .iter()
        .filter(|issue| issue.category == "done")
        .filter_map(|issue| issue.story_points)
        .sum::<f64>();
    let unestimated = app.planning_sprint().iter().filter(|issue| issue.story_points.is_none()).count();
    let velocity = app.planning_velocity();
    let average = velocity.as_ref().and_then(|view| view.average_last_3);
    let load = average.filter(|value| *value > 0.0).map(|value| {
        let percent = planned / value * 100.0;
        if percent == 0.0 { 0.0 } else { percent }
    });
    let bar_width = 20;
    let filled = load
        .map_or(0, |value| ((value / 100.0) * bar_width as f64).round() as usize)
        .min(bar_width);
    let bar = format!("{}{}", "█".repeat(filled), "░".repeat(bar_width - filled));
    let load_style = match load {
        Some(value) if value > 120.0 => Style::new().fg(Color::Red),
        Some(value) if value > 100.0 => Style::new().fg(Color::Yellow),
        Some(_) => Style::new().fg(Color::Green),
        None => Style::new().fg(Color::DarkGray),
    };
    let summary = selected.map_or_else(
        || match lang {
            Lang::En => "No sprints. Press N to create one".to_owned(),
            Lang::Ja => "スプリントがありません．N で作成".to_owned(),
        },
        |sprint| {
            let period = format!("{} – {}", sprint.start.as_deref().unwrap_or("—"), sprint.end.as_deref().unwrap_or("—"));
            format!(
                "{} · {period} · {}",
                sprint_title(&sprint.name, sprint.provisional_id.as_deref()),
                i18n::sprint_state(lang, &sprint.state)
            )
        },
    );
    let estimate_style = if unestimated > 0 { Style::new().fg(Color::Yellow) } else { Style::new() };
    let planned = crate::text::format_points(planned);
    let done = crate::text::format_points(done);
    let ledger_view = app.ledger_sprint_view();
    let ledger_card = ledger_view.map(|view| ledger_sprint_card(lang, view, true, area.width));
    let height = ledger_card.as_ref().map_or(5, |lines| lines.len() as u16 + 2);
    let [summary_area, rest] = Layout::vertical([Constraint::Length(height), Constraint::Fill(1)]).areas(area);
    frame.render_widget(
        Paragraph::new(ledger_card.unwrap_or_else(|| {
            vec![
                Line::styled(summary, Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
                Line::raw(match lang {
                    Lang::En => format!(
                        "Planned {planned} · completed {done} · velocity {}",
                        average.map_or_else(|| "—".into(), crate::text::format_points_one_decimal)
                    ),
                    Lang::Ja => format!(
                        "計画ポイント {planned} · うち完了 {done} · velocity {}",
                        average.map_or_else(|| "—".into(), crate::text::format_points_one_decimal)
                    ),
                }),
                Line::from(vec![
                    Span::styled(
                        load.map_or_else(
                            || format!("{} — ", labels.planning_load),
                            |value| format!("{} {value:.0}% ", labels.planning_load),
                        ),
                        load_style,
                    ),
                    Span::styled(bar, load_style),
                    Span::raw("  "),
                    Span::styled(format!("{} {unestimated}", labels.planning_unestimated), estimate_style),
                ]),
            ]
        }))
        .block(Block::new().borders(Borders::ALL)),
        summary_area,
    );
    let show_history = app.planning_show_velocity() && (velocity.is_some() || ledger_view.is_some()) && rest.height >= 15;
    let (tables, history) = if show_history {
        let [tables, history] = Layout::vertical([Constraint::Fill(1), Constraint::Length(7)]).areas(rest);
        (tables, Some(history))
    } else {
        (rest, None)
    };
    let left_percentage = if app.planning_focus() == PlanningFocus::Backlog { 75 } else { 25 };
    let [left, right] = Layout::horizontal([Constraint::Percentage(left_percentage), Constraint::Percentage(100 - left_percentage)]).areas(tables);
    let year = crate::clock::today().ok().map(|today| today.year());
    draw_planning_table(frame, app, left, PlanningFocus::Backlog, year);
    draw_planning_table(frame, app, right, PlanningFocus::Sprint, year);
    if let (Some(history), Some(view)) = (history, ledger_view) {
        let lines = view
            .averages
            .iter()
            .map(|(name, average)| {
                Line::raw(format!(
                    "{name}  {}",
                    average.map_or_else(|| "—".into(), crate::text::format_points_one_decimal)
                ))
            })
            .collect::<Vec<_>>();
        frame.render_widget(
            Paragraph::new(lines).block(Block::new().borders(Borders::ALL).title(" velocity ")),
            history,
        );
    } else if let (Some(history), Some(velocity)) = (history, velocity) {
        let max = velocity.sprints.iter().map(|sprint| sprint.completed_points).fold(0.0_f64, f64::max);
        let lines = velocity
            .sprints
            .iter()
            .take(6)
            .map(|sprint| {
                let width = if max > 0.0 {
                    (sprint.completed_points / max * 20.0).round() as usize
                } else {
                    0
                };
                Line::raw(format!(
                    "{:<18} {:>6} {}",
                    truncate_to_width(&sprint.name, 18),
                    crate::text::format_points(sprint.completed_points),
                    "█".repeat(width)
                ))
            })
            .collect::<Vec<_>>();
        frame.render_widget(
            Paragraph::new(lines).block(Block::new().borders(Borders::ALL).title(terminal_title(" velocity "))),
            history,
        );
    }
}

fn draw_planning_search(frame: &mut Frame<'_>, app: &App, labels: &i18n::TuiLabels, area: Rect) {
    if area.is_empty() {
        return;
    }
    let backlog = app.planning_backlog();
    let matches = backlog.matching().len();
    let total = backlog.all().len();
    let ignored = backlog.ignored_conditions();
    let mut prefix = format!("{matches} / {total}");
    if ignored != 0 {
        prefix.push_str(&format!(" · {} {ignored}", labels.planning_ignored));
    }
    prefix.push_str("  / ");
    let width = usize::from(area.width);
    let query = terminal_title(backlog.filter());
    let available = width.saturating_sub(prefix.width() + 1);
    let displayed = if query.width() <= available {
        query
    } else if available == 0 {
        String::new()
    } else {
        let mut used = 0;
        let start = query
            .char_indices()
            .rev()
            .take_while(|&(_, character)| {
                used += character.width().unwrap_or(0);
                used < available
            })
            .last()
            .map_or(query.len(), |(index, _)| index);
        format!("…{}", &query[start..])
    };
    let line = Line::from(vec![
        Span::styled(truncate_to_width(&prefix, width), Style::new().fg(Color::Cyan)),
        Span::raw(displayed),
    ]);
    let cursor = u16::try_from(line.width()).unwrap_or(u16::MAX).min(area.width - 1);
    frame.render_widget(Paragraph::new(line), area);
    frame.set_cursor_position((area.x + cursor, area.y));
}

struct PlanningColumns {
    key: usize,
    kind: Option<usize>,
    priority: Option<usize>,
    detailed: bool,
}

impl PlanningColumns {
    fn new<'a>(issues: impl Iterator<Item = &'a crate::store::query::ListIssue>, width: usize, grouped: bool, detailed: bool) -> Self {
        let mut issues = issues.peekable();
        let first = issues.peek().copied();
        let mut key = 10;
        let mut show_type = false;
        let mut show_priority = false;
        let mut priority = PRIORITY_WIDTH;
        let mut qualified = false;
        for issue in issues {
            qualified |= issue.key.contains(':');
            key = key.max(issue.key.width() + 2 * usize::from(grouped));
            if detailed && let Some(first) = first {
                show_type |= issue.issue_type != first.issue_type;
                show_priority |= issue.priority != first.priority;
                if let Some(value) = &issue.priority {
                    priority = priority.max(value.width().min(PRIORITY_MAX_WIDTH));
                }
            }
        }
        Self {
            key: key.min(if qualified && !detailed {
                width.saturating_sub(3)
            } else {
                (width / 3).max(3)
            }),
            kind: show_type.then_some(TYPE_WIDTH),
            priority: show_priority.then_some(priority),
            detailed,
        }
    }

    fn header(&self, labels: &i18n::TuiLabels) -> String {
        let mut columns = format!("  {} ", pad_to_width(labels.planning_key_column, self.key));
        if let Some(width) = self.kind {
            columns.push_str(&format!("{} ", pad_to_width(labels.planning_type_column, width)));
        }
        if let Some(width) = self.priority {
            columns.push_str(&format!("{} ", pad_to_width(labels.planning_priority_column, width)));
        }
        if self.detailed {
            columns.push_str(&format!(
                "{} {} ",
                pad_left_to_width(labels.planning_points_column, 8),
                pad_to_width(labels.planning_due_column, 10),
            ));
        }
        columns.push_str(labels.planning_summary_column);
        columns
    }

    fn issue(
        &self,
        issue: &crate::store::query::ListIssue,
        year: Option<i16>,
        selected: bool,
        marked: bool,
        grouped: bool,
        width: usize,
    ) -> Line<'static> {
        let cursor = if selected { '>' } else { ' ' };
        let mark = if marked { '*' } else { ' ' };
        let key = if grouped { format!("  {}", issue.key) } else { issue.key.clone() };
        let mut prefix = format!("{cursor}{mark}{} ", pad_to_width(&key, self.key));
        if let Some(width) = self.kind {
            prefix.push_str(&format!("{} ", pad_to_width(&terminal_title(&issue.issue_type), width)));
        }
        if let Some(width) = self.priority {
            let priority = terminal_title(issue.priority.as_deref().unwrap_or("-"));
            prefix.push_str(&format!("{} ", pad_to_width(&priority, width)));
        }
        let mut spans = Vec::new();
        if self.detailed {
            let points = issue.story_points.map_or_else(|| "-".into(), crate::text::format_points);
            prefix.push_str(&format!("{} ", pad_left_to_width(&points, 8)));
            let due = issue.due.as_deref().unwrap_or("-");
            let due = match crate::time::parse_date(due) {
                Some(date) if Some(date.year()) == year => due.get(5..).unwrap_or(due),
                _ => due,
            };
            let due_style = if issue.due_state == "overdue" {
                Style::new().fg(Color::Red)
            } else {
                Style::new()
            };
            spans.push(Span::styled(format!("{} ", pad_to_width(&terminal_title(due), 10)), due_style));
        }
        let prefix_width = prefix.width() + spans.iter().map(Span::width).sum::<usize>();
        spans.insert(0, Span::raw(prefix));
        spans.push(Span::raw(truncate_to_width(
            &terminal_title(&issue.summary),
            width.saturating_sub(prefix_width),
        )));
        Line::from(spans).style(planning_row_style(selected, issue.category == "done"))
    }
}

fn planning_row_style(selected: bool, done: bool) -> Style {
    let mut style = Style::new();
    if done {
        style = style.fg(Color::DarkGray);
    }
    if selected {
        style = style.add_modifier(Modifier::REVERSED | Modifier::BOLD);
    }
    style
}

fn planning_group_line(row: BacklogRow<'_>, selected: bool, labels: &i18n::TuiLabels, width: usize) -> Line<'static> {
    let BacklogRow::Group {
        parent,
        ledger,
        summary,
        count,
        overdue,
        open,
        hidden_marks,
    } = row
    else {
        unreachable!()
    };
    let cursor = if selected { '>' } else { ' ' };
    let arrow = if open { '▾' } else { '▸' };
    let no_parent = ledger.map_or_else(
        || labels.planning_no_parent.to_owned(),
        |name| format!("{name}: {}", labels.planning_no_parent),
    );
    let key = terminal_title(parent.unwrap_or(&no_parent));
    let mut prefix = format!("{cursor} {arrow} {key}");
    let count = format!("  {count}");
    let overdue = if overdue > 0 {
        format!("  {} {overdue}", labels.planning_overdue)
    } else {
        String::new()
    };
    let marks = if hidden_marks > 0 { format!("  *{hidden_marks}") } else { String::new() };
    let prefix_width = width.saturating_sub(count.width() + overdue.width() + marks.width());
    let summary_width = prefix_width.saturating_sub(prefix.width() + 1);
    if let Some(summary) = summary.filter(|_| summary_width > 0) {
        prefix.push(' ');
        prefix.push_str(&truncate_to_width(&terminal_title(summary), summary_width));
    }
    Line::from(vec![
        Span::raw(truncate_to_width(&prefix, prefix_width)),
        Span::raw(count),
        Span::styled(overdue, Style::new().fg(Color::Red)),
        Span::raw(marks),
    ])
    .style(planning_row_style(selected, false))
}

fn draw_planning_table(frame: &mut Frame<'_>, app: &App, area: Rect, focus: PlanningFocus, year: Option<i16>) {
    let labels = i18n::tui_labels(app.lang);
    let backlog = app.planning_backlog();
    let active = app.planning_focus() == focus;
    let grouped = focus == PlanningFocus::Backlog && backlog.grouped();
    let border = if active { Color::Cyan } else { Color::DarkGray };
    let height = usize::from(area.height.saturating_sub(2));
    let width = usize::from(area.width.saturating_sub(2));
    let (selected, marks, title, count, columns) = match focus {
        PlanningFocus::Backlog => {
            let total = backlog.all().len();
            let count = if backlog.filtered() {
                format!("{}/{total}", backlog.matching().len())
            } else {
                total.to_string()
            };
            (
                backlog.cursor(),
                app.planning_backlog_marks(),
                labels.planning_backlog_title,
                count,
                PlanningColumns::new(backlog.all(), width, grouped, active),
            )
        }
        PlanningFocus::Sprint => (
            app.planning_sprint_selected(),
            app.planning_sprint_marks(),
            labels.planning_sprint_title,
            app.planning_sprint().len().to_string(),
            PlanningColumns::new(app.planning_sprint().iter(), width, false, active),
        ),
    };
    let title_room = width.saturating_sub(count.width() + 1);
    let mut title = if title.width() < title_room {
        format!(" {title} {count}")
    } else if title_room > 0 {
        format!("{} {count}", truncate_to_width(title, title_room))
    } else {
        count
    };
    let marked_in_columns = if marks.is_empty() {
        None
    } else {
        let marked = format!(" · {} {}", labels.planning_marked, marks.len());
        let compact = format!(" *{}", marks.len());
        if title.width() + marked.width() <= width {
            title.push_str(&marked);
            None
        } else if title.width() + compact.width() <= width {
            title.push_str(&compact);
            None
        } else {
            Some(compact.trim().to_owned())
        }
    };
    if focus == PlanningFocus::Backlog && title.width() + 3 < width {
        let grouping = if grouped {
            labels.planning_group_parent
        } else {
            labels.planning_group_flat
        };
        let sort = match backlog.sort() {
            PlanningSort::Due => labels.planning_sort_due,
            PlanningSort::Priority => labels.planning_sort_priority,
            PlanningSort::Points => labels.planning_sort_points,
            PlanningSort::Key => labels.planning_sort_key,
        };
        if backlog.filtered() {
            title.push_str(&format!(" · /{}", backlog.filter()));
        }
        title.push_str(&format!(" · {grouping} · {sort}"));
    }
    if title.width() < width {
        title.push(' ');
    }
    let block = Block::new()
        .borders(Borders::ALL)
        .border_style(Style::new().fg(border))
        .title(truncate_to_width(&terminal_title(title), width));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let rows = height.saturating_sub(1);
    if active {
        app.set_page_rows(rows);
    }
    let mut header = columns.header(&labels);
    if let Some(marked) = marked_in_columns {
        if marked.width() + 1 < width {
            header = format!("{} {marked}", pad_to_width(&header, width - marked.width() - 1));
        } else {
            header = marked;
        }
    }
    let header = Line::styled(truncate_to_width(&header, width), Style::new().fg(Color::DarkGray));
    let [header_area, body] = Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(inner);
    frame.render_widget(Paragraph::new(header), header_area);
    let row_count = match focus {
        PlanningFocus::Backlog => backlog.row_count(),
        PlanningFocus::Sprint => app.planning_sprint().len(),
    };
    if row_count == 0 {
        let message = match focus {
            PlanningFocus::Sprint => labels.planning_no_issues,
            PlanningFocus::Backlog => labels.planning_no_backlog_issues,
        };
        frame.render_widget(
            Paragraph::new(Line::styled(message, Style::new().fg(Color::DarkGray))).wrap(Wrap { trim: true }),
            body,
        );
        return;
    }
    let offset = selected.saturating_sub(rows.saturating_sub(1));
    let lines = (offset..row_count)
        .take(rows)
        .filter_map(|index| {
            let row = match focus {
                PlanningFocus::Backlog => backlog.row(index, marks)?,
                PlanningFocus::Sprint => BacklogRow::Issue(&app.planning_sprint()[index]),
            };
            let selected = active && index == selected;
            Some(match row {
                BacklogRow::Issue(issue) => columns.issue(issue, year, selected, marks.contains(&issue.key), grouped, width),
                group @ BacklogRow::Group { .. } => planning_group_line(group, selected, &labels, width),
            })
        })
        .collect::<Vec<_>>();
    frame.render_widget(Paragraph::new(lines), body);
}

fn draw_burndown_terminal_axes(frame: &mut Frame<'_>, points: &[crate::viz::burndown::BurndownPoint], inner: Rect, plot: Rect, max: usize) {
    for tick in 0..=max {
        let y = plot.y
            + u16::try_from(crate::viz::burndown::point_y(tick as f64, max.max(1) as f64, f32::from(plot.height.saturating_sub(1))).round() as usize)
                .unwrap_or(u16::MAX)
                .min(plot.height.saturating_sub(1));
        frame.render_widget(
            Paragraph::new(tick.to_string()).alignment(Alignment::Right),
            Rect::new(inner.x, y, plot.x.saturating_sub(inner.x), 1),
        );
    }
    let dates = burndown_date_axis(
        points,
        usize::from(inner.width),
        usize::from(plot.x.saturating_sub(inner.x)),
        usize::from(plot.width),
    );
    frame.render_widget(
        Paragraph::new(dates),
        Rect::new(inner.x, inner.y + inner.height.saturating_sub(1), inner.width, 1),
    );
}

fn burndown_date_axis(points: &[crate::viz::burndown::BurndownPoint], width: usize, plot_offset: usize, plot_width: usize) -> String {
    let mut dates = vec![' '; width];
    let mut previous_end = None;
    for (index, point) in points.iter().enumerate() {
        let label = point.date.strftime("%m/%d").to_string();
        if label.len() > dates.len() {
            continue;
        }
        let offset = crate::viz::burndown::point_x(index, points.len(), plot_width.saturating_sub(1) as f32).round() as usize;
        let column = plot_offset + offset;
        let start = column.saturating_sub(label.len() / 2).min(dates.len().saturating_sub(label.len()));
        if previous_end.is_some_and(|end| start <= end) {
            continue;
        }
        for (position, character) in label.chars().enumerate() {
            dates[start + position] = character;
        }
        previous_end = Some(start + label.len() - 1);
    }
    dates.into_iter().collect()
}

fn draw_wbs(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let labels = i18n::tui_labels(app.lang);
    let left_width = area.width.min(60).min(area.width.saturating_sub(20));
    let [left, right] = Layout::horizontal([Constraint::Length(left_width), Constraint::Fill(1)]).areas(area);
    let [right_header, right_rows, right_footer] = Layout::vertical([Constraint::Length(3), Constraint::Fill(1), Constraint::Length(1)]).areas(right);
    let [left_header, left_rows, _left_footer] = Layout::vertical([Constraint::Length(3), Constraint::Fill(1), Constraint::Length(1)]).areas(left);
    frame.render_widget(
        Paragraph::new(vec![
            Line::styled(app.wbs_title(), Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
            Line::raw(format!(
                "   {} {} {} {}",
                pad_to_width(i18n::wbs_number(app.lang), 6),
                pad_to_width(i18n::query_labels(app.lang).key, 11),
                pad_to_width(labels.col_status, 10),
                labels.summary
            )),
            Line::raw(""),
        ]),
        left_header,
    );

    let visible_rows = usize::from(left_rows.height.min(right_rows.height));
    app.set_page_rows(visible_rows);
    let offset = wbs_scroll_offset(app.wbs_selected(), visible_rows, app.wbs_rows().len());
    let left_lines = app
        .wbs_rows()
        .iter()
        .enumerate()
        .skip(offset)
        .take(visible_rows)
        .map(|(index, row)| {
            let selected = index == app.wbs_selected();
            let row_style = if selected {
                Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD)
            } else {
                Style::new()
            };
            let status = pad_to_width(&truncate_to_width(&row.status, 10), 10);
            let summary = format_wbs_summary(row, usize::from(left_rows.width).saturating_sub(33));
            let fold = if row.expandable {
                if row.hidden_descendants > 0 { "▸" } else { "▾" }
            } else {
                " "
            };
            Line::from(vec![
                Span::styled(
                    format!(
                        "{}{fold} {} {} ",
                        if selected { ">" } else { " " },
                        pad_to_width(app.wbs_numbers().get(index).map_or("", String::as_str), 6),
                        pad_to_width(&row.key, 11),
                    ),
                    row_style,
                ),
                Span::styled(status, if selected { row_style } else { status_style(&row.category, row.pinned) }),
                Span::styled(format!(" {summary}"), row_style),
            ])
        })
        .collect::<Vec<_>>();
    frame.render_widget(Paragraph::new(left_lines), left_rows);

    let window = app.wbs_window();
    let chart_width = usize::from(right_rows.width);
    let today = crate::clock::today().unwrap_or(window.from);
    let mut months = vec![' '; chart_width];
    let mut month_end = None::<usize>;
    for tick in crate::viz::geometry::month_ticks(window.from, window.to) {
        let Some(position) = crate::viz::geometry::timeline_position(tick.date, window, chart_width as f64) else {
            continue;
        };
        let column = position.floor().clamp(0.0, chart_width.saturating_sub(1) as f64) as usize;
        let characters = tick.label.chars().collect::<Vec<_>>();
        if column + characters.len() <= months.len() && month_end.is_none_or(|end| column > end) {
            months[column..column + characters.len()].copy_from_slice(&characters);
            month_end = Some(column + characters.len() - 1);
        }
    }
    let mut weeks = vec![' '; chart_width];
    let mut week_end = None::<usize>;
    let full_week_labels = crate::viz::geometry::timeline_day_width(window, chart_width as f64) * 7.0 >= 9.0;
    let week_label_width = if full_week_labels { 9 } else { 3 };
    for tick in crate::viz::geometry::week_ticks(window.from, window.to, Some((chart_width / week_label_width).max(1)))
        .into_iter()
        .filter(|tick| tick.show_label)
    {
        let Some(position) = crate::viz::geometry::timeline_position(tick.date, window, chart_width as f64) else {
            continue;
        };
        let column = position.floor().clamp(0.0, chart_width.saturating_sub(1) as f64) as usize;
        let week = tick.date.iso_week_date().week();
        let label = if full_week_labels {
            format!("W{week:02} {}/{}", tick.date.month(), tick.date.day())
        } else {
            format!("W{week:02}")
        };
        let characters = label.chars().collect::<Vec<_>>();
        if column + characters.len() <= weeks.len() && week_end.is_none_or(|end| column > end) {
            weeks[column..column + characters.len()].copy_from_slice(&characters);
            week_end = Some(column + characters.len() - 1);
        }
    }
    let mut days = vec![(" ".to_owned(), Style::new()); chart_width];
    if crate::viz::geometry::timeline_day_width(window, chart_width as f64) >= 2.0 {
        let mut date = window.from;
        loop {
            let position = crate::viz::geometry::timeline_position(date, window, chart_width as f64).unwrap_or_default();
            let column = position.floor().clamp(0.0, chart_width.saturating_sub(1) as f64) as usize;
            let label = date.day().to_string();
            let style = if date == today {
                Style::new().fg(Color::Red)
            } else if matches!(date.weekday(), Weekday::Saturday | Weekday::Sunday) {
                Style::new().fg(Color::DarkGray)
            } else {
                Style::new()
            };
            if column + label.len() <= days.len() {
                for (offset, character) in label.chars().enumerate() {
                    days[column + offset] = (character.to_string(), style);
                }
            }
            if date == window.to {
                break;
            }
            let Ok(next) = date.tomorrow() else {
                break;
            };
            date = next;
        }
    }
    frame.render_widget(
        Paragraph::new(vec![
            Line::raw(months.into_iter().collect::<String>()),
            Line::raw(weeks.into_iter().collect::<String>()),
            Line::from(days.into_iter().map(|(symbol, style)| Span::styled(symbol, style)).collect::<Vec<_>>()),
        ]),
        right_header,
    );
    let items = app
        .wbs_rows()
        .iter()
        .skip(offset)
        .take(visible_rows)
        .map(|row| crate::viz::gantt::GanttItem {
            key: row.key.clone(),
            version: row.version,
            start: row.start.as_deref().and_then(crate::viz::geometry::parse_day),
            due: row.due.as_deref().and_then(crate::viz::geometry::parse_day),
            category: row.category.clone(),
            is_epic: row.hierarchy == 1,
        })
        .collect::<Vec<_>>();
    let mut cache = app.chart_images.borrow_mut();
    if let Some(protocol) = cache.gantt_protocol(&app.graphics_detection, &items, window, today, right_rows.width, right_rows.height) {
        let mut regions = ImageRegions::new();
        regions.push(place_image(frame.buffer_mut(), protocol, right_rows));
        debug_assert!(regions.intersects(right_rows));
    } else {
        let chart_lines = crate::viz::gantt::render_gantt_text(&items, window, today, chart_width)
            .into_iter()
            .take(usize::from(right_rows.height))
            .map(Line::raw)
            .collect::<Vec<_>>();
        frame.render_widget(Paragraph::new(chart_lines), right_rows);
    }
    frame.render_widget(
        Paragraph::new(format!("{}: {} — {}", labels.period, window.from, window.to)),
        right_footer,
    );
}

fn format_wbs_summary(row: &Row, width: usize) -> String {
    if row.hidden_descendants == 0 {
        return truncate_to_width(&row.summary, width);
    }
    let suffix = format!(" (+{})", row.hidden_descendants);
    let suffix_width = unicode_width::UnicodeWidthStr::width(suffix.as_str());
    if suffix_width >= width {
        return truncate_to_width(&suffix, width);
    }
    format!("{}{suffix}", truncate_to_width(&row.summary, width - suffix_width))
}

/// First WBS row to draw so that the selected row stays on screen.
/// The chart image holds exactly the visible rows, one cell high each, so it
/// fills the chart area instead of being shrunk to fit every row.
fn wbs_scroll_offset(selected: usize, visible: usize, total: usize) -> usize {
    if visible == 0 {
        return 0;
    }
    selected.saturating_sub(visible - 1).min(total.saturating_sub(visible))
}

fn draw_list(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let header_height = area.height.min(1);
    let header_area = Rect::new(area.x, area.y, area.width, header_height);
    let rows_area = Rect::new(
        area.x,
        area.y.saturating_add(header_height),
        area.width,
        area.height.saturating_sub(header_height),
    );
    frame.render_widget(
        Paragraph::new(Line::styled(
            format_list_header(app, usize::from(header_area.width)),
            Style::new().fg(Color::DarkGray).add_modifier(Modifier::BOLD),
        )),
        header_area,
    );

    let width = usize::from(rows_area.width);
    let selected = app
        .selected_key()
        .and_then(|key| app.rows().iter().position(|row| row.key == key))
        .unwrap_or(0);
    let height = usize::from(rows_area.height);
    app.set_page_rows(height);
    let offset = selected.saturating_sub(height.saturating_sub(1));
    let lines = if app.rows().is_empty() {
        vec![Line::styled(i18n::tui_labels(app.lang).no_items, Style::new().fg(Color::DarkGray))]
    } else {
        app.rows()
            .iter()
            .skip(offset)
            .take(height)
            .map(|row| {
                let selected = app.selected_key() == Some(row.key.as_str());
                let image_columns = PROGRESS_IMAGE_COLUMNS.min(rows_area.width);
                let text_width = if images_enabled(app) && row_progress(row).is_some() {
                    width.saturating_sub(usize::from(image_columns).saturating_add(1))
                } else {
                    width
                };
                let text = truncate_to_width(&format_row(app, row, selected), text_width);
                let mut style = list_row_style(row.due_state, &row.category, row.pinned);
                if selected {
                    style = style.add_modifier(Modifier::REVERSED | Modifier::BOLD);
                }
                Line::styled(text, style)
            })
            .collect()
    };
    frame.render_widget(Paragraph::new(lines), rows_area);
    let today = crate::clock::today().unwrap_or(Date::MIN);
    let mut cache = app.chart_images.borrow_mut();
    let mut regions = ImageRegions::new();
    for (line, row) in app.rows().iter().skip(offset).take(height).enumerate() {
        let Some(counts) = row_progress(row) else {
            continue;
        };
        let columns = PROGRESS_IMAGE_COLUMNS.min(rows_area.width);
        if let Some(protocol) = cache.progress_protocol(&app.graphics_detection, (row.key.clone(), row.version), counts, today, columns) {
            let image_area = Rect::new(
                rows_area.x + rows_area.width.saturating_sub(columns),
                rows_area.y.saturating_add(u16::try_from(line).unwrap_or(u16::MAX)),
                columns,
                1,
            );
            regions.push(place_image(frame.buffer_mut(), protocol, image_area));
        }
    }
}

fn format_row(app: &App, row: &Row, selected: bool) -> String {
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
    let tree = pad_to_width(&format!("{}{branch} {}", "  ".repeat(row.depth), row.key), TREE_WIDTH);
    let issue_type = pad_to_width(&row.issue_type, TYPE_WIDTH);
    let status = pad_to_width(&format!("{pinned}{}", row.status), STATUS_WIDTH);
    let priority = pad_to_width(priority, priority_width(app));
    let due = pad_to_width(&format!("{due_mark}{due}"), DUE_WIDTH);
    let progress = row_progress(row).map_or_else(String::new, |counts| {
        let total = counts.done + counts.in_progress + counts.not_started;
        if images_enabled(app) {
            format!(" {}/{total}", counts.done)
        } else {
            let bar = crate::viz::progress::render_progress_text(counts, 10);
            format!(" {}/{total} {bar}", counts.done)
        }
    });
    format!("{cursor}{tree} {issue_type} {status} {priority} {due}  {}{progress}", row.summary)
}

fn format_list_header(app: &App, width: usize) -> String {
    let labels = i18n::tui_labels(app.lang);
    let base = format!(
        " {} {} {} {}{}  {}",
        pad_to_width(labels.col_key, TREE_WIDTH),
        pad_to_width(labels.col_type, TYPE_WIDTH),
        pad_to_width(labels.col_status, STATUS_WIDTH),
        pad_to_width(labels.col_priority, priority_width(app) + 1),
        pad_to_width(labels.col_due, DUE_WIDTH),
        labels.col_summary,
    );
    if images_enabled(app) {
        let progress_column = width.saturating_sub(width.min(usize::from(PROGRESS_IMAGE_COLUMNS)));
        let left = pad_to_width(&base, progress_column.saturating_sub(1));
        truncate_to_width(&format!("{left} {}", labels.col_progress), width)
    } else {
        truncate_to_width(&format!("{base}  {}", labels.col_progress), width)
    }
}

fn images_enabled(app: &App) -> bool {
    app.graphics_detection.mode != term_graphics::graphics::GraphicsMode::Off && app.graphics_detection.cell_pixels.is_some()
}

fn row_progress(row: &Row) -> Option<crate::viz::progress::ProgressCounts> {
    row.progress.filter(|counts| counts.done + counts.in_progress + counts.not_started > 0)
}

/// Colour of a row on the issue list: a due date of today or before draws the row in yellow or red, except
/// for a finished issue, which keeps the colour of its status (it is no longer something to act on).
fn list_row_style(due_state: &str, category: &str, pinned: bool) -> Style {
    if category == "done" {
        return status_style(category, pinned);
    }
    match due_state {
        "overdue" => Style::new().fg(Color::Red),
        "today" => Style::new().fg(Color::Yellow),
        _ => status_style(category, pinned),
    }
}

/// Colour of an issue's status: pinned statuses (such as «今日やる») get their own colour so they stand out
/// from other in-progress statuses.
fn status_style(category: &str, pinned: bool) -> Style {
    if pinned && category != "done" {
        return Style::new().fg(Color::LightMagenta);
    }
    category_style(category)
}

fn category_style(category: &str) -> Style {
    match category {
        "done" => Style::new().fg(Color::Green),
        "indeterminate" => Style::new().fg(Color::LightBlue),
        _ => Style::new().fg(Color::White),
    }
}

fn draw_detail(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let Some(issue) = app.detail() else { return };
    let labels = i18n::issue_labels(app.lang);
    let parent = app.detail_parent_label().unwrap_or_else(|| "-".to_owned());
    let parent_width = usize::from(area.width)
        .saturating_sub(unicode_width::UnicodeWidthStr::width(labels.parent))
        .saturating_sub(4);
    let parent = truncate_to_width(&parent, parent_width);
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
            labels.sprint,
            &issue
                .sprint
                .as_ref()
                .map_or_else(|| "-".to_owned(), |sprint| sprint_title(&sprint.name, sprint.provisional_id.as_deref())),
        ),
        field(
            labels.points,
            &issue.story_points.map_or_else(|| "-".to_owned(), crate::text::format_points),
        ),
        field(labels.labels, &issue.labels.join(", ")),
        field(labels.parent, &parent),
        field(labels.created, &display_time(&issue.created)),
        field(labels.updated, &display_time(&issue.updated)),
        field(labels.resolved, &issue.resolved.as_deref().map_or_else(|| "-".to_owned(), display_time)),
        field(labels.version, &issue.version.to_string()),
        Line::raw(""),
    ];
    if !app.detail_notes().is_empty() {
        lines.push(section(labels.notes));
        lines.extend(app.detail_notes().iter().enumerate().map(|(index, note)| {
            let source = match (app.lang, note.source) {
                (Lang::En, crate::obsidian::NoteSource::Description) => "description",
                (Lang::En, crate::obsidian::NoteSource::Frontmatter) => "reference",
                (Lang::Ja, crate::obsidian::NoteSource::Description) => "説明欄",
                (Lang::Ja, crate::obsidian::NoteSource::Frontmatter) => "参照",
            };
            Line::raw(format!("{}. {}  ({source})", index + 1, note.label))
        }));
        lines.push(Line::raw(""));
    }
    lines.push(section(labels.description));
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
    let inner_height = usize::from(area.height.saturating_sub(2));
    app.set_page_rows(inner_height);
    let inner_width = usize::from(area.width.saturating_sub(2)).max(1);
    // Lines wider than the window wrap onto more rows.
    let rows = lines.iter().map(|line| line.width().max(1).div_ceil(inner_width)).sum::<usize>();
    app.set_detail_max_scroll(u16::try_from(rows.saturating_sub(inner_height)).unwrap_or(u16::MAX));
    frame.render_widget(
        Paragraph::new(lines)
            .block(Block::new().borders(Borders::ALL).title(terminal_title(format!(" {} ", issue.key))))
            .scroll((app.detail_scroll, 0))
            .wrap(Wrap { trim: false }),
        area,
    );
}

/// A sprint's name, with its provisional number while it shares its number with another sprint
/// (05 §6.2): `Sprint-50 (3~ab12)`.
fn sprint_title(name: &str, provisional: Option<&str>) -> String {
    match provisional {
        Some(provisional) => format!("{name} ({provisional})"),
        None => name.to_owned(),
    }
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

fn draw_footer(frame: &mut Frame<'_>, app: &App, labels: &i18n::TuiLabels, area: Rect, short: bool) {
    if let Some(command) = app.command_line() {
        let mut lines = command
            .candidates
            .iter()
            .take(8)
            .enumerate()
            .map(|(index, candidate)| {
                let line = Line::raw(format!("{} {}", if index == 0 { ">" } else { " " }, candidate.label));
                if index == 0 {
                    line.style(Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD))
                } else {
                    line
                }
            })
            .collect::<Vec<_>>();
        if app.point_suggestion_status().is_some() {
            lines.insert(0, status_line(app, usize::from(area.width), false));
        }
        lines.push(Line::from(vec![
            Span::styled(":", Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
            Span::raw(command.input.clone()),
        ]));
        frame.render_widget(Paragraph::new(lines), area);
        return;
    }
    let width = usize::from(area.width);
    let hidden = app.footer_mode() == crate::config::FooterMode::Hidden;
    let mut lines = vec![status_line(app, width, hidden)];
    match app.footer_mode() {
        crate::config::FooterMode::Full if short => {
            lines.push(compact_key_help_line(app, screen_help_groups(app, labels), width));
            lines.push(short_shared_key_line(app, labels, width));
        }
        crate::config::FooterMode::Full => lines.extend(grouped_key_help_lines(app, labels, width)),
        crate::config::FooterMode::Compact => lines.push(compact_footer_line(app, labels, width)),
        crate::config::FooterMode::Hidden => {}
    }
    if !hidden
        && app.modal.is_none()
        && app.point_suggestions_available()
        && let Some(line) = lines.last_mut()
        && line.width() + "  :points suggest".len() <= width
    {
        line.spans.push(Span::styled("  :points suggest", Style::new().fg(Color::DarkGray)));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

fn status_line(app: &App, width: usize, hidden_hint: bool) -> Line<'static> {
    let status = app.status_message().unwrap_or("");
    let hint = hidden_hint.then_some("? :");
    let sync = app.sync_status_line();
    let (available, right_width, sync_width) = status_columns(width, hidden_hint, sync.as_deref());
    let status = truncate_to_width(status, available);
    let status_width = unicode_width::UnicodeWidthStr::width(status.as_str());
    let gap = width.saturating_sub(status_width + right_width);
    let mut spans = vec![Span::styled(status, Style::new().fg(Color::Yellow)), Span::raw(" ".repeat(gap))];
    if let Some(hint) = hint {
        spans.push(Span::styled(hint, Style::new().fg(Color::DarkGray)));
    }
    if let Some(sync) = sync.filter(|_| sync_width > 0) {
        if hint.is_some() {
            spans.push(Span::raw(" "));
        }
        spans.push(Span::styled(truncate_to_width(&sync, sync_width), Style::new().fg(Color::Cyan)));
    }
    Line::from(spans)
}

fn status_columns(width: usize, hidden_hint: bool, sync: Option<&str>) -> (usize, usize, usize) {
    let hint_width = if hidden_hint { "? :".width() } else { 0 };
    let sync_width = sync
        .map_or(0, unicode_width::UnicodeWidthStr::width)
        .min(width.saturating_sub(hint_width + usize::from(hidden_hint)));
    let right_width = hint_width + sync_width + usize::from(hidden_hint && sync_width > 0);
    (width.saturating_sub(right_width + usize::from(right_width > 0)), right_width, sync_width)
}

pub(super) fn status_message_fits(app: &App, message: &str) -> bool {
    let hidden_hint = app.footer_mode() == crate::config::FooterMode::Hidden;
    let (available, _, _) = status_columns(app.terminal_columns.get(), hidden_hint, app.sync_status_line().as_deref());
    !message.contains('\n') && terminal_title(message).width() <= available
}

fn compact_screen_pairs(app: &App, labels: &i18n::TuiLabels) -> &'static [i18n::KeyHelpPair] {
    match app.screen() {
        Screen::List => labels.list_compact,
        Screen::Detail => labels.detail_compact,
        Screen::Sprint => labels.sprint_compact,
        Screen::Planning => labels.planning_compact,
        Screen::Wbs => labels.wbs_compact,
        Screen::Calendar => labels.calendar_compact,
        Screen::Settings => labels.settings_compact,
    }
}

fn compact_footer_line(app: &App, labels: &i18n::TuiLabels, width: usize) -> Line<'static> {
    let screen = compact_screen_pairs(app, labels);
    let shared = labels.compact_shared;
    let full_width = |screen_count: usize| {
        let pair_count = screen_count + shared.len();
        screen
            .iter()
            .take(screen_count)
            .chain(shared.iter())
            .map(|pair| key_help_pair_width(app, *pair))
            .sum::<usize>()
            + pair_count.saturating_sub(1) * 2
            + usize::from(screen_count < screen.len()) * 3
    };
    let mut visible = screen.len();
    while visible > 1 && full_width(visible) > width {
        visible -= 1;
    }
    if full_width(visible) <= width {
        let mut spans = Vec::new();
        for pair in screen.iter().take(visible).chain(shared.iter()).copied() {
            if !spans.is_empty() {
                spans.push(Span::raw("  "));
            }
            spans.extend(key_help_pair_spans(app, pair));
            if visible < screen.len() && pair == screen[visible.saturating_sub(1)] {
                spans.push(Span::styled("  …", Style::new().fg(Color::DarkGray)));
            }
        }
        return Line::from(spans);
    }

    let mut keys = screen
        .iter()
        .map(|(key, _)| i18n::tui_key_hint(key, app.keymap()))
        .chain(shared.iter().map(|(key, _)| i18n::tui_key_hint(key, app.keymap())))
        .collect::<Vec<_>>();
    let keys_width = |keys: &[String]| {
        keys.iter()
            .map(|key| unicode_width::UnicodeWidthStr::width(key.as_str()) + 2)
            .sum::<usize>()
            + keys.len().saturating_sub(1)
    };
    while keys_width(&keys) > width && keys.len() > 2 {
        let removable = keys.len().saturating_sub(shared.len());
        if removable > 0 {
            keys.remove(removable - 1);
        } else if let Some(tab) = keys.iter().position(|key| key == "Tab") {
            keys.remove(tab);
        } else {
            break;
        }
    }
    let mut spans = Vec::new();
    for key in keys {
        if !spans.is_empty() {
            spans.push(Span::raw(" "));
        }
        spans.push(Span::styled(
            format!(" {key} "),
            Style::new().fg(Color::Gray).add_modifier(Modifier::REVERSED | Modifier::BOLD),
        ));
    }
    Line::from(spans)
}

/// The line of the keys every screen shares. Narrower terminals get shorter words, then the
/// keys alone; the line never leaves a key out while the keys alone fit.
fn short_shared_key_line(app: &App, labels: &i18n::TuiLabels, width: usize) -> Line<'static> {
    let heading_style = Style::new().fg(Color::DarkGray).add_modifier(Modifier::BOLD);
    let full = shared_pairs(app, labels, labels.shared_help);
    let short = shared_pairs(app, labels, labels.shared_help_short);
    let pairs_width =
        |pairs: &[i18n::KeyHelpPair]| pairs.iter().map(|pair| key_help_pair_width(app, *pair)).sum::<usize>() + pairs.len().saturating_sub(1) * 2;
    let heading = format!("{} ", labels.shared_heading);
    let heading_width = unicode_width::UnicodeWidthStr::width(heading.as_str());
    for (with_heading, pairs) in [(true, &full), (false, &full), (true, &short), (false, &short)] {
        let needed = pairs_width(pairs) + if with_heading { heading_width } else { 0 };
        if needed <= width {
            let mut spans = Vec::new();
            if with_heading {
                spans.push(Span::styled(heading.clone(), heading_style));
            }
            for (index, pair) in pairs.iter().enumerate() {
                if index > 0 {
                    spans.push(Span::raw("  "));
                }
                spans.extend(key_help_pair_spans(app, *pair));
            }
            return Line::from(spans);
        }
    }
    // The keys alone. Should even they not fit, `r`, `Tab`, and `q` go in turn;
    // `?` stays.
    let mut keys = short.iter().map(|(key, _)| i18n::tui_key_hint(key, app.keymap())).collect::<Vec<_>>();
    let keys_width = |keys: &[String]| {
        keys.iter()
            .map(|key| unicode_width::UnicodeWidthStr::width(key.as_str()) + 2)
            .sum::<usize>()
            + keys.len().saturating_sub(1)
    };
    for drop in ["r", "Tab", "q"] {
        if keys_width(&keys) <= width {
            break;
        }
        keys.retain(|key| key != drop);
    }
    let mut spans = Vec::new();
    for key in keys {
        if !spans.is_empty() {
            spans.push(Span::raw(" "));
        }
        spans.push(Span::styled(
            format!(" {key} "),
            Style::new().fg(Color::Gray).add_modifier(Modifier::REVERSED | Modifier::BOLD),
        ));
    }
    Line::from(spans)
}

fn screen_help_groups(app: &App, labels: &i18n::TuiLabels) -> &'static [i18n::KeyHelpGroup] {
    match app.screen() {
        Screen::List => labels.list_help,
        Screen::Detail => labels.detail_help,
        Screen::Sprint => labels.sprint_help,
        Screen::Planning => labels.planning_help,
        Screen::Wbs if app.wbs_uses_sprint() => labels.wbs_sprint_help,
        Screen::Wbs => labels.wbs_help,
        Screen::Calendar => labels.calendar_help,
        Screen::Settings => labels.settings_help,
    }
}

/// The keys every screen shares, in the last group of the footer: `q` goes back on the details.
fn shared_pairs(app: &App, labels: &i18n::TuiLabels, pairs: &[i18n::KeyHelpPair]) -> Vec<i18n::KeyHelpPair> {
    pairs
        .iter()
        .copied()
        .map(|pair| if app.is_detail() && pair.0 == "q" { labels.detail_back } else { pair })
        .collect()
}

/// A group of the footer: its heading and its pairs.
type HelpGroup<'a> = (&'static str, &'a [i18n::KeyHelpPair]);

fn compact_key_help_line(app: &App, groups: &[HelpGroup<'_>], width: usize) -> Line<'static> {
    let pairs = groups.iter().flat_map(|(_, pairs)| pairs.iter().copied());
    let mut spans = Vec::new();
    let mut used = 0;
    for pair in pairs {
        let gap = if spans.is_empty() { 0 } else { 2 };
        used += gap + key_help_pair_width(app, pair);
        if used > width {
            break;
        }
        if gap > 0 {
            spans.push(Span::raw(" ".repeat(gap)));
        }
        spans.extend(key_help_pair_spans(app, pair));
    }
    Line::from(spans)
}

fn grouped_key_help_lines(app: &App, labels: &i18n::TuiLabels, width: usize) -> Vec<Line<'static>> {
    let shared = shared_pairs(app, labels, labels.shared_help);
    let groups = screen_help_groups(app, labels);
    let heading_width = groups
        .iter()
        .map(|(heading, _)| heading.width())
        .fold(labels.shared_heading.width(), usize::max);
    groups
        .iter()
        .copied()
        .chain([(labels.shared_heading, shared.as_slice())])
        .map(|(heading, pairs)| grouped_key_help_line(app, heading, pairs, heading_width, width))
        .collect()
}

fn grouped_key_help_line(app: &App, heading: &str, pairs: &[i18n::KeyHelpPair], heading_width: usize, width: usize) -> Line<'static> {
    let heading_style = Style::new().fg(Color::DarkGray).add_modifier(Modifier::BOLD);
    let help = pairs.iter().position(|(key, _)| *key == "?");
    let selected = |prefix| {
        pairs[..prefix]
            .iter()
            .chain(help.filter(|index| *index >= prefix).map(|index| &pairs[index]))
    };
    let needed = |prefix| {
        heading_width
            + selected(prefix)
                .map(|pair| key_help_pair_width(app, *pair) + 2)
                .sum::<usize>()
                .saturating_sub(1)
            + if prefix < pairs.len() { 3 } else { 0 }
    };
    let mut prefix = pairs.len();
    while prefix > 1 && needed(prefix) > width {
        prefix -= 1;
    }
    // If even the mandatory pairs do not fit, keep their key caps visible.
    let keys_only = needed(prefix) > width;
    let mut spans = vec![Span::styled(pad_to_width(heading, heading_width + 1), heading_style)];
    for (index, pair) in selected(prefix).enumerate() {
        if index > 0 {
            spans.push(Span::raw("  "));
        }
        let [key, description] = key_help_pair_spans(app, *pair);
        spans.push(key);
        if !keys_only {
            spans.push(description);
        }
    }
    if prefix < pairs.len() || keys_only {
        spans.push(Span::styled("  …", heading_style));
    }
    Line::from(spans)
}

fn key_help_pair_spans(app: &App, (key, description): i18n::KeyHelpPair) -> [Span<'static>; 2] {
    let key = i18n::tui_key_hint(key, app.keymap());
    [
        Span::styled(
            format!(" {key} "),
            Style::new().fg(Color::Gray).add_modifier(Modifier::REVERSED | Modifier::BOLD),
        ),
        Span::styled(format!(" {description}"), Style::new().fg(Color::Gray)),
    ]
}

fn key_help_pair_width(app: &App, (key, description): (&str, &str)) -> usize {
    unicode_width::UnicodeWidthStr::width(i18n::tui_key_hint(key, app.keymap()).as_str()) + unicode_width::UnicodeWidthStr::width(description) + 3
}

fn draw_modal(frame: &mut Frame<'_>, app: &App, modal: &Modal) {
    let lang = app.lang;
    let labels = i18n::tui_labels(lang);
    if let Modal::Filter(editor) = modal {
        let available_width = frame.area().width.saturating_sub(2).max(1);
        let hint_width = unicode_width::UnicodeWidthStr::width(labels.filter_hint);
        let width = u16::try_from(hint_width + 2).unwrap_or(u16::MAX).max(64).min(available_width);
        let lines = filter_modal_lines(editor, &labels, usize::from(width.saturating_sub(2)));
        let height = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX).clamp(10, 22);
        return draw_modal_content(frame, labels.filter, lines, width, height);
    }
    if let Modal::Help(dialog) = modal {
        return draw_help(frame, app, &labels, dialog);
    }
    if let Modal::PointSuggestions(dialog) = modal {
        return draw_point_suggestions(frame, app, dialog);
    }
    let (title, lines, height) = match modal {
        Modal::PointSuggestions(_) => unreachable!("point suggestions are drawn separately"),
        Modal::Help(_) => unreachable!("help is drawn separately"),
        Modal::Status { options, selected, .. } => (
            labels.status,
            options
                .iter()
                .enumerate()
                .map(|(index, (option, _))| Line::raw(format!("{} {option}", if index == *selected { ">" } else { " " })))
                .collect(),
            (options.len() as u16 + 2).clamp(4, 14),
        ),
        Modal::CompletionConfirm { key, descendants, .. } => {
            let count = descendants.len();
            let mut descendant_labels = descendants.iter().take(3).map(|(key, _)| key.as_str()).collect::<Vec<_>>();
            if count > descendant_labels.len() {
                descendant_labels.push("…");
            }
            (
                labels.completion_confirm,
                vec![
                    Line::raw(i18n::tui_completion_message(lang, key, count)),
                    Line::raw(descendant_labels.join(" · ")),
                    Line::styled(labels.completion_confirm_hint, Style::new().fg(Color::DarkGray)),
                ],
                5,
            )
        }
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
        Modal::Properties {
            values, selected, editor, ..
        } => {
            if let Some(PropertyEditor::Parent {
                query,
                candidates,
                selected,
                include_done,
                allow_none,
            }) = editor
            {
                let choices = parent_choice_indices(query, candidates, *allow_none, labels.no_parent);
                let max_results = usize::from(frame.area().height.saturating_sub(5)).max(1);
                let offset = selected.saturating_sub(max_results.saturating_sub(1));
                let mut lines = vec![
                    Line::raw(format!("{}: {query}", labels.parent_filter)),
                    Line::styled(
                        if *include_done {
                            labels.parent_including_done
                        } else {
                            labels.parent_incomplete_only
                        },
                        Style::new().fg(Color::DarkGray),
                    ),
                ];
                if choices.is_empty() {
                    lines.push(Line::styled(labels.no_matches, Style::new().fg(Color::DarkGray)));
                } else {
                    lines.extend(choices.iter().enumerate().skip(offset).take(max_results).map(|(row, choice)| {
                        let value = choice.map_or_else(
                            || labels.no_parent.to_owned(),
                            |index| {
                                let candidate = &candidates[index];
                                let marker = if candidate.current {
                                    format!(" {}", labels.current_parent)
                                } else {
                                    String::new()
                                };
                                let fixed_width = unicode_width::UnicodeWidthStr::width(candidate.key.as_str())
                                    + unicode_width::UnicodeWidthStr::width(marker.as_str())
                                    + 4;
                                let summary = truncate_to_width(&candidate.summary, 60_usize.saturating_sub(fixed_width));
                                format!("{}  {summary}{marker}", candidate.key)
                            },
                        );
                        let line = Line::raw(truncate_to_width(&format!("{} {value}", if row == *selected { ">" } else { " " }), 60));
                        if row == *selected {
                            line.style(Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD))
                        } else {
                            line
                        }
                    }));
                }
                lines.push(Line::styled(labels.parent_choice_hint, Style::new().fg(Color::DarkGray)));
                let height = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX);
                return draw_modal_content(frame, labels.choose_parent, lines, 64, height);
            }
            let issue_labels = i18n::issue_labels(lang);
            let mut displayed = [
                values.summary.clone(),
                values.issue_type.clone(),
                values.priority.clone().unwrap_or_else(|| labels.none.to_owned()),
                values.points.map_or_else(|| labels.none.to_owned(), crate::text::format_points),
                values.labels.join(" "),
                values.parent.clone().unwrap_or_else(|| labels.none.to_owned()),
            ];
            if let Some(PropertyEditor::Text(value)) = editor {
                displayed[*selected] = value.clone();
            }
            let field_labels = [
                labels.summary,
                issue_labels.issue_type,
                issue_labels.priority,
                issue_labels.points,
                issue_labels.labels,
                issue_labels.parent,
            ];
            let mut lines = field_labels
                .into_iter()
                .zip(displayed)
                .enumerate()
                .map(|(index, (label, value))| modal_field(label, &value, index == *selected))
                .collect::<Vec<_>>();
            if let Some(PropertyEditor::Choice { options, selected }) = editor {
                lines.extend(options.iter().enumerate().map(|(index, option)| {
                    let option = option.as_deref().unwrap_or(labels.none);
                    Line::raw(format!("  {} {option}", if index == *selected { ">" } else { " " }))
                }));
            }
            let hint = match editor {
                None => labels.properties_hint,
                Some(PropertyEditor::Text(_)) => labels.property_input_hint,
                Some(PropertyEditor::Choice { .. }) => labels.property_choice_hint,
                Some(PropertyEditor::Parent { .. }) => unreachable!("parent picker returned above"),
            };
            lines.push(Line::styled(i18n::tui_key_hint(hint, app.keymap()), Style::new().fg(Color::DarkGray)));
            let height = lines.len() as u16 + 2;
            (labels.properties, lines, height)
        }
        Modal::Search { value } => (
            labels.search,
            vec![Line::raw(value), Line::styled(labels.search_hint, Style::new().fg(Color::DarkGray))],
            4,
        ),
        Modal::Filter(_) => unreachable!("filter modal returned above"),
        Modal::Sort(editor) => {
            let lines = sort_modal_lines(editor, &labels);
            let height = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX).clamp(10, 15);
            (labels.sort, lines, height)
        }
        Modal::Views { views, selected, .. } => {
            let mut lines = if views.is_empty() {
                vec![Line::styled(labels.no_views, Style::new().fg(Color::DarkGray))]
            } else {
                views
                    .iter()
                    .enumerate()
                    .map(|(index, view)| {
                        let line = Line::raw(format!(
                            "{} {} — {}",
                            if index == *selected { ">" } else { " " },
                            view.name,
                            crate::views::summary(&view.definition)
                        ));
                        if index == *selected {
                            line.style(Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD))
                        } else {
                            line
                        }
                    })
                    .collect::<Vec<_>>()
            };
            lines.push(Line::styled(
                i18n::tui_key_hint(labels.views_hint, app.keymap()),
                Style::new().fg(Color::DarkGray),
            ));
            let height = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX).clamp(4, 16);
            (labels.views, lines, height)
        }
        Modal::CalendarViews {
            views,
            selected,
            show_project,
        } => {
            let mut lines = if views.is_empty() {
                vec![Line::styled(labels.no_views, Style::new().fg(Color::DarkGray))]
            } else {
                views
                    .iter()
                    .enumerate()
                    .map(|(index, view)| {
                        let name = if *show_project {
                            format!("{}: {}", view.project, view.name)
                        } else {
                            view.name.clone()
                        };
                        let line = Line::raw(format!("{} {name}", if index == *selected { ">" } else { " " }));
                        if index == *selected {
                            line.style(Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD))
                        } else {
                            line
                        }
                    })
                    .collect::<Vec<_>>()
            };
            lines.push(Line::styled(
                i18n::tui_key_hint(labels.calendar_views_hint, app.keymap()),
                Style::new().fg(Color::DarkGray),
            ));
            let height = (lines.len() as u16 + 2).clamp(5, 18);
            (labels.views, lines, height)
        }
        Modal::CalendarIssues { issues, selected } => {
            let mut lines = issues
                .iter()
                .enumerate()
                .filter_map(|(row, index)| app.calendar_issues().get(*index).map(|issue| (row, issue)))
                .map(|(row, issue)| {
                    let line = Line::raw(format!(
                        "{} {} {} · {}",
                        if row == *selected { ">" } else { " " },
                        issue.key,
                        issue.summary,
                        issue.status
                    ));
                    if row == *selected {
                        line.style(Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD))
                    } else {
                        line
                    }
                })
                .collect::<Vec<_>>();
            lines.push(Line::styled(
                i18n::tui_key_hint(labels.calendar_issue_choice_hint, app.keymap()),
                Style::new().fg(Color::DarkGray),
            ));
            let height = (lines.len() as u16 + 2).clamp(5, 18);
            (labels.calendar_issue_choice, lines, height)
        }
        Modal::ViewName { value } => (
            labels.view_name,
            vec![Line::raw(value), Line::styled(labels.view_name_hint, Style::new().fg(Color::DarkGray))],
            4,
        ),
        Modal::ViewOverwrite { name, .. } => (
            labels.view_overwrite,
            vec![
                Line::raw(name.clone()),
                Line::styled(labels.view_overwrite_hint, Style::new().fg(Color::DarkGray)),
            ],
            4,
        ),
        Modal::ViewRename { old, value, .. } => (
            labels.view_rename,
            vec![
                Line::raw(format!("{old} → {value}")),
                Line::styled(labels.view_name_hint, Style::new().fg(Color::DarkGray)),
            ],
            4,
        ),
        Modal::ViewDelete { name, .. } => (
            labels.view_delete,
            vec![
                Line::raw(name.clone()),
                Line::styled(labels.view_delete_hint, Style::new().fg(Color::DarkGray)),
            ],
            4,
        ),
        Modal::SprintSearch { value, selected } => {
            const VISIBLE_RESULTS: usize = 10;
            let results = app.sprint_search_results(value);
            let mut lines = vec![Line::raw(format!("{}: {value}", labels.sprint_search_input))];
            if results.is_empty() {
                lines.push(Line::styled(labels.no_matches, Style::new().fg(Color::DarkGray)));
            } else {
                let offset = selected.saturating_sub(VISIBLE_RESULTS.saturating_sub(1));
                lines.extend(
                    results
                        .into_iter()
                        .enumerate()
                        .skip(offset)
                        .take(VISIBLE_RESULTS)
                        .map(|(index, (title, sprint))| {
                            let line = Line::raw(format!(
                                "{} {} · {} · {} — {}",
                                if index == *selected { ">" } else { " " },
                                sprint_title(&title, sprint.provisional_id.as_deref()),
                                i18n::sprint_state(lang, &sprint.state),
                                sprint.start.as_deref().unwrap_or("-"),
                                sprint.end.as_deref().unwrap_or("-")
                            ));
                            if index == *selected {
                                line.style(Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD))
                            } else {
                                line
                            }
                        }),
                );
            }
            lines.push(Line::styled(labels.sprint_search_hint, Style::new().fg(Color::DarkGray)));
            let height = (lines.len() as u16 + 2).clamp(5, 14);
            (labels.sprint_search, lines, height)
        }
        Modal::EditorSetting { value } => (
            labels.editor,
            vec![
                Line::raw(value),
                Line::styled(labels.editor_setting_hint, Style::new().fg(Color::DarkGray)),
            ],
            4,
        ),
        Modal::CreateDateSetting { start, value } => (
            match (lang, start) {
                (Lang::En, true) => "Default start",
                (Lang::En, false) => "Default due",
                (Lang::Ja, true) => "既定の開始日",
                (Lang::Ja, false) => "既定の期限",
            },
            vec![
                Line::raw(value.clone()),
                Line::styled(
                    match (lang, start) {
                        (Lang::En, true) => "today | +Nd | none · empty: remove from this layer",
                        (Lang::En, false) => "+Nd | none · empty: remove from this layer",
                        (Lang::Ja, true) => "today | +Nd | none · 空: この層の設定を消す",
                        (Lang::Ja, false) => "+Nd | none · 空: この層の設定を消す",
                    },
                    Style::new().fg(Color::DarkGray),
                ),
                Line::styled(labels.editor_setting_hint, Style::new().fg(Color::DarkGray)),
            ],
            5,
        ),
        Modal::FooterSetting { selected } => {
            let values = [labels.footer_full, labels.footer_compact, labels.footer_hidden];
            let mut lines = values
                .into_iter()
                .enumerate()
                .map(|(index, value)| {
                    let line = Line::raw(format!("{} {value}", if index == *selected { ">" } else { " " }));
                    if index == *selected {
                        line.style(Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD))
                    } else {
                        line
                    }
                })
                .collect::<Vec<_>>();
            lines.push(Line::styled(
                i18n::tui_key_hint(labels.footer_setting_hint, app.keymap()),
                Style::new().fg(Color::DarkGray),
            ));
            (labels.key_guide, lines, 6)
        }
        Modal::ObsidianSetting { field, value } => (
            match (lang, field) {
                (Lang::En, ObsidianSettingField::VaultName) => "Vault name",
                (Lang::En, ObsidianSettingField::VaultPath) => "Vault path",
                (Lang::En, ObsidianSettingField::FrontmatterKeys) => "Frontmatter keys",
                (Lang::Ja, ObsidianSettingField::VaultName) => "Vault 名",
                (Lang::Ja, ObsidianSettingField::VaultPath) => "Vault パス",
                (Lang::Ja, ObsidianSettingField::FrontmatterKeys) => "frontmatter キー",
            },
            vec![
                Line::raw(value.clone()),
                Line::styled(labels.editor_setting_hint, Style::new().fg(Color::DarkGray)),
            ],
            4,
        ),
        Modal::PlanningPoints { value, .. } => (
            if lang == Lang::Ja { "ポイント" } else { "Points" },
            vec![
                Line::raw(value.clone()),
                Line::styled(labels.property_input_hint, Style::new().fg(Color::DarkGray)),
            ],
            4,
        ),
        Modal::LedgerChoice { options, selected } => (
            if lang == Lang::Ja { "台帳" } else { "Ledger" },
            options
                .iter()
                .enumerate()
                .map(|(index, option)| {
                    let marker = if index == *selected { ">" } else { " " };
                    Line::raw(format!("{marker} {}", app.ledger_choice_label(option.as_deref())))
                })
                .chain(std::iter::once(Line::styled(
                    i18n::tui_key_hint("↑↓/jk · Enter · Esc", app.keymap()),
                    Style::new().fg(Color::DarkGray),
                )))
                .collect(),
            (options.len() as u16 + 3).clamp(4, 14),
        ),
        Modal::NoteChoice { notes, selected } => (
            if lang == Lang::Ja { "ノートを開く" } else { "Open note" },
            notes
                .iter()
                .enumerate()
                .map(|(index, note)| {
                    let marker = if index == *selected { ">" } else { " " };
                    Line::raw(format!("{marker} {}. {}", index + 1, note.path))
                })
                .chain(std::iter::once(Line::styled(
                    i18n::tui_key_hint("↑↓/jk · 1-9 · Enter · Esc", app.keymap()),
                    Style::new().fg(Color::DarkGray),
                )))
                .collect(),
            (notes.len() as u16 + 3).clamp(4, 14),
        ),
        Modal::Create(dialog) => {
            let (title, lines) = create_modal_lines(dialog, &labels, lang, frame.area().height, app.create_rule_points(dialog));
            let height = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX).min(frame.area().height);
            (title, lines, height)
        }
        Modal::SprintCreate {
            editing,
            name,
            start,
            end,
            goal,
            field,
        } => {
            let mut lines = vec![
                modal_field(labels.sprint_name, name, matches!(field, SprintCreateField::Name)),
                modal_field(i18n::issue_labels(lang).start, start, matches!(field, SprintCreateField::Start)),
                modal_field(i18n::issue_labels(lang).due, end, matches!(field, SprintCreateField::End)),
                modal_field(labels.goal, goal, matches!(field, SprintCreateField::Goal)),
            ];
            lines.extend(filter_hint_lines(
                if editing.is_some() { labels.edit_hint } else { labels.create_hint },
                60,
            ));
            let height = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX);
            (if editing.is_some() { labels.sprint_edit } else { labels.sprint_create }, lines, height)
        }
        Modal::GroupSprint(GroupDialog::Retry(retry)) => return draw_group_result(frame, app.lang, retry),
        Modal::GroupSprint(dialog) => {
            let (title, lines, cursor) = dialog.render(lang);
            let visible = usize::from(frame.area().height.saturating_sub(4)).max(1);
            if matches!(dialog, GroupDialog::Choice(choice) if choice.wrap) {
                let width = group_modal_width(frame, &title, &lines);
                let inner = usize::from(width.saturating_sub(2));
                let wrapped: Vec<_> = lines.iter().map(|line| group_modal_lines(line, inner)).collect();
                let end: usize = wrapped.iter().take(cursor + 1).map(Vec::len).sum();
                let lines = wrapped
                    .into_iter()
                    .flatten()
                    .skip(end.saturating_sub(visible))
                    .take(visible)
                    .collect::<Vec<_>>();
                let height = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX);
                return draw_modal_content(frame, &title, lines, width, height);
            }
            let offset = cursor.saturating_sub(visible - 1);
            let lines = lines
                .into_iter()
                .skip(offset)
                .take(visible)
                .map(|line| Line::raw(terminal_title(&line)))
                .collect::<Vec<_>>();
            let height = lines.len() as u16 + 2;
            let width = lines.iter().map(Line::width).chain(std::iter::once(title.width())).max().unwrap_or(0) + 4;
            let width = u16::try_from(width).unwrap_or(u16::MAX).max(56);
            return draw_modal_content(frame, &title, lines, width, height);
        }
        Modal::SprintDelete { name, issue_count, .. } => (
            labels.sprint_delete,
            vec![
                Line::raw(i18n::tui_sprint_delete_message(lang, name, *issue_count)),
                Line::styled(labels.sprint_delete_hint, Style::new().fg(Color::DarkGray)),
            ],
            4,
        ),
        Modal::SprintChoice { kind, options, selected, .. } => (
            match kind {
                SprintChoiceKind::Complete(_) => labels.carry_over,
                SprintChoiceKind::Move => labels.move_issue,
            },
            options
                .iter()
                .enumerate()
                .map(|(index, (label, _))| Line::raw(format!("{} {label}", if index == *selected { ">" } else { " " })))
                .collect(),
            (options.len() as u16 + 2).clamp(4, 14),
        ),
    };
    // Sprint choices can name a new sprint with its dates, so that list widens past the usual
    // 64 columns to fit its longest option. Other windows keep their fixed width.
    let width = if matches!(
        modal,
        Modal::Create(_) | Modal::SprintChoice { .. } | Modal::CalendarViews { .. } | Modal::CalendarIssues { .. }
    ) {
        let content = lines.iter().map(Line::width).max().unwrap_or(0);
        u16::try_from(content + 2)
            .unwrap_or(u16::MAX)
            .max(64)
            .min(frame.area().width.saturating_sub(2).max(1))
    } else {
        64
    };
    let duplicate_title = match modal {
        Modal::Create(dialog) => dialog
            .duplicate
            .as_ref()
            .map(|draft| i18n::tui_duplicate_title(lang, &draft.source, dialog.view == CreateView::Confirm)),
        _ => None,
    };
    draw_modal_content(frame, duplicate_title.as_deref().unwrap_or(title), lines, width, height);
}

fn filter_modal_lines(editor: &FilterEditor, labels: &i18n::TuiLabels, width: usize) -> Vec<Line<'static>> {
    const VISIBLE_CHOICES: usize = 8;
    let none = "—";
    let priorities = editor
        .draft
        .priorities
        .iter()
        .cloned()
        .chain(editor.draft.priority_none.then(|| labels.none.to_owned()))
        .collect::<Vec<_>>()
        .join(",");
    let due = match editor.draft.due {
        DueFilter::All => labels.due_all,
        DueFilter::Overdue => labels.due_overdue,
        DueFilter::WithinSevenDays => labels.due_week,
        DueFilter::None => labels.due_none,
    };
    let summaries = [
        set_summary(&editor.draft.issue_types, none),
        set_summary(&editor.draft.statuses, none),
        if priorities.is_empty() { none.to_owned() } else { priorities },
        set_summary(&editor.draft.labels, none),
        due.to_owned(),
        if editor.draft.text.is_empty() {
            none.to_owned()
        } else {
            editor.draft.text.clone()
        },
    ];
    let field_labels = [
        labels.filter_type,
        labels.filter_status,
        labels.filter_priority,
        labels.filter_labels,
        labels.filter_due,
        labels.filter_text,
    ];
    let mut lines = field_labels
        .into_iter()
        .zip(summaries)
        .enumerate()
        .map(|(index, (label, value))| {
            let marker = if index == editor.field.index() { ">" } else { " " };
            Line::raw(truncate_to_width(&format!("{marker} {label}: {value}"), 60))
        })
        .collect::<Vec<_>>();
    lines.push(Line::styled(
        "────────────────────────────────────────────────────────────",
        Style::new().fg(Color::DarkGray),
    ));
    match editor.field {
        FilterField::IssueType => lines.extend(
            editor
                .candidates
                .issue_types
                .iter()
                .enumerate()
                .skip(choice_offset(editor.selected, editor.candidates.issue_types.len(), VISIBLE_CHOICES))
                .take(VISIBLE_CHOICES)
                .map(|(index, value)| filter_choice_line(index, editor.selected, editor.draft.issue_types.contains(value), value)),
        ),
        FilterField::Status => lines.extend(
            editor
                .candidates
                .statuses
                .iter()
                .enumerate()
                .skip(choice_offset(editor.selected, editor.candidates.statuses.len(), VISIBLE_CHOICES))
                .take(VISIBLE_CHOICES)
                .map(|(index, value)| filter_choice_line(index, editor.selected, editor.draft.statuses.contains(value), value)),
        ),
        FilterField::Priority => lines.extend(
            editor
                .candidates
                .priorities
                .iter()
                .enumerate()
                .skip(choice_offset(editor.selected, editor.candidates.priorities.len(), VISIBLE_CHOICES))
                .take(VISIBLE_CHOICES)
                .map(|(index, value)| {
                    let (checked, value) = value.as_ref().map_or((editor.draft.priority_none, labels.none), |value| {
                        (editor.draft.priorities.contains(value), value.as_str())
                    });
                    filter_choice_line(index, editor.selected, checked, value)
                }),
        ),
        FilterField::Label => {
            lines.push(Line::raw(format!(
                "{} {}: {}",
                if editor.label_input { ">" } else { " " },
                labels.parent_filter,
                editor.label_query
            )));
            let choices = editor.filtered_labels();
            if choices.is_empty() {
                lines.push(Line::styled(labels.no_matches, Style::new().fg(Color::DarkGray)));
            } else {
                let selected = if editor.label_input { usize::MAX } else { editor.selected };
                let offset = choice_offset(editor.selected, choices.len(), VISIBLE_CHOICES);
                lines.extend(
                    choices
                        .into_iter()
                        .enumerate()
                        .skip(offset)
                        .take(VISIBLE_CHOICES)
                        .map(|(index, value)| filter_choice_line(index, selected, editor.draft.labels.contains(value), value)),
                );
            }
            lines.push(Line::styled(labels.filter_label_hint, Style::new().fg(Color::DarkGray)));
        }
        FilterField::Due => {
            for (index, (due, value)) in [
                (DueFilter::All, labels.due_all),
                (DueFilter::Overdue, labels.due_overdue),
                (DueFilter::WithinSevenDays, labels.due_week),
                (DueFilter::None, labels.due_none),
            ]
            .into_iter()
            .enumerate()
            {
                lines.push(filter_choice_line(index, editor.selected, editor.draft.due == due, value));
            }
        }
        FilterField::Text => lines.push(Line::raw(format!("> {}: {}", labels.filter_text, editor.draft.text))),
    }
    lines.extend(filter_hint_lines(labels.filter_hint, width));
    lines
}

fn filter_hint_lines(hint: &'static str, width: usize) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for group in hint.split(" · ") {
        if unicode_width::UnicodeWidthStr::width(group) > width {
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
            }
            if width > 0 {
                lines.push("…".to_owned());
            }
            continue;
        }
        let separator = if current.is_empty() { "" } else { " · " };
        let candidate_width = unicode_width::UnicodeWidthStr::width(current.as_str())
            + unicode_width::UnicodeWidthStr::width(separator)
            + unicode_width::UnicodeWidthStr::width(group);
        if candidate_width <= width {
            current.push_str(separator);
            current.push_str(group);
        } else {
            lines.push(std::mem::take(&mut current));
            current.push_str(group);
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    let style = Style::new().fg(Color::DarkGray);
    lines.into_iter().map(|line| Line::styled(line, style)).collect()
}

fn choice_offset(selected: usize, count: usize, visible: usize) -> usize {
    selected.saturating_sub(visible.saturating_sub(1)).min(count.saturating_sub(visible))
}

fn filter_choice_line(index: usize, selected: usize, checked: bool, value: &str) -> Line<'static> {
    let marker = if index == selected { ">" } else { " " };
    let checked = if checked { "x" } else { " " };
    let line = Line::raw(format!("{marker} [{checked}] {value}"));
    if index == selected {
        line.style(Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD))
    } else {
        line
    }
}

fn set_summary(values: &std::collections::BTreeSet<String>, none: &str) -> String {
    if values.is_empty() {
        none.to_owned()
    } else {
        values.iter().cloned().collect::<Vec<_>>().join(",")
    }
}

fn sort_modal_lines(editor: &SortEditor, labels: &i18n::TuiLabels) -> Vec<Line<'static>> {
    let mut lines = ListSortField::ALL
        .into_iter()
        .enumerate()
        .map(|(index, field)| {
            let marker = if index == editor.selected { ">" } else { " " };
            let direction = if index == editor.selected { editor.direction.arrow() } else { " " };
            Line::raw(format!("{marker} {} {direction}", sort_field_label(labels, field)))
        })
        .collect::<Vec<_>>();
    lines.push(Line::raw(format!(
        "{} {}",
        if editor.selected == ListSortField::ALL.len() { ">" } else { " " },
        labels.sort_default
    )));
    lines.push(Line::styled(labels.sort_hint, Style::new().fg(Color::DarkGray)));
    lines
}

fn sort_field_label(labels: &i18n::TuiLabels, field: ListSortField) -> &'static str {
    match field {
        ListSortField::Due => labels.col_due,
        ListSortField::Start => labels.sort_start,
        ListSortField::Priority => labels.col_priority,
        ListSortField::Status => labels.col_status,
        ListSortField::IssueType => labels.col_type,
        ListSortField::Updated => labels.sort_updated,
        ListSortField::Created => labels.sort_created,
        ListSortField::Key => labels.col_key,
        ListSortField::Summary => labels.col_summary,
    }
}

fn draw_point_suggestions(frame: &mut Frame<'_>, app: &App, dialog: &super::point_suggestions::Dialog) {
    use crate::store::points::suggest::Status;

    let labels = i18n::point_suggestion_labels(app.lang);
    let width = frame.area().width.saturating_sub(2).min(156);
    let inner = usize::from(width.saturating_sub(2));
    let height = usize::from(frame.area().height.saturating_sub(2));
    if inner < 12 || height < 5 {
        return;
    }
    let rows = &dialog.report.suggestions;
    let key_width = rows
        .iter()
        .map(|row| row.key.width())
        .max()
        .unwrap_or(0)
        .max(labels.key.width())
        .min(20)
        .min(inner / 4);
    let value_width = rows
        .iter()
        .map(|row| i18n::point_suggest_values(row.current, row.points).width())
        .max()
        .unwrap_or(0)
        .max(labels.values.width())
        .min(inner / 4);
    let remaining = inner.saturating_sub(8 + key_width + value_width);
    let reason_width = remaining / 2;
    let summary_width = remaining - reason_width;
    let row_line = |mark: &str, key: &str, value: &str, reason: &str, summary: &str| {
        format!(
            "{mark} {}  {}  {}  {}",
            pad_to_width(&truncate_to_width(key, key_width), key_width),
            pad_to_width(&truncate_to_width(value, value_width), value_width),
            pad_to_width(&truncate_to_width(reason, reason_width), reason_width),
            truncate_to_width(summary, summary_width),
        )
    };
    let reason = |row: &crate::store::points::suggest::Suggestion| {
        let reason = crate::output::sanitize_terminal(&row.reason);
        if row.status == Status::Failed {
            format!("{} · {reason}", labels.failed)
        } else {
            reason
        }
    };
    let mut details = Vec::new();
    if let Some(row) = rows.get(dialog.selected) {
        let reason = reason(row);
        let summary = crate::output::sanitize_terminal(&row.summary);
        if reason.width() > reason_width || summary.width() > summary_width {
            for (label, value) in [(labels.summary, &summary), (labels.reason, &reason)] {
                let text = format!("{label} · {value}");
                details.extend(wrap_help_text(&text, inner).into_iter().map(|line| Line::raw(line.to_owned())));
            }
        }
    }
    let hint = if dialog.editor.is_some() {
        labels.edit_hint.to_owned()
    } else {
        let keymap = app.keymap();
        if ['e', 'a', ' '].contains(&keymap.up) || ['e', 'a', ' '].contains(&keymap.down) {
            format!("↑↓  {}", labels.hint)
        } else {
            format!("↑↓/{}{}  {}", keymap.up, keymap.down, labels.hint)
        }
    };
    let mut bottom = Vec::new();
    if let Some(editor) = &dialog.editor {
        bottom.push(Line::raw(format!("{} > {}", labels.edit, editor.value)));
        if editor.invalid {
            bottom.push(Line::raw(i18n::tui_labels(app.lang).points_invalid));
        }
    }
    bottom.extend(
        wrap_help_text(&hint, inner)
            .into_iter()
            .map(|line| Line::styled(line.to_owned(), Style::new().fg(Color::Cyan))),
    );
    let mut detail_rows = height.saturating_sub(bottom.len() + 4);
    if details.len() > detail_rows && detail_rows > 1 {
        bottom.insert(0, Line::raw(labels.detail_hint));
        detail_rows -= 1;
    }
    let detail_limit = details.len().saturating_sub(detail_rows);
    dialog.detail_limit.set(detail_limit);
    let details = details.into_iter().skip(dialog.detail_offset.min(detail_limit)).take(detail_rows);
    let page = height.saturating_sub(details.len() + bottom.len() + 3).clamp(1, 18);
    let start = dialog.selected.saturating_sub(page - 1);
    let mut lines = vec![Line::styled(
        row_line("   ", labels.key, labels.values, labels.reason, labels.summary),
        Style::new().fg(Color::Cyan),
    )];
    lines.extend(rows.iter().enumerate().skip(start).take(page).map(|(index, row)| {
        let mark = if dialog.marked[index] { "[x]" } else { "[ ]" };
        let line = Line::raw(row_line(
            mark,
            &row.key,
            &i18n::point_suggest_values(row.current, row.points),
            &reason(row),
            &crate::output::sanitize_terminal(&row.summary),
        ));
        if index == dialog.selected {
            line.style(Style::new().add_modifier(Modifier::REVERSED))
        } else {
            line
        }
    }));
    lines.extend(details);
    lines.extend(bottom);
    let height = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX);
    draw_modal_content(frame, labels.title, lines, width, height);
}

fn draw_modal_content(frame: &mut Frame<'_>, title: &str, lines: Vec<Line<'_>>, width: u16, height: u16) {
    let area = centered(frame.area(), width, height);
    frame.render_widget(Clear, area);
    // A full-width character just left of the window spills into its first column and would hide
    // the left border, so blank such characters.
    if area.x > 0 {
        let buffer = frame.buffer_mut();
        for y in area.top()..area.bottom() {
            let cell = &mut buffer[(area.x - 1, y)];
            if unicode_width::UnicodeWidthStr::width(cell.symbol()) > 1 {
                cell.set_symbol(" ");
            }
        }
    }
    frame.render_widget(
        Paragraph::new(lines)
            .block(Block::new().borders(Borders::ALL).title(terminal_title(format!(" {title} "))))
            .alignment(Alignment::Left),
        area,
    );
}

fn group_modal_width(frame: &Frame<'_>, title: &str, lines: &[String]) -> u16 {
    let width = lines
        .iter()
        .map(|line| terminal_title(line).width())
        .chain([title.width()])
        .max()
        .unwrap_or(0);
    u16::try_from(width + 4).unwrap_or(u16::MAX).max(56).min(frame.area().width)
}

fn group_modal_lines(line: &str, width: usize) -> Vec<Line<'static>> {
    terminal_title(line)
        .split('\n')
        .flat_map(|line| {
            if line.is_empty() {
                vec![Line::default()]
            } else {
                wrap_help_text(line, width).into_iter().map(|part| Line::raw(part.to_owned())).collect()
            }
        })
        .collect()
}

fn draw_group_result(frame: &mut Frame<'_>, lang: Lang, retry: &GroupRetry) {
    use i18n::{LedgerSprintText as Text, ledger_sprint_text as text};

    let (title, messages) = retry.render(lang);
    let width = group_modal_width(frame, &title, &messages);
    let body: Vec<_> = messages
        .iter()
        .flat_map(|line| group_modal_lines(line, usize::from(width.saturating_sub(2))))
        .collect();
    let visible = usize::from(frame.area().height.saturating_sub(4)).max(1);
    let scrolls = body.len() > visible;
    let visible = visible.saturating_sub(usize::from(scrolls && visible > 1));
    let offset = retry.scroll().set_viewport(body.len(), visible);
    let mut lines: Vec<_> = body.into_iter().skip(offset).take(visible).collect();
    if scrolls && frame.area().height > 4 {
        lines.push(Line::styled(text(lang, Text::ScrollResult), Style::new().fg(Color::Gray)));
    }
    let height = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX);
    draw_modal_content(frame, &title, lines, width, height);
}

const HELP_HEADING: Style = Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD);
const HELP_USAGE: Style = Style::new().fg(Color::Green);

fn draw_help(frame: &mut Frame<'_>, app: &App, labels: &i18n::TuiLabels, dialog: &HelpDialog) {
    let modal_width = frame.area().width.saturating_sub(2).min(102);
    let width = usize::from(modal_width.saturating_sub(2));
    if width == 0 {
        return;
    }
    let tab = match dialog.page {
        HelpPage::Keys => Some(help_tabs(labels.keys_heading, labels.commands_heading, true)),
        HelpPage::Commands => Some(help_tabs(labels.keys_heading, labels.commands_heading, false)),
        HelpPage::Command(_) => None,
    };
    let body = match dialog.page {
        HelpPage::Keys => help_key_lines(app, labels, width),
        HelpPage::Commands => help_command_lines(app, width),
        HelpPage::Command(id) => command_help_lines(app, labels, id, width),
    };
    let chrome_rows = 2 + usize::from(tab.is_some());
    let available_rows = usize::from(frame.area().height).saturating_sub(chrome_rows);
    let mut footer = help_footer(app, tab.is_some(), width, body.len(), false);
    if body.len() + footer.len() > available_rows {
        footer = help_footer(app, tab.is_some(), width, body.len(), true);
    }
    footer.truncate(available_rows.saturating_sub(1));
    let visible = body.len().min(available_rows.saturating_sub(footer.len()));
    let offset = dialog.scroll().set_viewport(body.len(), visible);
    let position = format!("{}-{}/{}", offset + 1, offset + visible, body.len());
    let mut lines: Vec<_> = tab.into_iter().collect();
    lines.extend(body.into_iter().skip(offset).take(visible));
    lines.extend(
        footer
            .into_iter()
            .map(|line| Line::styled(line.replace("{position}", &position), Style::new().fg(Color::Gray))),
    );
    let height = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX);
    draw_modal_content(frame, labels.key_help, lines, modal_width, height);
}

fn help_tabs(keys: &str, commands: &str, keys_selected: bool) -> Line<'static> {
    let tab = |label: &str, selected| {
        if selected {
            Span::styled(format!("[{label}]"), HELP_HEADING.add_modifier(Modifier::REVERSED))
        } else {
            Span::raw(label.to_owned())
        }
    };
    Line::from(vec![tab(keys, keys_selected), Span::raw("  "), tab(commands, !keys_selected)])
}

fn help_footer(app: &App, tabs: bool, width: usize, total: usize, overflow: bool) -> Vec<String> {
    let (page, scroll, close) = match app.lang {
        Lang::En => ("Page", "Scroll", "Close"),
        Lang::Ja => ("切替", "スクロール", "閉じる"),
    };
    let mut parts = Vec::new();
    if tabs {
        parts.push(i18n::tui_key_hint(&format!("Tab/Shift+Tab ←→/hl {page}"), app.keymap()));
    }
    if overflow {
        parts.push(i18n::tui_key_hint(&format!("↑↓/jk g/G Ctrl+d/u {scroll} {{position}}"), app.keymap()));
    }
    let close = format!("Esc/q {close}");
    parts.push(close.clone());
    let single_row = parts.join(" ");
    // Reserve space for the widest range so scrolling cannot change the footer height.
    let longest_range = format!("{total}-{total}/{total}");
    let fits = |line: &str| line.replace("{position}", &longest_range).width() <= width;
    if fits(&single_row) {
        return vec![single_row];
    }
    let compact = single_row.replace("Ctrl+d/u", "^d/^u");
    if fits(&compact) {
        return vec![compact];
    }
    if !overflow {
        return parts;
    }
    let scroll_index = usize::from(tabs);
    let mut scroll_line = parts[scroll_index].replace("Ctrl+d/u", "^d/^u");
    if !fits(&scroll_line) {
        scroll_line = scroll_line.replace(&format!(" {scroll}"), "");
    }
    if tabs {
        vec![format!("{}  Esc/q", parts[0]), scroll_line]
    } else {
        vec![scroll_line, close]
    }
}

/// The current screen's keys, followed by movement and shared keys.
fn help_key_lines(app: &App, labels: &i18n::TuiLabels, width: usize) -> Vec<Line<'static>> {
    let screen = screen_help_groups(app, labels)
        .iter()
        .copied()
        .filter(|(heading, pairs)| !heading.is_empty() || !pairs.is_empty())
        .collect::<Vec<_>>();
    let settings = app.screen() == Screen::Settings;
    let mut shared = if settings { Vec::new() } else { labels.screen_switch_help.to_vec() };
    shared.extend(
        shared_pairs(app, labels, labels.shared_help)
            .into_iter()
            .filter(|(key, _)| !matches!(*key, "Tab" | "L" | "A")),
    );
    let movement = if app.is_detail() {
        labels.detail_movement_help
    } else {
        labels.movement_help
    };
    let mut common: Vec<HelpGroup<'_>> = Vec::new();
    if !settings {
        common.push((labels.movement_heading, movement));
    }
    common.push((labels.shared_heading, &shared));
    let heading_width = screen
        .iter()
        .chain(&common)
        .map(|(heading, _)| heading.width())
        .max()
        .unwrap_or(0)
        .min(width / 2);
    let mut lines = Vec::new();
    for (heading, pairs) in &screen {
        lines.extend(help_section_lines(app, heading, pairs, heading_width, width));
    }
    lines.push(Line::default());
    for (heading, pairs) in &common {
        lines.extend(help_section_lines(app, heading, pairs, heading_width, width));
    }
    if settings {
        lines.extend([
            Line::default(),
            Line::styled(if app.lang == Lang::Ja { "起票設定" } else { "Create settings" }, HELP_HEADING),
        ]);
        for note in i18n::tui_settings_help_notes(app.lang) {
            lines.extend(help_note_lines(note, width));
        }
    }
    lines
}

fn help_command_lines(app: &App, width: usize) -> Vec<Line<'static>> {
    let current = command_screen(app.screen());
    let mut specs: Vec<_> = command::COMMANDS.iter().filter(|spec| spec.screens.contains(&current)).collect();
    specs.sort_by_key(|spec| spec.group);
    let settings_note = (app.screen() == Screen::Settings).then_some((
        ":set default-start/-due VALUE",
        if app.lang == Lang::Ja {
            "選択中の保存先を変更"
        } else {
            "edit selected destination"
        },
    ));
    let entries: Vec<_> = specs
        .into_iter()
        .map(|spec| (spec, command_usage(spec), i18n::tui_command_description(app.lang, spec.name)))
        .collect();
    let usage_width = entries
        .iter()
        .map(|(_, usage, _)| usage.width())
        .chain(settings_note.map(|(usage, _)| usage.width()))
        .max()
        .unwrap_or(0)
        .min(width / 2);
    let mut lines = Vec::new();
    let mut current_heading = None;
    for (spec, usage, description) in entries {
        let heading = spec.group.heading(app.lang);
        if current_heading != Some(heading) {
            if current_heading.is_some() {
                lines.push(Line::default());
            }
            lines.push(Line::styled(heading, HELP_HEADING));
            current_heading = Some(heading);
        }
        lines.extend(command_entry_lines(&usage, description, usage_width, width));
        if spec.id == CommandId::Set
            && let Some((usage, description)) = settings_note
        {
            lines.extend(command_entry_lines(usage, description, usage_width, width));
        }
    }
    lines
}

fn command_usage(spec: &CommandSpec) -> String {
    let mut usage = format!(":{}", spec.usage);
    if !spec.aliases.is_empty() {
        let aliases = spec.aliases.join(", :");
        usage.push_str(&format!(" (:{aliases})"));
    }
    usage
}

fn command_entry_lines(usage: &str, description: &str, usage_width: usize, width: usize) -> Vec<Line<'static>> {
    let description_column = (usage_width + 2).min(width);
    let usages = wrap_help_text(usage, usage_width);
    let descriptions = wrap_help_text(description, width - description_column);
    (0..usages.len().max(descriptions.len()))
        .map(|row| {
            Line::from(vec![
                Span::styled(pad_to_width(usages.get(row).copied().unwrap_or(""), description_column), HELP_USAGE),
                Span::raw(descriptions.get(row).copied().unwrap_or("").to_owned()),
            ])
        })
        .collect()
}

fn command_help_lines(app: &App, labels: &i18n::TuiLabels, id: CommandId, width: usize) -> Vec<Line<'static>> {
    let spec = command::COMMANDS.iter().find(|spec| spec.id == id).expect("registered help command");
    let usage = command_usage(spec);
    let description = i18n::tui_command_description(app.lang, spec.name);
    let mut lines = vec![Line::styled(labels.commands_heading, HELP_HEADING)];
    lines.extend(command_entry_lines(&usage, description, usage.width().min(width / 2), width));
    if id == CommandId::Create {
        lines.extend([
            Line::default(),
            Line::styled(if app.lang == Lang::Ja { "動作" } else { "Behavior" }, HELP_HEADING),
        ]);
        for note in i18n::tui_create_help_notes(app.lang) {
            lines.extend(help_note_lines(note, width));
        }
    }
    lines
}

fn help_note_lines(note: &str, width: usize) -> impl Iterator<Item = Line<'static>> {
    wrap_help_text(note, width.saturating_sub(2))
        .into_iter()
        .enumerate()
        .map(|(row, text)| Line::raw(format!("{}{text}", if row == 0 { "• " } else { "  " })))
}

/// Wrap at spaces where possible, also breaking words (including unspaced Japanese text)
/// that cannot fit on a single row. Width and indentation are in terminal cells.
fn wrap_help_text(mut text: &str, width: usize) -> Vec<&str> {
    let mut lines = Vec::new();
    while !text.is_empty() {
        let mut used = 0;
        let mut space = None;
        let mut end = text.len();
        for (index, ch) in text.char_indices() {
            if ch.is_whitespace() && index > 0 {
                space = Some(index);
            }
            used += ch.width().unwrap_or(0);
            if used > width.max(1) {
                end = space.unwrap_or(if index > 0 { index } else { ch.len_utf8() });
                break;
            }
        }
        let (line, rest) = text.split_at(end);
        lines.push(line.trim_end());
        text = rest.trim_start();
    }
    lines
}

fn help_section_lines(app: &App, heading: &'static str, pairs: &[i18n::KeyHelpPair], heading_width: usize, width: usize) -> Vec<Line<'static>> {
    let heading_style = Style::new().fg(Color::DarkGray).add_modifier(Modifier::BOLD);
    let key_style = Style::new().fg(Color::Gray).add_modifier(Modifier::REVERSED | Modifier::BOLD);
    let mut lines = Vec::new();
    let heading_width = heading_width.max(heading.width());
    let mut spans = vec![Span::styled(pad_to_width(heading, heading_width), heading_style)];
    let mut used = heading_width;
    for &(key, description) in pairs {
        let key = i18n::tui_key_hint(key, app.keymap());
        let pair_width = key.width() + description.width() + 3;
        if used > heading_width && used + pair_width > width {
            lines.push(Line::from(std::mem::take(&mut spans)));
            used = heading_width;
        }
        if heading_width + pair_width <= width {
            if spans.is_empty() {
                spans.push(Span::raw(" ".repeat(heading_width)));
            }
            spans.extend([Span::raw("  "), Span::styled(key, key_style), Span::raw(format!(" {description}"))]);
            used += pair_width;
        } else {
            if !spans.is_empty() {
                lines.push(Line::from(std::mem::take(&mut spans)));
            }
            lines.extend(help_key_pair_lines(&key, description, width, key_style));
        }
    }
    if !spans.is_empty() {
        lines.push(Line::from(spans));
    }
    lines
}

fn help_key_pair_lines(key: &str, description: &str, width: usize, key_style: Style) -> Vec<Line<'static>> {
    let indent = 2;
    let key_width = key.width();
    if indent + key_width + 1 >= width {
        return wrap_help_text(key, width)
            .into_iter()
            .map(|part| Line::styled(part.to_owned(), key_style))
            .chain(wrap_help_text(description, width).into_iter().map(|part| Line::raw(part.to_owned())))
            .collect();
    }
    let description_column = indent + key_width + 1;
    wrap_help_text(description, width - description_column)
        .into_iter()
        .enumerate()
        .map(|(row, part)| {
            if row == 0 {
                Line::from(vec![
                    Span::raw("  "),
                    Span::styled(key.to_owned(), key_style),
                    Span::raw(format!(" {part}")),
                ])
            } else {
                Line::raw(format!("{}{part}", " ".repeat(description_column)))
            }
        })
        .collect()
}

fn modal_field(label: &str, value: &str, active: bool) -> Line<'static> {
    Line::raw(format!("{} {label}: {value}", if active { ">" } else { " " }))
}

fn create_modal_lines(
    dialog: &CreateDialog,
    labels: &i18n::TuiLabels,
    lang: Lang,
    frame_height: u16,
    rule_points: Option<f64>,
) -> (&'static str, Vec<Line<'static>>) {
    let issue_labels = i18n::issue_labels(lang);
    let points_line = |active| {
        let value = if let Some(points) = rule_points {
            Span::styled(i18n::point_rule_preview(lang, points), Style::new().fg(Color::DarkGray))
        } else {
            Span::raw(if dialog.points_input.is_empty() {
                labels.none.to_owned()
            } else {
                dialog.points_input.clone()
            })
        };
        let prefix = if active {
            "> "
        } else if dialog.view == CreateView::Form {
            "  "
        } else {
            ""
        };
        Line::from(vec![Span::raw(format!("{prefix}{}: ", issue_labels.points)), value])
    };
    if dialog.view == CreateView::Confirm {
        let parent = if dialog.parent.is_empty() {
            labels.none.to_owned()
        } else if let Some(summary) = &dialog.parent_summary {
            format!("{}  {summary}", dialog.parent)
        } else {
            dialog.parent.clone()
        };
        let mut lines = vec![
            Line::raw(format!("{}: {}", labels.create_ledger, dialog.ledger.as_deref().unwrap_or(labels.none))),
            Line::raw(format!("{}: {}", labels.create_project, dialog.project)),
            Line::raw(format!("{}: {}", issue_labels.issue_type, dialog.issue_type().name)),
            Line::raw(format!("{}: {}", issue_labels.priority, dialog.priority().unwrap_or(labels.none))),
            Line::raw(format!("{}: {}", labels.summary, dialog.summary)),
            Line::raw(format!("{}: {parent}", labels.parent)),
            Line::raw(format!(
                "{}: {}",
                issue_labels.start,
                if dialog.start.is_empty() { labels.none } else { &dialog.start }
            )),
            Line::raw(format!(
                "{}: {}",
                issue_labels.due,
                if dialog.due.is_empty() { labels.none } else { &dialog.due }
            )),
            points_line(false),
            Line::raw(format!(
                "{}: {}",
                issue_labels.description,
                create_description_summary(dialog, labels, lang)
            )),
        ];
        if let Some(draft) = &dialog.duplicate {
            let tags = if draft.labels.is_empty() {
                labels.none.to_owned()
            } else {
                draft.labels.join(", ")
            };
            lines.push(Line::raw(format!("{}: {tags}", issue_labels.labels)));
        }
        lines.push(Line::styled(labels.create_confirm_hint, Style::new().fg(Color::DarkGray)));
        return (labels.create_confirm, lines);
    }

    let hint = match dialog.field {
        CreateField::Type => labels.create_type_hint,
        CreateField::Priority => labels.create_priority_hint,
        CreateField::Parent if dialog.candidates_open => labels.create_parent_hint,
        CreateField::Description => labels.create_description_hint,
        _ => labels.create_hint,
    };
    let hint_lines = filter_hint_lines(hint, 74);
    let mut lines = vec![
        modal_field(labels.summary, &dialog.summary, dialog.field == CreateField::Summary),
        modal_field(issue_labels.issue_type, &dialog.issue_type().name, dialog.field == CreateField::Type),
        modal_field(
            issue_labels.priority,
            dialog.priority().unwrap_or(labels.none),
            dialog.field == CreateField::Priority,
        ),
        modal_field(labels.parent, &dialog.parent, dialog.field == CreateField::Parent),
    ];
    if dialog.field == CreateField::Parent && dialog.candidates_open {
        let choices = dialog.filtered_candidate_indices();
        let fixed_lines = 8 + dialog.warnings.len() + hint_lines.len();
        let visible = usize::from(frame_height.saturating_sub(u16::try_from(fixed_lines + 2).unwrap_or(u16::MAX))).min(8);
        let offset = choice_offset(dialog.candidate_selected, choices.len(), visible.max(1));
        if choices.is_empty() {
            lines.push(Line::styled(labels.no_matches, Style::new().fg(Color::DarkGray)));
        } else {
            lines.extend(choices.iter().enumerate().skip(offset).take(visible).map(|(row, index)| {
                let candidate = &dialog.candidates[*index];
                let text = truncate_to_width(
                    &format!(
                        "{} {}  {}",
                        if row == dialog.candidate_selected { ">" } else { " " },
                        candidate.key,
                        candidate.summary
                    ),
                    74,
                );
                let line = Line::raw(text);
                if row == dialog.candidate_selected {
                    line.style(Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD))
                } else {
                    line
                }
            }));
        }
    }
    lines.push(modal_field(issue_labels.start, &dialog.start, dialog.field == CreateField::Start));
    lines.push(modal_field(issue_labels.due, &dialog.due, dialog.field == CreateField::Due));
    lines.push(points_line(dialog.field == CreateField::Points));
    lines.push(modal_field(
        issue_labels.description,
        &create_description_summary(dialog, labels, lang),
        dialog.field == CreateField::Description,
    ));
    lines.extend(
        dialog
            .warnings
            .iter()
            .map(|warning| Line::styled(format!("! {}", warning.message), Style::new().fg(Color::Red))),
    );
    lines.extend(hint_lines);
    (labels.create, lines)
}

fn create_description_summary(dialog: &CreateDialog, labels: &i18n::TuiLabels, lang: Lang) -> String {
    if dialog.description.trim().is_empty() {
        return labels.none.to_owned();
    }
    let lines = dialog.description.lines().count().max(1);
    match (lang, lines, dialog.description_edited) {
        (Lang::En, 1, false) => "1 line · template".to_owned(),
        (Lang::En, 1, true) => "1 line · edited".to_owned(),
        (Lang::En, lines, false) => format!("{lines} lines · template"),
        (Lang::En, lines, true) => format!("{lines} lines · edited"),
        (Lang::Ja, lines, false) => format!("{lines} 行・テンプレート"),
        (Lang::Ja, lines, true) => format!("{lines} 行・編集済み"),
    }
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

fn display_time(value: &str) -> String {
    crate::output::local_time(value).unwrap_or_else(|_| value.to_owned())
}

#[cfg(test)]
mod list_row_style_tests {
    use super::*;

    #[test]
    fn done_issue_keeps_status_colour_even_when_due_today_or_overdue() {
        let done = status_style("done", false);
        assert_eq!(list_row_style("today", "done", false), done);
        assert_eq!(list_row_style("overdue", "done", false), done);
        assert_eq!(list_row_style("today", "done", true), done);
    }

    #[test]
    fn open_issue_due_today_or_overdue_is_highlighted() {
        assert_eq!(list_row_style("today", "new", false), Style::new().fg(Color::Yellow));
        assert_eq!(list_row_style("overdue", "indeterminate", true), Style::new().fg(Color::Red));
        assert_eq!(list_row_style("none", "indeterminate", false), status_style("indeterminate", false));
    }
}
