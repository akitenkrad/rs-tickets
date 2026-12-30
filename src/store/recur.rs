//! Recurring issue rules, schedule calculation, and occurrence creation.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use rusqlite::{OptionalExtension as _, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::clock;
use crate::error::{AppError, AppResult};
use crate::model;
use crate::sync::{EntityUid, Operation};

use super::Store;
use super::issues::{RequiredValues, validate_hierarchy, validate_required};
use super::oplog::{OpGroup, append_apply_commit};
use super::points::{PointNotice, PointRule, PointSums, local_rules, matching_points};
use super::projects::{canonical_priority, ensure_project, resolve_issue_type};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RecurRule {
    pub id: i64,
    pub project: String,
    pub name: String,
    pub summary_template: String,
    #[serde(rename = "type")]
    pub issue_type: String,
    pub parent: Option<String>,
    pub priority: Option<String>,
    pub labels: Vec<String>,
    pub description_template: String,
    pub story_points: Option<f64>,
    pub frequency: String,
    pub interval: i64,
    pub weekday: Option<u32>,
    pub month_day: Option<u32>,
    pub duration_days: i64,
    pub first_date: String,
    pub until_date: Option<String>,
    pub horizon_days: i64,
    pub paused: bool,
    pub created: String,
    pub updated: String,
}

#[derive(Clone, Debug)]
pub struct AddRecurInput {
    pub project: String,
    pub name: String,
    pub summary_template: String,
    pub issue_type: String,
    pub parent: Option<String>,
    pub priority: Option<String>,
    pub labels: Vec<String>,
    pub description_template: String,
    pub story_points: Option<f64>,
    pub frequency: String,
    pub interval: i64,
    pub weekday: Option<String>,
    pub month_day: Option<u32>,
    pub duration_days: Option<i64>,
    pub first_date: String,
    pub until_date: Option<String>,
    pub horizon_days: i64,
}

#[derive(Clone, Debug, Default)]
pub struct EditRecurInput {
    pub summary_template: Option<String>,
    pub issue_type: Option<String>,
    pub parent: Option<String>,
    pub priority: Option<String>,
    pub labels: Option<Vec<String>>,
    pub description_template: Option<String>,
    pub story_points: Option<f64>,
    pub frequency: Option<String>,
    pub interval: Option<i64>,
    pub weekday: Option<String>,
    pub month_day: Option<u32>,
    pub duration_days: Option<i64>,
    pub first_date: Option<String>,
    pub until_date: Option<String>,
    pub horizon_days: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct RecurRuleView {
    pub schema: &'static str,
    #[serde(flatten)]
    pub rule: RecurRule,
}

#[derive(Debug, Serialize)]
pub struct RecurListItem {
    pub project: String,
    pub name: String,
    pub schedule: String,
    pub next: Option<String>,
    pub paused: bool,
}

#[derive(Debug, Serialize)]
pub struct RecurListView {
    pub schema: &'static str,
    pub rules: Vec<RecurListItem>,
}

#[derive(Debug, Serialize)]
pub struct RecurPreview {
    pub date: String,
    pub seq: i64,
    pub summary: String,
    pub start: String,
    pub due: String,
}

#[derive(Debug, Serialize)]
pub struct RecurShowView {
    pub schema: &'static str,
    pub rule: RecurRule,
    pub next: Vec<RecurPreview>,
}

#[derive(Debug, Serialize)]
pub struct RecurRemovedView {
    pub schema: &'static str,
    pub project: String,
    pub name: String,
    pub removed: bool,
}

#[derive(Debug, Serialize)]
pub struct CreatedOccurrence {
    pub key: String,
    pub project: String,
    pub rule: String,
    pub occurrence_date: String,
    pub seq: i64,
    pub summary: String,
    pub start: String,
    pub due: String,
    pub parent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_points: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct RecurRunView {
    pub schema: &'static str,
    pub today: String,
    pub dry_run: bool,
    pub created: Vec<CreatedOccurrence>,
}

#[derive(Clone, Copy, Debug)]
struct ScheduledDate {
    date: Date,
    seq: i64,
}

impl Store {
    pub fn add_recur_rule(&mut self, mut input: AddRecurInput, actor: &str) -> AppResult<RecurRuleView> {
        input.project = self.resolve_project_key(&input.project)?;
        input.parent = input.parent.as_deref().map(|key| self.resolve_issue_key(key)).transpose()?;
        let first = parse_date(&input.first_date, "from")?;
        let until = input.until_date.as_deref().map(|value| parse_date(value, "until")).transpose()?;
        if until.is_some_and(|value| value < first) {
            return Err(AppError::Invalid("until must not be before from".to_owned()));
        }
        let weekday = normalize_weekday(&input.frequency, input.weekday.as_deref(), first)?;
        validate_schedule(&input.frequency, input.interval, weekday, input.month_day, input.horizon_days)?;
        validate_rule_values(&input)?;
        let duration = input.duration_days.unwrap_or_else(|| default_duration(&input.frequency, first));
        if duration < 1 {
            return Err(AppError::Invalid("duration must be at least 1".to_owned()));
        }
        let sample_due = add_days(first, duration_offset(duration)?, "recurrence due date")?;
        let sample_summary = render_template(&input.summary_template, first, sample_due, 1, &input.frequency)?;
        model::validate_summary(&sample_summary)?;
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_project(&transaction, &input.project)?;
        input.priority = canonical_priority(&transaction, &input.project, input.priority.as_deref())?;
        if transaction
            .query_row(
                "SELECT 1 FROM recur_rules WHERE project_key=?1 AND name=?2",
                params![input.project, input.name],
                |_| Ok(()),
            )
            .optional()?
            .is_some()
        {
            return Err(AppError::Invalid(
                "a recurrence rule with that name already exists in the project".to_owned(),
            ));
        }
        let (issue_type, hierarchy) = resolve_issue_type(&transaction, &input.project, &input.issue_type)?;
        validate_hierarchy(&transaction, &input.project, hierarchy, input.parent.as_deref())?;
        validate_required(
            &transaction,
            &input.project,
            &issue_type,
            RequiredValues {
                due: Some(&input.first_date),
                start: Some(&input.first_date),
                priority: input.priority.as_deref(),
                points: input.story_points.or_else(|| {
                    matching_points(
                        &transaction,
                        &local_rules(&self.path),
                        &input.project,
                        &issue_type,
                        &sample_summary,
                        input.parent.as_deref(),
                    )
                }),
                description: &input.description_template,
            },
        )?;
        let labels = dedup_labels(input.labels);
        let definition = recur_definition(
            project_uid(&transaction, &input.project)?,
            &input.name,
            &input.summary_template,
            &issue_type,
            input.parent.as_deref().map(|key| issue_uid(&transaction, key)).transpose()?,
            input.priority.as_deref(),
            &labels,
            &input.description_template,
            input.story_points,
            &input.frequency,
            input.interval,
            weekday,
            input.month_day,
            duration,
            &input.first_date,
            input.until_date.as_deref(),
            input.horizon_days,
            false,
        );
        let mut group = OpGroup::new(&transaction, actor, now)?;
        let uid = group.new_entity();
        group.push(uid, Operation::RecurPut { definition });
        let operations = group.finish("recur_add", format!("recur add {} {}", input.project, input.name));
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        Ok(RecurRuleView {
            schema: "rs-tickets.recur-rule/v1",
            rule: self.recur_rule(&input.project, &input.name)?,
        })
    }

