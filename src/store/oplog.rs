//! Helpers for generating one command group and applying it through the sync materializer.
//!
//! A local write runs inside one `BEGIN IMMEDIATE` transaction in this order:
//! validate and generate the operations, apply them (any `Pending` operation aborts the write
//! with nothing logged), append the whole group to the operation log with one write and fsync,
//! then commit. If the commit fails after the log write, the group is applied again the next time
//! the database is opened (roll-forward, see [`roll_forward`]).

use rusqlite::{Connection, OptionalExtension as _, Transaction, TransactionBehavior, params};

use crate::error::{AppError, AppResult};
use crate::sync::{CommandHeader, EntityUid, Hlc, HlcClock, MonotonicUlidGenerator, Op, OpId, OpSink, Operation, ReplicaId};

pub(crate) struct OpGroup {
    actor: String,
    clock: HlcClock,
    generator: MonotonicUlidGenerator,
    group: OpId,
    now: String,
    now_ms: u64,
    operations: Vec<Op>,
    replica: ReplicaId,
}

impl OpGroup {
    pub(crate) fn new(transaction: &Transaction<'_>, actor: &str, now: chrono::DateTime<chrono::Utc>) -> AppResult<Self> {
        let mut generator = MonotonicUlidGenerator::new();
        let local = transaction
            .query_row("SELECT replica_id,last_hlc FROM local_replica WHERE id=1", [], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
            })
            .optional()?;
        let (replica, own_last) = match local {
            Some((replica, last)) => {
                let replica = replica
                    .parse()
                    .map_err(|error| AppError::Internal(format!("invalid stored replica id {replica}: {error}")))?;
                (replica, last)
            }
            None => {
                // First write of this database (new, restored, or rebuilt): it gets an identity of its
                // own. The row is part of the write transaction, so a failed write leaves no identity.
                let replica = ReplicaId::generate(&mut generator);
                transaction.execute(
                    "INSERT INTO local_replica(id,replica_id,last_hlc) VALUES (1,?1,NULL)",
                    [replica.to_string()],
                )?;
                let applied = transaction.query_row("SELECT MAX(hlc) FROM applied_ops", [], |row| row.get::<_, Option<String>>(0))?;
                (replica, applied)
            }
        };
        let received = transaction.query_row("SELECT MAX(last_hlc) FROM replica_state", [], |row| row.get::<_, Option<String>>(0))?;
        let mut clock = HlcClock::new(replica);
        for last in [own_last, received].into_iter().flatten() {
            clock.observe(parse_hlc(&last)?);
        }
        let now_ms = u64::try_from(now.timestamp_millis()).map_err(|_| AppError::Internal("operation time precedes the Unix epoch".to_owned()))?;
        Ok(Self {
            actor: actor.to_owned(),
            clock,
            group: OpId::generate(&mut generator),
            generator,
            now: crate::clock::format_timestamp(now),
            now_ms,
            operations: Vec::new(),
            replica,
        })
    }

    pub(crate) fn new_entity(&mut self) -> EntityUid {
        EntityUid::generate(&mut self.generator)
    }

    pub(crate) fn push(&mut self, target: EntityUid, mut action: Operation) -> OpId {
        match &mut action {
            Operation::IssueCreate { fields, .. }
            | Operation::IssueSet { fields }
            | Operation::SprintCreate { fields, .. }
            | Operation::SprintSet { fields } => {
                fields.insert("$at".to_owned(), serde_json::Value::String(self.now.clone()));
            }
            _ => {}
        }
        let id = OpId::generate(&mut self.generator);
        self.operations.push(Op {
            id,
            hlc: self.clock.tick(self.now_ms),
            action,
            target,
            group: self.group,
            actor: self.actor.clone(),
            replica: self.replica,
            cmd: None,
        });
        id
    }

    /// Finishes the group, putting the command header on its first operation.
    pub(crate) fn finish(self, kind: &str, summary: String) -> Vec<Op> {
        self.finish_with(kind, summary, None)
    }

    /// Finishes an undo group; `undoes` is the group id of the undone command, when it has one.
    pub(crate) fn finish_undo(self, summary: String, undoes: Option<OpId>) -> Vec<Op> {
        self.finish_with("undo", summary, undoes)
    }

    fn finish_with(mut self, kind: &str, summary: String, undoes: Option<OpId>) -> Vec<Op> {
        let n = self.operations.len();
        if let Some(first) = self.operations.first_mut() {
            first.cmd = Some(CommandHeader {
                kind: kind.to_owned(),
                summary,
                n,
                undoes,
            });
        }
        self.operations
    }
}

fn parse_hlc(value: &str) -> AppResult<Hlc> {
    value
        .parse()
        .map_err(|error| AppError::Internal(format!("invalid stored HLC {value}: {error}")))
}

/// Applies a locally generated group, appends it to the log, and commits.
pub(crate) fn append_apply_commit(transaction: Transaction<'_>, sink: &mut dyn OpSink, operations: &[Op]) -> AppResult<()> {
    if !operations.is_empty() {
        apply_and_log(&transaction, sink, operations)?;
    }
    transaction.commit()?;
    Ok(())
}

/// Applies a locally generated group and appends it to the log without committing. Any operation
/// that the current state cannot take (`Pending`) fails the write before the log is touched; the
/// caller's transaction then rolls back the identity, HLC, and sequence numbers it advanced.
pub(crate) fn apply_and_log(transaction: &Transaction<'_>, sink: &mut dyn OpSink, operations: &[Op]) -> AppResult<()> {
    super::sync_applier::apply_local_group(transaction, operations)?;
    sink.append_group(operations)?;
    Ok(())
}

/// Applies the last group of the operation log when the database does not have it yet. This
/// happens only when a process crashed between appending a group and committing it.
pub(crate) fn roll_forward(connection: &mut Connection, sink: &mut dyn OpSink) -> AppResult<()> {
    if is_applied_group(connection, &sink.last_group()?)? {
        return Ok(());
    }
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Read again under the write lock: another process may have committed the group meanwhile.
    let last = sink.last_group()?;
    if !is_applied_group(&transaction, &last)? {
        super::sync_applier::apply_group(&transaction, &last)?;
    }
    transaction.commit()?;
    Ok(())
}

pub(crate) fn is_applied_group(connection: &Connection, operations: &[Op]) -> AppResult<bool> {
    for operation in operations {
        let applied = connection
            .query_row(
                "SELECT 1 FROM applied_ops WHERE op_id=?1 UNION ALL SELECT 1 FROM pending_ops WHERE op_id=?1 LIMIT 1",
                params![operation.id.to_string()],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if !applied {
            return Ok(false);
        }
    }
    Ok(true)
}
