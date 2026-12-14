//! Sprint lifecycle, membership, and burndown persistence.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use jiff::civil::Date;
use rusqlite::{Connection, OptionalExtension as _, TransactionBehavior, params, params_from_iter};
use serde::Serialize;
use serde_json::{Value, json};

use crate::clock;
use crate::error::{AppError, AppResult};
use crate::sync::{EntityUid, OpId, Operation};

use super::Store;
use super::issues::IssueView;
use super::oplog::{OpGroup, append_apply_commit};
use super::projects::ensure_project;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SprintReference {
    pub id: i64,
    pub name: String,
    pub state: String,
    /// `12~xxxx` while the sprint has lost its number to another and its creator has not
    /// renumbered it yet (05 §6.2); absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provisional_id: Option<String>,
    /// The sprint's row id: unlike the number, it names one sprint while two share a number.
    #[serde(skip)]
    pub row: i64,
}

/// How a sprint is named: by its number, as the user types it (when two share it, the one that
/// keeps it), or by its row id, which internal references use (05 §6.2).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SprintAt {
    Number(i64),
    Row(i64),
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct IssueSprintValues {
    pub sprint: Option<SprintReference>,
    pub closed_sprints: Vec<i64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SprintData {
    pub id: i64,
    pub project: String,
    pub name: String,
    pub state: String,
    pub start: Option<String>,
    pub end: Option<String>,
    pub goal: String,
    pub created: String,
    pub completed: Option<String>,
    pub days_left: Option<i64>,
    /// `12~xxxx` while the sprint has lost its number to another and its creator has not
    /// renumbered it yet (05 §6.2); absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provisional_id: Option<String>,
    /// The sprint's row id: unlike the number, it names one sprint while two share a number.
    #[serde(skip)]
    pub row: i64,
}

#[derive(Debug, Serialize)]
pub struct SprintView {
    pub schema: &'static str,
    #[serde(flatten)]
    pub sprint: SprintData,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issues: Option<Vec<IssueView>>,
}

#[derive(Debug, Serialize)]
pub struct SprintList {
    pub schema: &'static str,
    pub sprints: Vec<SprintData>,
}

#[derive(Debug, Serialize)]
pub struct DeletedSprint {
    pub schema: &'static str,
    pub id: i64,
    pub project: String,
    pub name: String,
    pub state: String,
    pub returned_to_backlog: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct BurndownView {
    pub schema: &'static str,
    pub sprint: SprintData,
    pub days: Vec<BurndownDay>,
}

#[derive(Debug, Serialize)]
pub struct BurndownDay {
    pub date: String,
    pub total: usize,
    pub done: usize,
    pub remaining: usize,
    pub added: usize,
    pub removed: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct VelocitySprint {
    pub id: i64,
    pub name: String,
    pub start_date: Option<String>,
    pub end_date: Option<String>,
    pub completed_at: String,
    pub completed_points: f64,
    pub completed_issues: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct VelocityView {
    pub sprints: Vec<VelocitySprint>,
    pub average_last_3: Option<f64>,
}

#[derive(Debug)]
pub struct CreateSprintInput {
    pub project: String,
    pub name: Option<String>,
    pub start: Option<String>,
    pub end: Option<String>,
    pub goal: Option<String>,
}

#[derive(Debug, Default)]
pub struct EditSprintInput {
    pub name: Option<String>,
    pub start: Option<Option<String>>,
    pub end: Option<Option<String>>,
    pub goal: Option<String>,
}

#[derive(Clone, Debug)]
struct RawSprint {
    id: i64,
    uid: Option<String>,
    seq: i64,
    project: String,
    name: String,
    state: String,
    start: Option<String>,
    end: Option<String>,
    goal: String,
    created: String,
    completed: Option<String>,
}

#[derive(Debug)]
struct Membership {
    issue_key: String,
    added_at: String,
    removed_at: Option<String>,
}

impl Store {
    pub fn create_sprint(&mut self, input: CreateSprintInput, actor: &str) -> AppResult<SprintView> {
        let mut input = input;
        input.project = self.resolve_project_key(&input.project)?;
        let now_value = clock::now()?;
        let today = crate::time::local_date(now_value);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_project(&transaction, &input.project)?;

        let latest_end = transaction
            .query_row(
                "SELECT MAX(end_date) FROM sprints WHERE project_key = ?1 AND state IN ('future', 'active')",
                [&input.project],
                |row| row.get::<_, Option<String>>(0),
            )?
            .map(|value| parse_date(&value))
            .transpose()?;
        let default_start = match latest_end {
            Some(end) => std::cmp::max(
                today,
                crate::time::checked_add_days(end, 1).map_err(|_| AppError::Invalid(crate::time::SUPPORTED_DATE_RANGE.to_owned()))?,
            ),
            None => today,
        };
        let start = input.start.as_deref().map(parse_date).transpose()?.unwrap_or(default_start);
        let end = match input.end.as_deref() {
            Some(value) => parse_date(value)?,
            None => crate::time::checked_add_days(start, 6).map_err(|_| AppError::Invalid(crate::time::SUPPORTED_DATE_RANGE.to_owned()))?,
        };
        validate_date_order(Some(start), Some(end))?;
        let name = input.name.unwrap_or_else(|| format!("Sprint-{}", start.iso_week_date().week()));
        if name.trim().is_empty() {
            return Err(AppError::Invalid("sprint name must not be empty".to_owned()));
        }
        let goal = input.goal.unwrap_or_default();
        let seq = next_sprint_seq(&transaction)?;
        let project_uid = project_uid(&transaction, &input.project)?;
        let mut group = OpGroup::new(&transaction, actor, now_value)?;
        let uid = group.new_entity();
        group.push(
            uid,
            Operation::SprintCreate {
                project: project_uid.to_string(),
                seq: u64::try_from(seq).map_err(|_| AppError::Internal("negative sprint sequence".to_owned()))?,
                fields: BTreeMap::from([
                    ("name".to_owned(), json!(name)),
                    ("state".to_owned(), json!("future")),
                    ("start_date".to_owned(), json!(start.to_string())),
                    ("end_date".to_owned(), json!(end.to_string())),
                    ("goal".to_owned(), json!(goal)),
                    ("completed_at".to_owned(), Value::Null),
                ]),
                external_id: None,
            },
        );
        let operations = group.finish("sprint_create", format!("sprint create {name}"));
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        self.sprint(seq, false)
    }

    pub fn edit_sprint(&mut self, id: i64, input: EditSprintInput, actor: &str) -> AppResult<SprintView> {
        self.edit_sprint_at(SprintAt::Number(id), input, actor)
    }

    pub fn edit_sprint_at(&mut self, at: SprintAt, input: EditSprintInput, actor: &str) -> AppResult<SprintView> {
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let old = raw_sprint_at(&transaction, at)?;
        if old.state == "closed" {
            return Err(AppError::Workflow("closed sprints cannot be edited".to_owned()));
        }
        let name = input.name.unwrap_or_else(|| old.name.clone());
        if name.trim().is_empty() {
            return Err(AppError::Invalid("sprint name must not be empty".to_owned()));
        }
        let start = input.start.unwrap_or_else(|| old.start.clone());
        let end = input.end.unwrap_or_else(|| old.end.clone());
        let parsed_start = start.as_deref().map(parse_date).transpose()?;
        let parsed_end = end.as_deref().map(parse_date).transpose()?;
        validate_date_order(parsed_start, parsed_end)?;
        let goal = input.goal.unwrap_or_else(|| old.goal.clone());
        let changes = [
            ("name", Some(old.name.as_str()), Some(name.as_str())),
            ("start", old.start.as_deref(), start.as_deref()),
            ("end", old.end.as_deref(), end.as_deref()),
            ("goal", Some(old.goal.as_str()), Some(goal.as_str())),
        ];
        let changes = changes.into_iter().filter(|(_, before, after)| before != after).collect::<Vec<_>>();
        if changes.is_empty() {
            transaction.commit()?;
            return self.sprint_by_row(old.id, false);
        }
        let mut fields = BTreeMap::new();
        for (field, _, _) in changes {
            match field {
                "name" => fields.insert("name".to_owned(), json!(name)),
                "start" => fields.insert("start_date".to_owned(), json!(start)),
                "end" => fields.insert("end_date".to_owned(), json!(end)),
                "goal" => fields.insert("goal".to_owned(), json!(goal)),
                _ => None,
            };
        }
        let mut group = OpGroup::new(&transaction, actor, now)?;
        group.push(sprint_uid(&transaction, old.id)?, Operation::SprintSet { fields });
        let operations = group.finish("sprint_edit", format!("sprint edit {}", old.name));
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        self.sprint_by_row(old.id, false)
    }

    pub fn start_sprint(&mut self, id: i64, actor: &str) -> AppResult<SprintView> {
        self.start_sprint_at(SprintAt::Number(id), actor)
    }

    pub fn start_sprint_at(&mut self, at: SprintAt, actor: &str) -> AppResult<SprintView> {
        let now_value = clock::now()?;
        let today_date = crate::time::local_date(now_value);
        let today = today_date.to_string();
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let sprint = raw_sprint_at(&transaction, at)?;
        if sprint.state != "future" {
            return Err(AppError::Workflow("only future sprints can be started".to_owned()));
        }
        let active = transaction
            .query_row(
                "SELECT seq FROM sprints WHERE project_key = ?1 AND state = 'active' ORDER BY seq LIMIT 1",
                [&sprint.project],
                |row| row.get::<_, i64>(0),
            )
            .optional()?;
        if let Some(active) = active {
            return Err(AppError::Workflow(format!(
                "project {} already has active sprint {active}",
                sprint.project
            )));
        }
        let effective_start = sprint.start.as_deref().map(parse_date).transpose()?.unwrap_or(today_date);
        let end = sprint.end.as_deref().map(parse_date).transpose()?;
        validate_date_order(Some(effective_start), end)?;
        let mut fields = BTreeMap::from([("state".to_owned(), json!("active"))]);
        if sprint.start.is_none() {
            fields.insert("start_date".to_owned(), json!(today));
        }
        let mut group = OpGroup::new(&transaction, actor, now_value)?;
        group.push(sprint_uid(&transaction, sprint.id)?, Operation::SprintSet { fields });
        let operations = group.finish("sprint_start", format!("sprint start {}", sprint.name));
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        self.sprint_by_row(sprint.id, false)
    }

    /// Completes an active sprint and carries its open issues into a new future sprint, in one
    /// transaction. The new sprint runs for seven days from the day after the completed sprint's
    /// end (today when it has none) and is named `Sprint-<ISO week of its start>`.
    pub fn complete_sprint_into_new(&mut self, id: i64, actor: &str) -> AppResult<(SprintView, SprintView)> {
        self.complete_sprint_into_new_at(SprintAt::Number(id), actor)
    }

    pub fn complete_sprint_into_new_at(&mut self, at: SprintAt, actor: &str) -> AppResult<(SprintView, SprintView)> {
        let now_value = clock::now()?;
        let today = crate::time::local_date(now_value);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let sprint = raw_sprint_at(&transaction, at)?;
        if sprint.state != "active" {
            return Err(AppError::Workflow("only active sprints can be completed".to_owned()));
        }
        let (name, start, end) = checked_next_sprint_fields(sprint.end.as_deref().map(parse_date).transpose()?, today)?;
        let new_seq = next_sprint_seq(&transaction)?;
        let project_uid = project_uid(&transaction, &sprint.project)?;
        let mut group = OpGroup::new(&transaction, actor, now_value)?;
        let new_uid = group.new_entity();
        group.push(
            new_uid,
            Operation::SprintCreate {
                project: project_uid.to_string(),
                seq: u64::try_from(new_seq).map_err(|_| AppError::Internal("negative sprint sequence".to_owned()))?,
                fields: BTreeMap::from([
                    ("name".to_owned(), json!(name)),
                    ("state".to_owned(), json!("future")),
                    ("start_date".to_owned(), json!(start.to_string())),
                    ("end_date".to_owned(), json!(end.to_string())),
                    ("goal".to_owned(), json!("")),
                    ("completed_at".to_owned(), Value::Null),
                ]),
                external_id: None,
            },
        );
        push_close_sprint(&transaction, &mut group, &sprint, Some(new_uid), now_value)?;
        let operations = group.finish("sprint_complete", format!("sprint complete {} → {name}", sprint.name));
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        let new_row = self
            .connection
            .query_row("SELECT id FROM sprints WHERE uid = ?1", [new_uid.to_string()], |row| row.get::<_, i64>(0))?;
        Ok((self.sprint_by_row(sprint.id, false)?, self.sprint_by_row(new_row, false)?))
    }

    pub fn complete_sprint(&mut self, id: i64, carry_over: &str, actor: &str) -> AppResult<SprintView> {
        let carry_over = if carry_over == "backlog" {
            None
        } else {
            Some(SprintAt::Number(
                carry_over
                    .parse::<i64>()
                    .map_err(|_| AppError::Invalid("carry-over must be a sprint id or backlog".to_owned()))?,
            ))
        };
        self.complete_sprint_at(SprintAt::Number(id), carry_over, actor)
    }

    /// Completes an active sprint; its open issues go to `carry_over`, or to the backlog.
    pub fn complete_sprint_at(&mut self, at: SprintAt, carry_over: Option<SprintAt>, actor: &str) -> AppResult<SprintView> {
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let sprint = raw_sprint_at(&transaction, at)?;
        if sprint.state != "active" {
            return Err(AppError::Workflow("only active sprints can be completed".to_owned()));
        }
        let target = if let Some(target_at) = carry_over {
            let target = raw_sprint_at(&transaction, target_at)?;
            if target.id == sprint.id {
                return Err(AppError::Workflow("a sprint cannot carry over to itself".to_owned()));
            }
            if target.project != sprint.project {
                return Err(AppError::Workflow("carry-over sprint must belong to the same project".to_owned()));
            }
            if target.state != "future" {
                return Err(AppError::Workflow("carry-over sprint must be future".to_owned()));
            }
            Some(target)
        } else {
            None
        };
        let target_uid = target.as_ref().map(|target| sprint_uid(&transaction, target.id)).transpose()?;
        let target_name = target.as_ref().map_or("backlog", |value| value.name.as_str());
        let summary = format!("sprint complete {} → {target_name}", sprint.name);
        let mut group = OpGroup::new(&transaction, actor, now)?;
        push_close_sprint(&transaction, &mut group, &sprint, target_uid, now)?;
        let operations = group.finish("sprint_complete", summary);
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        self.sprint_by_row(sprint.id, false)
    }

    pub fn sprint_issue_count(&self, id: i64) -> AppResult<usize> {
        self.sprint_issue_count_at(SprintAt::Number(id))
    }

    pub fn sprint_issue_count_at(&self, at: SprintAt) -> AppResult<usize> {
        let sprint = raw_sprint_at(&self.connection, at)?;
        let id = sprint.seq;
        let count = self.connection.query_row(
            "SELECT COUNT(*) FROM sprint_issues WHERE sprint_id = ?1 AND removed_at IS NULL",
            [sprint.id],
            |row| row.get::<_, i64>(0),
        )?;
        usize::try_from(count).map_err(|_| AppError::Internal(format!("invalid issue count for sprint {id}")))
    }

    pub fn delete_sprint(&mut self, id: i64, actor: &str) -> AppResult<DeletedSprint> {
        self.delete_sprint_at(SprintAt::Number(id), actor)
    }

    pub fn delete_sprint_at(&mut self, at: SprintAt, actor: &str) -> AppResult<DeletedSprint> {
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let sprint = raw_sprint_at(&transaction, at)?;
        if sprint.state == "closed" {
            return Err(AppError::Workflow("closed sprints cannot be deleted".to_owned()));
        }
        let mut statement = transaction.prepare(
            "SELECT si.issue_key FROM sprint_issues si
             JOIN issues i ON i.key = si.issue_key
             WHERE si.sprint_id = ?1 AND si.removed_at IS NULL
             ORDER BY i.seq",
        )?;
        let returned_to_backlog = statement
            .query_map([sprint.id], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        drop(statement);
        let mut group = OpGroup::new(&transaction, actor, now)?;
        group.push(sprint_uid(&transaction, sprint.id)?, Operation::SprintDelete);
        let operations = group.finish("sprint_delete", format!("sprint delete {}", sprint.name));
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        Ok(DeletedSprint {
            schema: "rs-tickets.sprint-deleted/v1",
            id: sprint.seq,
            project: sprint.project,
            name: sprint.name,
            state: sprint.state,
            returned_to_backlog,
        })
    }

    pub fn add_to_sprint(&mut self, id: i64, issue_keys: &[String], actor: &str) -> AppResult<SprintView> {
        self.add_to_sprint_at(SprintAt::Number(id), issue_keys, actor)
    }

    pub fn add_to_sprint_at(&mut self, at: SprintAt, issue_keys: &[String], actor: &str) -> AppResult<SprintView> {
        let issue_keys = issue_keys.iter().map(|key| self.resolve_issue_key(key)).collect::<AppResult<Vec<_>>>()?;
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let sprint = raw_sprint_at(&transaction, at)?;
        if !matches!(sprint.state.as_str(), "future" | "active") {
            return Err(AppError::Workflow("issues can only be added to future or active sprints".to_owned()));
        }
        for issue_key in &issue_keys {
            validate_movable_issue(&transaction, issue_key, &sprint.project)?;
        }
        let mut group = OpGroup::new(&transaction, actor, now)?;
        let target_uid = sprint_uid(&transaction, sprint.id)?;
        let mut timestamped = false;
        for issue_key in &issue_keys {
            let current = open_sprint_for_issue(&transaction, issue_key)?;
            if current == Some(sprint.id) {
                continue;
            }
            if !timestamped {
                group.push(target_uid, Operation::SprintSet { fields: BTreeMap::new() });
                timestamped = true;
            }
            let issue_uid = issue_uid(&transaction, issue_key)?;
            group.push(target_uid, Operation::SprintMemberAdd { issue: issue_uid });
            if let Some(old_row) = current {
                let old = raw_sprint_by_row(&transaction, old_row)?;
                let old_uid = sprint_uid(&transaction, old.id)?;
                group.push(
                    old_uid,
                    Operation::SprintMemberRemove {
                        issue: issue_uid,
                        tags: active_sprint_tags(&transaction, old_uid, issue_uid)?,
                        retract: false,
                    },
                );
            }
        }
        let operations = group.finish("sprint_add", format!("sprint add {} issue(s) to {}", issue_keys.len(), sprint.name));
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        self.sprint_by_row(sprint.id, true)
    }

    pub fn remove_from_sprints(&mut self, issue_keys: &[String], actor: &str) -> AppResult<Vec<String>> {
        let issue_keys = issue_keys.iter().map(|key| self.resolve_issue_key(key)).collect::<AppResult<Vec<_>>>()?;
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for issue_key in &issue_keys {
            validate_level_zero(&transaction, issue_key)?;
        }
        let mut removed = Vec::new();
        let mut group = OpGroup::new(&transaction, actor, now)?;
        let mut timestamped = false;
        for issue_key in &issue_keys {
            let Some(old_row) = open_sprint_for_issue(&transaction, issue_key)? else {
                continue;
            };
            let old = raw_sprint_by_row(&transaction, old_row)?;
            let old_uid = sprint_uid(&transaction, old.id)?;
            let issue_uid = issue_uid(&transaction, issue_key)?;
            if !timestamped {
                group.push(old_uid, Operation::SprintSet { fields: BTreeMap::new() });
                timestamped = true;
            }
            group.push(
                old_uid,
                Operation::SprintMemberRemove {
                    issue: issue_uid,
                    tags: active_sprint_tags(&transaction, old_uid, issue_uid)?,
                    retract: false,
                },
            );
            removed.push(issue_key.clone());
        }
        let operations = group.finish("sprint_remove", format!("sprint remove {} issue(s)", issue_keys.len()));
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        Ok(removed)
    }

    /// The sprint the user means by number `id` (when two share it, the one that keeps it).
    pub fn sprint(&self, id: i64, include_issues: bool) -> AppResult<SprintView> {
        let raw = raw_sprint(&self.connection, id)?;
        self.sprint_view(raw, include_issues)
    }

    /// The sprint whose row id is `row`. Internal references use this, never the number, which two
    /// sprints may share until one is renumbered (05 §6.2).
    pub fn sprint_by_row(&self, row: i64, include_issues: bool) -> AppResult<SprintView> {
        let raw = raw_sprint_by_row(&self.connection, row)?;
        self.sprint_view(raw, include_issues)
    }

    fn sprint_view(&self, raw: RawSprint, include_issues: bool) -> AppResult<SprintView> {
        let raw_id = raw.id;
        let sprint = sprint_data_of(&self.connection, raw, clock::today()?)?;
        let issues = if include_issues {
            let mut statement = self.connection.prepare(
                "SELECT si.issue_key FROM sprint_issues si JOIN issues i ON i.key = si.issue_key
                 WHERE si.sprint_id = ?1 AND si.removed_at IS NULL ORDER BY i.seq",
            )?;
            let keys = statement
                .query_map([raw_id], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Some(
                keys.into_iter()
                    .map(|key| self.issue(&key, false, false))
                    .collect::<AppResult<Vec<_>>>()?,
            )
        } else {
            None
        };
        Ok(SprintView {
            schema: "rs-tickets.sprint/v1",
            sprint,
            issues,
        })
    }

    pub fn sprints(&self, project: &str, states: &[String]) -> AppResult<SprintList> {
        let project = self.resolve_project_key(project)?;
        ensure_project(&self.connection, &project)?;
        for state in states {
            if !matches!(state.as_str(), "future" | "active" | "closed") {
                return Err(AppError::Invalid(format!("invalid sprint state {state}")));
            }
        }
        let mut statement = self.connection.prepare(
            "SELECT id FROM sprints WHERE project_key = ?1
             ORDER BY CASE state WHEN 'active' THEN 0 WHEN 'future' THEN 1 ELSE 2 END,
                      CASE WHEN state = 'future' THEN start_date END IS NULL,
                      CASE WHEN state = 'future' THEN start_date END,
                      CASE WHEN state = 'closed' THEN end_date END DESC,
                      seq, id",
        )?;
        let ids = statement
            .query_map([&project], |row| row.get::<_, i64>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let today = clock::today()?;
        let sprints = ids
            .into_iter()
            .map(|id| raw_sprint_by_row(&self.connection, id).and_then(|raw| sprint_data_of(&self.connection, raw, today)))
            .collect::<AppResult<Vec<_>>>()?
            .into_iter()
            .filter(|sprint| states.is_empty() || states.contains(&sprint.state))
            .collect();
        Ok(SprintList {
            schema: "rs-tickets.sprints/v1",
            sprints,
        })
    }

    pub fn burndown(&self, id: i64) -> AppResult<BurndownView> {
        self.burndown_at(SprintAt::Number(id))
    }

    pub fn burndown_at(&self, at: SprintAt) -> AppResult<BurndownView> {
        let today = clock::today()?;
        let raw = raw_sprint_at(&self.connection, at)?;
        let raw_id = raw.id;
        let sprint = sprint_data_of(&self.connection, raw, today)?;
        let start = sprint
            .start
            .as_deref()
            .map(parse_date)
            .transpose()?
            .ok_or_else(|| AppError::Invalid("sprint has no start date".to_owned()))?;
        let end = sprint.end.as_deref().map(parse_date).transpose()?.unwrap_or(today).min(today);
        let memberships = sprint_memberships(&self.connection, raw_id)?;
        let status_categories = status_categories(&self.connection, &sprint.project)?;
        let mut days = Vec::new();
        let mut day = start;
        while day <= end {
            let active = memberships
                .iter()
                .filter(|membership| membership_is_active(membership, day))
                .collect::<Vec<_>>();
            let mut done = 0;
            for membership in &active {
                if issue_category_at(&self.connection, &membership.issue_key, day, &status_categories)? == "done" {
                    done += 1;
                }
            }
            let total = active.len();
            days.push(BurndownDay {
                date: day.to_string(),
                total,
                done,
                remaining: total - done,
                added: memberships
                    .iter()
                    .filter(|membership| timestamp_date(&membership.added_at).is_ok_and(|date| date == day))
                    .count(),
                removed: memberships
                    .iter()
                    .filter(|membership| {
                        membership
                            .removed_at
                            .as_deref()
                            .is_some_and(|at| timestamp_date(at).is_ok_and(|date| date == day))
                    })
                    .count(),
            });
            if day == end {
                break;
            }
            let Ok(next) = crate::time::checked_add_days(day, 1) else {
                break;
            };
            day = next;
        }
        Ok(BurndownView {
            schema: "rs-tickets.burndown/v1",
            sprint,
            days,
        })
    }

    pub fn velocity(&self, project: &str, last: usize) -> AppResult<VelocityView> {
        let project = self.resolve_project_key(project)?;
        let mut statement = self.connection.prepare(
            "SELECT sp.seq, sp.name, sp.start_date, sp.end_date, sp.completed_at,
                    COALESCE(SUM(CASE WHEN i.resolved_at IS NOT NULL AND i.resolved_at <= sp.completed_at
                                      THEN COALESCE(i.story_points, 0) ELSE 0 END), 0),
                    SUM(CASE WHEN i.resolved_at IS NOT NULL AND i.resolved_at <= sp.completed_at THEN 1 ELSE 0 END)
             FROM sprints sp
             LEFT JOIN sprint_issues si ON si.sprint_id = sp.id AND si.removed_at IS NULL
             LEFT JOIN issues i ON i.key = si.issue_key
             WHERE sp.project_key = ?1 AND sp.state = 'closed' AND sp.completed_at IS NOT NULL
             GROUP BY sp.id
             ORDER BY sp.completed_at DESC, sp.seq DESC, sp.id DESC",
        )?;
        let all = statement
            .query_map([project], |row| {
                let count = row.get::<_, i64>(6)?;
                Ok(VelocitySprint {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    start_date: row.get(2)?,
                    end_date: row.get(3)?,
                    completed_at: row.get(4)?,
                    completed_points: row.get(5)?,
                    completed_issues: usize::try_from(count).unwrap_or_default(),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let recent = all.iter().take(3).collect::<Vec<_>>();
        let average_last_3 = (!recent.is_empty()).then(|| recent.iter().map(|sprint| sprint.completed_points).sum::<f64>() / recent.len() as f64);
        Ok(VelocityView {
            sprints: all.into_iter().take(last).collect(),
            average_last_3,
        })
    }
}

pub(crate) fn issue_sprints<'a>(
    connection: &Connection,
    issues: impl IntoIterator<Item = (&'a str, Option<&'a str>, i64)>,
) -> AppResult<HashMap<String, IssueSprintValues>> {
    let issue_memberships = issues
        .into_iter()
        .map(|(key, parent, hierarchy)| {
            let membership_key = if hierarchy == -1 { parent.unwrap_or(key) } else { key };
            (key.to_owned(), membership_key.to_owned())
        })
        .collect::<Vec<_>>();
    let membership_keys = issue_memberships
        .iter()
        .map(|(_, membership_key)| membership_key.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let mut memberships = HashMap::<String, IssueSprintValues>::new();
    for keys in membership_keys.chunks(900) {
        let placeholders = std::iter::repeat_n("?", keys.len()).collect::<Vec<_>>().join(",");
        let sql = format!(
            "SELECT si.issue_key, sp.seq, sp.name, sp.state, sp.id, sp.uid
             FROM sprint_issues si JOIN sprints sp ON sp.id = si.sprint_id
             WHERE si.removed_at IS NULL AND si.issue_key IN ({placeholders})
             ORDER BY si.issue_key, CASE sp.state WHEN 'active' THEN 0 WHEN 'future' THEN 1 ELSE 2 END, sp.seq, sp.id"
        );
        let mut statement = connection.prepare(&sql)?;
        let rows = statement.query_map(params_from_iter(keys), |row| {
            Ok((
                row.get::<_, String>(0)?,
                SprintReference {
                    id: row.get(1)?,
                    name: row.get(2)?,
                    state: row.get(3)?,
                    provisional_id: None,
                    row: row.get(4)?,
                },
                row.get::<_, Option<String>>(5)?,
            ))
        })?;
        for row in rows {
            let (membership_key, mut sprint, uid) = row?;
            sprint.provisional_id = provisional_label(connection, sprint.id, uid.as_deref())?;
            let values = memberships.entry(membership_key).or_default();
            match sprint.state.as_str() {
                "active" | "future" if values.sprint.is_none() => values.sprint = Some(sprint),
                "closed" => values.closed_sprints.push(sprint.id),
                _ => {}
            }
        }
    }
    Ok(issue_memberships
        .into_iter()
        .map(|(issue_key, membership_key)| {
            let values = memberships.get(&membership_key).cloned().unwrap_or_default();
            (issue_key, values)
        })
        .collect())
}

/// The clock that gave a sprint its number: its latest `sprint.rekey`, else its earliest create
/// (05 §6.2). Of two sprints with one number, the earlier claim keeps it.
pub(super) const SPRINT_CLAIM: &str = "COALESCE((SELECT hlc FROM field_clock WHERE entity_uid=sprints.uid AND field='$rekey'),
                                     (SELECT hlc FROM field_clock WHERE entity_uid=sprints.uid AND field='$create'),'')";

/// The sprint with number `seq`; when two share it, the one that keeps it.
fn raw_sprint(connection: &Connection, seq: i64) -> AppResult<RawSprint> {
    raw_sprint_where(connection, &format!("seq = ?1 ORDER BY {SPRINT_CLAIM}, uid LIMIT 1"), seq)?
        .ok_or_else(|| AppError::NotFound(format!("sprint {seq}")))
}

fn raw_sprint_at(connection: &Connection, at: SprintAt) -> AppResult<RawSprint> {
    match at {
        SprintAt::Number(seq) => raw_sprint(connection, seq),
        SprintAt::Row(row) => raw_sprint_by_row(connection, row),
    }
}

/// The sprint whose row id is `id`.
fn raw_sprint_by_row(connection: &Connection, id: i64) -> AppResult<RawSprint> {
    raw_sprint_where(connection, "id = ?1", id)?.ok_or_else(|| AppError::NotFound(format!("sprint row {id}")))
}

fn raw_sprint_where(connection: &Connection, condition: &str, value: i64) -> AppResult<Option<RawSprint>> {
    Ok(connection
        .query_row(
            &format!(
                "SELECT id, seq, project_key, name, state, start_date, end_date, goal, created_at, completed_at, uid FROM sprints WHERE {condition}"
            ),
            [value],
            |row| {
                Ok(RawSprint {
                    id: row.get(0)?,
                    seq: row.get(1)?,
                    project: row.get(2)?,
                    name: row.get(3)?,
                    state: row.get(4)?,
                    start: row.get(5)?,
                    end: row.get(6)?,
                    goal: row.get(7)?,
                    created: row.get(8)?,
                    completed: row.get(9)?,
                    uid: row.get(10)?,
                })
            },
        )
        .optional()?)
}

/// `12~xxxx` when another sprint keeps the sprint's number.
fn provisional_id(connection: &Connection, raw: &RawSprint) -> AppResult<Option<String>> {
    provisional_label(connection, raw.seq, raw.uid.as_deref())
}

/// `12~xxxx` for the sprint numbered `seq` with `uid` when another sprint keeps the number.
fn provisional_label(connection: &Connection, seq: i64, uid: Option<&str>) -> AppResult<Option<String>> {
    let Some(uid) = uid else { return Ok(None) };
    let keeper: Option<String> = connection
        .query_row(
            &format!("SELECT uid FROM sprints WHERE seq = ?1 ORDER BY {SPRINT_CLAIM}, uid LIMIT 1"),
            [seq],
            |row| row.get(0),
        )
        .optional()?;
    Ok((keeper.as_deref() != Some(uid)).then(|| format!("{seq}~{}", &uid[uid.len().saturating_sub(4)..])))
}

fn sprint_data_of(connection: &Connection, raw: RawSprint, today: Date) -> AppResult<SprintData> {
    let provisional_id = provisional_id(connection, &raw)?;
    let days_left = if raw.state == "active" {
        raw.end
            .as_deref()
            .map(parse_date)
            .transpose()?
            .map(|end| crate::time::days_between(end, today).max(0))
    } else {
        None
    };
    Ok(SprintData {
        row: raw.id,
        id: raw.seq,
        project: raw.project,
        name: raw.name,
        state: raw.state,
        start: raw.start,
        end: raw.end,
        goal: raw.goal,
        created: raw.created,
        completed: raw.completed,
        days_left,
        provisional_id,
    })
}

fn validate_movable_issue(connection: &Connection, key: &str, project: &str) -> AppResult<()> {
    let issue_project = validate_level_zero(connection, key)?;
    if issue_project == project {
        Ok(())
    } else {
        Err(AppError::Workflow(format!(
            "issue {key} belongs to project {issue_project}, not {project}"
        )))
    }
}

fn validate_level_zero(connection: &Connection, key: &str) -> AppResult<String> {
    let issue = connection
        .query_row(
            "SELECT i.project_key, it.hierarchy FROM issues i
             JOIN issue_types it ON it.project_key = i.project_key AND it.name = i.issue_type WHERE i.key = ?1",
            [key],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
        )
        .optional()?
        .ok_or_else(|| AppError::NotFound(format!("issue {key}")))?;
    if issue.1 == 0 {
        Ok(issue.0)
    } else {
        Err(AppError::Hierarchy(format!("issue {key} must have hierarchy 0")))
    }
}

/// The row id of the open sprint the issue belongs to.
fn open_sprint_for_issue(connection: &Connection, key: &str) -> AppResult<Option<i64>> {
    connection
        .query_row(
            "SELECT sp.id FROM sprint_issues si JOIN sprints sp ON sp.id = si.sprint_id
             WHERE si.issue_key = ?1 AND si.removed_at IS NULL AND sp.state IN ('future', 'active')
             ORDER BY CASE sp.state WHEN 'active' THEN 0 ELSE 1 END, sp.seq, sp.id LIMIT 1",
            [key],
            |row| row.get(0),
        )
        .optional()
        .map_err(AppError::from)
}

pub(super) fn next_sprint_seq(connection: &Connection) -> AppResult<i64> {
    connection
        .query_row(
            "SELECT MAX(
                COALESCE((SELECT MAX(seq) FROM sprints),0),
                COALESCE((SELECT seq FROM sqlite_sequence WHERE name='sprints'),0)
             ) + 1",
            [],
            |row| row.get(0),
        )
        .map_err(AppError::from)
}

fn project_uid(connection: &Connection, project: &str) -> AppResult<EntityUid> {
    let value: String = connection.query_row("SELECT uid FROM projects WHERE key=?1", [project], |row| row.get(0))?;
    value
        .parse()
        .map_err(|error| AppError::Internal(format!("invalid project uid {value}: {error}")))
}

fn sprint_uid(connection: &Connection, id: i64) -> AppResult<EntityUid> {
    let value: String = connection.query_row("SELECT uid FROM sprints WHERE id=?1", [id], |row| row.get(0))?;
    value
        .parse()
        .map_err(|error| AppError::Internal(format!("invalid sprint uid {value}: {error}")))
}

fn issue_uid(connection: &Connection, key: &str) -> AppResult<EntityUid> {
    let value: String = connection.query_row("SELECT uid FROM issues WHERE key=?1", [key], |row| row.get(0))?;
    value
        .parse()
        .map_err(|error| AppError::Internal(format!("invalid issue uid {value}: {error}")))
}

fn active_sprint_tags(connection: &Connection, sprint: EntityUid, issue: EntityUid) -> AppResult<BTreeSet<OpId>> {
    let mut statement = connection.prepare(
        "SELECT t.tag FROM sprint_member_tags t
         WHERE t.sprint_uid=?1 AND t.issue_uid=?2 AND t.removed IS NULL
         ORDER BY t.tag",
    )?;
    statement
        .query_map(params![sprint.to_string(), issue.to_string()], |row| row.get::<_, String>(0))?
        .map(|value| {
            let value = value?;
            value
                .parse()
                .map_err(|error| AppError::Internal(format!("invalid sprint member tag {value}: {error}")))
        })
        .collect()
}

fn parse_date(value: &str) -> AppResult<Date> {
    if value.len() != 10 || value.as_bytes().get(4) != Some(&b'-') || value.as_bytes().get(7) != Some(&b'-') {
        return Err(AppError::Invalid(format!("invalid date {value}")));
    }
    crate::time::parse_date(value).ok_or_else(|| AppError::Invalid(format!("invalid date {value}")))
}

fn validate_date_order(start: Option<Date>, end: Option<Date>) -> AppResult<()> {
    if start.zip(end).is_some_and(|(start, end)| start > end) {
        Err(AppError::Invalid("sprint start date must not be after end date".to_owned()))
    } else {
        Ok(())
    }
}

fn sprint_memberships(connection: &Connection, id: i64) -> AppResult<Vec<Membership>> {
    let mut statement = connection.prepare("SELECT issue_key, added_at, removed_at FROM sprint_issues WHERE sprint_id = ?1 ORDER BY id")?;
    Ok(statement
        .query_map([id], |row| {
            Ok(Membership {
                issue_key: row.get(0)?,
                added_at: row.get(1)?,
                removed_at: row.get(2)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?)
}

fn membership_is_active(membership: &Membership, day: Date) -> bool {
    timestamp_date(&membership.added_at).is_ok_and(|added| added <= day)
        && membership
            .removed_at
            .as_deref()
            .is_none_or(|removed| timestamp_date(removed).is_ok_and(|removed| removed > day))
}

fn timestamp_date(value: &str) -> AppResult<Date> {
    crate::time::parse_timestamp(value)
        .map(crate::time::local_date)
        .map_err(|error| AppError::Internal(format!("invalid stored timestamp {value}: {error}")))
}

fn issue_category_at(connection: &Connection, key: &str, day: Date, status_categories: &HashMap<String, String>) -> AppResult<String> {
    let current_status = connection
        .query_row("SELECT status FROM issues WHERE key = ?1", [key], |row| row.get::<_, String>(0))
        .optional()?
        .ok_or_else(|| AppError::NotFound(format!("issue {key}")))?;
    let mut statement =
        connection.prepare("SELECT at, old_value, new_value FROM events WHERE issue_key = ?1 AND kind = 'transitioned' ORDER BY id")?;
    let transitions = statement
        .query_map([key], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut status_at_end = None;
    let mut first_after = None;
    for (at, old, new) in transitions {
        if timestamp_date(&at)? <= day {
            status_at_end = new;
        } else if first_after.is_none() {
            first_after = old;
        }
    }
    let status = status_at_end.or(first_after).unwrap_or(current_status);
    Ok(status_category(status_categories, &status).to_owned())
}

fn status_category<'a>(status_categories: &'a HashMap<String, String>, status: &str) -> &'a str {
    status_categories.get(status).map(String::as_str).unwrap_or("new")
}

fn status_categories(connection: &Connection, project: &str) -> AppResult<HashMap<String, String>> {
    let mut categories = HashMap::new();
    let mut statement = connection.prepare("SELECT name, category FROM statuses WHERE project_key = ?1 ORDER BY position, name")?;
    for row in statement.query_map([project], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))? {
        let (name, category) = row?;
        categories.insert(name, category);
    }

    let raw_statuses = connection
        .query_row(
            "SELECT json FROM import_raw WHERE source = 'jira' AND entity = 'statuses' AND entity_id = ?1",
            [project],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    let mut categories_by_id = HashMap::new();
    if let Some(raw_statuses) = raw_statuses {
        let value: Value = serde_json::from_str(&raw_statuses)?;
        for status in value
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|entry| entry.get("statuses").and_then(Value::as_array).into_iter().flatten())
        {
            if let (Some(id), Some(category)) = (
                status.get("id").and_then(json_id),
                status.pointer("/statusCategory/key").and_then(Value::as_str),
            ) {
                categories_by_id.insert(id, category.to_owned());
            }
        }
    }

    if categories_by_id.is_empty() {
        return Ok(categories);
    }
    let mut statement = connection.prepare(
        "SELECT raw.json FROM import_raw raw
         JOIN issues issue ON issue.key = raw.entity_id
         WHERE raw.source = 'jira' AND raw.entity = 'changelog' AND issue.project_key = ?1
         ORDER BY raw.entity_id",
    )?;
    let changelogs = statement
        .query_map([project], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for changelog in changelogs {
        let value: Value = serde_json::from_str(&changelog)?;
        for item in value
            .get("values")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .flat_map(|history| history.get("items").and_then(Value::as_array).into_iter().flatten())
            .filter(|item| {
                item.get("field")
                    .and_then(Value::as_str)
                    .is_some_and(|field| field.eq_ignore_ascii_case("status"))
            })
        {
            for (name_field, id_field) in [("fromString", "from"), ("toString", "to")] {
                let Some(name) = item.get(name_field).and_then(Value::as_str) else {
                    continue;
                };
                let Some(id) = item.get(id_field).and_then(json_id) else {
                    continue;
                };
                if let Some(category) = categories_by_id.get(&id) {
                    categories.entry(name.to_owned()).or_insert_with(|| category.clone());
                }
            }
        }
    }
    Ok(categories)
}

fn json_id(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::to_owned)
        .or_else(|| value.as_i64().map(|value| value.to_string()))
}

/// Adds operations that move open issues to `target` (or the backlog) and close the sprint.
fn push_close_sprint(
    transaction: &Connection,
    group: &mut OpGroup,
    sprint: &RawSprint,
    target: Option<EntityUid>,
    now: jiff::Timestamp,
) -> AppResult<()> {
    let mut statement = transaction.prepare(
        "SELECT i.uid
         FROM sprint_issues si
         JOIN issues i ON i.key = si.issue_key
         JOIN statuses st ON st.project_key = i.project_key AND st.name = i.status
         WHERE si.sprint_id = ?1 AND si.removed_at IS NULL AND st.category <> 'done'
         ORDER BY i.seq",
    )?;
    let incomplete = statement
        .query_map([sprint.id], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    drop(statement);
    let source_uid = sprint_uid(transaction, sprint.id)?;
    group.push(source_uid, Operation::SprintSet { fields: BTreeMap::new() });
    for issue in incomplete {
        let issue: EntityUid = issue
            .parse()
            .map_err(|error| AppError::Internal(format!("invalid issue uid {issue}: {error}")))?;
        if let Some(target) = target {
            group.push(target, Operation::SprintMemberAdd { issue });
        }
        group.push(
            source_uid,
            Operation::SprintMemberRemove {
                issue,
                tags: active_sprint_tags(transaction, source_uid, issue)?,
                retract: false,
            },
        );
    }
    group.push(
        source_uid,
        Operation::SprintSet {
            fields: BTreeMap::from([
                ("state".to_owned(), json!("closed")),
                ("completed_at".to_owned(), json!(clock::format_timestamp(now))),
            ]),
        },
    );
    Ok(())
}

/// Name and dates for the sprint that follows one ending on `previous_end`.
pub fn next_sprint_fields(previous_end: Option<Date>, today: Date) -> (String, Date, Date) {
    let start = previous_end.map_or(today, |end| crate::time::saturating_add_days(end, 1));
    let end = crate::time::saturating_add_days(start, 6);
    (format!("Sprint-{}", start.iso_week_date().week()), start, end)
}

fn checked_next_sprint_fields(previous_end: Option<Date>, today: Date) -> AppResult<(String, Date, Date)> {
    let start = match previous_end {
        Some(end) => crate::time::checked_add_days(end, 1).map_err(|_| AppError::Invalid(crate::time::SUPPORTED_DATE_RANGE.to_owned()))?,
        None => today,
    };
    let end = crate::time::checked_add_days(start, 6).map_err(|_| AppError::Invalid(crate::time::SUPPORTED_DATE_RANGE.to_owned()))?;
    Ok((format!("Sprint-{}", start.iso_week_date().week()), start, end))
}