    pub fn recur_rules(&self, project: Option<&str>) -> AppResult<RecurListView> {
        let project = project.map(|value| self.resolve_project_key(value)).transpose()?;
        let rules = select_rules(&self.connection, project.as_deref(), None)?;
        let today = clock::today()?;
        let rules = rules
            .into_iter()
            .map(|rule| {
                let next = next_uncreated(&self.connection, &rule, today)?.map(|value| value.date.to_string());
                Ok(RecurListItem {
                    project: rule.project.clone(),
                    name: rule.name.clone(),
                    schedule: schedule_words(&rule),
                    next,
                    paused: rule.paused,
                })
            })
            .collect::<AppResult<Vec<_>>>()?;
        Ok(RecurListView {
            schema: "rs-tickets.recur-rules/v1",
            rules,
        })
    }

    pub fn show_recur_rule(&self, project: &str, name: &str) -> AppResult<RecurShowView> {
        let rule = self.recur_rule(project, name)?;
        let first = parse_date(&rule.first_date, "from")?;
        let dates = scheduled_dates(&rule, first.max(clock::today()?), None, Some(5))?.into_iter();
        let next = dates.map(|scheduled| preview(&rule, scheduled)).collect::<AppResult<Vec<_>>>()?;
        Ok(RecurShowView {
            schema: "rs-tickets.recur-show/v1",
            rule,
            next,
        })
    }

