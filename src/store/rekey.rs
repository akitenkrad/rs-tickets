//! Renumbering the issues and sprints that lost their number (05 §6.2).
//!
//! Two machines that write without syncing hand out the same issue key or sprint number. Every
//! replica then agrees on which claim keeps the number (the earliest claim; the others are shown
//! as `TASK-12~xxxx` and `12~xxxx`), but only the replica that created a loser renumbers it: it
//! issues `issue.rekey` / `sprint.rekey` with a number above every number it knows. Were every
//! replica to renumber, they would choose different numbers.

use std::collections::BTreeMap;

use rusqlite::{OptionalExtension as _, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::clock;
use crate::error::{AppError, AppResult};
use crate::sync::{EntityUid, Hlc, Operation};

use super::Store;
use super::oplog::{OpGroup, append_apply_commit};

/// One renumbering: `issue` (`TASK-12~xxxx` → `TASK-15`) or `sprint` (`12~xxxx` → `15`).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Rekeyed {
    pub kind: String,
    pub old: String,
    pub new: String,
}

impl Rekeyed {
    /// The line shown on standard error: `TASK-12~xxxx → TASK-15`, `sprint 12~xxxx → 15`.
    pub fn line(&self) -> String {
        if self.kind == "sprint" {
            format!("sprint {} → {}", self.old, self.new)
        } else {
            format!("{} → {}", self.old, self.new)
        }
    }
}

/// A loser to renumber: its uid, its current display, and the scope it is numbered in.
struct Loser {
    uid: EntityUid,
    old: String,
    scope: String,
}

impl Store {
    /// Renumbers the issues and sprints this replica created that lost their number (05 §6.2,
    /// step 2), as one command group (`rekey`, not undoable) written to the ledger's log. Returns
    /// what was renumbered; nothing outside a ledger, or when this replica has not written yet.
    pub fn rekey_losers(&mut self, actor: &str) -> AppResult<Vec<Rekeyed>> {
        if self.ledger.is_none() {
            return Ok(Vec::new());
        }
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(replica) = transaction
            .query_row("SELECT replica_id FROM local_replica WHERE id=1", [], |row| row.get::<_, String>(0))
            .optional()?
        else {
            return Ok(Vec::new());
        };
        let issues = issue_losers(&transaction, &replica)?;
        let sprints = sprint_losers(&transaction, &replica)?;
        if issues.is_empty() && sprints.is_empty() {
            return Ok(Vec::new());
        }
        let mut group = OpGroup::new(&transaction, actor, clock::now()?)?;
        let mut rekeyed = Vec::new();
        let mut next_by_project = BTreeMap::new();
        for loser in issues {
            let next = match next_by_project.get(&loser.scope) {
                Some(next) => *next,
                None => next_issue_seq(&transaction, &loser.scope)?,
            };
            next_by_project.insert(loser.scope.clone(), next + 1);
            group.push(loser.uid, Operation::IssueRekey { seq: to_u64(next)? });
            rekeyed.push(Rekeyed {
                kind: "issue".to_owned(),
                old: loser.old,
                new: format!("{}-{next}", loser.scope),
            });
        }
        let mut next_sprint = None;
        for loser in sprints {
            let next = match next_sprint {
                Some(next) => next,
                None => super::sprints::next_sprint_seq(&transaction)?,
            };
            next_sprint = Some(next + 1);
            group.push(loser.uid, Operation::SprintRekey { seq: to_u64(next)? });
            rekeyed.push(Rekeyed {
                kind: "sprint".to_owned(),
                old: loser.old,
                new: next.to_string(),
            });
        }
        let summary = match rekeyed.as_slice() {
            [one] => format!("rekey {} → {}", one.old, one.new),
            [first, rest @ ..] => format!("rekey {} → {} (+{} more)", first.old, first.new, rest.len()),
            [] => unreachable!("a renumbering has at least one loser"),
        };
        let operations = group.finish("rekey", summary);
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        Ok(rekeyed)
    }
}

fn to_u64(value: i64) -> AppResult<u64> {
    u64::try_from(value).map_err(|_| AppError::Internal(format!("negative sequence number {value}")))
}

/// The replica that created an entity: the writer of its earliest create (`$create` clock).
fn created_by(clock: Option<&str>) -> Option<String> {
    clock?.parse::<Hlc>().ok().map(|clock| clock.replica.to_string())
}

/// Issues of `replica` that lost their number: stored as `<project>-<seq>~xxxx` (an issue that
/// keeps its number is stored as `<project>-<seq>`; the project key itself may carry `~`).
fn issue_losers(transaction: &Transaction<'_>, replica: &str) -> AppResult<Vec<Loser>> {
    let rows = transaction
        .prepare(
            "SELECT i.uid,i.key,i.project_key,c.hlc FROM issues i
             LEFT JOIN field_clock c ON c.entity_uid=i.uid AND c.field='$create'
             WHERE i.uid IS NOT NULL AND i.key<>i.project_key||'-'||i.seq
             ORDER BY i.project_key,i.seq,i.uid",
        )?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut losers = Vec::new();
    for (uid, key, project, clock) in rows {
        if created_by(clock.as_deref()).as_deref() != Some(replica) {
            continue;
        }
        losers.push(Loser {
            uid: parse_uid(&uid)?,
            old: key,
            scope: project,
        });
    }
    Ok(losers)
}

/// The next issue number of a project: above every number its issues hold or claimed (the
/// project's `next_seq` keeps the claims, including the old numbers of renumbered issues).
fn next_issue_seq(transaction: &Transaction<'_>, project: &str) -> AppResult<i64> {
    Ok(transaction.query_row(
        "SELECT MAX((SELECT next_seq FROM projects WHERE key=?1),COALESCE((SELECT MAX(seq) FROM issues WHERE project_key=?1),0)+1)",
        [project],
        |row| row.get(0),
    )?)
}

/// Sprints of `replica` that lost their number. Sprint numbers are one sequence for the whole
/// ledger; the sprint whose number was claimed earliest (its latest `sprint.rekey`, else its
/// earliest `sprint.create`) keeps it, as in the reference model's `sprint_seq_conflicts`.
fn sprint_losers(transaction: &Transaction<'_>, replica: &str) -> AppResult<Vec<Loser>> {
    let rows = transaction
        .prepare(
            "SELECT s.uid,s.seq,COALESCE(r.hlc,c.hlc,''),c.hlc FROM sprints s
             LEFT JOIN field_clock c ON c.entity_uid=s.uid AND c.field='$create'
             LEFT JOIN field_clock r ON r.entity_uid=s.uid AND r.field='$rekey'
             WHERE s.uid IS NOT NULL AND s.seq IN (SELECT seq FROM sprints GROUP BY seq HAVING COUNT(*)>1)
             ORDER BY s.seq,COALESCE(r.hlc,c.hlc,''),s.uid",
        )?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut losers = Vec::new();
    let mut previous = None;
    for (uid, seq, _, created) in rows {
        let first = previous != Some(seq);
        previous = Some(seq);
        if first || created_by(created.as_deref()).as_deref() != Some(replica) {
            continue;
        }
        let uid = parse_uid(&uid)?;
        losers.push(Loser {
            uid,
            old: format!("{seq}~{}", uid.suffix4()),
            scope: String::new(),
        });
    }
    Ok(losers)
}

fn parse_uid(value: &str) -> AppResult<EntityUid> {
    value.parse().map_err(|error| AppError::Internal(format!("invalid uid {value}: {error}")))
}
