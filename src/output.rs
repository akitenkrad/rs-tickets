//! Shared JSON and human-readable output formatting.

use chrono::{DateTime, Local};
use serde::Serialize;

use crate::error::{AppError, AppResult};
use crate::i18n::{self, Lang};
use crate::store::issues::{IssueView, TransitionsView};
use crate::store::projects::{ProjectList, ProjectView};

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

fn local_time(value: &str) -> AppResult<String> {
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
