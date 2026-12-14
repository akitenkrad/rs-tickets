//! Shared JSON and human-readable output formatting.

use chrono::{DateTime, Local};
use serde::Serialize;

use crate::error::{AppError, AppResult};
use crate::i18n::{self, Lang};
use crate::obsidian::IssueNotes;
use crate::store::issues::{IssueView, TransitionsView};
use crate::store::projects::{ProjectList, ProjectView};
use crate::store::query::{ListIssue, ListView, PickView, StatsView, TreeView};
use crate::store::sprints::{BurndownView, SprintList, SprintView, VelocityView};

pub fn json_line<T: Serialize>(value: &T) -> AppResult<String> {
    Ok(serde_json::to_string(value)?)
}

/// Makes terminal control characters visible without changing ordinary Unicode text.
pub fn sanitize_terminal(value: &str) -> String {
    sanitize_terminal_with(value, false)
}

/// Makes terminal control characters visible while preserving human-readable line layout.
pub fn sanitize_terminal_text(value: &str) -> String {
    sanitize_terminal_with(value, true)
}

fn sanitize_terminal_with(value: &str, preserve_layout: bool) -> String {
    value
        .chars()
        .flat_map(|character| {
            if matches!(character, '\u{0}'..='\u{1f}' | '\u{7f}'..='\u{9f}') && !(preserve_layout && matches!(character, '\n' | '\t')) {
                character.escape_unicode().collect::<Vec<_>>()
            } else {
                vec![character]
            }
        })
        .collect()
}

/// Writes one human-readable line to stderr after making terminal controls visible.
pub fn human_stderr(value: &str) {
    eprintln!("{}", sanitize_terminal_text(value));
}

pub fn issue(issue: &IssueView, lang: Lang) -> AppResult<String> {
    let labels = i18n::issue_labels(lang);
    let mut lines = vec![format!("{}  {}", issue.key, issue.summary)];
    lines.push(format!("{}: {}", labels.issue_type, issue.issue_type));
    lines.push(format!("{}: {} ({})", labels.status, issue.status, issue.category));
    lines.push(format!("{}: {}", labels.priority, optional(issue.priority.as_deref())));
    lines.push(format!("{}: {}", labels.start, optional(issue.start.as_deref())));
    lines.push(format!("{}: {}", labels.due, optional(issue.due.as_deref())));
    lines.push(format!(
        "{}: {}",
        labels.points,
        issue.story_points.map(crate::text::format_points).unwrap_or_else(|| "-".to_owned())
    ));
    lines.push(format!(
        "{}: {}",
        labels.labels,
        if issue.labels.is_empty() {
            "-".to_owned()
        } else {
            issue.labels.join(", ")
        }
    ));
    lines.push(format!("{}: {}", labels.parent, optional(issue.parent.as_deref())));
    lines.push(format!("{}: {}", labels.created, local_time(&issue.created)?));
    lines.push(format!("{}: {}", labels.updated, local_time(&issue.updated)?));
    lines.push(format!("{}: {}", labels.resolved, optional_time(issue.resolved.as_deref())?));
    lines.push(format!("{}: {}", labels.version, issue.version));

    lines.push(format!("{}:", labels.links));
    if issue.links.is_empty() {
        lines.push("  -".to_owned());
    } else {
        lines.extend(issue.links.iter().map(|link| format!("  {} {}", link.verb, link.key)));
    }
    lines.push(format!("{}:", labels.description));
    lines.push(if issue.description.is_empty() {
        "-".to_owned()
    } else {
        issue.description.clone()
    });

    if let Some(comments) = &issue.comments {
        lines.push(format!("{}:", labels.comments));
        if comments.is_empty() {
            lines.push("  -".to_owned());
        } else {
            for comment in comments {
                lines.push(format!("{}  {}", local_time(&comment.created)?, comment.body));
            }
        }
    }
    if let Some(history) = &issue.history {
        lines.push(format!("{}:", labels.history));
        if history.is_empty() {
            lines.push("  -".to_owned());
        } else {
            for event in history {
                lines.push(format!(
                    "{}  {}  {}  {}  {} → {}",
                    local_time(&event.at)?,
                    event.actor,
                    event.kind,
                    optional(event.field.as_deref()),
                    optional(event.old.as_deref()),
                    optional(event.new.as_deref())
                ));
            }
        }
    }
    Ok(lines.join("\n"))
}

