//! Local story point defaults and parent totals. Only the resulting values enter the operation log.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use rusqlite::{Connection, OptionalExtension as _, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use toml_edit::{DocumentMut, TableLike, Value};

use crate::error::{AppError, AppResult};
use crate::sync::{EntityUid, Operation};

pub(crate) mod suggest;

use super::Store;
use super::issues::resolve_issue_key;
use super::oplog::{OpGroup, append_apply_commit};
use super::projects::resolve_issue_type;

#[derive(Clone, Copy)]
pub(crate) enum RuleProblem {
    List,
    Table,
    Text(&'static str),
    MissingPoints,
    InvalidPoints,
    NoConditions,
}

#[derive(Default)]
pub(crate) struct PointRule {
    pub parent: Option<String>,
    pub issue_type: Option<String>,
    pub summary: Option<String>,
    pub points: Option<f64>,
    pub problem: Option<RuleProblem>,
}

impl PointRule {
    fn read(table: Option<&dyn TableLike>) -> Self {
        let mut rule = Self::default();
        let Some(table) = table else {
            rule.problem = Some(RuleProblem::Table);
            return rule;
        };
        for (field, target) in [
            ("parent", &mut rule.parent),
            ("type", &mut rule.issue_type),
            ("summary", &mut rule.summary),
        ] {
            if let Some(item) = table.get(field) {
                *target = item.as_str().map(str::to_owned);
                if target.is_none() {
                    rule.problem.get_or_insert(RuleProblem::Text(field));
                }
            }
        }
        let points = table.get("points");
        rule.points = points.and_then(|item| item.as_float().or_else(|| item.as_integer().map(|number| number as f64)));
        if points.is_none() {
            rule.problem.get_or_insert(RuleProblem::MissingPoints);
        } else if rule.points.is_none_or(|value| !value.is_finite() || value < 0.0) {
            rule.problem.get_or_insert(RuleProblem::InvalidPoints);
        }
        if rule.parent.is_none() && rule.issue_type.is_none() && rule.summary.is_none() {
            rule.problem.get_or_insert(RuleProblem::NoConditions);
        }
        rule
    }
}

pub(crate) fn read_rules(document: &DocumentMut) -> Vec<PointRule> {
    let Some(rules) = document.get("points").and_then(|section| section.get("rules")) else {
        return Vec::new();
    };
    if let Some(tables) = rules.as_array_of_tables() {
        tables.iter().map(|table| PointRule::read(Some(table))).collect()
    } else if let Some(array) = rules.as_array() {
        array
            .iter()
            .map(|value| PointRule::read(value.as_inline_table().map(|table| table as &dyn TableLike)))
            .collect()
    } else {
        vec![PointRule {
            problem: Some(RuleProblem::List),
            ..PointRule::default()
        }]
    }
}

pub(super) fn local_rules(database: &Path) -> Vec<PointRule> {
    std::fs::read_to_string(crate::config::path(database))
        .ok()
        .and_then(|text| text.parse::<DocumentMut>().ok())
        .map_or_else(Vec::new, |document| read_rules(&document))
}

pub(super) fn matching_points(
    connection: &Connection,
    rules: &[PointRule],
    project: &str,
    issue_type: &str,
    summary: &str,
    parent: Option<&str>,
) -> Option<f64> {
    let summary = summary.to_lowercase();
    rules
        .iter()
        .find(|rule| {
            rule.problem.is_none()
                && rule
                    .parent
                    .as_deref()
                    .is_none_or(|key| parent.is_some_and(|parent| resolve_issue_key(connection, key).is_ok_and(|key| key == parent)))
                && rule
                    .issue_type
                    .as_deref()
                    .is_none_or(|name| resolve_issue_type(connection, project, name).is_ok_and(|(canonical, _)| canonical == issue_type))
                && rule.summary.as_deref().is_none_or(|needle| summary.contains(&needle.to_lowercase()))
        })
        .and_then(|rule| rule.points)
}

pub(crate) fn rule_table_item(rule: &PointRule) -> impl Iterator<Item = (&'static str, Value)> + '_ {
    [("parent", &rule.parent), ("type", &rule.issue_type), ("summary", &rule.summary)]
        .into_iter()
        .filter_map(|(field, value)| value.as_ref().map(|value| (field, Value::from(value.as_str()))))
        .chain(rule.points.map(|points| ("points", Value::from(points))))
}

#[derive(Clone, Debug)]
pub(crate) enum PointNotice {
    Rule { key: String, points: f64 },
    Parent(PointChange),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct PointChange {
    pub key: String,
    pub old: Option<f64>,
    pub total: f64,
}

#[derive(Serialize)]
pub(crate) struct RecalcReport {
    pub schema: &'static str,
    pub applied: bool,
    pub changes: Vec<PointChange>,
}

#[derive(Clone, Copy)]
struct Parent {
    uid: EntityUid,
    points: Option<f64>,
}

impl Parent {
    fn load(connection: &Connection, key: &str) -> AppResult<Option<Self>> {
        let row = connection
            .query_row(
                "SELECT i.uid, i.story_points FROM issues i
                 JOIN issue_types t ON t.project_key = i.project_key AND t.name = i.issue_type
                 WHERE i.key = ?1 AND t.hierarchy = 0",
                [key],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<f64>>(1)?)),
            )
            .optional()?;
        row.map(|(uid, points)| {
            Ok(Self {
                uid: uid.parse().map_err(|error| AppError::Internal(format!("invalid issue uid: {error}")))?,
                points,
            })
        })
        .transpose()
    }

    fn update(&self, group: &mut OpGroup, total: f64) {
        group.push(
            self.uid,
            Operation::IssueSet {
                fields: BTreeMap::from([("story_points".to_owned(), json!(total))]),
            },
        );
    }
}

fn child_points(connection: &Connection, parent: &str) -> AppResult<BTreeMap<String, f64>> {
    let mut statement = connection.prepare(
        "SELECT key, story_points FROM issues
         WHERE parent_key = ?1 AND archived_at IS NULL AND story_points IS NOT NULL",
    )?;
    Ok(statement
        .query_map([parent], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?)
}

fn total(children: &BTreeMap<String, f64>) -> Option<f64> {
    if children.is_empty() {
        return None;
    }
    let sum = children.values().sum::<f64>();
    sum.is_finite().then_some(sum)
}

fn equal(left: f64, right: f64) -> bool {
    (left - right).abs() <= 8.0 * f64::EPSILON * left.abs().max(right.abs()).max(1.0)
}

/// Projects the final set of estimated children while the database still holds the old values.
pub(super) struct PointSums {
    enabled: bool,
    children: BTreeMap<String, BTreeMap<String, Option<f64>>>,
    new_parents: BTreeMap<String, Parent>,
}

impl PointSums {
    pub(super) fn new(database: &Path) -> Self {
        Self {
            enabled: crate::config::points_sum_children(database).0,
            children: BTreeMap::new(),
            new_parents: BTreeMap::new(),
        }
    }

    pub(super) fn new_parent(&mut self, key: &str, uid: EntityUid, points: Option<f64>) {
        if self.enabled {
            self.new_parents.insert(key.to_owned(), Parent { uid, points });
        }
    }

    pub(super) fn child(&mut self, parent: Option<&str>, key: &str, points: Option<f64>) {
        if self.enabled
            && let Some(parent) = parent
        {
            self.children.entry(parent.to_owned()).or_default().insert(key.to_owned(), points);
        }
    }

    pub(super) fn append(self, connection: &Connection, group: &mut OpGroup) -> AppResult<Vec<PointNotice>> {
        let mut notices = Vec::new();
        for (key, children) in self.children {
            let (parent, mut existing) = if let Some(parent) = self.new_parents.get(&key) {
                (*parent, BTreeMap::new())
            } else if let Some(parent) = Parent::load(connection, &key)? {
                (parent, child_points(connection, &key)?)
            } else {
                continue;
            };
            let before = total(&existing);
            if parent.points.is_some_and(|value| !before.is_some_and(|sum| equal(value, sum))) {
                continue;
            }
            for (child, points) in children {
                if let Some(points) = points {
                    existing.insert(child, points);
                } else {
                    existing.remove(&child);
                }
            }
            if let Some(total) = total(&existing)
                && !parent.points.is_some_and(|old| equal(old, total))
            {
                parent.update(group, total);
                notices.push(PointNotice::Parent(PointChange {
                    key,
                    old: parent.points,
                    total,
                }));
            }
        }
        Ok(notices)
    }
}

impl Store {
    pub(crate) fn take_point_notices(&mut self) -> Vec<PointNotice> {
        std::mem::take(&mut self.point_notices)
    }

    pub(crate) fn preview_rule_points(&self, project: &str, issue_type: &str, summary: &str, parent: Option<&str>) -> Option<f64> {
        let rules = local_rules(&self.path);
        let parent = parent.and_then(|key| self.resolve_issue_key(key).ok());
        matching_points(&self.connection, &rules, project, issue_type, summary, parent.as_deref())
    }

    pub(crate) fn validate_point_rule_targets(&self, rule: &PointRule) -> AppResult<bool> {
        let project = rule
            .parent
            .as_deref()
            .map(|key| self.issue(key, false, false).map(|issue| issue.project))
            .transpose()?;
        let Some(issue_type) = &rule.issue_type else {
            return Ok(true);
        };
        if let Some(project) = project {
            return Ok(resolve_issue_type(&self.connection, &project, issue_type).is_ok());
        }
        self.connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM issue_types WHERE name = ?1 COLLATE NOCASE
                 UNION ALL SELECT 1 FROM issue_type_aliases WHERE alias = ?1 COLLATE NOCASE)",
                [issue_type],
                |row| row.get(0),
            )
            .map_err(Into::into)
    }

