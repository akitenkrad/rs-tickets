//! Query execution and list, tree, statistics, and picker views.

use std::collections::HashMap;

use rusqlite::{Connection, params, params_from_iter};
use serde::Serialize;

use crate::clock;
use crate::error::{AppError, AppResult};
use crate::model::LinkType;
use crate::query;

use super::Store;
use super::issues::LinkView;
use super::sprints::{SprintReference, issue_sprints};

#[derive(Clone, Debug, Serialize)]
pub struct ListIssue {
    pub schema: &'static str,
    pub key: String,
    pub project: String,
    pub seq: i64,
    #[serde(rename = "type")]
    pub issue_type: String,
    pub hierarchy: i64,
    pub parent: Option<String>,
    pub summary: String,
    pub status: String,
    pub category: String,
    pub pinned: bool,
    pub priority: Option<String>,
    #[serde(skip)]
    pub priority_position: Option<i64>,
    pub start: Option<String>,
    pub due: Option<String>,
    pub due_state: &'static str,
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
}

#[derive(Clone, Debug, Serialize)]
pub struct ListView {
    pub schema: &'static str,
    pub query: String,
    pub total: i64,
    pub issues: Vec<ListIssue>,
}

#[derive(Clone, Debug, Serialize)]
pub struct TreeView {
    pub schema: &'static str,
    pub query: String,
    pub groups: Vec<TreeGroup>,
}

#[derive(Clone, Debug, Serialize)]
pub struct TreeGroup {
    pub epic: Option<ListIssue>,
    pub extra: bool,
    pub tasks: Vec<TreeTask>,
    pub stats: GroupStats,
}

