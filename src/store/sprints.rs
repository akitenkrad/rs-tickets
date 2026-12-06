//! Sprint lifecycle, membership, and burndown persistence.

use std::collections::{BTreeSet, HashMap};

use chrono::{DateTime, Datelike as _, Duration, Local, NaiveDate};
use rusqlite::{Connection, OptionalExtension as _, Transaction, TransactionBehavior, params, params_from_iter};
use serde::Serialize;
use serde_json::Value;

use crate::clock;
use crate::error::{AppError, AppResult};

use super::Store;
use super::issues::IssueView;
use super::operations::{StoredSprint, StoredSprintMembership, insert_operation};
use super::projects::ensure_project;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SprintReference {
    pub id: i64,
    pub name: String,
    pub state: String,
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
        let today = now_value.with_timezone(&Local).date_naive();
        let now = clock::format_timestamp(now_value);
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
        let default_start = latest_end.map_or(today, |end| std::cmp::max(today, end + Duration::days(1)));
        let start = input.start.as_deref().map(parse_date).transpose()?.unwrap_or(default_start);
        let end = input.end.as_deref().map(parse_date).transpose()?.unwrap_or(start + Duration::days(6));
        validate_date_order(Some(start), Some(end))?;
        let name = input.name.unwrap_or_else(|| format!("Sprint-{}", start.iso_week().week()));
        if name.trim().is_empty() {
            return Err(AppError::Invalid("sprint name must not be empty".to_owned()));
        }
        let goal = input.goal.unwrap_or_default();
        transaction.execute(
            "INSERT INTO sprints(project_key, name, state, start_date, end_date, goal, created_at) VALUES (?1, ?2, 'future', ?3, ?4, ?5, ?6)",
            params![input.project, name, start.to_string(), end.to_string(), goal, now],
        )?;
        let id = transaction.last_insert_rowid();
        let operation_id = insert_operation(&transaction, &now, actor, "sprint_create", &format!("sprint create {name}"))?;
        insert_sprint_event(
            &transaction,
            operation_id,
            &now,
            actor,
            None,
            id,
            "sprint_created",
            None,
            None,
            Some(&id.to_string()),
        )?;
        transaction.commit()?;
        self.sprint(id, false)
    }

    pub fn edit_sprint(&mut self, id: i64, input: EditSprintInput, actor: &str) -> AppResult<SprintView> {
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let old = raw_sprint(&transaction, id)?;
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
            return self.sprint(id, false);
        }
        let operation_id = insert_operation(&transaction, &now, actor, "sprint_edit", &format!("sprint edit {}", old.name))?;
        transaction.execute(
            "UPDATE sprints SET name = ?2, start_date = ?3, end_date = ?4, goal = ?5 WHERE id = ?1",
            params![id, name, start, end, goal],
        )?;
        for (field, before, after) in changes {
            insert_sprint_event(
                &transaction,
                operation_id,
                &now,
                actor,
                None,
                id,
                "sprint_changed",
                Some(field),
                before,
                after,
            )?;
        }
        transaction.commit()?;
        self.sprint(id, false)
    }

    pub fn start_sprint(&mut self, id: i64, actor: &str) -> AppResult<SprintView> {
        let now_value = clock::now()?;
        let today_date = now_value.with_timezone(&Local).date_naive();
        let today = today_date.to_string();
        let now = clock::format_timestamp(now_value);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let sprint = raw_sprint(&transaction, id)?;
        if sprint.state != "future" {
            return Err(AppError::Workflow("only future sprints can be started".to_owned()));
        }
        let active = transaction
            .query_row(
                "SELECT id FROM sprints WHERE project_key = ?1 AND state = 'active' LIMIT 1",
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
        let operation_id = insert_operation(&transaction, &now, actor, "sprint_start", &format!("sprint start {}", sprint.name))?;
        transaction.execute(
            "UPDATE sprints SET state = 'active', start_date = COALESCE(start_date, ?2) WHERE id = ?1",
            params![id, today],
        )?;
        insert_sprint_event(
            &transaction,
            operation_id,
            &now,
            actor,
            None,
            id,
            "sprint_started",
            None,
            Some("future"),
            Some("active"),
        )?;
        if sprint.start.is_none() {
            insert_sprint_event(
                &transaction,
                operation_id,
                &now,
                actor,
                None,
                id,
                "sprint_changed",
                Some("start"),
                None,
                Some(&today),
            )?;
        }
        transaction.commit()?;
        self.sprint(id, false)
    }

    /// Completes an active sprint and carries its open issues into a new future sprint, in one
    /// transaction. The new sprint runs for seven days from the day after the completed sprint's
    /// end (today when it has none) and is named `Sprint-<ISO week of its start>`.
    pub fn complete_sprint_into_new(&mut self, id: i64, actor: &str) -> AppResult<(SprintView, SprintView)> {
        let now_value = clock::now()?;
        let today = now_value.with_timezone(&Local).date_naive();
        let now = clock::format_timestamp(now_value);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let sprint = raw_sprint(&transaction, id)?;
        if sprint.state != "active" {
            return Err(AppError::Workflow("only active sprints can be completed".to_owned()));
        }
        let (name, start, end) = next_sprint_fields(sprint.end.as_deref().map(parse_date).transpose()?, today);
        transaction.execute(
            "INSERT INTO sprints(project_key, name, state, start_date, end_date, goal, created_at) VALUES (?1, ?2, 'future', ?3, ?4, '', ?5)",
            params![sprint.project, name, start.to_string(), end.to_string(), now],
        )?;
        let new_id = transaction.last_insert_rowid();
        let operation_id = insert_operation(
            &transaction,
            &now,
            actor,
            "sprint_complete",
            &format!("sprint complete {} → {name}", sprint.name),
        )?;
        insert_sprint_event(
            &transaction,
            operation_id,
            &now,
            actor,
            None,
            new_id,
            "sprint_created",
            None,
            None,
            Some(&new_id.to_string()),
        )?;
        let target = raw_sprint(&transaction, new_id)?;
        close_sprint(&transaction, &sprint, Some(&target), operation_id, &now, actor)?;
        transaction.commit()?;
        Ok((self.sprint(id, false)?, self.sprint(new_id, false)?))
    }

    pub fn complete_sprint(&mut self, id: i64, carry_over: &str, actor: &str) -> AppResult<SprintView> {
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let sprint = raw_sprint(&transaction, id)?;
        if sprint.state != "active" {
            return Err(AppError::Workflow("only active sprints can be completed".to_owned()));
        }
        let target = if carry_over == "backlog" {
            None
        } else {
            let target_id = carry_over
                .parse::<i64>()
                .map_err(|_| AppError::Invalid("carry-over must be a sprint id or backlog".to_owned()))?;
            let target = raw_sprint(&transaction, target_id)?;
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
        };
        let target_name = target.as_ref().map_or("backlog", |value| value.name.as_str());
        let operation_id = insert_operation(
            &transaction,
            &now,
            actor,
            "sprint_complete",
            &format!("sprint complete {} → {target_name}", sprint.name),
        )?;
        close_sprint(&transaction, &sprint, target.as_ref(), operation_id, &now, actor)?;
        transaction.commit()?;
        self.sprint(id, false)
    }

    pub fn sprint_issue_count(&self, id: i64) -> AppResult<usize> {
        raw_sprint(&self.connection, id)?;
        let count = self.connection.query_row(
            "SELECT COUNT(*) FROM sprint_issues WHERE sprint_id = ?1 AND removed_at IS NULL",
            [id],
            |row| row.get::<_, i64>(0),
        )?;
        usize::try_from(count).map_err(|_| AppError::Internal(format!("invalid issue count for sprint {id}")))
    }

    pub fn delete_sprint(&mut self, id: i64, actor: &str) -> AppResult<DeletedSprint> {
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let sprint = raw_sprint(&transaction, id)?;
        if sprint.state == "closed" {
            return Err(AppError::Workflow("closed sprints cannot be deleted".to_owned()));
        }
        let mut statement = transaction.prepare(
            "SELECT si.issue_key FROM sprint_issues si
             JOIN issues i ON i.key = si.issue_key
             WHERE si.sprint_id = ?1 AND si.removed_at IS NULL
             ORDER BY i.seq",
        )?;
        let returned_to_backlog = statement.query_map([id], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
        drop(statement);
        let old_id = id.to_string();
        let memberships = transaction
            .prepare("SELECT id, issue_key, added_at, removed_at FROM sprint_issues WHERE sprint_id = ?1 ORDER BY id")?
            .query_map([id], |row| {
                Ok(StoredSprintMembership {
                    id: row.get(0)?,
                    issue_key: row.get(1)?,
                    added_at: row.get(2)?,
                    removed_at: row.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let stored = serde_json::to_string(&StoredSprint {
            id: sprint.id,
            project: sprint.project.clone(),
            name: sprint.name.clone(),
            state: sprint.state.clone(),
            start: sprint.start.clone(),
            end: sprint.end.clone(),
            goal: sprint.goal.clone(),
            created: sprint.created.clone(),
            completed: sprint.completed.clone(),
            memberships,
        })?;
        let operation_id = insert_operation(&transaction, &now, actor, "sprint_delete", &format!("sprint delete {}", sprint.name))?;
        for issue_key in &returned_to_backlog {
            insert_sprint_event(
                &transaction,
                operation_id,
                &now,
                actor,
                Some(issue_key),
                id,
                "sprint_moved",
                None,
                Some(&old_id),
                Some("backlog"),
            )?;
        }
        insert_sprint_event(
            &transaction,
            operation_id,
            &now,
            actor,
            None,
            id,
            "sprint_snapshot",
            None,
            Some(&stored),
            None,
        )?;
        insert_sprint_event(
            &transaction,
            operation_id,
            &now,
            actor,
            None,
            id,
            "sprint_deleted",
            None,
            Some(&sprint.name),
            None,
        )?;
        transaction.execute("DELETE FROM sprint_issues WHERE sprint_id = ?1", [id])?;
        transaction.execute("DELETE FROM sprints WHERE id = ?1", [id])?;
        transaction.commit()?;
        Ok(DeletedSprint {
            schema: "rs-tickets.sprint-deleted/v1",
            id: sprint.id,
            project: sprint.project,
            name: sprint.name,
            state: sprint.state,
            returned_to_backlog,
        })
    }

    pub fn add_to_sprint(&mut self, id: i64, issue_keys: &[String], actor: &str) -> AppResult<SprintView> {
        let issue_keys = issue_keys.iter().map(|key| self.resolve_issue_key(key)).collect::<AppResult<Vec<_>>>()?;
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let sprint = raw_sprint(&transaction, id)?;
        if !matches!(sprint.state.as_str(), "future" | "active") {
            return Err(AppError::Workflow("issues can only be added to future or active sprints".to_owned()));
        }
        for issue_key in &issue_keys {
            validate_movable_issue(&transaction, issue_key, &sprint.project)?;
        }
        let mut operation_id = None;
        for issue_key in &issue_keys {
            let current = open_sprint_for_issue(&transaction, issue_key)?;
            if current == Some(id) {
                continue;
            }
            if let Some(old_id) = current {
                transaction.execute(
                    "UPDATE sprint_issues SET removed_at = ?3 WHERE sprint_id = ?1 AND issue_key = ?2 AND removed_at IS NULL",
                    params![old_id, issue_key, now],
                )?;
            }
            transaction.execute(
                "INSERT INTO sprint_issues(sprint_id, issue_key, added_at) VALUES (?1, ?2, ?3)",
                params![id, issue_key, now],
            )?;
            let operation_id = match operation_id {
                Some(value) => value,
                None => {
                    let value = insert_operation(
                        &transaction,
                        &now,
                        actor,
                        "sprint_add",
                        &format!("sprint add {} issue(s) to {}", issue_keys.len(), sprint.name),
                    )?;
                    operation_id = Some(value);
                    value
                }
            };
            let old_value = current.map_or_else(|| "backlog".to_owned(), |old| old.to_string());
            insert_sprint_event(
                &transaction,
                operation_id,
                &now,
                actor,
                Some(issue_key),
                id,
                "sprint_moved",
                None,
                Some(&old_value),
                Some(&id.to_string()),
            )?;
            if let Some(old_id) = current {
                insert_sprint_event(&transaction, operation_id, &now, actor, None, old_id, "sprint_touched", None, None, None)?;
            }
        }
        transaction.commit()?;
        self.sprint(id, true)
    }

    pub fn remove_from_sprints(&mut self, issue_keys: &[String], actor: &str) -> AppResult<Vec<String>> {
        let issue_keys = issue_keys.iter().map(|key| self.resolve_issue_key(key)).collect::<AppResult<Vec<_>>>()?;
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for issue_key in &issue_keys {
            validate_level_zero(&transaction, issue_key)?;
        }
        let mut removed = Vec::new();
        let mut operation_id = None;
        for issue_key in &issue_keys {
            let Some(old_id) = open_sprint_for_issue(&transaction, issue_key)? else {
                continue;
            };
            transaction.execute(
                "UPDATE sprint_issues SET removed_at = ?3 WHERE sprint_id = ?1 AND issue_key = ?2 AND removed_at IS NULL",
                params![old_id, issue_key, now],
            )?;
            let operation_id = match operation_id {
                Some(value) => value,
                None => {
                    let value = insert_operation(
                        &transaction,
                        &now,
                        actor,
                        "sprint_remove",
                        &format!("sprint remove {} issue(s)", issue_keys.len()),
                    )?;
                    operation_id = Some(value);
                    value
                }
            };
            insert_sprint_event(
                &transaction,
                operation_id,
                &now,
                actor,
                Some(issue_key),
                old_id,
                "sprint_moved",
                None,
                Some(&old_id.to_string()),
                Some("backlog"),
            )?;
            removed.push(issue_key.clone());
        }
        transaction.commit()?;
        Ok(removed)
    }

    pub fn sprint(&self, id: i64, include_issues: bool) -> AppResult<SprintView> {
        let sprint = sprint_data(&self.connection, id, clock::today()?)?;
        let issues = if include_issues {
            let mut statement = self.connection.prepare(
                "SELECT si.issue_key FROM sprint_issues si JOIN issues i ON i.key = si.issue_key
                 WHERE si.sprint_id = ?1 AND si.removed_at IS NULL ORDER BY i.seq",
            )?;
            let keys = statement.query_map([id], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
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
                      id",
        )?;
        let ids = statement
            .query_map([&project], |row| row.get::<_, i64>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let today = clock::today()?;
        let sprints = ids
            .into_iter()
            .map(|id| sprint_data(&self.connection, id, today))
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
        let today = clock::today()?;
        let sprint = sprint_data(&self.connection, id, today)?;
        let start = sprint
            .start
            .as_deref()
            .map(parse_date)
            .transpose()?
            .ok_or_else(|| AppError::Invalid("sprint has no start date".to_owned()))?;
        let end = sprint.end.as_deref().map(parse_date).transpose()?.unwrap_or(today).min(today);
        let memberships = sprint_memberships(&self.connection, id)?;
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
            day += Duration::days(1);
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
            "SELECT sp.id, sp.name, sp.start_date, sp.end_date, sp.completed_at,
                    COALESCE(SUM(CASE WHEN i.resolved_at IS NOT NULL AND i.resolved_at <= sp.completed_at
                                      THEN COALESCE(i.story_points, 0) ELSE 0 END), 0),
                    SUM(CASE WHEN i.resolved_at IS NOT NULL AND i.resolved_at <= sp.completed_at THEN 1 ELSE 0 END)
             FROM sprints sp
             LEFT JOIN sprint_issues si ON si.sprint_id = sp.id AND si.removed_at IS NULL
             LEFT JOIN issues i ON i.key = si.issue_key
             WHERE sp.project_key = ?1 AND sp.state = 'closed' AND sp.completed_at IS NOT NULL
             GROUP BY sp.id
             ORDER BY sp.completed_at DESC, sp.id DESC",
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
            "SELECT si.issue_key, sp.id, sp.name, sp.state
             FROM sprint_issues si JOIN sprints sp ON sp.id = si.sprint_id
             WHERE si.removed_at IS NULL AND si.issue_key IN ({placeholders})
             ORDER BY si.issue_key, CASE sp.state WHEN 'active' THEN 0 WHEN 'future' THEN 1 ELSE 2 END, sp.id"
        );
        let mut statement = connection.prepare(&sql)?;
        let rows = statement.query_map(params_from_iter(keys), |row| {
            Ok((
                row.get::<_, String>(0)?,
                SprintReference {
                    id: row.get(1)?,
                    name: row.get(2)?,
                    state: row.get(3)?,
                },
            ))
        })?;
        for row in rows {
            let (membership_key, sprint) = row?;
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

fn raw_sprint(connection: &Connection, id: i64) -> AppResult<RawSprint> {
    connection
        .query_row(
            "SELECT id, project_key, name, state, start_date, end_date, goal, created_at, completed_at FROM sprints WHERE id = ?1",
            [id],
            |row| {
                Ok(RawSprint {
                    id: row.get(0)?,
                    project: row.get(1)?,
                    name: row.get(2)?,
                    state: row.get(3)?,
                    start: row.get(4)?,
                    end: row.get(5)?,
                    goal: row.get(6)?,
                    created: row.get(7)?,
                    completed: row.get(8)?,
                })
            },
        )
        .optional()?
        .ok_or_else(|| AppError::NotFound(format!("sprint {id}")))
}

fn sprint_data(connection: &Connection, id: i64, today: NaiveDate) -> AppResult<SprintData> {
    let raw = raw_sprint(connection, id)?;
    let days_left = if raw.state == "active" {
        raw.end.as_deref().map(parse_date).transpose()?.map(|end| (end - today).num_days().max(0))
    } else {
        None
    };
    Ok(SprintData {
        id: raw.id,
        project: raw.project,
        name: raw.name,
        state: raw.state,
        start: raw.start,
        end: raw.end,
        goal: raw.goal,
        created: raw.created,
        completed: raw.completed,
        days_left,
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

fn open_sprint_for_issue(connection: &Connection, key: &str) -> AppResult<Option<i64>> {
    connection
        .query_row(
            "SELECT sp.id FROM sprint_issues si JOIN sprints sp ON sp.id = si.sprint_id
             WHERE si.issue_key = ?1 AND si.removed_at IS NULL AND sp.state IN ('future', 'active')
             ORDER BY CASE sp.state WHEN 'active' THEN 0 ELSE 1 END, sp.id LIMIT 1",
            [key],
            |row| row.get(0),
        )
        .optional()
        .map_err(AppError::from)
}

#[allow(clippy::too_many_arguments)]
fn insert_sprint_event(
    transaction: &Transaction<'_>,
    operation_id: i64,
    at: &str,
    actor: &str,
    issue_key: Option<&str>,
    sprint_id: i64,
    kind: &str,
    field: Option<&str>,
    old: Option<&str>,
    new: Option<&str>,
) -> AppResult<()> {
    transaction.execute(
        "INSERT INTO events(at, actor, issue_key, sprint_id, kind, field, old_value, new_value, operation_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![at, actor, issue_key, sprint_id, kind, field, old, new, operation_id],
    )?;
    Ok(())
}

fn parse_date(value: &str) -> AppResult<NaiveDate> {
    if value.len() != 10 || value.as_bytes().get(4) != Some(&b'-') || value.as_bytes().get(7) != Some(&b'-') {
        return Err(AppError::Invalid(format!("invalid date {value}")));
    }
    NaiveDate::parse_from_str(value, "%Y-%m-%d").map_err(|_| AppError::Invalid(format!("invalid date {value}")))
}

fn validate_date_order(start: Option<NaiveDate>, end: Option<NaiveDate>) -> AppResult<()> {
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

fn membership_is_active(membership: &Membership, day: NaiveDate) -> bool {
    timestamp_date(&membership.added_at).is_ok_and(|added| added <= day)
        && membership
            .removed_at
            .as_deref()
            .is_none_or(|removed| timestamp_date(removed).is_ok_and(|removed| removed > day))
}

fn timestamp_date(value: &str) -> AppResult<NaiveDate> {
    DateTime::parse_from_rfc3339(value)
        .map(|time| time.with_timezone(&Local).date_naive())
        .map_err(|error| AppError::Internal(format!("invalid stored timestamp {value}: {error}")))
}

fn issue_category_at(connection: &Connection, key: &str, day: NaiveDate, status_categories: &HashMap<String, String>) -> AppResult<String> {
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

/// Moves the sprint's open issues to `target` (or the backlog) and closes it, inside `transaction`.
fn close_sprint(
    transaction: &rusqlite::Transaction<'_>,
    sprint: &RawSprint,
    target: Option<&RawSprint>,
    operation_id: i64,
    now: &str,
    actor: &str,
) -> AppResult<()> {
    let id = sprint.id;
    if let Some(target) = target {
        insert_sprint_event(transaction, operation_id, now, actor, None, target.id, "sprint_touched", None, None, None)?;
    }
    let mut statement = transaction.prepare(
        "SELECT si.issue_key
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
    for issue_key in incomplete {
        transaction.execute(
            "UPDATE sprint_issues SET removed_at = ?3 WHERE sprint_id = ?1 AND issue_key = ?2 AND removed_at IS NULL",
            params![id, issue_key, now],
        )?;
        let new_value = if let Some(target) = target {
            transaction.execute(
                "INSERT INTO sprint_issues(sprint_id, issue_key, added_at) VALUES (?1, ?2, ?3)",
                params![target.id, issue_key, now],
            )?;
            target.id.to_string()
        } else {
            "backlog".to_owned()
        };
        insert_sprint_event(
            transaction,
            operation_id,
            now,
            actor,
            Some(&issue_key),
            id,
            "sprint_moved",
            None,
            Some(&id.to_string()),
            Some(&new_value),
        )?;
    }
    transaction.execute("UPDATE sprints SET state = 'closed', completed_at = ?2 WHERE id = ?1", params![id, now])?;
    insert_sprint_event(
        transaction,
        operation_id,
        now,
        actor,
        None,
        id,
        "sprint_completed",
        None,
        Some("active"),
        Some("closed"),
    )?;
    Ok(())
}

/// Name and dates for the sprint that follows one ending on `previous_end`.
pub fn next_sprint_fields(previous_end: Option<NaiveDate>, today: NaiveDate) -> (String, NaiveDate, NaiveDate) {
    let start = previous_end.map_or(today, |end| end + Duration::days(1));
    let end = start + Duration::days(6);
    (format!("Sprint-{}", start.iso_week().week()), start, end)
}
