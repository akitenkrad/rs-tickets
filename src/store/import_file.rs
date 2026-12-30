//! Validation and atomic creation for one external issue file.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension as _, TransactionBehavior};
use serde_json::{Value, json};

use crate::clock;
use crate::error::{AppError, AppResult};
use crate::import::record::{CommandDefaults, ImportFileReport, ImportProblem, ImportedIssue, ParsedFile, Position, field_definition};
use crate::model;
use crate::sync::{EntityUid, Operation};

use super::Store;
use super::issues::{RequiredValues, resolve_issue_key, validate_hierarchy, validate_required};
use super::oplog::{OpGroup, append_apply_commit};
use super::points::{PointNotice, PointRule, PointSums, local_rules, matching_points};
use super::projects::{canonical_priority, resolve_issue_type, resolve_project_key};

#[derive(Clone)]
enum PlannedParent {
    Existing { key: String, uid: EntityUid },
    File { index: usize, key: String },
}

impl PlannedParent {
    fn key(&self) -> &str {
        match self {
            Self::Existing { key, .. } | Self::File { key, .. } => key,
        }
    }
}

#[derive(Clone)]
struct PlannedIssue {
    index: usize,
    key: String,
    project: String,
    project_uid: EntityUid,
    issue_type: String,
    hierarchy: i64,
    summary: String,
    parent: Option<PlannedParent>,
    priority: Option<String>,
    start: Option<String>,
    due: Option<String>,
    points: Option<f64>,
    rule_points: Option<f64>,
    labels: Vec<String>,
    description: String,
    status: String,
    reference: Option<String>,
}

impl Store {
    pub fn import_file(
        &mut self,
        parsed: &ParsedFile,
        arguments: &CommandDefaults,
        source: String,
        format: &'static str,
        dry_run: bool,
        actor: &str,
    ) -> AppResult<ImportFileReport> {
        if dry_run {
            let mut offsets = BTreeMap::new();
            return self.import_file_dry_run_with_offsets(parsed, arguments, source, format, &mut offsets);
        }
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let planned = plan(&transaction, parsed, arguments, &BTreeMap::new(), &local_rules(&self.path))?;
        let mut group = OpGroup::new(&transaction, actor, now)?;
        let mut file_uids = BTreeMap::<usize, EntityUid>::new();
        let mut sums = PointSums::new(&self.path);
        let mut notices = Vec::new();
        for issue in &planned {
            let uid = group.new_entity();
            file_uids.insert(issue.index, uid);
            if issue.hierarchy == 0 {
                sums.new_parent(&issue.key, uid, issue.points);
            }
            sums.child(issue.parent.as_ref().map(PlannedParent::key), &issue.key, issue.points);
            if let Some(points) = issue.rule_points {
                notices.push(PointNotice::Rule {
                    key: issue.key.clone(),
                    points,
                });
            }
            let parent_uid = match &issue.parent {
                None => None,
                Some(PlannedParent::Existing { uid, .. }) => Some(*uid),
                Some(PlannedParent::File { index, .. }) => Some(
                    *file_uids
                        .get(index)
                        .ok_or_else(|| AppError::Internal("file parent was not planned before its child".to_owned()))?,
                ),
            };
            let mut fields = BTreeMap::<String, Value>::new();
            fields.insert("issue_type".to_owned(), json!(issue.issue_type));
            fields.insert("parent".to_owned(), json!(parent_uid));
            fields.insert("summary".to_owned(), json!(issue.summary));
            fields.insert("description".to_owned(), json!(issue.description));
            fields.insert("status".to_owned(), json!(issue.status));
            fields.insert("priority".to_owned(), json!(issue.priority));
            fields.insert("start_date".to_owned(), json!(issue.start));
            fields.insert("due_date".to_owned(), json!(issue.due));
            fields.insert("story_points".to_owned(), json!(issue.points));
            fields.insert("resolved_at".to_owned(), Value::Null);
            fields.insert("archived_at".to_owned(), Value::Null);
            let seq = issue
                .key
                .rsplit_once('-')
                .and_then(|(_, sequence)| sequence.parse::<u64>().ok())
                .ok_or_else(|| AppError::Internal(format!("invalid planned issue key {}", issue.key)))?;
            group.push(
                uid,
                Operation::IssueCreate {
                    project: issue.project_uid.to_string(),
                    seq,
                    fields,
                },
            );
            for label in issue.labels.iter().cloned().collect::<BTreeSet<_>>() {
                group.push(uid, Operation::LabelAdd { label });
            }
        }
        notices.extend(sums.append(&transaction, &mut group)?);
        let operations = group.finish("import_file", format!("import file {source}"));
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        self.point_notices.extend(notices);
        Ok(report(source, format, false, &planned))
    }

