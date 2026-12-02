//! Shared JSON and human-readable output formatting.

use chrono::{DateTime, Local};
use serde::Serialize;

use crate::error::{AppError, AppResult};
use crate::i18n::{self, Lang};
use crate::store::issues::{IssueView, TransitionsView};
use crate::store::projects::{ProjectList, ProjectView};
use crate::store::query::{ListIssue, ListView, PickView, StatsView, TreeView};
use crate::store::sprints::{BurndownView, SprintList, SprintView};

pub fn json_line<T: Serialize>(value: &T) -> AppResult<String> {
    Ok(serde_json::to_string(value)?)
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
        issue.story_points.map(|value| value.to_string()).unwrap_or_else(|| "-".to_owned())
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
    lines.push(format!("{} | {} | {}", labels.name, labels.hierarchy, labels.aliases));
    lines.extend(
        project
            .issue_types
            .iter()
            .map(|issue_type| format!("{} | {} | {}", issue_type.name, issue_type.hierarchy, optional_join(&issue_type.aliases))),
    );
    lines.push(format!("{}:", labels.statuses));
    lines.push(format!("{} | {} | {} | {}", labels.name, labels.category, labels.position, labels.pinned));
    lines.extend(
        project
            .statuses
            .iter()
            .map(|status| format!("{} | {} | {} | {}", status.name, status.category, status.position, status.pinned)),
    );
    lines.push(format!("{}:", labels.transitions));
    lines.push(format!("{} | {} | {}", labels.from, labels.to, labels.transition_name));
    if project.transitions.is_empty() {
        lines.push("- | - | -".to_owned());
    } else {
        lines.extend(project.transitions.iter().map(|transition| {
            format!(
                "{} | {} | {}",
                optional(transition.from.as_deref()),
                transition.to,
                optional(transition.name.as_deref())
            )
        }));
    }
    lines.push(format!("{}:", labels.required_fields));
    lines.push(format!("{} | {}", labels.issue_type, labels.field));
    if project.required_fields.is_empty() {
        lines.push("- | -".to_owned());
    } else {
        lines.extend(
            project
                .required_fields
                .iter()
                .map(|required| format!("{} | {}", required.issue_type, required.field)),
        );
    }
    lines.join("\n")
}

pub fn projects(projects: &ProjectList, lang: Lang) -> String {
    let labels = i18n::project_labels(lang);
    let mut lines = vec![
        format!("{}:", labels.projects),
        format!("{} | {} | {}", labels.key, labels.name, labels.next_sequence),
    ];
    if projects.projects.is_empty() {
        lines.push("- | - | -".to_owned());
    } else {
        lines.extend(
            projects
                .projects
                .iter()
                .map(|project| format!("{} | {} | {}", project.key, project.name, project.next_seq)),
        );
    }
    lines.join("\n")
}

pub fn transitions(transitions: &TransitionsView, lang: Lang) -> String {
    let labels = i18n::project_labels(lang);
    let mut lines = vec![
        format!("{}  {}", transitions.key, transitions.current),
        format!("{}:", labels.transitions),
    ];
    lines.push(format!("{} | {} | {}", labels.statuses, labels.category, labels.transition_name));
    if transitions.available.is_empty() {
        lines.push("- | - | -".to_owned());
    } else {
        lines.extend(transitions.available.iter().map(|transition| {
            format!(
                "{} | {} | {}",
                transition.status,
                transition.category,
                optional(transition.name.as_deref())
            )
        }));
    }
    lines.join("\n")
}

pub fn list(list: &ListView, lang: Lang) -> String {
    let labels = i18n::query_labels(lang);
    let mut lines = vec![format!(
        "{} | {} | {} | {} | {} | {}",
        labels.key, labels.issue_type, labels.status, labels.priority, labels.due, labels.summary
    )];
    if list.issues.is_empty() {
        lines.push("- | - | - | - | - | -".to_owned());
    } else {
        lines.extend(list.issues.iter().map(|issue| issue_row(issue, lang)));
    }
    lines.join("\n")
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
    [
        format!("{} | {}", labels.category, labels.count),
        format!("new | {}", stats.by_category.new),
        format!("indeterminate | {}", stats.by_category.indeterminate),
        format!("done | {}", stats.by_category.done),
        format!("{} | {}", labels.pinned_open, stats.pinned_open),
        format!("{} | {}", labels.due_open, stats.due_open),
    ]
    .join("\n")
}