    pub fn edit_recur_rule(&mut self, project: &str, name: &str, input: EditRecurInput, actor: &str) -> AppResult<RecurRuleView> {
        let project = self.resolve_project_key(project)?;
        let old = self.recur_rule(&project, name)?;
        let frequency_changed = input.frequency.as_deref().is_some_and(|value| value != old.frequency);
        let target_frequency = input.frequency.clone().unwrap_or_else(|| old.frequency.clone());
        let mut candidate = AddRecurInput {
            project: old.project.clone(),
            name: old.name.clone(),
            summary_template: input.summary_template.unwrap_or_else(|| old.summary_template.clone()),
            issue_type: input.issue_type.unwrap_or_else(|| old.issue_type.clone()),
            parent: input.parent.or_else(|| old.parent.clone()),
            priority: input.priority.or_else(|| old.priority.clone()),
            labels: input.labels.unwrap_or_else(|| old.labels.clone()),
            description_template: input.description_template.unwrap_or_else(|| old.description_template.clone()),
            story_points: input.story_points.or(old.story_points),
            frequency: target_frequency.clone(),
            interval: input.interval.unwrap_or(old.interval),
            weekday: input.weekday.or_else(|| {
                if !frequency_changed || target_frequency == "weekly" {
                    old.weekday.map(weekday_name)
                } else {
                    None
                }
            }),
            month_day: input.month_day.or_else(|| {
                if !frequency_changed || target_frequency == "monthly" {
                    old.month_day
                } else {
                    None
                }
            }),
            duration_days: input.duration_days.or(Some(old.duration_days)),
            first_date: input.first_date.unwrap_or_else(|| old.first_date.clone()),
            until_date: input.until_date.or_else(|| old.until_date.clone()),
            horizon_days: input.horizon_days.unwrap_or(old.horizon_days),
        };
        candidate.parent = candidate.parent.as_deref().map(|key| self.resolve_issue_key(key)).transpose()?;
        let first = parse_date(&candidate.first_date, "from")?;
        let until = candidate.until_date.as_deref().map(|value| parse_date(value, "until")).transpose()?;
        if until.is_some_and(|value| value < first) {
            return Err(AppError::Invalid("until must not be before from".to_owned()));
        }
        let weekday = normalize_weekday(&candidate.frequency, candidate.weekday.as_deref(), first)?;
        validate_schedule(
            &candidate.frequency,
            candidate.interval,
            weekday,
            candidate.month_day,
            candidate.horizon_days,
        )?;
        validate_rule_values(&candidate)?;
        let duration = candidate.duration_days.unwrap_or_else(|| default_duration(&candidate.frequency, first));
        if duration < 1 {
            return Err(AppError::Invalid("duration must be at least 1".to_owned()));
        }
        let sample_due = add_days(first, duration_offset(duration)?, "recurrence due date")?;
        let sample_summary = render_template(&candidate.summary_template, first, sample_due, 1, &candidate.frequency)?;
        model::validate_summary(&sample_summary)?;
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        candidate.priority = canonical_priority(&transaction, &project, candidate.priority.as_deref())?;
        let (issue_type, hierarchy) = resolve_issue_type(&transaction, &project, &candidate.issue_type)?;
        validate_hierarchy(&transaction, &project, hierarchy, candidate.parent.as_deref())?;
        validate_required(
            &transaction,
            &project,
            &issue_type,
            RequiredValues {
                due: Some(&candidate.first_date),
                start: Some(&candidate.first_date),
                priority: candidate.priority.as_deref(),
                points: candidate.story_points.or_else(|| {
                    matching_points(
                        &transaction,
                        &local_rules(&self.path),
                        &project,
                        &issue_type,
                        &sample_summary,
                        candidate.parent.as_deref(),
                    )
                }),
                description: &candidate.description_template,
            },
        )?;
        let labels = dedup_labels(candidate.labels);
        let definition = recur_definition(
            project_uid(&transaction, &project)?,
            &candidate.name,
            &candidate.summary_template,
            &issue_type,
            candidate.parent.as_deref().map(|key| issue_uid(&transaction, key)).transpose()?,
            candidate.priority.as_deref(),
            &labels,
            &candidate.description_template,
            candidate.story_points,
            &candidate.frequency,
            candidate.interval,
            weekday,
            candidate.month_day,
            duration,
            &candidate.first_date,
            candidate.until_date.as_deref(),
            candidate.horizon_days,
            old.paused,
        );
        let stored_definition: Option<String> =
            transaction.query_row("SELECT sync_definition FROM recur_rules WHERE id=?1", [old.id], |row| row.get(0))?;
        if stored_definition
            .as_deref()
            .and_then(|value| serde_json::from_str::<Value>(value).ok())
            .as_ref()
            == Some(&definition)
        {
            return Ok(RecurRuleView {
                schema: "rs-tickets.recur-rule/v1",
                rule: old,
            });
        }
        let mut group = OpGroup::new(&transaction, actor, now)?;
        group.push(recur_uid(&transaction, old.id)?, Operation::RecurPut { definition });
        let operations = group.finish("recur_edit", format!("recur edit {project} {name}"));
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        Ok(RecurRuleView {
            schema: "rs-tickets.recur-rule/v1",
            rule: self.recur_rule_by_id(old.id)?,
        })
    }

    pub fn set_recur_paused(&mut self, project: &str, name: &str, paused: bool, actor: &str) -> AppResult<RecurRuleView> {
        let project = self.resolve_project_key(project)?;
        let rule = self.recur_rule(&project, name)?;
        if rule.paused == paused {
            return Ok(RecurRuleView {
                schema: "rs-tickets.recur-rule/v1",
                rule,
            });
        }
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let definition = definition_for_rule(&transaction, &rule, paused)?;
        let mut group = OpGroup::new(&transaction, actor, now)?;
        group.push(recur_uid(&transaction, rule.id)?, Operation::RecurPut { definition });
        let kind = if paused { "recur_pause" } else { "recur_resume" };
        let operations = group.finish(kind, format!("{kind} {project} {name}"));
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        Ok(RecurRuleView {
            schema: "rs-tickets.recur-rule/v1",
            rule: self.recur_rule_by_id(rule.id)?,
        })
    }

    pub fn remove_recur_rule(&mut self, project: &str, name: &str, yes: bool, actor: &str) -> AppResult<RecurRemovedView> {
        let project = self.resolve_project_key(project)?;
        let rule = self.recur_rule(&project, name)?;
        if !yes {
            return Ok(RecurRemovedView {
                schema: "rs-tickets.recur-removed/v1",
                project,
                name: name.to_owned(),
                removed: false,
            });
        }
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut group = OpGroup::new(&transaction, actor, now)?;
        group.push(recur_uid(&transaction, rule.id)?, Operation::RecurDelete);
        let operations = group.finish("recur_remove", format!("recur remove {project} {name}"));
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        Ok(RecurRemovedView {
            schema: "rs-tickets.recur-removed/v1",
            project,
            name: name.to_owned(),
            removed: true,
        })
    }

