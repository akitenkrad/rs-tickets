//! Issue, comment, link, and workflow persistence.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use rusqlite::{Connection, OptionalExtension as _, Transaction, TransactionBehavior, params};
use serde::Serialize;
use serde_json::{Value, json};

use crate::clock;
use crate::error::{AppError, AppResult};
use crate::markdown::notes::extract_note_links;
use crate::model::{self, LinkType, REQUIRED_FIELD_ORDER};
use crate::sync::{EntityUid, OpId, Operation};

use super::Store;
use super::oplog::{OpGroup, append_apply_commit};
use super::points::{PointNotice, PointSums, local_rules, matching_points};
use super::projects::{canonical_priority, ensure_project, resolve_issue_type, resolve_project_key, status};
use super::sprints::{SprintReference, issue_sprints};

#[derive(Debug)]
pub struct CreateIssueInput {
    pub project: String,
    pub issue_type: String,
    pub summary: String,
    pub parent: Option<String>,
    pub priority: Option<String>,
    pub start: Option<String>,
    pub due: Option<String>,
    pub points: Option<f64>,
    pub labels: Vec<String>,
    pub description: String,
}

#[derive(Debug, Default)]
pub struct DuplicateIssueInput {
    pub issue_type: Option<String>,
    pub summary: Option<String>,
    pub parent: Option<Option<String>>,
    pub priority: Option<Option<String>>,
    pub start: Option<String>,
    pub due: Option<String>,
    pub points: Option<Option<f64>>,
    pub labels: Option<Vec<String>>,
    pub description: Option<String>,
    pub link: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct CreateParentCandidate {
    pub(crate) key: String,
    pub(crate) summary: String,
    pub(crate) seq: i64,
}

#[derive(Debug, Default)]
pub struct EditIssueInput {
    pub summary: Option<String>,
    pub issue_type: Option<String>,
    pub parent: Option<Option<String>>,
    pub priority: Option<Option<String>>,
    pub start: Option<Option<String>>,
    pub due: Option<Option<String>>,
    pub points: Option<Option<f64>>,
    pub add_labels: Vec<String>,
    pub remove_labels: Vec<String>,
    pub description: Option<String>,
    pub if_version: Option<i64>,
}

/// An issue that moved to an in-progress status with `transition.set_start_date` on, whose start
/// date was left as it was because `today` is after its due date.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SkippedStartDate {
    pub key: String,
    pub due: jiff::civil::Date,
    pub today: jiff::civil::Date,
}