    pub(crate) fn import_file_dry_run_with_offsets(
        &self,
        parsed: &ParsedFile,
        arguments: &CommandDefaults,
        source: String,
        format: &'static str,
        offsets: &mut BTreeMap<String, i64>,
    ) -> AppResult<ImportFileReport> {
        let planned = plan(&self.connection, parsed, arguments, offsets, &local_rules(&self.path))?;
        for issue in &planned {
            *offsets.entry(issue.project.clone()).or_default() += 1;
        }
        Ok(report(source, format, true, &planned))
    }
}

fn plan(
    connection: &Connection,
    parsed: &ParsedFile,
    arguments: &CommandDefaults,
    starting_offsets: &BTreeMap<String, i64>,
    rules: &[PointRule],
) -> AppResult<Vec<PlannedIssue>> {
    let mut problems = parsed.problems.clone();
    let order = reference_order(parsed, &mut problems);
    let mut planned_by_index = BTreeMap::<usize, PlannedIssue>::new();
    let mut next_by_project = BTreeMap::<String, i64>::new();
    for &index in &order {
        let located = &parsed.records[index];
        let position = located.position.clone();
        let record = &located.record;
        if record.values.parent.is_some() && record.parent_ref.is_some() {
            add_problem(&mut problems, &position, "parent", "parent and parent_ref cannot both be set");
        }
        let summary = record.summary.clone().unwrap_or_default();
        if record.summary.is_none() {
            if field_definition("summary").is_some_and(|field| field.required) && !has_problem(parsed, &position, "summary") {
                add_problem(&mut problems, &position, "summary", "is required");
            }
        } else if let Err(error) = model::validate_summary(&summary) {
            add_error(&mut problems, &position, "summary", error);
        }
        let start = choose(&record.values.start, &parsed.defaults.start, &arguments.start);
        let due = choose(&record.values.due, &parsed.defaults.due, &arguments.due);
        validate_dates(&mut problems, &position, start.as_deref(), due.as_deref());
        let points = choose_copy(record.values.points, parsed.defaults.points, arguments.points);
        if let Err(error) = model::validate_points(points) {
            add_error(&mut problems, &position, "points", error);
        }
        let labels = record
            .values
            .labels
            .clone()
            .or_else(|| parsed.defaults.labels.clone())
            .or_else(|| arguments.labels.clone())
            .unwrap_or_default();
        for label in &labels {
            if let Err(error) = model::validate_label(label) {
                add_error(&mut problems, &position, "labels", error);
            }
        }
        let description = choose(&record.values.description, &parsed.defaults.description, &arguments.description).unwrap_or_default();
        let project_value = choose(&record.values.project, &parsed.defaults.project, &arguments.project);
        let Some(project_value) = project_value else {
            add_problem(&mut problems, &position, "project", "is required after applying defaults");
            continue;
        };
        let project = match resolve_project_key(connection, &project_value) {
            Ok(project) => project,
            Err(error) => {
                add_error(&mut problems, &position, "project", error);
                continue;
            }
        };
        let priority_value = choose(&record.values.priority, &parsed.defaults.priority, &arguments.priority);
        let priority = match canonical_priority(connection, &project, priority_value.as_deref()) {
            Ok(value) => value,
            Err(error) => {
                add_error(&mut problems, &position, "priority", error);
                None
            }
        };
        let parent_from_file = record.parent_ref.as_ref().and_then(|reference| {
            planned_by_index
                .iter()
                .find(|(_, issue)| issue.reference.as_ref() == Some(reference))
                .map(|(index, issue)| (*index, issue.clone()))
        });
        let requested_type = if let Some(value) = &record.values.issue_type {
            value.clone()
        } else if parent_from_file
            .as_ref()
            .is_some_and(|(_, parent)| matches!(parent.issue_type.to_ascii_lowercase().as_str(), "task" | "bug"))
        {
            "Subtask".to_owned()
        } else {
            parsed
                .defaults
                .issue_type
                .clone()
                .or_else(|| arguments.issue_type.clone())
                .unwrap_or_else(|| "Task".to_owned())
        };
        let (issue_type, hierarchy) = match resolve_issue_type(connection, &project, &requested_type) {
            Ok(value) => value,
            Err(error) => {
                add_error(&mut problems, &position, "type", error);
                continue;
            }
        };
        let parent_value = if record.parent_ref.is_none() {
            choose(&record.values.parent, &parsed.defaults.parent, &arguments.parent)
        } else {
            None
        };
        let parent = if let Some((parent_index, parent)) = parent_from_file {
            if let Err(error) = validate_file_hierarchy(&project, hierarchy, &parent) {
                add_error(&mut problems, &position, "parent_ref", error);
            }
            Some(PlannedParent::File {
                index: parent_index,
                key: parent.key,
            })
        } else if record.parent_ref.is_some() {
            None
        } else if let Some(parent_value) = parent_value {
            match resolve_issue_key(connection, &parent_value) {
                Ok(key) => match validate_hierarchy(connection, &project, hierarchy, Some(&key)) {
                    Ok(()) => {
                        let uid = issue_uid(connection, &key)?;
                        Some(PlannedParent::Existing { key, uid })
                    }
                    Err(error) => {
                        add_error(&mut problems, &position, "parent", error);
                        None
                    }
                },
                Err(error) => {
                    add_error(&mut problems, &position, "parent", error);
                    None
                }
            }
        } else {
            if let Err(error) = validate_hierarchy(connection, &project, hierarchy, None) {
                add_error(&mut problems, &position, "parent", error);
            }
            None
        };
        let rule_points = points
            .is_none()
            .then(|| {
                matching_points(
                    connection,
                    rules,
                    &project,
                    &issue_type,
                    &summary,
                    parent.as_ref().map(PlannedParent::key),
                )
            })
            .flatten();
        let points = points.or(rule_points);
        if let Err(error) = validate_required(
            connection,
            &project,
            &issue_type,
            RequiredValues {
                due: due.as_deref(),
                start: start.as_deref(),
                priority: priority.as_deref(),
                points,
                description: &description,
            },
        ) {
            match error {
                AppError::MissingFields(fields) => {
                    for field in fields {
                        let field = import_field(&field);
                        if !has_problem(parsed, &position, field) {
                            add_problem(&mut problems, &position, field, "required field is missing after applying defaults");
                        }
                    }
                }
                error => return Err(error),
            }
        }
        let status = match initial_status(connection, &project) {
            Ok(status) => status,
            Err(error) => {
                add_error(&mut problems, &position, "project", error);
                continue;
            }
        };
        let next = match next_by_project.get(&project) {
            Some(next) => *next,
            None => {
                let next = connection.query_row("SELECT next_seq FROM projects WHERE key=?1", [&project], |row| row.get::<_, i64>(0))?;
                next + starting_offsets.get(&project).copied().unwrap_or_default()
            }
        };
        next_by_project.insert(project.clone(), next + 1);
        let key = format!("{project}-{next}");
        let project_uid = project_uid(connection, &project)?;
        planned_by_index.insert(
            index,
            PlannedIssue {
                index,
                key,
                project,
                project_uid,
                issue_type,
                hierarchy,
                summary,
                parent,
                priority,
                start,
                due,
                points,
                rule_points,
                labels,
                description,
                status,
                reference: record.reference.clone(),
            },
        );
    }
    if !problems.is_empty() {
        return Err(AppError::ImportProblems(problems));
    }
    Ok(order.into_iter().filter_map(|index| planned_by_index.remove(&index)).collect())
}

