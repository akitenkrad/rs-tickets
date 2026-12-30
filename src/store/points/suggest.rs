//! Prepare and apply point suggestions. Preparing a plan only reads issue data.

mod estimator;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use rusqlite::{Connection, OpenFlags, OptionalExtension as _};
use serde::Serialize;

use super::super::Store;
use super::super::issues::EditIssueInput;
use super::super::projects::resolve_project_key;
use super::{child_points, local_rules, matching_points, total};
use crate::error::{AppError, AppResult};
use crate::i18n::{self, Lang};

pub(crate) use estimator::Cancellation;

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Source {
    Children,
    Rule,
    Estimate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Status {
    Suggested,
    Undecided,
    Failed,
    Applied,
    Skipped,
}

#[derive(Debug, Serialize)]
pub(crate) struct Suggestion {
    pub key: String,
    pub summary: String,
    pub current: Option<f64>,
    pub points: Option<f64>,
    pub source: Source,
    pub reason: String,
    pub status: Status,
    #[serde(skip)]
    version: i64,
    #[serde(skip)]
    hierarchy: i64,
    #[serde(skip)]
    uid: String,
}

#[derive(Serialize)]
pub(crate) struct Report {
    pub schema: &'static str,
    pub suggestions: Vec<Suggestion>,
}

pub(crate) struct Plan {
    report: Report,
    estimates: Vec<(usize, EstimateIssue)>,
    examples: BTreeMap<String, Vec<SiblingExample>>,
}

#[derive(Serialize)]
struct EstimateIssue {
    key: String,
    #[serde(rename = "type")]
    issue_type: String,
    summary: String,
    parent: Option<ParentContext>,
    description: String,
    description_truncated: bool,
    subtasks: Vec<String>,
}

#[derive(Serialize)]
struct ParentContext {
    key: String,
    summary: String,
}

#[derive(Serialize)]
struct SiblingExample {
    summary: String,
    points: f64,
}

impl Plan {
    pub(crate) fn open(database: &Path, keys: &[String], project: Option<&str>, limit: Option<usize>, estimate: bool, lang: Lang) -> AppResult<Self> {
        let connection = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        Self::prepare(&connection, database, keys, project, limit, estimate, lang)
    }

    fn prepare(
        connection: &Connection,
        database: &Path,
        keys: &[String],
        project: Option<&str>,
        limit: Option<usize>,
        estimate: bool,
        lang: Lang,
    ) -> AppResult<Self> {
        let transaction = connection.unchecked_transaction()?;
        let project = project.map(|key| resolve_project_key(&transaction, key)).transpose()?;
        let mut seen = BTreeSet::new();
        let candidates = if keys.is_empty() {
            transaction
                .prepare(
                    "SELECT i.key FROM issues i
                 JOIN issue_types t ON t.project_key = i.project_key AND t.name = i.issue_type
                 JOIN statuses s ON s.project_key = i.project_key AND s.name = i.status
                 WHERE t.hierarchy <= 0 AND i.archived_at IS NULL AND s.category != 'done'
                   AND i.story_points IS NULL AND (?1 IS NULL OR i.project_key = ?1)
                 ORDER BY i.project_key, i.seq",
                )?
                .query_map([&project], |row| row.get::<_, String>(0))?
                .take(limit.unwrap_or(usize::MAX))
                .collect::<Result<Vec<_>, _>>()?
        } else {
            let mut candidates = Vec::new();
            for key in keys {
                let key = super::resolve_issue_key(&transaction, key)?;
                if seen.insert(key.clone()) {
                    candidates.push(key);
                }
            }
            candidates
        };
        let rules = local_rules(database);
        let external = crate::config::point_suggest_external(database, lang)?;
        let mut plan = Self {
            report: Report {
                schema: "rs-tickets.points-suggest/v1",
                suggestions: Vec::new(),
            },
            estimates: Vec::new(),
            examples: BTreeMap::new(),
        };
        let mut candidate = transaction.prepare(
            "SELECT i.uid, i.project_key, i.issue_type, t.hierarchy, i.summary, i.parent_key,
                    i.story_points, i.version, i.description_md
             FROM issues i JOIN issue_types t ON t.project_key = i.project_key AND t.name = i.issue_type
             WHERE i.key = ?1",
        )?;
        let mut order = 0;
        for key in candidates {
            let (uid, issue_project, issue_type, hierarchy, summary, parent, current, version, description) = candidate.query_row([&key], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<f64>>(6)?,
                    row.get::<_, i64>(7)?,
                    row.get::<_, String>(8)?,
                ))
            })?;
            if hierarchy > 0 {
                return Err(AppError::Invalid(i18n::point_suggest_hierarchy(lang, &key)));
            }
            if project.as_ref().is_some_and(|project| *project != issue_project) || limit.is_some_and(|limit| order >= limit) {
                continue;
            }
            order += 1;
            let has_children = hierarchy == 0
                && transaction.query_row("SELECT EXISTS(SELECT 1 FROM issues WHERE parent_key = ?1)", [&key], |row| {
                    row.get::<_, bool>(0)
                })?;
            let (source, points, reason) = if has_children {
                let points = total(&child_points(&transaction, &key)?);
                let reason = if points.is_none() && !external {
                    i18n::point_suggest_external_blocked(lang)
                } else {
                    i18n::point_suggest_children(lang, points.is_some())
                };
                (Source::Children, points, reason)
            } else if let Some(points) = matching_points(&transaction, &rules, &issue_project, &issue_type, &summary, parent.as_deref()) {
                (Source::Rule, Some(points), i18n::point_suggest_rule(lang))
            } else if !external {
                (Source::Estimate, None, i18n::point_suggest_external_blocked(lang))
            } else if estimate {
                plan.estimates.push((
                    plan.report.suggestions.len(),
                    EstimateIssue::load(&transaction, &key, issue_type, &summary, parent.as_deref(), &description)?,
                ));
                (Source::Estimate, None, i18n::point_suggest_no_answer(lang))
            } else {
                continue;
            };
            plan.report.suggestions.push(Suggestion {
                key,
                summary,
                current,
                points,
                source,
                reason: reason.to_owned(),
                status: if points.is_some() { Status::Suggested } else { Status::Undecided },
                version,
                hierarchy,
                uid,
            });
        }
        plan.examples = sibling_examples(&transaction, &plan.estimates)?;
        drop(candidate);
        transaction.commit()?;
        Ok(plan)
    }

    pub(crate) fn count(&self) -> usize {
        self.report.suggestions.len()
    }

    pub(crate) fn run(mut self, database: &Path, cancellation: &Cancellation, lang: Lang, announce: bool) -> AppResult<Report> {
        if !self.estimates.is_empty() {
            estimator::estimate(
                database,
                &self.estimates,
                &self.examples,
                &mut self.report.suggestions,
                cancellation,
                lang,
                announce,
            )?;
        }
        Ok(self.report)
    }
}