    pub fn run_recur(&mut self, today: Date, dry_run: bool, project: Option<&str>, name: Option<&str>, actor: &str) -> AppResult<RecurRunView> {
        let project = project.map(|value| self.resolve_project_key(value)).transpose()?;
        let selected = select_rules(&self.connection, project.as_deref(), name)?;
        if name.is_some() && selected.is_empty() {
            return Err(AppError::NotFound(format!("recurrence rule {}", name.unwrap_or_default())));
        }
        let rules = selected.into_iter().filter(|rule| !rule.paused).collect::<Vec<_>>();
        let point_rules = local_rules(&self.path);
        if dry_run {
            let mut created = Vec::new();
            let mut next_by_project = BTreeMap::<String, i64>::new();
            for rule in &rules {
                let next = match next_by_project.get(&rule.project) {
                    Some(next) => *next,
                    None => self
                        .connection
                        .query_row("SELECT next_seq FROM projects WHERE key=?1", [&rule.project], |row| row.get::<_, i64>(0))?,
                };
                let mut next = next;
                for mut occurrence in planned_occurrences(&self.connection, rule, today)? {
                    validate_occurrence_issue(&self.connection, rule, &mut occurrence, &point_rules)?;
                    occurrence.key = format!("{}-{next}", rule.project);
                    next += 1;
                    created.push(occurrence);
                }
                next_by_project.insert(rule.project.clone(), next);
            }
            return Ok(RecurRunView {
                schema: "rs-tickets.recur-run/v1",
                today: today.to_string(),
                dry_run: true,
                created,
            });
        }
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut planned = Vec::new();
        let mut next_by_project = BTreeMap::<String, i64>::new();
        for rule in &rules {
            let mut next = match next_by_project.get(&rule.project) {
                Some(next) => *next,
                None => transaction.query_row("SELECT next_seq FROM projects WHERE key=?1", [&rule.project], |row| row.get::<_, i64>(0))?,
            };
            for mut occurrence in planned_occurrences(&transaction, rule, today)? {
                let (issue_type, description, status) = validate_occurrence_issue(&transaction, rule, &mut occurrence, &point_rules)?;
                occurrence.key = format!("{}-{next}", rule.project);
                planned.push((rule.clone(), occurrence, issue_type, description, status, next));
                next += 1;
            }
            next_by_project.insert(rule.project.clone(), next);
        }
        let mut group = OpGroup::new(&transaction, actor, now)?;
        let mut created = Vec::with_capacity(planned.len());
        let mut sums = PointSums::new(&self.path);
        let mut notices = Vec::new();
        for (rule, occurrence, issue_type, description, status, seq) in planned {
            let issue = group.new_entity();
            let mut fields = BTreeMap::<String, Value>::new();
            fields.insert("issue_type".to_owned(), json!(issue_type));
            fields.insert(
                "parent".to_owned(),
                json!(rule.parent.as_deref().map(|key| issue_uid(&transaction, key)).transpose()?),
            );
            fields.insert("summary".to_owned(), json!(occurrence.summary));
            fields.insert("description".to_owned(), json!(description));
            fields.insert("status".to_owned(), json!(status));
            fields.insert("priority".to_owned(), json!(rule.priority));
            fields.insert("start_date".to_owned(), json!(occurrence.start));
            fields.insert("due_date".to_owned(), json!(occurrence.due));
            let points = rule.story_points.or(occurrence.rule_points);
            if let Some(points) = occurrence.rule_points {
                notices.push(PointNotice::Rule {
                    key: occurrence.key.clone(),
                    points,
                });
            }
            sums.child(rule.parent.as_deref(), &occurrence.key, points);
            fields.insert("story_points".to_owned(), json!(points));
            fields.insert("resolved_at".to_owned(), Value::Null);
            fields.insert("archived_at".to_owned(), Value::Null);
            group.push(
                issue,
                Operation::IssueCreate {
                    project: project_uid(&transaction, &rule.project)?.to_string(),
                    seq: u64::try_from(seq).map_err(|_| AppError::Internal("negative project sequence".to_owned()))?,
                    fields,
                },
            );
            for label in &rule.labels {
                group.push(issue, Operation::LabelAdd { label: label.clone() });
            }
            group.push(
                recur_uid(&transaction, rule.id)?,
                Operation::RecurOccur {
                    date: occurrence.occurrence_date.clone(),
                    issue,
                    seq: Some(u64::try_from(occurrence.seq).map_err(|_| AppError::Internal("negative occurrence ordinal".to_owned()))?),
                },
            );
            created.push(occurrence);
        }
        notices.extend(sums.append(&transaction, &mut group)?);
        let operations = group.finish("recur_run", format!("recur run {today}"));
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        self.point_notices.extend(notices);
        Ok(RecurRunView {
            schema: "rs-tickets.recur-run/v1",
            today: today.to_string(),
            dry_run: false,
            created,
        })
    }

    fn recur_rule(&self, project: &str, name: &str) -> AppResult<RecurRule> {
        let project = self.resolve_project_key(project)?;
        select_rules(&self.connection, Some(&project), Some(name))?
            .into_iter()
            .next()
            .ok_or_else(|| AppError::NotFound(format!("recurrence rule {project}/{name}")))
    }