fn reference_order(parsed: &ParsedFile, problems: &mut Vec<ImportProblem>) -> Vec<usize> {
    let mut refs = BTreeMap::<String, Vec<usize>>::new();
    for (index, located) in parsed.records.iter().enumerate() {
        if let Some(reference) = &located.record.reference {
            refs.entry(reference.clone()).or_default().push(index);
        }
    }
    for (reference, indexes) in &refs {
        if indexes.len() > 1 {
            for index in indexes {
                add_problem(
                    &mut *problems,
                    &parsed.records[*index].position,
                    "ref",
                    format!("duplicate ref {reference}"),
                );
            }
        }
    }
    let unique = refs
        .iter()
        .filter(|(_, indexes)| indexes.len() == 1)
        .map(|(reference, indexes)| (reference.clone(), indexes[0]))
        .collect::<BTreeMap<_, _>>();
    let mut children = vec![Vec::<usize>::new(); parsed.records.len()];
    let mut indegree = vec![0usize; parsed.records.len()];
    for (index, located) in parsed.records.iter().enumerate() {
        if let Some(parent_ref) = &located.record.parent_ref {
            match unique.get(parent_ref) {
                Some(parent) => {
                    children[*parent].push(index);
                    indegree[index] += 1;
                }
                None if !refs.contains_key(parent_ref) => {
                    add_problem(problems, &located.position, "parent_ref", format!("undefined ref {parent_ref}"));
                }
                None => {}
            }
        }
    }
    let mut ready = indegree
        .iter()
        .enumerate()
        .filter_map(|(index, count)| (*count == 0).then_some(index))
        .collect::<BTreeSet<_>>();
    let mut order = Vec::with_capacity(parsed.records.len());
    while let Some(index) = ready.pop_first() {
        order.push(index);
        for child in &children[index] {
            indegree[*child] -= 1;
            if indegree[*child] == 0 {
                ready.insert(*child);
            }
        }
    }
    if order.len() != parsed.records.len() {
        for (index, count) in indegree.iter().enumerate().filter(|(_, count)| **count > 0) {
            let _ = count;
            add_problem(problems, &parsed.records[index].position, "parent_ref", "parent_ref cycle");
        }
        let remaining = (0..parsed.records.len()).filter(|index| !order.contains(index)).collect::<Vec<_>>();
        order.extend(remaining);
    }
    order
}