impl EstimateIssue {
    fn load(connection: &Connection, key: &str, issue_type: String, summary: &str, parent: Option<&str>, description: &str) -> AppResult<Self> {
        let parent = parent
            .map(|key| {
                connection
                    .query_row("SELECT summary FROM issues WHERE key = ?1", [key], |row| {
                        Ok(ParentContext {
                            key: key.to_owned(),
                            summary: row.get(0)?,
                        })
                    })
                    .optional()
            })
            .transpose()?
            .flatten();
        let subtasks = connection
            .prepare("SELECT summary FROM issues WHERE parent_key = ?1 ORDER BY seq")?
            .query_map([key], |row| row.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut characters = description.chars();
        let description = characters.by_ref().take(2000).collect();
        Ok(Self {
            key: key.to_owned(),
            issue_type,
            summary: summary.to_owned(),
            parent,
            description,
            description_truncated: characters.next().is_some(),
            subtasks,
        })
    }
}

fn sibling_examples(connection: &Connection, estimates: &[(usize, EstimateIssue)]) -> AppResult<BTreeMap<String, Vec<SiblingExample>>> {
    let mut examples = BTreeMap::new();
    let targets = estimates.iter().map(|(_, issue)| issue.key.as_str()).collect::<BTreeSet<_>>();
    let parents = estimates
        .iter()
        .filter_map(|(_, issue)| issue.parent.as_ref().map(|parent| &parent.key))
        .collect::<BTreeSet<_>>();
    let mut statement = connection.prepare(
        "SELECT i.key, i.summary, i.story_points FROM issues i
         JOIN statuses s ON s.project_key = i.project_key AND s.name = i.status
         WHERE i.parent_key = ?1 AND i.archived_at IS NULL AND i.story_points IS NOT NULL AND s.category != 'done'
         ORDER BY i.seq",
    )?;
    for parent in parents {
        let mut siblings = Vec::new();
        let mut rows = statement.query([parent])?;
        while siblings.len() < 5
            && let Some(row) = rows.next()?
        {
            let key: String = row.get(0)?;
            if !targets.contains(key.as_str()) {
                siblings.push(SiblingExample {
                    summary: row.get(1)?,
                    points: row.get(2)?,
                });
            }
        }
        if !siblings.is_empty() {
            examples.insert(parent.clone(), siblings);
        }
    }
    Ok(examples)
}

impl Store {
    pub(crate) fn prepare_point_suggestions(&self, keys: &[String], project: Option<&str>, lang: Lang) -> AppResult<Plan> {
        Plan::prepare(&self.connection, self.path(), keys, project, None, true, lang)
    }
}

pub(crate) fn apply(store: &mut Store, report: &mut Report, selected: &[usize], actor: &str, lang: Lang) -> usize {
    let mut selected = selected.iter().copied().collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>();
    selected.sort_by_key(|&index| std::cmp::Reverse(report.suggestions[index].hierarchy));
    // A skipped parent must also be left alone by an approved child's automatic total.
    let mut protected_parents = report
        .suggestions
        .iter()
        .filter(|row| row.hierarchy == 0 && row.status == Status::Skipped)
        .map(|row| row.key.clone())
        .collect::<BTreeSet<_>>();
    let mut applied = 0;
    for index in selected {
        let row = &mut report.suggestions[index];
        let Some(points) = row.points else { continue };
        let input = EditIssueInput {
            points: Some(Some(points)),
            if_version: Some(row.version),
            ..EditIssueInput::default()
        };
        match store.edit_issue_with_identity(&row.key, input, actor, &protected_parents, Some(&row.uid)) {
            Ok(_) => {
                row.status = Status::Applied;
                applied += 1;
            }
            Err(AppError::Conflict { .. } | AppError::NotFound(_)) => {
                row.status = Status::Skipped;
                row.reason = i18n::point_suggest_changed(lang).to_owned();
            }
            Err(error) => {
                row.status = Status::Failed;
                row.reason = error.render(false, lang);
            }
        }
        if row.hierarchy == 0 && row.status != Status::Applied {
            protected_parents.insert(row.key.clone());
        }
    }
    applied
}
