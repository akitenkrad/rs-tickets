//! Helpers for generating one command group and applying it through the sync materializer.

use rusqlite::{OptionalExtension as _, Transaction};

use crate::error::{AppError, AppResult};
use crate::sync::{EntityUid, HlcClock, Op, OpId, OpSink, Operation, ReplicaId, SystemUlidGenerator};

pub(crate) struct OpGroup {
    actor: String,
    clock: HlcClock,
    generator: SystemUlidGenerator,
    group: OpId,
    now: String,
    now_ms: u64,
    operations: Vec<Op>,
    replica: ReplicaId,
}

impl OpGroup {
    pub(crate) fn new(transaction: &Transaction<'_>, actor: &str, now: chrono::DateTime<chrono::Utc>) -> AppResult<Self> {
        let mut generator = SystemUlidGenerator;
        let stored_replica = transaction
            .query_row("SELECT replica_id FROM replica_state ORDER BY rowid LIMIT 1", [], |row| {
                row.get::<_, String>(0)
            })
            .optional()?;
        let last = transaction.query_row("SELECT MAX(last_hlc) FROM replica_state", [], |row| row.get::<_, Option<String>>(0))?;
        let (replica, last) = match stored_replica {
            Some(replica) => {
                let replica = replica
                    .parse()
                    .map_err(|error| AppError::Internal(format!("invalid stored replica id {replica}: {error}")))?;
                let last = last
                    .map(|last| {
                        last.parse()
                            .map_err(|error| AppError::Internal(format!("invalid stored HLC {last}: {error}")))
                    })
                    .transpose()?;
                (replica, last)
            }
            None => (ReplicaId::generate(&mut generator), None),
        };
        let mut clock = HlcClock::new(replica);
        if let Some(last) = last {
            clock.observe(last);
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
        });
        id
    }

    pub(crate) fn finish(self) -> Vec<Op> {
        self.operations
    }
}

pub(crate) fn append_apply_commit(transaction: Transaction<'_>, sink: &mut dyn OpSink, operations: &[Op]) -> AppResult<()> {
    if operations.is_empty() {
        transaction.commit()?;
        return Ok(());
    }
    sink.append_group(operations)?;
    super::sync_applier::apply_group(&transaction, operations)?;
    transaction.commit()?;
    Ok(())
}