#[derive(Debug, Serialize)]
pub struct IssueView {
    pub schema: &'static str,
    pub key: String,
    pub project: String,
    pub seq: i64,
    #[serde(rename = "type")]
    pub issue_type: String,
    pub hierarchy: i64,
    pub parent: Option<String>,
    pub summary: String,
    pub description: String,
    pub note_links: Vec<String>,
    pub status: String,
    pub category: String,
    pub pinned: bool,
    pub priority: Option<String>,
    pub start: Option<String>,
    pub due: Option<String>,
    pub story_points: Option<f64>,
    pub labels: Vec<String>,
    pub links: Vec<LinkView>,
    pub sprint: Option<SprintReference>,
    pub closed_sprints: Vec<i64>,
    pub created: String,
    pub updated: String,
    pub resolved: Option<String>,
    pub archived: Option<String>,
    pub version: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comments: Option<Vec<CommentView>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history: Option<Vec<HistoryView>>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct LinkView {
    #[serde(rename = "type")]
    pub link_type: String,
    pub direction: &'static str,
    pub verb: &'static str,
    pub key: String,
}

#[derive(Debug, Serialize)]
pub struct CommentView {
    pub id: i64,
    pub body: String,
    pub created: String,
    pub updated: String,
    pub source: String,
}

#[derive(Debug, Serialize)]
pub struct HistoryView {
    pub at: String,
    pub actor: String,
    pub kind: String,
    pub field: Option<String>,
    pub old: Option<String>,
    pub new: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct TransitionsView {
    pub schema: &'static str,
    pub key: String,
    pub current: String,
    pub available: Vec<AvailableTransition>,
}

#[derive(Debug, Serialize)]
pub struct AvailableTransition {
    pub status: String,
    pub category: String,
    pub name: Option<String>,
}

#[derive(Clone, Debug)]
struct RawIssue {
    key: String,
    project: String,
    seq: i64,
    issue_type: String,
    hierarchy: i64,
    parent: Option<String>,
    summary: String,
    description: String,
    status: String,
    category: String,
    pinned: bool,
    priority: Option<String>,
    start: Option<String>,
    due: Option<String>,
    points: Option<f64>,
    created: String,
    updated: String,
    resolved: Option<String>,
    archived: Option<String>,
    version: i64,
}

struct TransitionPlan {
    old: RawIssue,
    new_status: String,
    new_category: String,
}

impl Store {
    /// Returns the issues that the store's own hierarchy rule accepts as a parent for a new issue.
    /// Candidate visibility is deliberately stricter than hand-entered parent validation: the
    /// picker only offers unfinished, unarchived issues.
    pub(crate) fn create_parent_candidates(&self, project: &str, hierarchy: i64) -> AppResult<Vec<CreateParentCandidate>> {
        let project = self.resolve_project_key(project)?;
        let mut statement = self.connection.prepare(
            "SELECT i.key, i.summary, i.seq
             FROM issues i
             JOIN statuses s ON s.project_key = i.project_key AND s.name = i.status
             WHERE i.project_key = ?1 AND i.archived_at IS NULL AND s.category != 'done'
             ORDER BY i.seq DESC",
        )?;
        let candidates = statement
            .query_map([&project], |row| {
                Ok(CreateParentCandidate {
                    key: row.get(0)?,
                    summary: row.get(1)?,
                    seq: row.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(candidates
            .into_iter()
            .filter(|candidate| validate_hierarchy(&self.connection, &project, hierarchy, Some(&candidate.key)).is_ok())
            .collect())
    }

    pub(crate) fn validate_create_parent(&self, project: &str, hierarchy: i64, parent: Option<&str>) -> AppResult<()> {
        let project = self.resolve_project_key(project)?;
        let parent = parent.map(|key| self.resolve_issue_key(key)).transpose()?;
        validate_hierarchy(&self.connection, &project, hierarchy, parent.as_deref())
    }

    pub fn create_issue(&mut self, input: CreateIssueInput, actor: &str) -> AppResult<IssueView> {
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (key, _, group, notices) = prepare_issue_creation(&transaction, &self.path, input, true, actor)?;
        let operations = group.finish("create", format!("create {key}"));
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        self.point_notices.extend(notices);
        self.issue(&key, false, false)
    }

    /// Returns the resolved source key and the new issue.
    pub fn duplicate_issue(&mut self, source: &str, input: DuplicateIssueInput, actor: &str) -> AppResult<(String, IssueView)> {
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let source = resolve_issue_key(&transaction, source)?;
        let original = raw_issue(&transaction, &source)?;
        let creation = CreateIssueInput {
            project: original.project,
            issue_type: input.issue_type.unwrap_or(original.issue_type),
            summary: input.summary.unwrap_or(original.summary),
            parent: input.parent.unwrap_or(original.parent),
            priority: input.priority.unwrap_or(original.priority),
            start: input.start,
            due: input.due,
            points: input.points.unwrap_or(original.points),
            labels: match input.labels {
                Some(labels) => labels,
                None => labels(&transaction, &source)?,
            },
            description: input.description.unwrap_or(original.description),
        };
        let (key, new_uid, mut group, notices) = prepare_issue_creation(&transaction, &self.path, creation, original.points.is_none(), actor)?;
        if input.link {
            group.push(
                new_uid,
                Operation::LinkAdd {
                    link_type: LinkType::Cloners.database_name().to_owned(),
                    link: issue_uid(&transaction, &source)?,
                    external_id: None,
                },
            );
        }
        let operations = group.finish("duplicate", format!("duplicate {source} as {key}"));
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        self.point_notices.extend(notices);
        Ok((source, self.issue(&key, false, false)?))
    }

    pub fn issue(&self, key: &str, include_comments: bool, include_history: bool) -> AppResult<IssueView> {
        let key = self.resolve_issue_key(key)?;
        let raw = raw_issue(&self.connection, &key)?;
        let labels = labels(&self.connection, &key)?;
        let mut link_statement = self
            .connection
            .prepare("SELECT link_type, source_key, target_key FROM links WHERE source_key = ?1 OR target_key = ?1")?;
        let mut links = link_statement
            .query_map([&key], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?))
            })?
            .map(|result| {
                let (type_name, source, target) = result?;
                let link_type = LinkType::from_database(&type_name)?;
                let outward = source == key;
                Ok(LinkView {
                    link_type: type_name,
                    direction: if outward { "outward" } else { "inward" },
                    verb: if outward { link_type.outward_verb() } else { link_type.inward_verb() },
                    key: if outward { target } else { source },
                })
            })
            .collect::<AppResult<Vec<_>>>()?;
        links.sort_by(|left, right| (&left.link_type, &left.key).cmp(&(&right.link_type, &right.key)));
        let comments = include_comments.then(|| comments(&self.connection, &key)).transpose()?;
        let history = include_history.then(|| history(&self.connection, &key)).transpose()?;
        let mut sprint_values = issue_sprints(&self.connection, std::iter::once((key.as_str(), raw.parent.as_deref(), raw.hierarchy)))?;
        let sprint_values = sprint_values.remove(&key).unwrap_or_default();
        Ok(IssueView {
            schema: "rs-tickets.issue/v1",
            key: raw.key,
            project: raw.project,
            seq: raw.seq,
            issue_type: raw.issue_type,
            hierarchy: raw.hierarchy,
            parent: raw.parent,
            summary: raw.summary,
            note_links: extract_note_links(&raw.description),
            description: raw.description,
            status: raw.status,
            category: raw.category,
            pinned: raw.pinned,
            priority: raw.priority,
            start: raw.start,
            due: raw.due,
            story_points: raw.points,
            labels,
            links,
            sprint: sprint_values.sprint,
            closed_sprints: sprint_values.closed_sprints,
            created: raw.created,
            updated: raw.updated,
            resolved: raw.resolved,
            archived: raw.archived,
            version: raw.version,
            comments,
            history,
        })
    }

    pub fn edit_issue(&mut self, key: &str, input: EditIssueInput, actor: &str) -> AppResult<IssueView> {
        self.edit_issue_protecting_points(key, input, actor, &BTreeSet::new())
    }

    pub(crate) fn edit_issue_protecting_points(
        &mut self,
        key: &str,
        input: EditIssueInput,
        actor: &str,
        protected_parents: &BTreeSet<String>,
    ) -> AppResult<IssueView> {
        self.edit_issue_with_identity(key, input, actor, protected_parents, None)
    }

    pub(crate) fn edit_issue_with_identity(
        &mut self,
        key: &str,
        input: EditIssueInput,
        actor: &str,
        protected_parents: &BTreeSet<String>,
        expected_uid: Option<&str>,
    ) -> AppResult<IssueView> {
        let key = if expected_uid.is_some() {
            key.to_owned()
        } else {
            self.resolve_issue_key(key)?
        };
        let mut input = input;
        input.parent = input
            .parent
            .map(|parent| parent.as_deref().map(|value| self.resolve_issue_key(value)).transpose())
            .transpose()?;
        for label in input.add_labels.iter().chain(&input.remove_labels) {
            model::validate_label(label)?;
        }
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let old = raw_issue(&transaction, &key)?;
        if let Some(uid) = expected_uid {
            let matches = transaction.query_row("SELECT uid = ?2 FROM issues WHERE key = ?1", params![key, uid], |row| {
                row.get::<_, bool>(0)
            })?;
            if !matches {
                return Err(AppError::NotFound(format!("issue {key}")));
            }
        }
        check_version(&old, input.if_version)?;
        let (issue_type, hierarchy) = match input.issue_type.as_deref() {
            Some(value) => resolve_issue_type(&transaction, &old.project, value)?,
            None => (old.issue_type.clone(), old.hierarchy),
        };
        if hierarchy != old.hierarchy {
            return Err(AppError::Hierarchy("issue type changes must stay at the same hierarchy level".to_owned()));
        }
        let summary = input.summary.unwrap_or_else(|| old.summary.clone());
        let description = input.description.unwrap_or_else(|| old.description.clone());
        let parent = input.parent.unwrap_or_else(|| old.parent.clone());
        let priority = input.priority.unwrap_or_else(|| old.priority.clone());
        let priority = canonical_priority(&transaction, &old.project, priority.as_deref())?;
        let start = input.start.unwrap_or_else(|| old.start.clone());
        let due = input.due.unwrap_or_else(|| old.due.clone());
        let points = input.points.unwrap_or(old.points);
        model::validate_summary(&summary)?;
        model::validate_points(points)?;
        model::validate_dates(start.as_deref(), due.as_deref())?;
        validate_hierarchy(&transaction, &old.project, hierarchy, parent.as_deref())?;
        validate_required_edit(
            &transaction,
            &old.project,
            &issue_type,
            RequiredValues {
                due: old.due.as_deref(),
                start: old.start.as_deref(),
                priority: old.priority.as_deref(),
                points: old.points,
                description: &old.description,
            },
            RequiredValues {
                due: due.as_deref(),
                start: start.as_deref(),
                priority: priority.as_deref(),
                points,
                description: &description,
            },
        )?;
        let old_labels = labels(&transaction, &key)?.into_iter().collect::<BTreeSet<_>>();
        let mut new_labels = old_labels.clone();
        new_labels.extend(input.add_labels);
        for label in input.remove_labels {
            new_labels.remove(&label);
        }
        let mut changes = Vec::new();
        push_change(&mut changes, "summary", Some(&old.summary), Some(&summary));
        push_change(&mut changes, "description", Some(&old.description), Some(&description));
        push_change(&mut changes, "issue_type", Some(&old.issue_type), Some(&issue_type));
        push_change(&mut changes, "parent", old.parent.as_deref(), parent.as_deref());
        push_change(&mut changes, "priority", old.priority.as_deref(), priority.as_deref());
        push_change(&mut changes, "start_date", old.start.as_deref(), start.as_deref());
        push_change(&mut changes, "due_date", old.due.as_deref(), due.as_deref());
        let old_points = old.points.map(crate::text::format_points);
        let new_points = points.map(crate::text::format_points);
        push_change(&mut changes, "story_points", old_points.as_deref(), new_points.as_deref());
        let added = new_labels.difference(&old_labels).cloned().collect::<Vec<_>>();
        let removed = old_labels.difference(&new_labels).cloned().collect::<Vec<_>>();
        if changes.is_empty() && added.is_empty() && removed.is_empty() {
            transaction.commit()?;
            return self.issue(&key, false, false);
        }
        let target_uid = issue_uid(&transaction, &key)?;
        let mut group = OpGroup::new(&transaction, actor, now)?;
        if !changes.is_empty() {
            let mut fields = BTreeMap::new();
            for (field, _, _) in &changes {
                let value = match *field {
                    "summary" => json!(summary),
                    "description" => json!(description),
                    "issue_type" => json!(issue_type),
                    "parent" => json!(parent.as_deref().map(|value| issue_uid(&transaction, value)).transpose()?),
                    "priority" => json!(priority),
                    "start_date" => json!(start),
                    "due_date" => json!(due),
                    "story_points" => json!(points),
                    _ => continue,
                };
                fields.insert((*field).to_owned(), value);
            }
            group.push(target_uid, Operation::IssueSet { fields });
        } else {
            // Labels are edited by the issue edit command and therefore retain its local version bump.
            group.push(
                target_uid,
                Operation::IssueSet {
                    fields: BTreeMap::from([("$version".to_owned(), Value::Bool(true))]),
                },
            );
        }
        for label in added {
            group.push(target_uid, Operation::LabelAdd { label });
        }
        for label in removed {
            group.push(
                target_uid,
                Operation::LabelRemove {
                    tags: active_label_tags(&transaction, target_uid, &label)?,
                    label,
                },
            );
        }
        let mut notices = Vec::new();
        if old.points != points || old.parent != parent {
            let mut sums = PointSums::new(&self.path);
            let contribution = points.filter(|_| old.archived.is_none());
            for (parent, value) in [(old.parent.as_deref(), None), (parent.as_deref(), contribution)] {
                if parent.is_none_or(|key| !protected_parents.contains(key)) {
                    sums.child(parent, &key, value);
                }
            }
            notices = sums.append(&transaction, &mut group)?;
        }
        let operations = group.finish("edit", format!("edit {key}"));
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        self.point_notices.extend(notices);
        self.issue(&key, false, false)
    }

    pub fn transitions(&self, key: &str) -> AppResult<TransitionsView> {
        let key = self.resolve_issue_key(key)?;
        let issue = raw_issue(&self.connection, &key)?;
        let constrained: i64 = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM transitions WHERE project_key = ?1)",
            [&issue.project],
            |row| row.get(0),
        )?;
        let mut statement = if constrained == 0 {
            self.connection
                .prepare("SELECT name, category, NULL FROM statuses WHERE project_key = ?1 AND name <> ?2 ORDER BY position, name")?
        } else {
            self.connection.prepare(
                "SELECT s.name, s.category, t.name FROM transitions t
                 JOIN statuses s ON s.project_key = t.project_key AND s.name = t.to_status
                 WHERE t.project_key = ?1 AND (t.from_status = ?2 OR t.from_status IS NULL) AND t.to_status <> ?2
                 ORDER BY s.position, s.name, t.id",
            )?
        };
        let available = statement
            .query_map(params![issue.project, issue.status], |row| {
                Ok(AvailableTransition {
                    status: row.get(0)?,
                    category: row.get(1)?,
                    name: row.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(TransitionsView {
            schema: "rs-tickets.transitions/v1",
            key,
            current: issue.status,
            available,
        })
    }

    pub fn unfinished_descendants(&self, key: &str) -> AppResult<Vec<(String, String)>> {
        let key = self.resolve_issue_key(key)?;
        unfinished_descendants(&self.connection, &key)
    }

    pub fn transition_issue(&mut self, key: &str, requested_status: &str, if_version: Option<i64>, actor: &str) -> AppResult<IssueView> {
        let now_value = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let key = resolve_issue_key(&transaction, key)?;
        let plan = plan_transition(&transaction, &key, requested_status, if_version)?;
        if plan.new_status != plan.old.status {
            let summary = format!("transition {} → {}", plan.old.key, plan.new_status);
            let mut group = OpGroup::new(&transaction, actor, now_value)?;
            let skipped = push_transition(&transaction, &mut group, plan, now_value, &self.path)?;
            let operations = group.finish("transition", summary);
            append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
            self.skipped_start_dates.extend(skipped);
        } else {
            transaction.commit()?;
        }
        self.issue(&key, false, false)
    }

    pub fn transition_issue_with_descendants(
        &mut self,
        key: &str,
        requested_status: &str,
        if_version: Option<i64>,
        actor: &str,
    ) -> AppResult<(IssueView, Vec<String>)> {
        let now_value = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let key = resolve_issue_key(&transaction, key)?;
        let parent_plan = plan_transition(&transaction, &key, requested_status, if_version)?;
        let descendants = if parent_plan.old.category != "done" && parent_plan.new_category == "done" {
            unfinished_descendants(&transaction, &key)?
        } else {
            Vec::new()
        };
        if parent_plan.new_status == parent_plan.old.status {
            transaction.commit()?;
            return Ok((self.issue(&key, false, false)?, Vec::new()));
        }
        let summary = if descendants.is_empty() {
            format!("transition {} → {}", parent_plan.old.key, parent_plan.new_status)
        } else {
            format!(
                "transition {} → {} (+{} children)",
                parent_plan.old.key,
                parent_plan.new_status,
                descendants.len()
            )
        };
        let mut group = OpGroup::new(&transaction, actor, now_value)?;
        let mut completed_keys = Vec::with_capacity(descendants.len());
        let mut skipped = Vec::new();
        for (descendant_key, _) in descendants {
            let plan = plan_transition(&transaction, &descendant_key, requested_status, None)?;
            skipped.extend(push_transition(&transaction, &mut group, plan, now_value, &self.path)?);
            completed_keys.push(descendant_key);
        }
        skipped.extend(push_transition(&transaction, &mut group, parent_plan, now_value, &self.path)?);
        let operations = group.finish("transition", summary);
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        self.skipped_start_dates.extend(skipped);
        Ok((self.issue(&key, false, false)?, completed_keys))
    }

    pub fn add_comment(&mut self, key: &str, body: &str, actor: &str) -> AppResult<IssueView> {
        self.add_comment_if_version(key, body, None, actor)
    }

    pub fn add_comment_if_version(&mut self, key: &str, body: &str, if_version: Option<i64>, actor: &str) -> AppResult<IssueView> {
        let key = self.resolve_issue_key(key)?;
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let issue = raw_issue(&transaction, &key)?;
        check_version(&issue, if_version)?;
        let issue_uid = issue_uid(&transaction, &key)?;
        let mut group = OpGroup::new(&transaction, actor, now)?;
        let comment_uid = group.new_entity();
        group.push(
            comment_uid,
            Operation::CommentAdd {
                issue: issue_uid,
                body: body.to_owned(),
                source: None,
                external_id: None,
            },
        );
        let operations = group.finish("comment", format!("comment {key}"));
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        self.issue(&key, true, false)
    }

    pub fn change_link(&mut self, key: &str, other: &str, link_type: LinkType, add: bool, actor: &str) -> AppResult<IssueView> {
        let key = self.resolve_issue_key(key)?;
        let other = self.resolve_issue_key(other)?;
        if key == other {
            return Err(AppError::Invalid("an issue cannot link to itself".to_owned()));
        }
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let left = raw_issue(&transaction, &key)?;
        let right = raw_issue(&transaction, &other)?;
        let (source, target) = if link_type == LinkType::Relates && (&left.project, left.seq) > (&right.project, right.seq) {
            (&other, &key)
        } else {
            (&key, &other)
        };
        let source_uid = issue_uid(&transaction, source)?;
        let target_uid = issue_uid(&transaction, target)?;
        let tags = active_link_tags(&transaction, source_uid, link_type.database_name(), target_uid)?;
        if (add && tags.is_empty()) || (!add && !tags.is_empty()) {
            let mut group = OpGroup::new(&transaction, actor, now)?;
            let action = if add {
                Operation::LinkAdd {
                    link_type: link_type.database_name().to_owned(),
                    link: target_uid,
                    external_id: None,
                }
            } else {
                Operation::LinkRemove {
                    link_type: link_type.database_name().to_owned(),
                    link: target_uid,
                    tags,
                }
            };
            group.push(source_uid, action);
            let verb = if add { "link" } else { "unlink" };
            let operations = group.finish(verb, format!("{verb} {key} {} {other}", link_type.outward_verb()));
            append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        } else {
            transaction.commit()?;
        }
        self.issue(&key, false, false)
    }

    pub fn resolve_issue_key(&self, key: &str) -> AppResult<String> {
        resolve_issue_key(&self.connection, key)
    }

    pub(crate) fn issue_descriptions(&self) -> AppResult<Vec<(String, String)>> {
        let mut statement = self.connection.prepare("SELECT key, description_md FROM issues ORDER BY key")?;
        Ok(statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?)
    }

    pub(crate) fn issue_key_alias_map(&self) -> AppResult<HashMap<String, String>> {
        let mut statement = self.connection.prepare(
            "SELECT key, key FROM issues
             UNION ALL
             SELECT alias, issue_key FROM issue_key_aliases",
        )?;
        Ok(statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<HashMap<_, _>, _>>()?)
    }
}

fn prepare_issue_creation(
    transaction: &Transaction<'_>,
    database: &Path,
    mut input: CreateIssueInput,
    apply_rule: bool,
    actor: &str,
) -> AppResult<(String, EntityUid, OpGroup, Vec<PointNotice>)> {
    input.project = resolve_project_key(transaction, &input.project)?;
    input.parent = input.parent.as_deref().map(|key| resolve_issue_key(transaction, key)).transpose()?;
    model::validate_summary(&input.summary)?;
    model::validate_points(input.points)?;
    model::validate_dates(input.start.as_deref(), input.due.as_deref())?;
    for label in &input.labels {
        model::validate_label(label)?;
    }
    let now = clock::now()?;
    ensure_project(transaction, &input.project)?;
    input.priority = canonical_priority(transaction, &input.project, input.priority.as_deref())?;
    let (issue_type, hierarchy) = resolve_issue_type(transaction, &input.project, &input.issue_type)?;
    validate_hierarchy(transaction, &input.project, hierarchy, input.parent.as_deref())?;
    let rule_points = if apply_rule && input.points.is_none() {
        matching_points(
            transaction,
            &local_rules(database),
            &input.project,
            &issue_type,
            &input.summary,
            input.parent.as_deref(),
        )
    } else {
        None
    };
    input.points = input.points.or(rule_points);
    validate_required(
        transaction,
        &input.project,
        &issue_type,
        RequiredValues {
            due: input.due.as_deref(),
            start: input.start.as_deref(),
            priority: input.priority.as_deref(),
            points: input.points,
            description: &input.description,
        },
    )?;
    let initial_status: String = transaction
        .query_row(
            "SELECT name FROM statuses WHERE project_key = ?1 AND category = 'new' ORDER BY position, name LIMIT 1",
            [&input.project],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| AppError::Workflow(format!("project {} has no new status", input.project)))?;
    let seq: i64 = transaction.query_row("SELECT next_seq FROM projects WHERE key = ?1", [&input.project], |row| row.get(0))?;
    let key = format!("{}-{seq}", input.project);
    let project_uid: EntityUid = transaction
        .query_row("SELECT uid FROM projects WHERE key=?1", [&input.project], |row| row.get::<_, String>(0))?
        .parse()
        .map_err(|error| AppError::Internal(format!("invalid project uid: {error}")))?;
    let parent_uid: Option<EntityUid> = input
        .parent
        .as_deref()
        .map(|parent| {
            transaction
                .query_row("SELECT uid FROM issues WHERE key=?1", [parent], |row| row.get::<_, String>(0))?
                .parse()
                .map_err(|error| AppError::Internal(format!("invalid parent uid: {error}")))
        })
        .transpose()?;
    let mut fields = BTreeMap::<String, Value>::new();
    fields.insert("issue_type".to_owned(), json!(issue_type));
    fields.insert("parent".to_owned(), json!(parent_uid));
    fields.insert("summary".to_owned(), json!(input.summary));
    fields.insert("description".to_owned(), json!(input.description));
    fields.insert("status".to_owned(), json!(initial_status));
    fields.insert("priority".to_owned(), json!(input.priority));
    fields.insert("start_date".to_owned(), json!(input.start));
    fields.insert("due_date".to_owned(), json!(input.due));
    fields.insert("story_points".to_owned(), json!(input.points));
    fields.insert("resolved_at".to_owned(), Value::Null);
    fields.insert("archived_at".to_owned(), Value::Null);
    let labels = input.labels.into_iter().collect::<BTreeSet<_>>();
    let mut group = OpGroup::new(transaction, actor, now)?;
    let issue_uid = group.new_entity();
    group.push(
        issue_uid,
        Operation::IssueCreate {
            project: project_uid.to_string(),
            seq: u64::try_from(seq).map_err(|_| AppError::Internal("negative project sequence".to_owned()))?,
            fields,
        },
    );
    for label in labels {
        group.push(issue_uid, Operation::LabelAdd { label });
    }
    let mut sums = PointSums::new(database);
    sums.child(input.parent.as_deref(), &key, input.points);
    let mut notices = sums.append(transaction, &mut group)?;
    if let Some(points) = rule_points {
        notices.insert(0, PointNotice::Rule { key: key.clone(), points });
    }
    Ok((key, issue_uid, group, notices))
}

/// Resolves a key typed by the user: an issue's current key first, then an alias. A key that was
/// renumbered (05 §6.2) is an alias `<key>~xxxx`; the bare `<key>` also finds it when no issue
/// holds that key now. When it could mean two or more issues, the candidates are listed and
/// nothing is chosen.
pub(crate) fn resolve_issue_key(connection: &Connection, key: &str) -> AppResult<String> {
    let current = connection
        .query_row("SELECT key FROM issues WHERE key = ?1", [key], |row| row.get::<_, String>(0))
        .optional()?;
    if let Some(current) = current {
        return Ok(current);
    }
    let mut candidates = connection
        .prepare(
            "SELECT DISTINCT issue_key FROM issue_key_aliases
             WHERE alias = ?1 OR (instr(?1,'~') = 0 AND substr(alias,1,length(?1)+1) = ?1||'~')
             ORDER BY issue_key",
        )?
        .query_map([key], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    match candidates.len() {
        0 => Err(AppError::NotFound(format!("issue {key}"))),
        1 => Ok(candidates.remove(0)),
        _ => Err(AppError::Invalid(format!(
            "issue key {key} is ambiguous: it was the key of {} (renumbered); use one of them",
            candidates.join(", ")
        ))),
    }
}

fn raw_issue(connection: &Connection, key: &str) -> AppResult<RawIssue> {
    connection
        .query_row(
            "SELECT i.key, i.project_key, i.seq, i.issue_type, it.hierarchy, i.parent_key, i.summary, i.description_md,
                    i.status, s.category, s.pinned, i.priority, i.start_date, i.due_date, i.story_points,
                    i.created_at, i.updated_at, i.resolved_at, i.archived_at, i.version
             FROM issues i
             JOIN issue_types it ON it.project_key = i.project_key AND it.name = i.issue_type
             JOIN statuses s ON s.project_key = i.project_key AND s.name = i.status
             WHERE i.key = ?1",
            [key],
            |row| {
                Ok(RawIssue {
                    key: row.get(0)?,
                    project: row.get(1)?,
                    seq: row.get(2)?,
                    issue_type: row.get(3)?,
                    hierarchy: row.get(4)?,
                    parent: row.get(5)?,
                    summary: row.get(6)?,
                    description: row.get(7)?,
                    status: row.get(8)?,
                    category: row.get(9)?,
                    pinned: row.get::<_, i64>(10)? != 0,
                    priority: row.get(11)?,
                    start: row.get(12)?,
                    due: row.get(13)?,
                    points: row.get(14)?,
                    created: row.get(15)?,
                    updated: row.get(16)?,
                    resolved: row.get(17)?,
                    archived: row.get(18)?,
                    version: row.get(19)?,
                })
            },
        )
        .optional()?
        .ok_or_else(|| AppError::NotFound(format!("issue {key}")))
}

fn unfinished_descendants(connection: &Connection, key: &str) -> AppResult<Vec<(String, String)>> {
    let mut statement = connection.prepare(
        "WITH RECURSIVE descendants(key, status, category) AS (
             SELECT issue.key, issue.status, status.category
             FROM issues issue
             JOIN statuses status ON status.project_key = issue.project_key AND status.name = issue.status
             WHERE issue.parent_key = ?1
             UNION ALL
             SELECT issue.key, issue.status, status.category
             FROM issues issue
             JOIN descendants parent ON issue.parent_key = parent.key
             JOIN statuses status ON status.project_key = issue.project_key AND status.name = issue.status
         )
         SELECT key, status FROM descendants WHERE category <> 'done' ORDER BY key",
    )?;
    statement
        .query_map([key], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(AppError::from)
}

fn plan_transition(connection: &Connection, key: &str, requested_status: &str, if_version: Option<i64>) -> AppResult<TransitionPlan> {
    let old = raw_issue(connection, key)?;
    check_version(&old, if_version)?;
    let (new_status, new_category) =
        status(connection, &old.project, requested_status)?.ok_or_else(|| AppError::NotFound(format!("status {requested_status}")))?;
    if new_status != old.status {
        let constrained: i64 = connection.query_row("SELECT EXISTS(SELECT 1 FROM transitions WHERE project_key = ?1)", [&old.project], |row| {
            row.get(0)
        })?;
        if constrained != 0 {
            let allowed: i64 = connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM transitions WHERE project_key = ?1 AND to_status = ?2 AND (from_status = ?3 OR from_status IS NULL))",
                params![old.project, new_status, old.status],
                |row| row.get(0),
            )?;
            if allowed == 0 {
                return Err(AppError::Workflow(format!(
                    "{} cannot transition from {} to {new_status}",
                    old.key, old.status
                )));
            }
        }
    }
    Ok(TransitionPlan {
        old,
        new_status,
        new_category,
    })
}

/// Adds the one operation of a transition: the status, and the resolution and start dates that follow
/// from it. Returns the start date it left alone because of the due date, if any.
fn push_transition(
    transaction: &Transaction<'_>,
    group: &mut OpGroup,
    plan: TransitionPlan,
    now: jiff::Timestamp,
    database: &Path,
) -> AppResult<Option<SkippedStartDate>> {
    let resolved = match (plan.old.category.as_str(), plan.new_category.as_str()) {
        (old_category, "done") if old_category != "done" => Some(clock::format_timestamp(now)),
        ("done", new_category) if new_category != "done" => None,
        _ => plan.old.resolved.clone(),
    };
    let mut fields = BTreeMap::from([("status".to_owned(), json!(plan.new_status))]);
    if plan.old.resolved != resolved {
        fields.insert("resolved_at".to_owned(), json!(resolved));
    }
    let mut skipped = None;
    if starts_today(transaction, &plan, database)? {
        let today = crate::time::local_date(now);
        let start = today.to_string();
        if plan.old.start.as_deref() != Some(start.as_str()) {
            match plan.old.due.as_deref().and_then(crate::time::parse_date).filter(|due| today > *due) {
                Some(due) => {
                    skipped = Some(SkippedStartDate {
                        key: plan.old.key.clone(),
                        due,
                        today,
                    });
                }
                None => {
                    fields.insert("start_date".to_owned(), json!(start));
                }
            }
        }
    }
    group.push(issue_uid(transaction, &plan.old.key)?, Operation::IssueSet { fields });
    Ok(skipped)
}

/// Whether `transition.set_start_date` makes today the start date in this transition: the issue
/// enters an in-progress status, and either has no start date or leaves a `new` status for the first
/// time (a planned date gives way to the actual one). The configuration is read here, at write time;
/// the operation log carries only the resulting date.
fn starts_today(connection: &Connection, plan: &TransitionPlan, database: &Path) -> AppResult<bool> {
    if plan.old.category == "indeterminate" || plan.new_category != "indeterminate" || !crate::config::transition_set_start_date(database).0 {
        return Ok(false);
    }
    Ok(plan.old.start.is_none() || (plan.old.category == "new" && !was_in_progress(connection, &plan.old)?))
}

/// Whether the status history of `issue` names a status of category `indeterminate`. The old values
/// count too: an issue can be created in progress, which records no status change.
fn was_in_progress(connection: &Connection, issue: &RawIssue) -> AppResult<bool> {
    Ok(connection.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM events e
           JOIN statuses s ON s.project_key = ?2 AND s.category = 'indeterminate' AND s.name IN (e.old_value, e.new_value)
           WHERE e.issue_key = ?1 AND e.kind = 'transitioned' AND e.field = 'status'
         )",
        params![issue.key, issue.project],
        |row| row.get(0),
    )?)
}

fn issue_uid(connection: &Connection, key: &str) -> AppResult<EntityUid> {
    let value: String = connection.query_row("SELECT uid FROM issues WHERE key=?1", [key], |row| row.get(0))?;
    value
        .parse()
        .map_err(|error| AppError::Internal(format!("invalid issue uid {value}: {error}")))
}

fn active_label_tags(connection: &Connection, issue: EntityUid, label: &str) -> AppResult<BTreeSet<OpId>> {
    let mut statement = connection.prepare("SELECT tag FROM label_tags WHERE issue_uid=?1 AND label=?2 AND removed IS NULL ORDER BY tag")?;
    statement
        .query_map(params![issue.to_string(), label], |row| row.get::<_, String>(0))?
        .map(|value| {
            let value = value?;
            value
                .parse()
                .map_err(|error| AppError::Internal(format!("invalid label tag {value}: {error}")))
        })
        .collect()
}

fn active_link_tags(connection: &Connection, source: EntityUid, link_type: &str, target: EntityUid) -> AppResult<BTreeSet<OpId>> {
    let mut statement = connection.prepare(
        "SELECT tag FROM link_tags
         WHERE source_uid=?1 AND link_type=?2 AND target_uid=?3 AND removed IS NULL ORDER BY tag",
    )?;
    statement
        .query_map(params![source.to_string(), link_type, target.to_string()], |row| row.get::<_, String>(0))?
        .map(|value| {
            let value = value?;
            value
                .parse()
                .map_err(|error| AppError::Internal(format!("invalid link tag {value}: {error}")))
        })
        .collect()
}

fn labels(connection: &Connection, key: &str) -> AppResult<Vec<String>> {
    let mut statement = connection.prepare("SELECT label FROM labels WHERE issue_key = ?1 ORDER BY label")?;
    Ok(statement.query_map([key], |row| row.get(0))?.collect::<Result<Vec<_>, _>>()?)
}

fn comments(connection: &Connection, key: &str) -> AppResult<Vec<CommentView>> {
    let mut statement = connection.prepare("SELECT id, body_md, created_at, updated_at, source FROM comments WHERE issue_key = ?1 ORDER BY id")?;
    Ok(statement
        .query_map([key], |row| {
            Ok(CommentView {
                id: row.get(0)?,
                body: row.get(1)?,
                created: row.get(2)?,
                updated: row.get(3)?,
                source: row.get(4)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?)
}

fn history(connection: &Connection, key: &str) -> AppResult<Vec<HistoryView>> {
    let mut statement = connection.prepare("SELECT at, actor, kind, field, old_value, new_value FROM events WHERE issue_key = ?1 ORDER BY id")?;
    Ok(statement
        .query_map([key], |row| {
            Ok(HistoryView {
                at: row.get(0)?,
                actor: row.get(1)?,
                kind: row.get(2)?,
                field: row.get(3)?,
                old: row.get(4)?,
                new: row.get(5)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?)
}

fn check_version(issue: &RawIssue, expected: Option<i64>) -> AppResult<()> {
    if let Some(expected) = expected.filter(|expected| *expected != issue.version) {
        Err(AppError::Conflict {
            key: issue.key.clone(),
            expected,
            actual: issue.version,
        })
    } else {
        Ok(())
    }
}

pub(crate) fn validate_hierarchy(connection: &Connection, project: &str, hierarchy: i64, parent_key: Option<&str>) -> AppResult<()> {
    match (hierarchy, parent_key) {
        (1, Some(_)) => Err(AppError::Hierarchy("hierarchy 1 issues cannot have a parent".to_owned())),
        (1 | 0, None) => Ok(()),
        (-1, None) => Err(AppError::Hierarchy("hierarchy -1 issues require a parent".to_owned())),
        (0 | -1, Some(parent_key)) => {
            let parent = raw_issue(connection, parent_key)?;
            let expected = if hierarchy == 0 { 1 } else { 0 };
            if parent.project == project && parent.hierarchy == expected {
                Ok(())
            } else {
                Err(AppError::Hierarchy(format!(
                    "parent {parent_key} must be a hierarchy {expected} issue in project {project}"
                )))
            }
        }
        _ => Err(AppError::Internal(format!("invalid hierarchy {hierarchy}"))),
    }
}

#[derive(Clone, Copy)]
pub(crate) struct RequiredValues<'a> {
    pub(crate) due: Option<&'a str>,
    pub(crate) start: Option<&'a str>,
    pub(crate) priority: Option<&'a str>,
    pub(crate) points: Option<f64>,
    pub(crate) description: &'a str,
}

impl RequiredValues<'_> {
    fn has_value(self, field: &str) -> bool {
        match field {
            "due_date" => self.due.is_some(),
            "start_date" => self.start.is_some(),
            "priority" => self.priority.is_some(),
            "story_points" => self.points.is_some(),
            "description" => !self.description.is_empty(),
            _ => false,
        }
    }
}

pub(crate) fn validate_required(connection: &Connection, project: &str, issue_type: &str, values: RequiredValues<'_>) -> AppResult<()> {
    validate_required_where(connection, project, issue_type, |field| !values.has_value(field))
}

fn validate_required_edit(
    connection: &Connection,
    project: &str,
    issue_type: &str,
    before: RequiredValues<'_>,
    after: RequiredValues<'_>,
) -> AppResult<()> {
    validate_required_where(connection, project, issue_type, |field| {
        before.has_value(field) && !after.has_value(field)
    })
}

fn validate_required_where(connection: &Connection, project: &str, issue_type: &str, is_missing: impl Fn(&str) -> bool) -> AppResult<()> {
    let mut statement = connection.prepare("SELECT field FROM required_fields WHERE project_key = ?1 AND issue_type = ?2")?;
    let required = statement
        .query_map(params![project, issue_type], |row| row.get::<_, String>(0))?
        .collect::<Result<BTreeSet<_>, _>>()?;
    let missing = REQUIRED_FIELD_ORDER
        .into_iter()
        .filter(|field| required.contains(*field) && is_missing(field))
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(AppError::MissingFields(missing))
    }
}

fn push_change(changes: &mut Vec<(&'static str, Option<String>, Option<String>)>, field: &'static str, old: Option<&str>, new: Option<&str>) {
    if old != new {
        changes.push((field, old.map(str::to_owned), new.map(str::to_owned)));
    }
}