pub fn project(project: &ProjectView, lang: Lang) -> String {
    let labels = i18n::project_labels(lang);
    let mut lines = vec![format!("{}  {}", project.key, project.name), format!("{}:", labels.issue_types)];
    let mut rows = vec![vec![labels.name.to_owned(), labels.hierarchy.to_owned(), labels.aliases.to_owned()]];
    rows.extend(project.issue_types.iter().map(|issue_type| {
        vec![
            issue_type.name.clone(),
            issue_type.hierarchy.to_string(),
            optional_join(&issue_type.aliases),
        ]
    }));
    lines.extend(crate::text::format_table(&rows));
    lines.push(format!("{}:", labels.statuses));
    let mut rows = vec![vec![
        labels.name.to_owned(),
        labels.category.to_owned(),
        labels.position.to_owned(),
        labels.pinned.to_owned(),
    ]];
    rows.extend(project.statuses.iter().map(|status| {
        vec![
            status.name.clone(),
            status.category.clone(),
            status.position.to_string(),
            status.pinned.to_string(),
        ]
    }));
    lines.extend(crate::text::format_table(&rows));
    lines.push(match lang {
        Lang::En => "Priorities:".to_owned(),
        Lang::Ja => "優先度：".to_owned(),
    });
    let mut rows = vec![vec![labels.name.to_owned(), labels.position.to_owned()]];
    rows.extend(
        project
            .priorities
            .iter()
            .map(|priority| vec![priority.name.clone(), priority.position.to_string()]),
    );
    if project.priorities.is_empty() {
        rows.push(vec!["-".into(), "-".into()]);
    }
    lines.extend(crate::text::format_table(&rows));
    lines.push(format!("{}:", labels.transitions));
    let mut rows = vec![vec![labels.from.to_owned(), labels.to.to_owned(), labels.transition_name.to_owned()]];
    rows.extend(project.transitions.iter().map(|transition| {
        vec![
            optional(transition.from.as_deref()).to_owned(),
            transition.to.clone(),
            optional(transition.name.as_deref()).to_owned(),
        ]
    }));
    if project.transitions.is_empty() {
        rows.push(vec!["-".into(), "-".into(), "-".into()]);
    }
    lines.extend(crate::text::format_table(&rows));
    lines.push(format!("{}:", labels.required_fields));
    let mut rows = vec![vec![labels.issue_type.to_owned(), labels.field.to_owned()]];
    rows.extend(
        project
            .required_fields
            .iter()
            .map(|required| vec![required.issue_type.clone(), required.field.clone()]),
    );
    if project.required_fields.is_empty() {
        rows.push(vec!["-".into(), "-".into()]);
    }
    lines.extend(crate::text::format_table(&rows));
    lines.join("\n")
}

pub fn projects(projects: &ProjectList, lang: Lang) -> String {
    let labels = i18n::project_labels(lang);
    let mut lines = vec![format!("{}:", labels.projects)];
    let mut rows = vec![vec![labels.key.to_owned(), labels.name.to_owned(), labels.next_sequence.to_owned()]];
    if projects.projects.is_empty() {
        rows.push(vec!["-".into(), "-".into(), "-".into()]);
    } else {
        rows.extend(
            projects
                .projects
                .iter()
                .map(|project| vec![project.key.clone(), project.name.clone(), project.next_seq.to_string()]),
        );
    }
    lines.extend(crate::text::format_table(&rows));
    lines.join("\n")
}