    fn recur_rule_by_id(&self, id: i64) -> AppResult<RecurRule> {
        rule_by_id(&self.connection, id)?.ok_or_else(|| AppError::NotFound(format!("recurrence rule {id}")))
    }
}

fn validate_rule_values(input: &AddRecurInput) -> AppResult<()> {
    if input.name.trim().is_empty() {
        return Err(AppError::Invalid("recurrence rule name must not be empty".to_owned()));
    }
    validate_template(&input.summary_template)?;
    validate_template(&input.description_template)?;
    model::validate_points(input.story_points)?;
    for label in &input.labels {
        model::validate_label(label)?;
    }
    Ok(())
}

fn validate_schedule(frequency: &str, interval: i64, weekday: Option<u32>, month_day: Option<u32>, horizon: i64) -> AppResult<()> {
    if interval < 1 {
        return Err(AppError::Invalid("interval must be at least 1".to_owned()));
    }
    if horizon < 0 {
        return Err(AppError::Invalid("horizon must not be negative".to_owned()));
    }
    jiff::Span::new()
        .try_days(horizon)
        .map_err(|_| AppError::Invalid(crate::time::SUPPORTED_DATE_RANGE.to_owned()))?;
    match frequency {
        "daily" if weekday.is_some() || month_day.is_some() => Err(AppError::Invalid("daily rules do not accept weekday or month-day".to_owned())),
        "weekly" if month_day.is_some() => Err(AppError::Invalid("weekly rules do not accept month-day".to_owned())),
        "weekly" if !weekday.is_some_and(|value| (1..=7).contains(&value)) => Err(AppError::Invalid("weekday must be mon through sun".to_owned())),
        "monthly" if weekday.is_some() => Err(AppError::Invalid("monthly rules do not accept weekday".to_owned())),
        "monthly" if !month_day.is_some_and(|value| (1..=31).contains(&value)) => Err(AppError::Invalid("month-day must be from 1 to 31".to_owned())),
        "daily" | "weekly" | "monthly" => Ok(()),
        _ => Err(AppError::Invalid(format!("unknown recurrence frequency {frequency}"))),
    }
}

fn normalize_weekday(frequency: &str, value: Option<&str>, first: Date) -> AppResult<Option<u32>> {
    if frequency != "weekly" {
        return match value {
            Some(_) => Err(AppError::Invalid("weekday is only valid for weekly rules".to_owned())),
            None => Ok(None),
        };
    }
    match value {
        Some(value) => parse_weekday(value).map(Some),
        None => Ok(Some(
            u32::try_from(first.weekday().to_monday_one_offset()).expect("weekday offset is positive"),
        )),
    }
}

fn parse_weekday(value: &str) -> AppResult<u32> {
    match value.to_ascii_lowercase().as_str() {
        "mon" => Ok(1),
        "tue" => Ok(2),
        "wed" => Ok(3),
        "thu" => Ok(4),
        "fri" => Ok(5),
        "sat" => Ok(6),
        "sun" => Ok(7),
        _ => Err(AppError::Invalid("weekday must be mon, tue, wed, thu, fri, sat, or sun".to_owned())),
    }
}

fn weekday_name(value: u32) -> String {
    ["mon", "tue", "wed", "thu", "fri", "sat", "sun"][(value.saturating_sub(1).min(6)) as usize].to_owned()
}

fn parse_date(value: &str, field: &str) -> AppResult<Date> {
    crate::time::parse_date(value).ok_or_else(|| AppError::Invalid(format!("{field} must be a date in YYYY-MM-DD format")))
}

fn default_duration(frequency: &str, first: Date) -> i64 {
    match frequency {
        "weekly" => 7,
        "monthly" => i64::from(days_in_month(first.year(), first.month())),
        _ => 1,
    }
}

fn dedup_labels(labels: Vec<String>) -> Vec<String> {
    labels.into_iter().collect::<BTreeSet<_>>().into_iter().collect()
}

#[allow(clippy::too_many_arguments)]
fn recur_definition(
    project: EntityUid,
    name: &str,
    summary_template: &str,
    issue_type: &str,
    parent: Option<EntityUid>,
    priority: Option<&str>,
    labels: &[String],
    description_template: &str,
    story_points: Option<f64>,
    frequency: &str,
    interval: i64,
    weekday: Option<u32>,
    month_day: Option<u32>,
    duration_days: i64,
    first_date: &str,
    until_date: Option<&str>,
    horizon_days: i64,
    paused: bool,
) -> Value {
    json!({
        "project": project,
        "name": name,
        "summary_template": summary_template,
        "issue_type": issue_type,
        "parent": parent,
        "priority": priority,
        "labels": labels,
        "description_template": description_template,
        "story_points": story_points,
        "frequency": frequency,
        "interval": interval,
        "weekday": weekday,
        "month_day": month_day,
        "duration_days": duration_days,
        "first_date": first_date,
        "until_date": until_date,
        "horizon_days": horizon_days,
        "paused": paused,
    })
}

fn definition_for_rule(connection: &rusqlite::Connection, rule: &RecurRule, paused: bool) -> AppResult<Value> {
    Ok(recur_definition(
        project_uid(connection, &rule.project)?,
        &rule.name,
        &rule.summary_template,
        &rule.issue_type,
        rule.parent.as_deref().map(|key| issue_uid(connection, key)).transpose()?,
        rule.priority.as_deref(),
        &rule.labels,
        &rule.description_template,
        rule.story_points,
        &rule.frequency,
        rule.interval,
        rule.weekday,
        rule.month_day,
        rule.duration_days,
        &rule.first_date,
        rule.until_date.as_deref(),
        rule.horizon_days,
        paused,
    ))
}

/// The sync definition of a rule written before the operation log, for the genesis of a ledger.
pub(crate) fn genesis_definition(connection: &rusqlite::Connection, id: i64) -> AppResult<Value> {
    let rule = rule_by_id(connection, id)?.ok_or_else(|| AppError::NotFound(format!("recurrence rule {id}")))?;
    definition_for_rule(connection, &rule, rule.paused)
}

pub(crate) fn renamed_issue_type_definitions(
    connection: &rusqlite::Connection,
    project: &str,
    old: &str,
    new: &str,
) -> AppResult<Vec<(EntityUid, Value)>> {
    select_rules(connection, Some(project), None)?
        .into_iter()
        .filter(|rule| rule.issue_type == old)
        .map(|rule| {
            let uid = recur_uid(connection, rule.id)?;
            let mut definition = definition_for_rule(connection, &rule, rule.paused)?;
            definition["issue_type"] = Value::String(new.to_owned());
            Ok((uid, definition))
        })
        .collect()
}

fn project_uid(connection: &rusqlite::Connection, project: &str) -> AppResult<EntityUid> {
    parse_entity_uid(
        connection.query_row("SELECT uid FROM projects WHERE key=?1", [project], |row| row.get(0))?,
        "project",
    )
}

fn issue_uid(connection: &rusqlite::Connection, key: &str) -> AppResult<EntityUid> {
    parse_entity_uid(
        connection.query_row("SELECT uid FROM issues WHERE key=?1", [key], |row| row.get(0))?,
        "issue",
    )
}

fn recur_uid(connection: &rusqlite::Connection, id: i64) -> AppResult<EntityUid> {
    parse_entity_uid(
        connection.query_row("SELECT uid FROM recur_rules WHERE id=?1", [id], |row| row.get(0))?,
        "recurrence rule",
    )
}

fn parse_entity_uid(value: String, kind: &str) -> AppResult<EntityUid> {
    value
        .parse()
        .map_err(|error| AppError::Internal(format!("invalid {kind} uid {value}: {error}")))
}

fn select_rules(connection: &rusqlite::Connection, project: Option<&str>, name: Option<&str>) -> AppResult<Vec<RecurRule>> {
    let mut statement = connection.prepare(
        "SELECT id, project_key, name, summary_template, issue_type, parent_key, priority, labels,
         description_template, story_points, frequency, interval, weekday, month_day, duration_days,
         first_date, until_date, horizon_days, paused, created_at, updated_at
         FROM recur_rules WHERE (?1 IS NULL OR project_key=?1) AND (?2 IS NULL OR name=?2)
         ORDER BY project_key, name",
    )?;
    Ok(statement
        .query_map(params![project, name], rule_from_row)?
        .collect::<Result<Vec<_>, _>>()?)
}

fn rule_by_id(connection: &rusqlite::Connection, id: i64) -> AppResult<Option<RecurRule>> {
    connection
        .query_row(
            "SELECT id, project_key, name, summary_template, issue_type, parent_key, priority, labels,
             description_template, story_points, frequency, interval, weekday, month_day, duration_days,
             first_date, until_date, horizon_days, paused, created_at, updated_at FROM recur_rules WHERE id=?1",
            [id],
            rule_from_row,
        )
        .optional()
        .map_err(AppError::from)
}

fn rule_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RecurRule> {
    let labels: String = row.get(7)?;
    let labels =
        serde_json::from_str(&labels).map_err(|error| rusqlite::Error::FromSqlConversionFailure(7, rusqlite::types::Type::Text, Box::new(error)))?;
    Ok(RecurRule {
        id: row.get(0)?,
        project: row.get(1)?,
        name: row.get(2)?,
        summary_template: row.get(3)?,
        issue_type: row.get(4)?,
        parent: row.get(5)?,
        priority: row.get(6)?,
        labels,
        description_template: row.get(8)?,
        story_points: row.get(9)?,
        frequency: row.get(10)?,
        interval: row.get(11)?,
        weekday: row.get(12)?,
        month_day: row.get(13)?,
        duration_days: row.get(14)?,
        first_date: row.get(15)?,
        until_date: row.get(16)?,
        horizon_days: row.get(17)?,
        paused: row.get::<_, i64>(18)? != 0,
        created: row.get(19)?,
        updated: row.get(20)?,
    })
}

fn scheduled_dates(rule: &RecurRule, from: Date, through: Option<Date>, limit: Option<usize>) -> AppResult<Vec<ScheduledDate>> {
    if rule.interval < 1 {
        return Err(AppError::Invalid("recurrence interval must be at least 1".to_owned()));
    }
    let first = parse_date(&rule.first_date, "from")?;
    let until = rule.until_date.as_deref().map(|value| parse_date(value, "until")).transpose()?;
    let hard_end = through.or(until).unwrap_or(Date::MAX);
    let end = until.map_or(hard_end, |value| value.min(hard_end));
    if end < first {
        return Ok(Vec::new());
    }
    let mut values = Vec::new();
    match rule.frequency.as_str() {
        "daily" => {
            let step = rule.interval;
            let total = crate::time::days_between(end, first);
            for index in 0..=(total / step) {
                let days = index
                    .checked_mul(step)
                    .ok_or_else(|| AppError::Invalid(crate::time::SUPPORTED_DATE_RANGE.to_owned()))?;
                let date = add_days(first, days, "recurrence date")?;
                if date >= from {
                    values.push(ScheduledDate { date, seq: index + 1 });
                    if limit.is_some_and(|limit| values.len() >= limit) {
                        break;
                    }
                }
            }
        }
        "weekly" => {
            let weekday = rule.weekday.ok_or_else(|| AppError::Internal("weekly rule has no weekday".to_owned()))?;
            if !(1..=7).contains(&weekday) {
                return Err(AppError::Invalid("recurrence weekday must be from 1 to 7".to_owned()));
            }
            let week_start = crate::time::checked_add_days(first, -i64::from(first.weekday().to_monday_zero_offset()))
                .map_err(|_| AppError::Invalid(crate::time::SUPPORTED_DATE_RANGE.to_owned()))?;
            let mut ordinal = 0;
            let mut period = 0_i64;
            loop {
                let weeks = period
                    .checked_mul(rule.interval)
                    .ok_or_else(|| AppError::Invalid("recurrence interval is too large".to_owned()))?;
                let weekday_offset = weekday
                    .checked_sub(1)
                    .map(i64::from)
                    .ok_or_else(|| AppError::Invalid("recurrence weekday must be from 1 to 7".to_owned()))?;
                let days = weeks
                    .checked_mul(7)
                    .and_then(|value| value.checked_add(weekday_offset))
                    .ok_or_else(|| AppError::Invalid("recurrence interval is too large".to_owned()))?;
                let date = add_days(week_start, days, "recurrence date")?;
                if date > end {
                    break;
                }
                if date >= first {
                    ordinal += 1;
                    if date >= from {
                        values.push(ScheduledDate { date, seq: ordinal });
                        if limit.is_some_and(|limit| values.len() >= limit) {
                            break;
                        }
                    }
                }
                period = period
                    .checked_add(1)
                    .ok_or_else(|| AppError::Invalid("recurrence interval is too large".to_owned()))?;
            }
        }
        "monthly" => {
            let month_day = rule
                .month_day
                .ok_or_else(|| AppError::Internal("monthly rule has no month-day".to_owned()))?;
            let mut ordinal = 0;
            let mut period = 0_i64;
            loop {
                let offset = period
                    .checked_mul(rule.interval)
                    .ok_or_else(|| AppError::Invalid("recurrence interval is too large".to_owned()))?;
                let (year, month) = add_months(first.year(), first.month(), offset)?;
                let day = month_day.min(days_in_month(year, month));
                let date = Date::new(
                    year,
                    month,
                    i8::try_from(day).map_err(|_| AppError::Internal("invalid computed monthly day".to_owned()))?,
                )
                .map_err(|_| AppError::Invalid(crate::time::SUPPORTED_DATE_RANGE.to_owned()))?;
                if date > end {
                    break;
                }
                if date >= first {
                    ordinal += 1;
                    if date >= from {
                        values.push(ScheduledDate { date, seq: ordinal });
                        if limit.is_some_and(|limit| values.len() >= limit) {
                            break;
                        }
                    }
                }
                period = period
                    .checked_add(1)
                    .ok_or_else(|| AppError::Invalid("recurrence interval is too large".to_owned()))?;
            }
        }
        other => return Err(AppError::Internal(format!("unknown stored recurrence frequency {other}"))),
    }
    Ok(values)
}

fn next_uncreated(connection: &rusqlite::Connection, rule: &RecurRule, today: Date) -> AppResult<Option<ScheduledDate>> {
    let end = crate::time::saturating_add_days(today, 3660);
    let first = parse_date(&rule.first_date, "from")?;
    for value in scheduled_dates(rule, first, Some(end), None)? {
        if add_days(value.date, duration_offset(rule.duration_days)?, "recurrence due date")? < today {
            continue;
        }
        let exists: i64 = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM recur_occurrences WHERE rule_id=?1 AND occurrence_date=?2)",
            params![rule.id, value.date.to_string()],
            |row| row.get(0),
        )?;
        if exists == 0 {
            return Ok(Some(value));
        }
    }
    Ok(None)
}