    pub(crate) fn recalc_points(&mut self, keys: &[String], project: Option<&str>, apply: bool, actor: &str) -> AppResult<RecalcReport> {
        let transaction = self.connection.transaction_with_behavior(if apply {
            TransactionBehavior::Immediate
        } else {
            TransactionBehavior::Deferred
        })?;
        let project = project.map(|key| super::projects::resolve_project_key(&transaction, key)).transpose()?;
        let keys = keys
            .iter()
            .map(|key| resolve_issue_key(&transaction, key))
            .collect::<AppResult<BTreeSet<_>>>()?;
        let candidates = {
            let mut statement = transaction.prepare(
                "SELECT i.key FROM issues i
                 JOIN issue_types t ON t.project_key = i.project_key AND t.name = i.issue_type
                 JOIN statuses s ON s.project_key = i.project_key AND s.name = i.status
                 WHERE t.hierarchy = 0 AND (?1 IS NULL OR i.project_key = ?1)
                   AND (?2 OR (i.archived_at IS NULL AND s.category != 'done'))
                   AND EXISTS (SELECT 1 FROM issues child WHERE child.parent_key = i.key
                               AND child.archived_at IS NULL AND child.story_points IS NOT NULL)
                 ORDER BY i.project_key, i.seq",
            )?;
            statement
                .query_map(params![project, !keys.is_empty()], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        let mut changes = Vec::new();
        for key in candidates {
            if !keys.is_empty() && !keys.contains(&key) {
                continue;
            }
            if let Some(parent) = Parent::load(&transaction, &key)?
                && let Some(total) = total(&child_points(&transaction, &key)?)
                && !parent.points.is_some_and(|old| equal(old, total))
            {
                changes.push((
                    PointChange {
                        key,
                        old: parent.points,
                        total,
                    },
                    parent,
                ));
            }
        }
        if apply && !changes.is_empty() {
            let mut group = OpGroup::new(&transaction, actor, crate::clock::now()?)?;
            for (change, parent) in &changes {
                parent.update(&mut group, change.total);
            }
            let operations = group.finish("points_recalc", format!("recalculate points for {} parent issues", changes.len()));
            append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        } else {
            transaction.commit()?;
        }
        Ok(RecalcReport {
            schema: "rs-tickets.points-recalc/v1",
            applied: apply,
            changes: changes.into_iter().map(|(change, _)| change).collect(),
        })
    }
}