#[derive(Clone, Debug, Serialize)]
pub struct TreeTask {
    pub issue: ListIssue,
    pub extra: bool,
    pub subtasks: Vec<ListIssue>,
    pub subtask_progress: SubtaskProgress,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct SubtaskProgress {
    pub done: usize,
    pub total: usize,
    pub pct: usize,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct GroupStats {
    pub total: usize,
    pub done: usize,
    pub open: usize,
    pub overdue: usize,
    pub today: usize,
    pub soon: usize,
    pub nearest_due: Option<String>,
    pub task_count: usize,
    pub subtask_count: usize,
    pub updated: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct StatsView {
    pub schema: &'static str,
    pub by_category: CategoryCounts,
    pub pinned_open: usize,
    pub due_open: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct CategoryCounts {
    pub new: usize,
    pub indeterminate: usize,
    pub done: usize,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct DescendantCategoryCounts {
    pub new: usize,
    pub indeterminate: usize,
    pub done: usize,
}

#[derive(Debug, Serialize)]
pub struct PickView {
    pub schema: &'static str,
    pub issues: Vec<PickIssue>,
}

#[derive(Debug, Serialize)]
pub struct PickIssue {
    pub key: String,
    pub summary: String,
    #[serde(rename = "type")]
    pub issue_type: String,
    pub status: String,
    pub category: String,
    pub sprint: Option<SprintReference>,
    pub closed_sprints: Vec<i64>,
    /// What the pick order needs to merge several ledgers (`--all-stores`); not in the output.
    #[serde(skip)]
    pub(crate) updated: String,
    #[serde(skip)]
    pub(crate) project: String,
    #[serde(skip)]
    pub(crate) seq: i64,
}

#[derive(Clone)]
struct TreeItem {
    issue: ListIssue,
    extra: bool,
    rank: usize,
}

impl Store {
    pub(crate) fn issue_summary(&self, key: &str) -> AppResult<String> {
        let key = self.resolve_issue_key(key)?;
        Ok(self
            .connection()
            .query_row("SELECT summary FROM issues WHERE key = ?1", [key], |row| row.get(0))?)
    }

    pub(crate) fn parent_candidates(&self, project: &str, hierarchy: i64, include_done: bool) -> AppResult<Vec<(String, String, bool)>> {
        let project = self.resolve_project_key(project)?;
        let mut statement = self.connection().prepare(
            "SELECT i.key, i.summary, s.category = 'done'
             FROM issues i
             JOIN issue_types it ON it.project_key = i.project_key AND it.name = i.issue_type
             JOIN statuses s ON s.project_key = i.project_key AND s.name = i.status
             WHERE i.project_key = ?1 AND it.hierarchy = ?2 AND (?3 OR s.category != 'done')
             ORDER BY i.seq DESC",
        )?;
        Ok(statement
            .query_map(params![project, hierarchy, include_done], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get::<_, i64>(2)? != 0))
            })?
            .collect::<Result<Vec<_>, _>>()?)
    }

    pub(crate) fn descendant_category_counts(&self, parent_keys: &[String]) -> AppResult<HashMap<String, DescendantCategoryCounts>> {
        if parent_keys.is_empty() {
            return Ok(HashMap::new());
        }
        let placeholders = (1..=parent_keys.len()).map(|index| format!("?{index}")).collect::<Vec<_>>().join(", ");
        let sql = format!(
            "WITH RECURSIVE requested(root_key, root_hierarchy) AS (
                 SELECT i.key, it.hierarchy
                 FROM issues i
                 JOIN issue_types it ON it.project_key = i.project_key AND it.name = i.issue_type
                 WHERE i.key IN ({placeholders})
             ), descendants(root_key, root_hierarchy, issue_key, depth) AS (
                 SELECT requested.root_key, requested.root_hierarchy, child.key, 1
                 FROM requested
                 JOIN issues child ON child.parent_key = requested.root_key
                 UNION ALL
                 SELECT descendants.root_key, descendants.root_hierarchy, child.key, descendants.depth + 1
                 FROM descendants
                 JOIN issues child ON child.parent_key = descendants.issue_key
                 WHERE descendants.root_hierarchy = 1 AND descendants.depth < 2
             )
             SELECT descendants.root_key, statuses.category, COUNT(*)
             FROM descendants
             JOIN issues ON issues.key = descendants.issue_key
             JOIN statuses ON statuses.project_key = issues.project_key AND statuses.name = issues.status
             GROUP BY descendants.root_key, statuses.category"
        );
        let mut statement = self.connection().prepare(&sql)?;
        let rows = statement
            .query_map(params_from_iter(parent_keys.iter()), |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut counts = HashMap::<String, DescendantCategoryCounts>::new();
        for (key, category, count) in rows {
            let count = usize::try_from(count).map_err(|_| AppError::Internal(format!("negative descendant count for {key}")))?;
            let entry = counts.entry(key).or_default();
            match category.as_str() {
                "done" => entry.done += count,
                "indeterminate" => entry.indeterminate += count,
                _ => entry.new += count,
            }
        }
        Ok(counts)
    }

    pub fn list_issues(&self, jql: &str, limit: Option<usize>, include_archived: bool) -> AppResult<ListView> {
        let parsed = query::parse(jql)?;
        let compiled = query::compile(&parsed, clock::now()?)?;
        let archived = if include_archived { "1 = 1" } else { "i.archived_at IS NULL" };
        let from = issue_from();
        let count_sql = format!("SELECT COUNT(*) {from} WHERE {archived} AND ({})", compiled.where_sql);
        let total = self
            .connection()
            .query_row(&count_sql, params_from_iter(compiled.params.iter()), |row| row.get(0))?;
        let mut values = compiled.params;
        let limit_sql = limit.map_or_else(String::new, |limit| {
            values.push((limit as i64).into());
            format!(" LIMIT ?{}", values.len())
        });
        let sql = format!(
            "{} {from} WHERE {archived} AND ({}) ORDER BY {}{limit_sql}",
            issue_select(),
            compiled.where_sql,
            compiled.order_sql
        );
        let issues = query_issue_rows(self.connection(), &sql, &values, clock::today()?)?;
        Ok(ListView {
            schema: "rs-tickets.list/v1",
            query: jql.to_owned(),
            total,
            issues,
        })
    }

    /// Loads the planning backlog with searchable labels, without links or sprint history.
    pub(crate) fn planning_backlog_issues(&self, project: &str) -> AppResult<Vec<ListIssue>> {
        let project = self.resolve_project_key(project)?;
        let sql = format!(
            "{} {}
             LEFT JOIN (
                 SELECT qsi.issue_key
                 FROM sprint_issues qsi
                 JOIN sprints qsp ON qsp.id = qsi.sprint_id
                 WHERE qsi.removed_at IS NULL AND qsp.state IN ('future', 'active')
                 GROUP BY qsi.issue_key
             ) open_sprint ON open_sprint.issue_key = i.key
             WHERE i.project_key = ?1
             AND i.archived_at IS NULL
             AND s.category != 'done'
             AND it.hierarchy = 0
             AND open_sprint.issue_key IS NULL",
            issue_select(),
            issue_from()
        );
        let values = [project.into()];
        let mut issues = query_issue_rows_basic(self.connection(), &sql, &values, clock::today()?)?;
        let positions = issue_positions(&issues);
        enrich_labels(
            self.connection(),
            &mut issues,
            &positions,
            "SELECT issue_key, label FROM labels
             WHERE issue_key IN (SELECT key FROM issues WHERE project_key = ?1)
             ORDER BY issue_key, label",
            &values,
        )?;
        Ok(issues)
    }

    /// Fetches parent summaries in one query, including completed and archived parents.
    pub(crate) fn planning_parent_summaries(&self, project: &str) -> AppResult<HashMap<String, String>> {
        let mut statement = self.connection().prepare(
            "SELECT key, summary FROM issues
             WHERE key IN (SELECT parent_key FROM issues WHERE project_key = ?1 AND parent_key IS NOT NULL)",
        )?;
        Ok(statement
            .query_map([project], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?)
    }

    /// Loads current members of one sprint using a single query and no list-only enrichment.
    /// `sprint` is the sprint number (`sprints.seq`) shown to the user, not the row id (M3); when two
    /// sprints share it, the one that keeps it (05 §6.2).
    pub(crate) fn planning_sprint_issues(&self, sprint: super::sprints::SprintAt) -> AppResult<Vec<ListIssue>> {
        let (condition, value) = match sprint {
            super::sprints::SprintAt::Number(seq) => (
                format!(
                    "(SELECT id FROM sprints WHERE seq = ?1 ORDER BY {}, uid LIMIT 1)",
                    super::sprints::SPRINT_CLAIM
                ),
                seq,
            ),
            super::sprints::SprintAt::Row(row) => ("?1".to_owned(), row),
        };
        let sql = format!(
            "{} {} JOIN sprint_issues psi ON psi.issue_key = i.key
             WHERE psi.sprint_id = {condition}
             AND psi.removed_at IS NULL AND it.hierarchy = 0
             ORDER BY i.seq",
            issue_select(),
            issue_from(),
        );
        query_issue_rows_basic(self.connection(), &sql, &[value.into()], clock::today()?)
    }

    pub fn issue_tree(&self, jql: &str, limit: Option<usize>, include_archived: bool) -> AppResult<TreeView> {
        let listed = self.list_issues(jql, limit, include_archived)?;
        let mut items = listed
            .issues
            .into_iter()
            .enumerate()
            .map(|(rank, issue)| (issue.key.clone(), TreeItem { issue, extra: false, rank }))
            .collect::<HashMap<_, _>>();

        let matched = items.keys().cloned().collect::<Vec<_>>();
        for key in matched {
            let item = items.get(&key).expect("matched key came from the item map").clone();
            if item.issue.hierarchy <= -1
                && let Some(parent) = item.issue.parent.clone()
            {
                self.ensure_tree_item(&mut items, &parent, item.rank)?;
            }
        }
        let task_keys = items
            .values()
            .filter(|item| item.issue.hierarchy == 0)
            .map(|item| item.issue.key.clone())
            .collect::<Vec<_>>();
        for key in task_keys {
            let item = items.get(&key).expect("task key came from the item map").clone();
            if let Some(parent) = item.issue.parent.clone() {
                self.ensure_tree_item(&mut items, &parent, item.rank)?;
            }
        }

        let mut group_keys = items
            .values()
            .filter(|item| item.issue.hierarchy >= 1)
            .map(|item| (Some(item.issue.key.clone()), item.rank))
            .collect::<HashMap<_, _>>();
        for item in items.values().filter(|item| item.issue.hierarchy == 0) {
            let group_key = item.issue.parent.clone();
            group_keys
                .entry(group_key)
                .and_modify(|rank| *rank = (*rank).min(item.rank))
                .or_insert(item.rank);
        }
        let mut group_keys = group_keys.into_iter().collect::<Vec<_>>();
        group_keys.sort_by(|(left_key, left_rank), (right_key, right_rank)| match (left_key, right_key) {
            (None, None) => left_rank.cmp(right_rank),
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (Some(_), None) => std::cmp::Ordering::Less,
            (Some(left), Some(right)) => left_rank.cmp(right_rank).then_with(|| left.cmp(right)),
        });

        let mut groups = Vec::with_capacity(group_keys.len());
        for (group_key, _) in group_keys {
            let epic_item = group_key.as_ref().and_then(|key| items.get(key)).cloned();
            let mut task_items = items
                .values()
                .filter(|item| item.issue.hierarchy == 0 && item.issue.parent == group_key)
                .cloned()
                .collect::<Vec<_>>();
            task_items.sort_by(|left, right| left.rank.cmp(&right.rank).then_with(|| left.issue.key.cmp(&right.issue.key)));
            let mut tasks = Vec::with_capacity(task_items.len());
            for task in task_items {
                let mut subtasks = items
                    .values()
                    .filter(|item| item.issue.hierarchy <= -1 && item.issue.parent.as_deref() == Some(&task.issue.key))
                    .cloned()
                    .collect::<Vec<_>>();
                subtasks.sort_by(|left, right| left.rank.cmp(&right.rank).then_with(|| left.issue.key.cmp(&right.issue.key)));
                let subtask_progress = progress(&subtasks);
                tasks.push(TreeTask {
                    issue: task.issue,
                    extra: task.extra,
                    subtasks: subtasks.into_iter().map(|item| item.issue).collect(),
                    subtask_progress,
                });
            }
            let extra = epic_item.as_ref().is_some_and(|item| item.extra);
            let epic = epic_item.map(|item| item.issue);
            let stats = group_stats(epic.as_ref(), extra, &tasks);
            groups.push(TreeGroup { epic, extra, tasks, stats });
        }
        Ok(TreeView {
            schema: "rs-tickets.tree/v1",
            query: jql.to_owned(),
            groups,
        })
    }

    pub fn issue_stats(&self, jql: &str) -> AppResult<StatsView> {
        let issues = self.list_issues(jql, None, false)?.issues;
        let mut by_category = CategoryCounts::default();
        let mut pinned_open = 0;
        let mut due_open = 0;
        for issue in issues {
            match issue.category.as_str() {
                "new" => by_category.new += 1,
                "indeterminate" => by_category.indeterminate += 1,
                "done" => by_category.done += 1,
                category => return Err(AppError::Internal(format!("unknown status category {category}"))),
            }
            if issue.hierarchy >= 1 || issue.category == "done" {
                continue;
            }
            if issue.pinned {
                pinned_open += 1;
            }
            if matches!(issue.due_state, "overdue" | "today") {
                due_open += 1;
            }
        }
        Ok(StatsView {
            schema: "rs-tickets.stats/v1",
            by_category,
            pinned_open,
            due_open,
        })
    }

    pub fn pick_issues(&self, text: &str, limit: usize) -> AppResult<PickView> {
        let sql = "SELECT i.key, i.summary, i.issue_type, i.status, s.category, i.parent_key, it.hierarchy,
                          i.updated_at, i.project_key, i.seq
                   FROM issues i
                   JOIN issue_types it ON it.project_key = i.project_key AND it.name = i.issue_type
                   JOIN statuses s ON s.project_key = i.project_key AND s.name = i.status
                   WHERE i.archived_at IS NULL
                     AND (SUBSTR(LOWER(i.key), 1, LENGTH(?1)) = LOWER(?1)
                          OR EXISTS (
                              SELECT 1 FROM issue_key_aliases ika
                              WHERE ika.issue_key = i.key
                                AND SUBSTR(LOWER(ika.alias), 1, LENGTH(?1)) = LOWER(?1)
                          )
                          OR INSTR(LOWER(i.summary), LOWER(?1)) > 0)
                   ORDER BY (s.category = 'done') ASC, i.updated_at DESC, i.project_key ASC, i.seq ASC
                   LIMIT ?2";
        let mut statement = self.connection().prepare(sql)?;
        let mut issues = statement
            .query_map(params![text, limit as i64], |row| {
                Ok((
                    PickIssue {
                        key: row.get(0)?,
                        summary: row.get(1)?,
                        issue_type: row.get(2)?,
                        status: row.get(3)?,
                        category: row.get(4)?,
                        sprint: None,
                        closed_sprints: Vec::new(),
                        updated: row.get(7)?,
                        project: row.get(8)?,
                        seq: row.get(9)?,
                    },
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, i64>(6)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut sprint_values = issue_sprints(
            self.connection(),
            issues
                .iter()
                .map(|(issue, parent, hierarchy)| (issue.key.as_str(), parent.as_deref(), *hierarchy)),
        )?;
        for (issue, _, _) in &mut issues {
            let values = sprint_values.remove(&issue.key).unwrap_or_default();
            issue.sprint = values.sprint;
            issue.closed_sprints = values.closed_sprints;
        }
        Ok(PickView {
            schema: "rs-tickets.pick/v1",
            issues: issues.into_iter().map(|(issue, _, _)| issue).collect(),
        })
    }

    fn ensure_tree_item(&self, items: &mut HashMap<String, TreeItem>, key: &str, rank: usize) -> AppResult<()> {
        if let Some(item) = items.get_mut(key) {
            item.rank = item.rank.min(rank);
            return Ok(());
        }
        let issue = load_issue(self.connection(), key, clock::today()?)?;
        items.insert(key.to_owned(), TreeItem { issue, extra: true, rank });
        Ok(())
    }
}

fn issue_select() -> &'static str {
    "SELECT i.key, i.project_key, i.seq, i.issue_type, it.hierarchy, i.parent_key, i.summary,
            i.status, s.category, s.pinned, i.priority, i.start_date, i.due_date, i.story_points,
            i.created_at, i.updated_at, i.resolved_at, i.archived_at, i.version, pr.position"
}

fn issue_from() -> &'static str {
    "FROM issues i
     JOIN issue_types it ON it.project_key = i.project_key AND it.name = i.issue_type
     JOIN statuses s ON s.project_key = i.project_key AND s.name = i.status
     LEFT JOIN priorities pr ON pr.project_key = i.project_key AND pr.name = i.priority"
}

fn query_issue_rows(connection: &Connection, sql: &str, values: &[rusqlite::types::Value], today: jiff::civil::Date) -> AppResult<Vec<ListIssue>> {
    let mut issues = query_issue_rows_basic(connection, sql, values, today)?;
    enrich_issues(connection, &mut issues)?;
    Ok(issues)
}

fn query_issue_rows_basic(
    connection: &Connection,
    sql: &str,
    values: &[rusqlite::types::Value],
    today: jiff::civil::Date,
) -> AppResult<Vec<ListIssue>> {
    let mut statement = connection.prepare(sql)?;
    let issues = statement
        .query_map(params_from_iter(values.iter()), |row| {
            let due: Option<String> = row.get(12)?;
            Ok(ListIssue {
                schema: "rs-tickets.issue/v1",
                key: row.get(0)?,
                project: row.get(1)?,
                seq: row.get(2)?,
                issue_type: row.get(3)?,
                hierarchy: row.get(4)?,
                parent: row.get(5)?,
                summary: row.get(6)?,
                status: row.get(7)?,
                category: row.get(8)?,
                pinned: row.get::<_, i64>(9)? != 0,
                priority: row.get(10)?,
                priority_position: row.get(19)?,
                start: row.get(11)?,
                due_state: due_state(due.as_deref(), today),
                due,
                story_points: row.get(13)?,
                labels: Vec::new(),
                links: Vec::new(),
                sprint: None,
                closed_sprints: Vec::new(),
                created: row.get(14)?,
                updated: row.get(15)?,
                resolved: row.get(16)?,
                archived: row.get(17)?,
                version: row.get(18)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(issues)
}

fn load_issue(connection: &Connection, key: &str, today: jiff::civil::Date) -> AppResult<ListIssue> {
    let sql = format!("{} {} WHERE i.key = ?1", issue_select(), issue_from());
    let mut issues = query_issue_rows(connection, &sql, &[key.to_owned().into()], today)?;
    issues.pop().ok_or_else(|| AppError::NotFound(format!("issue {key}")))
}

fn issue_positions(issues: &[ListIssue]) -> HashMap<String, usize> {
    issues.iter().enumerate().map(|(index, issue)| (issue.key.clone(), index)).collect()
}

fn enrich_labels(
    connection: &Connection,
    issues: &mut [ListIssue],
    positions: &HashMap<String, usize>,
    sql: &str,
    values: &[rusqlite::types::Value],
) -> AppResult<()> {
    let mut statement = connection.prepare(sql)?;
    let labels = statement.query_map(params_from_iter(values), |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
    for label in labels {
        let (key, label) = label?;
        if let Some(index) = positions.get(&key) {
            issues[*index].labels.push(label);
        }
    }
    Ok(())
}

fn enrich_issues(connection: &Connection, issues: &mut [ListIssue]) -> AppResult<()> {
    let positions = issue_positions(issues);
    enrich_labels(
        connection,
        issues,
        &positions,
        "SELECT issue_key, label FROM labels ORDER BY issue_key, label",
        &[],
    )?;
    let mut link_statement = connection.prepare("SELECT link_type, source_key, target_key FROM links ORDER BY id")?;
    let links = link_statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (type_name, source, target) in links {
        let link_type = LinkType::from_database(&type_name)?;
        if let Some(index) = positions.get(&source) {
            issues[*index].links.push(LinkView {
                link_type: type_name.clone(),
                direction: "outward",
                verb: link_type.outward_verb(),
                key: target.clone(),
            });
        }
        if let Some(index) = positions.get(&target) {
            issues[*index].links.push(LinkView {
                link_type: type_name.clone(),
                direction: "inward",
                verb: link_type.inward_verb(),
                key: source.clone(),
            });
        }
    }
    let mut sprint_values = issue_sprints(
        connection,
        issues.iter().map(|issue| (issue.key.as_str(), issue.parent.as_deref(), issue.hierarchy)),
    )?;
    for issue in issues {
        let values = sprint_values.remove(&issue.key).unwrap_or_default();
        issue.sprint = values.sprint;
        issue.closed_sprints = values.closed_sprints;
        issue
            .links
            .sort_by(|left, right| (&left.link_type, &left.key).cmp(&(&right.link_type, &right.key)));
    }
    Ok(())
}

pub fn due_state(due: Option<&str>, today: jiff::civil::Date) -> &'static str {
    let Some(due) = due else {
        return "none";
    };
    let Some(due) = crate::time::parse_date(due) else {
        return "none";
    };
    let days = crate::time::days_between(due, today);
    match days {
        ..=-1 => "overdue",
        0 => "today",
        1..=7 => "soon",
        _ => "later",
    }
}

fn progress(subtasks: &[TreeItem]) -> SubtaskProgress {
    let total = subtasks.iter().filter(|item| !item.extra).count();
    let done = subtasks.iter().filter(|item| !item.extra && item.issue.category == "done").count();
    let pct = if total == 0 {
        0
    } else {
        ((done as f64 / total as f64) * 100.0).round() as usize
    };
    SubtaskProgress { done, total, pct }
}

fn group_stats(epic: Option<&ListIssue>, epic_extra: bool, tasks: &[TreeTask]) -> GroupStats {
    let mut stats = GroupStats::default();
    if let Some(epic) = epic.filter(|_| !epic_extra) {
        update_latest(&mut stats.updated, &epic.updated);
    }
    for task in tasks {
        if !task.extra {
            stats.task_count += 1;
            count_issue(&mut stats, &task.issue);
        }
        for subtask in &task.subtasks {
            stats.subtask_count += 1;
            count_issue(&mut stats, subtask);
        }
    }
    stats
}

fn count_issue(stats: &mut GroupStats, issue: &ListIssue) {
    stats.total += 1;
    update_latest(&mut stats.updated, &issue.updated);
    if issue.category == "done" {
        stats.done += 1;
        return;
    }
    stats.open += 1;
    match issue.due_state {
        "overdue" => stats.overdue += 1,
        "today" => stats.today += 1,
        "soon" => stats.soon += 1,
        _ => {}
    }
    if let Some(due) = &issue.due
        && stats.nearest_due.as_ref().is_none_or(|nearest| due < nearest)
    {
        stats.nearest_due = Some(due.clone());
    }
}

fn update_latest(latest: &mut Option<String>, candidate: &str) {
    if latest.as_ref().is_none_or(|current| candidate > current.as_str()) {
        *latest = Some(candidate.to_owned());
    }
}

// --- merging the answers of several ledgers (`--all-stores`, 05 §9.4) -------------------------

/// Merges lists that are each in the order of `jql` into one list in that order. Ties (and fields
/// that cannot be compared across ledgers, such as a status's position) keep the order of the
/// inputs: the ledgers in the order given, and each ledger's own order.
pub fn merge_lists<T>(jql: &str, lists: Vec<(T, Vec<ListIssue>)>) -> AppResult<Vec<(T, ListIssue)>>
where
    T: Clone,
{
    let orders = query::parse(jql)?.orders;
    Ok(merge_by(lists, |left, right| compare_listed(&orders, left, right)))
}

/// Merges pick answers in the pick order: open before done, then the most recently updated, then
/// project and number.
pub fn merge_picks<T>(lists: Vec<(T, Vec<PickIssue>)>) -> Vec<(T, PickIssue)>
where
    T: Clone,
{
    merge_by(lists, |left, right| {
        (left.category == "done")
            .cmp(&(right.category == "done"))
            .then_with(|| right.updated.cmp(&left.updated))
            .then_with(|| left.project.cmp(&right.project))
            .then_with(|| left.seq.cmp(&right.seq))
    })
}

/// A stable k-way merge: each list is already sorted by `compare`; on a tie the earlier list
/// goes first.
fn merge_by<T, I>(lists: Vec<(T, Vec<I>)>, compare: impl Fn(&I, &I) -> std::cmp::Ordering) -> Vec<(T, I)>
where
    T: Clone,
{
    let mut queues = lists
        .into_iter()
        .map(|(label, items)| (label, std::collections::VecDeque::from(items)))
        .collect::<Vec<_>>();
    let mut merged = Vec::new();
    loop {
        let mut best: Option<usize> = None;
        for index in 0..queues.len() {
            let Some(candidate) = queues[index].1.front() else {
                continue;
            };
            let better = match best {
                None => true,
                Some(best) => {
                    let current = queues[best].1.front().expect("the best queue has a head");
                    compare(candidate, current) == std::cmp::Ordering::Less
                }
            };
            if better {
                best = Some(index);
            }
        }
        let Some(best) = best else {
            return merged;
        };
        let item = queues[best].1.pop_front().expect("the best queue has a head");
        merged.push((queues[best].0.clone(), item));
    }
}

/// The order `query::compile_order` gives in SQL, for issues of different databases.
fn compare_listed(orders: &[query::Order], left: &ListIssue, right: &ListIssue) -> std::cmp::Ordering {
    use std::cmp::Ordering;

    fn directed(ordering: Ordering, direction: query::Direction) -> Ordering {
        match direction {
            query::Direction::Asc => ordering,
            query::Direction::Desc => ordering.reverse(),
        }
    }
    // `x IS NULL ASC, x <direction>`: missing values last in either direction.
    fn nulls_last(left: Option<&str>, right: Option<&str>, direction: query::Direction) -> Ordering {
        match (left, right) {
            (Some(left), Some(right)) => directed(left.cmp(right), direction),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
    }
    fn category_rank(category: &str) -> Option<i32> {
        match category {
            "new" => Some(0),
            "indeterminate" => Some(1),
            "done" => Some(2),
            _ => None,
        }
    }

    let mut ordering = Ordering::Equal;
    for order in orders {
        let direction = order.direction;
        ordering = ordering.then_with(|| match order.field {
            query::OrderField::Key => directed(left.project.cmp(&right.project).then_with(|| left.seq.cmp(&right.seq)), direction),
            query::OrderField::Due => nulls_last(left.due.as_deref(), right.due.as_deref(), direction),
            query::OrderField::Start => nulls_last(left.start.as_deref(), right.start.as_deref(), direction),
            query::OrderField::Resolved => nulls_last(left.resolved.as_deref(), right.resolved.as_deref(), direction),
            query::OrderField::Created => directed(left.created.cmp(&right.created), direction),
            query::OrderField::Updated => directed(left.updated.cmp(&right.updated), direction),
            query::OrderField::Priority => left.priority.is_none().cmp(&right.priority.is_none()).then_with(|| {
                let ordering = left.priority_position.cmp(&right.priority_position);
                match direction {
                    query::Direction::Desc => ordering,
                    query::Direction::Asc => ordering.reverse(),
                }
            }),
            // The status's position belongs to its project in one ledger; only the category is compared.
            query::OrderField::Status => directed(category_rank(&left.category).cmp(&category_rank(&right.category)), direction),
            // SQLite's LOWER only folds ASCII.
            query::OrderField::Summary => directed(left.summary.to_ascii_lowercase().cmp(&right.summary.to_ascii_lowercase()), direction),
            query::OrderField::IssueType => directed(
                left.issue_type.to_ascii_lowercase().cmp(&right.issue_type.to_ascii_lowercase()),
                direction,
            ),
        });
    }
    ordering
        .then_with(|| left.project.cmp(&right.project))
        .then_with(|| left.seq.cmp(&right.seq))
}