fn planned_occurrences(connection: &rusqlite::Connection, rule: &RecurRule, today: Date) -> AppResult<Vec<CreatedOccurrence>> {
    let horizon =
        crate::time::checked_add_days(today, rule.horizon_days).map_err(|_| AppError::Invalid(crate::time::SUPPORTED_DATE_RANGE.to_owned()))?;
    let first = parse_date(&rule.first_date, "from")?;
    let mut planned = Vec::new();
    for scheduled in scheduled_dates(rule, first, Some(horizon), None)? {
        let due = add_days(scheduled.date, duration_offset(rule.duration_days)?, "recurrence due date")?;
        if due < today {
            continue;
        }
        let exists: i64 = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM recur_occurrences WHERE rule_id=?1 AND occurrence_date=?2)",
            params![rule.id, scheduled.date.to_string()],
            |row| row.get(0),
        )?;
        if exists == 0 {
            let preview = preview(rule, scheduled)?;
            planned.push(CreatedOccurrence {
                key: String::new(),
                project: rule.project.clone(),
                rule: rule.name.clone(),
                occurrence_date: preview.date,
                seq: preview.seq,
                summary: preview.summary,
                start: preview.start,
                due: preview.due,
                parent: rule.parent.clone(),
                rule_points: None,
            });
        }
    }
    Ok(planned)
}