pub fn transitions(transitions: &TransitionsView, lang: Lang) -> String {
    let labels = i18n::project_labels(lang);
    let mut lines = vec![
        format!("{}  {}", transitions.key, transitions.current),
        format!("{}:", labels.transitions),
    ];
    let mut rows = vec![vec![
        labels.statuses.to_owned(),
        labels.category.to_owned(),
        labels.transition_name.to_owned(),
    ]];
    if transitions.available.is_empty() {
        rows.push(vec!["-".into(), "-".into(), "-".into()]);
    } else {
        rows.extend(transitions.available.iter().map(|transition| {
            vec![
                transition.status.clone(),
                transition.category.clone(),
                optional(transition.name.as_deref()).to_owned(),
            ]
        }));
    }
    lines.extend(crate::text::format_table(&rows));
    lines.join("\n")
}

pub fn list(list: &ListView, lang: Lang) -> String {
    let labels = i18n::query_labels(lang);
    let mut rows = vec![vec![
        labels.key.to_owned(),
        labels.issue_type.to_owned(),
        labels.status.to_owned(),
        labels.priority.to_owned(),
        labels.due.to_owned(),
        labels.summary.to_owned(),
    ]];
    if list.issues.is_empty() {
        rows.push(vec!["-".into(), "-".into(), "-".into(), "-".into(), "-".into(), "-".into()]);
    } else {
        rows.extend(list.issues.iter().map(|issue| issue_cells(issue, lang)));
    }
    crate::text::format_table(&rows).join("\n")
}

pub fn tree(tree: &TreeView, lang: Lang) -> String {
    let labels = i18n::query_labels(lang);
    let mut lines = Vec::new();
    for group in &tree.groups {
        let title = group
            .epic
            .as_ref()
            .map_or_else(|| labels.no_epic.to_owned(), |epic| format!("{}  {}", epic.key, epic.summary));
        lines.push(format!("{title}  {}: {}/{}", labels.progress, group.stats.done, group.stats.total));
        for task in &group.tasks {
            lines.push(format!("  {}", issue_row(&task.issue, lang)));
            for subtask in &task.subtasks {
                lines.push(format!("    {}", issue_row(subtask, lang)));
            }
            if !task.subtasks.is_empty() {
                lines.push(format!(
                    "    {}: {}/{}",
                    labels.progress, task.subtask_progress.done, task.subtask_progress.total
                ));
            }
        }
    }
    if lines.is_empty() { "-".to_owned() } else { lines.join("\n") }
}

pub fn stats(stats: &StatsView, lang: Lang) -> String {
    let labels = i18n::query_labels(lang);
    crate::text::format_table(&[
        vec![labels.category.to_owned(), labels.count.to_owned()],
        vec!["new".into(), stats.by_category.new.to_string()],
        vec!["indeterminate".into(), stats.by_category.indeterminate.to_string()],
        vec!["done".into(), stats.by_category.done.to_string()],
        vec![labels.pinned_open.to_owned(), stats.pinned_open.to_string()],
        vec![labels.due_open.to_owned(), stats.due_open.to_string()],
    ])
    .join("\n")
}

pub fn pick(pick: &PickView, lang: Lang) -> String {
    let labels = i18n::query_labels(lang);
    let mut rows = vec![vec![
        labels.key.to_owned(),
        labels.issue_type.to_owned(),
        labels.status.to_owned(),
        labels.category.to_owned(),
        labels.summary.to_owned(),
    ]];
    if pick.issues.is_empty() {
        rows.push(vec!["-".into(), "-".into(), "-".into(), "-".into(), "-".into()]);
    } else {
        rows.extend(pick.issues.iter().map(|issue| {
            vec![
                issue.key.clone(),
                issue.issue_type.clone(),
                issue.status.clone(),
                issue.category.clone(),
                issue.summary.clone(),
            ]
        }));
    }
    crate::text::format_table(&rows).join("\n")
}

/// The sprint's number, or `12~xxxx` while another sprint keeps the number (05 §6.2).
fn sprint_label(sprint: &crate::store::sprints::SprintData) -> String {
    sprint.provisional_id.clone().unwrap_or_else(|| sprint.id.to_string())
}