fn validate_file_hierarchy(project: &str, hierarchy: i64, parent: &PlannedIssue) -> AppResult<()> {
    let expected = match hierarchy {
        1 => return Err(AppError::Hierarchy("hierarchy 1 issues cannot have a parent".to_owned())),
        0 => 1,
        -1 => 0,
        _ => return Err(AppError::Internal(format!("invalid hierarchy {hierarchy}"))),
    };
    if parent.project == project && parent.hierarchy == expected {
        Ok(())
    } else {
        Err(AppError::Hierarchy(format!(
            "parent {} must be a hierarchy {expected} issue in project {project}",
            parent.key
        )))
    }
}

fn report(source: String, format: &'static str, dry_run: bool, planned: &[PlannedIssue]) -> ImportFileReport {
    ImportFileReport {
        schema: "rs-tickets.import-file/v1",
        source,
        format,
        dry_run,
        created: planned
            .iter()
            .map(|issue| ImportedIssue {
                key: issue.key.clone(),
                summary: issue.summary.clone(),
                issue_type: issue.issue_type.clone(),
                parent: issue.parent.as_ref().map(|parent| parent.key().to_owned()),
                rule_points: issue.rule_points,
                reference: issue.reference.clone(),
            })
            .collect(),
    }
}

fn choose(record: &Option<String>, file: &Option<String>, command: &Option<String>) -> Option<String> {
    record.clone().or_else(|| file.clone()).or_else(|| command.clone())
}

fn choose_copy<T: Copy>(record: Option<T>, file: Option<T>, command: Option<T>) -> Option<T> {
    record.or(file).or(command)
}

fn add_problem(problems: &mut Vec<ImportProblem>, position: &Position, field: impl Into<String>, message: impl Into<String>) {
    problems.push(ImportProblem {
        position: position.clone(),
        field: field.into(),
        message: message.into(),
    });
}

fn add_error(problems: &mut Vec<ImportProblem>, position: &Position, field: &str, error: AppError) {
    add_problem(problems, position, field, error.to_string());
}

fn validate_dates(problems: &mut Vec<ImportProblem>, position: &Position, start: Option<&str>, due: Option<&str>) {
    let start_valid = match model::validate_dates(start, None) {
        Ok(()) => true,
        Err(error) => {
            add_error(problems, position, "start", error);
            false
        }
    };
    let due_valid = match model::validate_dates(None, due) {
        Ok(()) => true,
        Err(error) => {
            add_error(problems, position, "due", error);
            false
        }
    };
    if start_valid
        && due_valid
        && let Err(error) = model::validate_dates(start, due)
    {
        add_error(problems, position, "start", error);
    }
}

fn import_field(field: &str) -> &str {
    match field {
        "due_date" => "due",
        "start_date" => "start",
        "story_points" => "points",
        other => other,
    }
}

fn has_problem(parsed: &ParsedFile, position: &Position, field: &str) -> bool {
    parsed
        .problems
        .iter()
        .any(|problem| &problem.position == position && problem.field == field)
}

fn initial_status(connection: &Connection, project: &str) -> AppResult<String> {
    connection
        .query_row(
            "SELECT name FROM statuses WHERE project_key = ?1 AND category = 'new' ORDER BY position, name LIMIT 1",
            [project],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| AppError::Workflow(format!("project {project} has no new status")))
}

fn project_uid(connection: &Connection, project: &str) -> AppResult<EntityUid> {
    parse_uid(
        connection.query_row("SELECT uid FROM projects WHERE key=?1", [project], |row| row.get(0))?,
        "project",
    )
}

fn issue_uid(connection: &Connection, key: &str) -> AppResult<EntityUid> {
    parse_uid(
        connection.query_row("SELECT uid FROM issues WHERE key=?1", [key], |row| row.get(0))?,
        "issue",
    )
}

fn parse_uid(value: String, kind: &str) -> AppResult<EntityUid> {
    value
        .parse()
        .map_err(|error| AppError::Internal(format!("invalid {kind} uid {value}: {error}")))
}