fn preview(rule: &RecurRule, scheduled: ScheduledDate) -> AppResult<RecurPreview> {
    let due = add_days(scheduled.date, duration_offset(rule.duration_days)?, "recurrence due date")?;
    Ok(RecurPreview {
        date: scheduled.date.to_string(),
        seq: scheduled.seq,
        summary: render_template(&rule.summary_template, scheduled.date, due, scheduled.seq, &rule.frequency)?,
        start: scheduled.date.to_string(),
        due: due.to_string(),
    })
}

fn validate_occurrence_issue(
    connection: &rusqlite::Connection,
    rule: &RecurRule,
    occurrence: &mut CreatedOccurrence,
    point_rules: &[PointRule],
) -> AppResult<(String, String, String)> {
    let (issue_type, hierarchy) = resolve_issue_type(connection, &rule.project, &rule.issue_type)?;
    validate_hierarchy(connection, &rule.project, hierarchy, rule.parent.as_deref())?;
    model::validate_summary(&occurrence.summary)?;
    model::validate_dates(Some(&occurrence.start), Some(&occurrence.due))?;
    let description = render_template(
        &rule.description_template,
        parse_date(&occurrence.start, "start")?,
        parse_date(&occurrence.due, "due")?,
        occurrence.seq,
        &rule.frequency,
    )?;
    if rule.story_points.is_none() {
        occurrence.rule_points = matching_points(
            connection,
            point_rules,
            &rule.project,
            &issue_type,
            &occurrence.summary,
            rule.parent.as_deref(),
        );
    }
    validate_required(
        connection,
        &rule.project,
        &issue_type,
        RequiredValues {
            due: Some(&occurrence.due),
            start: Some(&occurrence.start),
            priority: rule.priority.as_deref(),
            points: rule.story_points.or(occurrence.rule_points),
            description: &description,
        },
    )?;
    let status: String = connection
        .query_row(
            "SELECT name FROM statuses WHERE project_key=?1 AND category='new' ORDER BY position, name LIMIT 1",
            [&rule.project],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| AppError::Workflow(format!("project {} has no new status", rule.project)))?;
    Ok((issue_type, description, status))
}