pub fn sprint(sprint: &SprintView, lang: Lang) -> String {
    let value = &sprint.sprint;
    let (project, state, start, end, goal, created, completed, days_left, issues) = match lang {
        Lang::En => ("Project", "State", "Start", "End", "Goal", "Created", "Completed", "Days left", "Issues"),
        Lang::Ja => ("プロジェクト", "状態", "開始日", "終了日", "ゴール", "作成", "完了", "残り日数", "課題"),
    };
    let mut lines = vec![format!("{}  {}", sprint_label(value), value.name)];
    lines.extend(crate::text::format_table(&[
        vec![
            project.into(),
            state.into(),
            start.into(),
            end.into(),
            goal.into(),
            created.into(),
            completed.into(),
            days_left.into(),
        ],
        vec![
            value.project.clone(),
            localized_sprint_state(lang, &value.state).to_owned(),
            optional(value.start.as_deref()).to_owned(),
            optional(value.end.as_deref()).to_owned(),
            if value.goal.is_empty() { "-".to_owned() } else { value.goal.clone() },
            value.created.clone(),
            optional(value.completed.as_deref()).to_owned(),
            value.days_left.map_or_else(|| "-".to_owned(), |days| days.to_string()),
        ],
    ]));
    if let Some(values) = &sprint.issues {
        lines.push(format!("{issues}:"));
        let mut rows = vec![match lang {
            Lang::En => vec!["Key".into(), "Type".into(), "Status".into(), "Summary".into()],
            Lang::Ja => vec!["キー".into(), "種別".into(), "ステータス".into(), "件名".into()],
        }];
        if values.is_empty() {
            rows.push(vec!["-".into(), "-".into(), "-".into(), "-".into()]);
        } else {
            rows.extend(
                values
                    .iter()
                    .map(|issue| vec![issue.key.clone(), issue.issue_type.clone(), issue.status.clone(), issue.summary.clone()]),
            );
        }
        lines.extend(crate::text::format_table(&rows));
    }
    lines.join("\n")
}

pub fn sprints(sprints: &SprintList, lang: Lang) -> String {
    let mut rows = vec![match lang {
        Lang::En => vec!["ID".into(), "Name".into(), "State".into(), "Start".into(), "End".into(), "Goal".into()],
        Lang::Ja => vec![
            "ID".into(),
            "名前".into(),
            "状態".into(),
            "開始日".into(),
            "終了日".into(),
            "ゴール".into(),
        ],
    }];
    if sprints.sprints.is_empty() {
        rows.push(vec!["-".into(), "-".into(), "-".into(), "-".into(), "-".into(), "-".into()]);
    } else {
        rows.extend(sprints.sprints.iter().map(|sprint| {
            vec![
                sprint_label(sprint),
                sprint.name.clone(),
                localized_sprint_state(lang, &sprint.state).to_owned(),
                optional(sprint.start.as_deref()).to_owned(),
                optional(sprint.end.as_deref()).to_owned(),
                if sprint.goal.is_empty() { "-".to_owned() } else { sprint.goal.clone() },
            ]
        }));
    }
    crate::text::format_table(&rows).join("\n")
}

pub fn velocity(velocity: &VelocityView, lang: Lang) -> String {
    let mut rows = vec![match lang {
        Lang::En => vec!["ID".into(), "Name".into(), "Completed".into(), "Points".into(), "Issues".into()],
        Lang::Ja => vec!["ID".into(), "名前".into(), "終了日時".into(), "完了ポイント".into(), "完了件数".into()],
    }];
    if velocity.sprints.is_empty() {
        rows.push(vec!["-".into(), "-".into(), "-".into(), "-".into(), "-".into()]);
    } else {
        rows.extend(velocity.sprints.iter().map(|sprint| {
            vec![
                sprint.id.to_string(),
                sprint.name.clone(),
                sprint.completed_at.clone(),
                crate::text::format_points(sprint.completed_points),
                sprint.completed_issues.to_string(),
            ]
        }));
    }
    let average = velocity
        .average_last_3
        .map_or_else(|| "—".to_owned(), crate::text::format_points_one_decimal);
    let mut lines = crate::text::format_table(&rows);
    lines.push(match lang {
        Lang::En => format!("Average (last 3): {average}"),
        Lang::Ja => format!("直近 3 件の平均: {average}"),
    });
    lines.join("\n")
}