pub fn pick(pick: &PickView, lang: Lang) -> String {
    let labels = i18n::query_labels(lang);
    let mut lines = vec![format!(
        "{} | {} | {} | {} | {}",
        labels.key, labels.issue_type, labels.status, labels.category, labels.summary
    )];
    if pick.issues.is_empty() {
        lines.push("- | - | - | - | -".to_owned());
    } else {
        lines.extend(pick.issues.iter().map(|issue| {
            format!(
                "{} | {} | {} | {} | {}",
                issue.key, issue.issue_type, issue.status, issue.category, issue.summary
            )
        }));
    }
    lines.join("\n")
}

pub fn sprint(sprint: &SprintView, lang: Lang) -> String {
    let value = &sprint.sprint;
    let (project, state, start, end, goal, created, completed, days_left, issues) = match lang {
        Lang::En => ("Project", "State", "Start", "End", "Goal", "Created", "Completed", "Days left", "Issues"),
        Lang::Ja => ("プロジェクト", "状態", "開始日", "終了日", "ゴール", "作成", "完了", "残り日数", "課題"),
    };
    let mut lines = vec![format!("{}  {}", value.id, value.name)];
    lines.push(format!(
        "{project} | {state} | {start} | {end} | {goal} | {created} | {completed} | {days_left}"
    ));
    lines.push(format!(
        "{} | {} | {} | {} | {} | {} | {} | {}",
        value.project,
        localized_sprint_state(lang, &value.state),
        optional(value.start.as_deref()),
        optional(value.end.as_deref()),
        if value.goal.is_empty() { "-" } else { &value.goal },
        value.created,
        optional(value.completed.as_deref()),
        value.days_left.map_or_else(|| "-".to_owned(), |days| days.to_string())
    ));
    if let Some(values) = &sprint.issues {
        lines.push(format!("{issues}:"));
        lines.push(match lang {
            Lang::En => "Key | Type | Status | Summary".to_owned(),
            Lang::Ja => "キー | 種別 | ステータス | 件名".to_owned(),
        });
        if values.is_empty() {
            lines.push("- | - | - | -".to_owned());
        } else {
            lines.extend(
                values
                    .iter()
                    .map(|issue| format!("{} | {} | {} | {}", issue.key, issue.issue_type, issue.status, issue.summary)),
            );
        }
    }
    lines.join("\n")
}

pub fn sprints(sprints: &SprintList, lang: Lang) -> String {
    let mut lines = vec![match lang {
        Lang::En => "ID | Name | State | Start | End | Goal".to_owned(),
        Lang::Ja => "ID | 名前 | 状態 | 開始日 | 終了日 | ゴール".to_owned(),
    }];
    if sprints.sprints.is_empty() {
        lines.push("- | - | - | - | - | -".to_owned());
    } else {
        lines.extend(sprints.sprints.iter().map(|sprint| {
            format!(
                "{} | {} | {} | {} | {} | {}",
                sprint.id,
                sprint.name,
                localized_sprint_state(lang, &sprint.state),
                optional(sprint.start.as_deref()),
                optional(sprint.end.as_deref()),
                if sprint.goal.is_empty() { "-" } else { &sprint.goal }
            )
        }));
    }
    lines.join("\n")
}

pub fn burndown(burndown: &BurndownView, lang: Lang) -> String {
    let mut lines = vec![format!("{}  {}", burndown.sprint.id, burndown.sprint.name)];
    lines.push(match lang {
        Lang::En => "Date | Total | Done | Remaining | Added | Removed".to_owned(),
        Lang::Ja => "日付 | 全体 | 完了 | 残り | 追加 | 削除".to_owned(),
    });
    if burndown.days.is_empty() {
        lines.push("- | - | - | - | - | -".to_owned());
    } else {
        lines.extend(burndown.days.iter().map(|day| {
            format!(
                "{} | {} | {} | {} | {} | {}",
                day.date, day.total, day.done, day.remaining, day.added, day.removed
            )
        }));
    }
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
    format!(
        "{} | {} | {} | {} | {} | {}",
        issue.key,
        issue.issue_type,
        issue.status,
        optional(issue.priority.as_deref()),
        display_due(issue, lang),
        issue.summary
    )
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