fn validate_template(template: &str) -> AppResult<()> {
    parse_template(template, None).map(|_| ())
}

fn render_template(template: &str, start: Date, due: Date, seq: i64, frequency: &str) -> AppResult<String> {
    parse_template(template, Some((start, due, seq, frequency)))
}

fn parse_template(template: &str, values: Option<(Date, Date, i64, &str)>) -> AppResult<String> {
    let chars = template.chars().collect::<Vec<_>>();
    let mut output = String::new();
    let mut index = 0;
    while index < chars.len() {
        match chars[index] {
            '{' if chars.get(index + 1) == Some(&'{') => {
                output.push('{');
                index += 2;
            }
            '}' if chars.get(index + 1) == Some(&'}') => {
                output.push('}');
                index += 2;
            }
            '{' => {
                let close = chars[index + 1..]
                    .iter()
                    .position(|character| *character == '}')
                    .map(|offset| index + 1 + offset)
                    .ok_or_else(|| AppError::Invalid("unclosed template placeholder".to_owned()))?;
                let placeholder = chars[index + 1..close].iter().collect::<String>();
                validate_placeholder(&placeholder)?;
                if let Some((start, due, seq, frequency)) = values {
                    output.push_str(&placeholder_value(&placeholder, start, due, seq, frequency)?);
                }
                index = close + 1;
            }
            '}' => return Err(AppError::Invalid("unmatched closing brace in template".to_owned())),
            character => {
                output.push(character);
                index += 1;
            }
        }
    }
    Ok(output)
}

fn validate_placeholder(value: &str) -> AppResult<()> {
    if matches!(value, "week" | "year" | "date" | "start" | "due" | "month" | "n") {
        return Ok(());
    }
    if value.strip_prefix("n:0").is_some_and(|width| {
        !width.is_empty()
            && width.chars().all(|character| character.is_ascii_digit())
            && width.parse::<usize>().is_ok_and(|value| value > 0 && value <= 100)
    }) {
        return Ok(());
    }
    Err(AppError::Invalid(format!("unknown template placeholder {{{value}}}")))
}

fn placeholder_value(value: &str, start: Date, due: Date, seq: i64, frequency: &str) -> AppResult<String> {
    let iso = start.iso_week_date();
    let rendered = match value {
        "n" => seq.to_string(),
        "week" => format!("{:02}", iso.week()),
        "year" if frequency == "weekly" => iso.year().to_string(),
        "year" => start.year().to_string(),
        "date" | "start" => start.to_string(),
        "due" => due.to_string(),
        "month" => format!("{:02}", start.month()),
        other if other.starts_with("n:0") => {
            let width = other[3..]
                .parse::<usize>()
                .map_err(|_| AppError::Invalid(format!("invalid sequence placeholder {{{other}}}")))?;
            format!("{seq:0width$}")
        }
        other => return Err(AppError::Invalid(format!("unknown template placeholder {{{other}}}"))),
    };
    Ok(rendered)
}

fn days_in_month(year: i16, month: i8) -> u32 {
    (28..=31)
        .rev()
        .find(|day| Date::new(year, month, i8::try_from(*day).expect("month day fits i8")).is_ok())
        .unwrap_or(28)
}

fn add_days(date: Date, days: i64, label: &str) -> AppResult<Date> {
    crate::time::checked_add_days(date, days).map_err(|_| AppError::Invalid(format!("{label}: {}", crate::time::SUPPORTED_DATE_RANGE)))
}

fn duration_offset(duration: i64) -> AppResult<i64> {
    duration
        .checked_sub(1)
        .ok_or_else(|| AppError::Invalid(crate::time::SUPPORTED_DATE_RANGE.to_owned()))
}

fn add_months(year: i16, month: i8, offset: i64) -> AppResult<(i16, i8)> {
    let base = i64::from(year) * 12 + i64::from(month - 1);
    let total = base
        .checked_add(offset)
        .ok_or_else(|| AppError::Invalid("recurrence date is outside the supported range".to_owned()))?;
    let new_year = i16::try_from(total.div_euclid(12)).map_err(|_| AppError::Invalid("recurrence year is outside the supported range".to_owned()))?;
    let new_month = i8::try_from(total.rem_euclid(12) + 1).map_err(|_| AppError::Internal("invalid computed month".to_owned()))?;
    Ok((new_year, new_month))
}

fn schedule_words(rule: &RecurRule) -> String {
    match rule.frequency.as_str() {
        "daily" => format!("every {} day(s)", rule.interval),
        "weekly" => format!("every {} week(s) on {}", rule.interval, weekday_name(rule.weekday.unwrap_or(1))),
        "monthly" => format!("every {} month(s) on day {}", rule.interval, rule.month_day.unwrap_or(1)),
        _ => rule.frequency.clone(),
    }
}