pub fn notes(notes: &IssueNotes, lang: Lang) -> String {
    if notes.notes.is_empty() {
        return match lang {
            Lang::En => "No notes".to_owned(),
            Lang::Ja => "ノートがありません".to_owned(),
        };
    }
    let mut rows = vec![match lang {
        Lang::En => vec!["No.".into(), "Source".into(), "Path".into(), "URI".into()],
        Lang::Ja => vec!["番号".into(), "出所".into(), "パス".into(), "URI".into()],
    }];
    rows.extend(notes.notes.iter().enumerate().map(|(index, note)| {
        let source = match (lang, note.source) {
            (Lang::En, crate::obsidian::NoteSource::Description) => "description",
            (Lang::En, crate::obsidian::NoteSource::Frontmatter) => "frontmatter",
            (Lang::Ja, crate::obsidian::NoteSource::Description) => "説明欄",
            (Lang::Ja, crate::obsidian::NoteSource::Frontmatter) => "参照",
        };
        vec![
            (index + 1).to_string(),
            source.to_owned(),
            note.path.clone(),
            note.uri.clone().unwrap_or_else(|| "-".to_owned()),
        ]
    }));
    crate::text::format_table(&rows).join("\n")
}

pub fn burndown(burndown: &BurndownView, lang: Lang) -> String {
    let mut lines = vec![format!("{}  {}", sprint_label(&burndown.sprint), burndown.sprint.name)];
    let mut rows = vec![match lang {
        Lang::En => vec![
            "Date".into(),
            "Total".into(),
            "Done".into(),
            "Remaining".into(),
            "Added".into(),
            "Removed".into(),
        ],
        Lang::Ja => vec!["日付".into(), "全体".into(), "完了".into(), "残り".into(), "追加".into(), "削除".into()],
    }];
    if burndown.days.is_empty() {
        rows.push(vec!["-".into(), "-".into(), "-".into(), "-".into(), "-".into(), "-".into()]);
    } else {
        rows.extend(burndown.days.iter().map(|day| {
            vec![
                day.date.clone(),
                day.total.to_string(),
                day.done.to_string(),
                day.remaining.to_string(),
                day.added.to_string(),
                day.removed.to_string(),
            ]
        }));
    }
    lines.extend(crate::text::format_table(&rows));
    lines.join("\n")
}

fn localized_sprint_state(lang: Lang, state: &str) -> &str {
    match (lang, state) {
        (Lang::Ja, "future") => "開始前",
        (Lang::Ja, "active") => "進行中",
        (Lang::Ja, "closed") => "完了",
        _ => state,
    }
}

fn issue_row(issue: &ListIssue, lang: Lang) -> String {
    crate::text::format_table(&[issue_cells(issue, lang)]).remove(0)
}

fn issue_cells(issue: &ListIssue, lang: Lang) -> Vec<String> {
    vec![
        issue.key.clone(),
        issue.issue_type.clone(),
        issue.status.clone(),
        optional(issue.priority.as_deref()).to_owned(),
        display_due(issue, lang),
        issue.summary.clone(),
    ]
}

fn display_due(issue: &ListIssue, lang: Lang) -> String {
    let Some(due) = &issue.due else {
        return "-".to_owned();
    };
    match (lang, issue.due_state) {
        (Lang::En, "overdue") => format!("! {due} overdue"),
        (Lang::Ja, "overdue") => format!("! {due} 期限超過"),
        (Lang::En, "today") => format!("* {due} today"),
        (Lang::Ja, "today") => format!("* {due} 今日"),
        _ => due.clone(),
    }
}

pub(crate) fn local_time(value: &str) -> AppResult<String> {
    DateTime::parse_from_rfc3339(value)
        .map(|time| time.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string())
        .map_err(|error| AppError::Internal(format!("invalid stored timestamp {value}: {error}")))
}

fn optional_time(value: Option<&str>) -> AppResult<String> {
    value.map(local_time).transpose().map(|value| value.unwrap_or_else(|| "-".to_owned()))
}

fn optional(value: Option<&str>) -> &str {
    value.unwrap_or("-")
}

fn optional_join(values: &[String]) -> String {
    if values.is_empty() { "-".to_owned() } else { values.join(", ") }
}
