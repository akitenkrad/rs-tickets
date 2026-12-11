//! The genesis of a ledger (05 §8): the whole state of a database as `*.create` / `*.set`
//! operations, written once to `ops/<replica>/0000-genesis.jsonl` by `store init`.
//!
//! - Every group is "one entity and what belongs to it": a project, an issue with its labels, a
//!   comment, a link, a sprint, the sprint memberships that started (or ended) at one time, a view,
//!   a recurrence rule, an occurrence. Each group starts with a `cmd` of kind `genesis`, which
//!   the read-only operation log does not expose as writable commands.
//! - Timestamps that the applier takes from the HLC wall time (comments, links, project and alias
//!   creation, view and rule times, membership and occurrence times) are reproduced by giving the
//!   operation the HLC of the original time. Each operation gets its own counter, so the HLCs of
//!   the genesis are all distinct.
//! - Issue and sprint `created_at` / `updated_at` come from `$at`.
//! - Tags of the OR-Sets (labels, links, sprint memberships) keep their ids: the `*.add` that
//!   creates a tag is the operation with the tag's id.
//! - Left out: `import_raw`, `events`, and the command history (Q1).

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension as _};
use serde_json::{Value, json};

use crate::error::{AppError, AppResult};
use crate::sync::{CommandHeader, EntityUid, Hlc, MonotonicUlidGenerator, Op, OpId, Operation, ReplicaId};

pub const GENESIS_FILE: &str = "0000-genesis.jsonl";
pub const GENESIS_KIND: &str = "genesis";

/// Builds the genesis groups of the state in `connection`.
pub(crate) fn generate(connection: &Connection, replica: ReplicaId, actor: &str, now_ms: u64) -> AppResult<Vec<Vec<Op>>> {
    let mut writer = Writer {
        replica,
        actor: actor.to_owned(),
        generator: MonotonicUlidGenerator::new(),
        counter: 0,
        now_ms,
        groups: Vec::new(),
    };
    projects(connection, &mut writer)?;
    issues(connection, &mut writer)?;
    comments(connection, &mut writer)?;
    links(connection, &mut writer)?;
    sprints(connection, &mut writer)?;
    memberships(connection, &mut writer)?;
    views(connection, &mut writer)?;
    rules(connection, &mut writer)?;
    occurrences(connection, &mut writer)?;
    tombstones(connection, &mut writer)?;
    Ok(writer.groups)
}

struct Writer {
    replica: ReplicaId,
    actor: String,
    generator: MonotonicUlidGenerator,
    counter: u32,
    now_ms: u64,
    groups: Vec<Vec<Op>>,
}

/// The clock of one operation: an original timestamp, an HLC stored in the database, or (when
/// neither is readable) the time of `store init`.
enum At<'a> {
    Time(Option<&'a str>),
    Stored(Option<&'a str>, Option<&'a str>),
}

impl Writer {
    fn hlc(&mut self, at: &At<'_>) -> AppResult<Hlc> {
        if let At::Stored(Some(stored), _) = at
            && let Ok(hlc) = stored.parse::<Hlc>()
        {
            return Ok(hlc);
        }
        let time = match at {
            At::Time(time) | At::Stored(_, time) => *time,
        };
        let wall_ms = time.and_then(crate::sync::timestamp_millis).unwrap_or(self.now_ms);
        self.counter = self
            .counter
            .checked_add(1)
            .ok_or_else(|| AppError::Internal("the genesis has more operations than its HLC counter can number".to_owned()))?;
        Ok(Hlc {
            wall_ms,
            counter: self.counter,
            replica: self.replica,
        })
    }

    fn op(&mut self, id: Option<OpId>, at: &At<'_>, target: EntityUid, action: Operation) -> AppResult<Op> {
        let id = match id {
            Some(id) => id,
            None => OpId::generate(&mut self.generator),
        };
        Ok(Op {
            id,
            hlc: self.hlc(at)?,
            action,
            target,
            group: OpId::from_u128(0),
            actor: self.actor.clone(),
            replica: self.replica,
            cmd: None,
        })
    }

    fn group(&mut self, summary: String, mut operations: Vec<Op>) {
        if operations.is_empty() {
            return;
        }
        let group = OpId::generate(&mut self.generator);
        let n = operations.len();
        for operation in &mut operations {
            operation.group = group;
        }
        operations[0].cmd = Some(CommandHeader {
            kind: GENESIS_KIND.to_owned(),
            summary,
            n,
            undoes: None,
        });
        self.groups.push(operations);
    }
}

fn parse<T: std::str::FromStr>(value: &str, what: &str) -> AppResult<T>
where
    T::Err: std::fmt::Display,
{
    value
        .parse()
        .map_err(|error| AppError::Internal(format!("invalid {what} {value}: {error}")))
}

fn projects(connection: &Connection, writer: &mut Writer) -> AppResult<()> {
    let rows = connection
        .prepare("SELECT uid,key,name,created_at FROM projects ORDER BY created_at,key")?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (uid, key, name, created_at) in rows {
        let target: EntityUid = parse(&uid, "project uid")?;
        // A key stored with a `~XXXX` suffix lost a collision; the logical key is the claim.
        let logical = connection
            .query_row("SELECT value FROM project_values WHERE entity_uid=?1 AND field='key'", [&uid], |row| {
                row.get::<_, String>(0)
            })
            .optional()?
            .and_then(|value| serde_json::from_str::<Value>(&value).ok())
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_else(|| key.clone());
        let aliases = connection
            .prepare("SELECT alias,created_at FROM project_aliases WHERE project_key=?1 ORDER BY created_at,alias")?
            .query_map([&key], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut fields = BTreeMap::new();
        fields.insert("key".to_owned(), Value::String(logical.clone()));
        fields.insert("name".to_owned(), Value::String(name));
        fields.insert("statuses".to_owned(), Value::Array(super::projects::statuses_value(connection, &key)?));
        fields.insert(
            "priorities".to_owned(),
            Value::Array(super::projects::priorities_value(connection, &key)?),
        );
        fields.insert(
            "issue_types".to_owned(),
            Value::Array(super::projects::issue_types_value(connection, &key)?),
        );
        fields.insert(
            "transitions".to_owned(),
            Value::Array(super::projects::transitions_value(connection, &key)?),
        );
        fields.insert(
            "required_fields".to_owned(),
            Value::Array(super::projects::required_fields_value(connection, &key)?),
        );
        fields.insert(
            "issue_type_aliases".to_owned(),
            super::projects::issue_type_aliases_value(connection, &key)?,
        );
        if aliases.is_empty() {
            fields.insert("aliases".to_owned(), json!([]));
        }
        let mut operations = vec![writer.op(None, &At::Time(Some(&created_at)), target, Operation::ProjectSet { fields })?];
        // Each alias is claimed at its own creation time (the claim's HLC is the alias's
        // `created_at`); the list grows in time order, so the last one holds them all.
        let mut claimed = BTreeSet::new();
        let mut index = 0;
        while index < aliases.len() {
            let time = aliases[index].1.clone();
            while index < aliases.len() && aliases[index].1 == time {
                claimed.insert(aliases[index].0.clone());
                index += 1;
            }
            let fields = BTreeMap::from([("aliases".to_owned(), json!(claimed.iter().collect::<Vec<_>>()))]);
            operations.push(writer.op(None, &At::Time(Some(&time)), target, Operation::ProjectSet { fields })?);
        }
        writer.group(format!("genesis project {logical}"), operations);
    }
    Ok(())
}

struct IssueRow {
    uid: String,
    project: String,
    seq: i64,
    key: String,
    parent: Option<String>,
    created_at: String,
    updated_at: String,
    fields: BTreeMap<String, Value>,
}

fn issues(connection: &Connection, writer: &mut Writer) -> AppResult<()> {
    let rows = connection
        .prepare(
            "SELECT i.uid,p.uid,i.seq,i.key,parent.uid,i.created_at,i.updated_at,
                    i.issue_type,i.summary,i.description_md,i.status,i.priority,i.start_date,i.due_date,
                    i.story_points,i.resolved_at,i.archived_at
             FROM issues i JOIN projects p ON p.key=i.project_key LEFT JOIN issues parent ON parent.key=i.parent_key
             ORDER BY i.created_at,i.project_key,i.seq,i.uid",
        )?
        .query_map([], |row| {
            let text = |index: usize| -> rusqlite::Result<Value> { Ok(row.get::<_, Option<String>>(index)?.map_or(Value::Null, Value::String)) };
            let parent = row.get::<_, Option<String>>(4)?;
            let mut fields = BTreeMap::new();
            fields.insert("issue_type".to_owned(), text(7)?);
            fields.insert("parent".to_owned(), parent.clone().map_or(Value::Null, Value::String));
            fields.insert("summary".to_owned(), text(8)?);
            fields.insert("description".to_owned(), text(9)?);
            fields.insert("status".to_owned(), text(10)?);
            fields.insert("priority".to_owned(), text(11)?);
            fields.insert("start_date".to_owned(), text(12)?);
            fields.insert("due_date".to_owned(), text(13)?);
            fields.insert(
                "story_points".to_owned(),
                row.get::<_, Option<f64>>(14)?.map_or(Value::Null, |value| json!(value)),
            );
            fields.insert("resolved_at".to_owned(), text(15)?);
            fields.insert("archived_at".to_owned(), text(16)?);
            Ok(IssueRow {
                uid: row.get(0)?,
                project: row.get(1)?,
                seq: row.get(2)?,
                key: row.get(3)?,
                parent,
                created_at: row.get(5)?,
                updated_at: row.get(6)?,
                fields,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut labels: BTreeMap<String, Vec<(String, String, Option<String>)>> = BTreeMap::new();
    for row in connection
        .prepare("SELECT issue_uid,label,tag,removed FROM label_tags ORDER BY issue_uid,tag")?
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?, row.get(3)?))
        })?
    {
        let (issue, label, tag, removed) = row?;
        labels.entry(issue).or_default().push((label, tag, removed));
    }
    // Parents before their children.
    let by_uid = rows
        .iter()
        .enumerate()
        .map(|(index, row)| (row.uid.clone(), index))
        .collect::<BTreeMap<_, _>>();
    let mut emitted = vec![false; rows.len()];
    let mut order = Vec::with_capacity(rows.len());
    for start in 0..rows.len() {
        let mut chain = Vec::new();
        let mut current = Some(start);
        while let Some(index) = current {
            if emitted[index] || chain.contains(&index) {
                break;
            }
            chain.push(index);
            current = rows[index].parent.as_ref().and_then(|parent| by_uid.get(parent).copied());
        }
        for index in chain.into_iter().rev() {
            if !emitted[index] {
                emitted[index] = true;
                order.push(index);
            }
        }
    }
    for index in order {
        let row = &rows[index];
        let target: EntityUid = parse(&row.uid, "issue uid")?;
        let created = At::Time(Some(&row.created_at));
        let mut fields = row.fields.clone();
        fields.insert("$at".to_owned(), Value::String(row.created_at.clone()));
        let seq = u64::try_from(row.seq).map_err(|_| AppError::Internal(format!("negative sequence of {}", row.key)))?;
        let mut operations = vec![writer.op(
            None,
            &created,
            target,
            Operation::IssueCreate {
                project: row.project.clone(),
                seq,
                fields,
            },
        )?];
        for (label, tag, removed) in labels.get(&row.uid).into_iter().flatten() {
            let tag: OpId = parse(tag, "label tag")?;
            operations.push(writer.op(Some(tag), &created, target, Operation::LabelAdd { label: label.clone() })?);
            if let Some(removed) = removed {
                operations.push(writer.op(
                    None,
                    &At::Stored(Some(removed), Some(&row.updated_at)),
                    target,
                    Operation::LabelRemove {
                        label: label.clone(),
                        tags: BTreeSet::from([tag]),
                    },
                )?);
            }
        }
        if row.updated_at != row.created_at {
            operations.push(writer.op(
                None,
                &At::Time(Some(&row.updated_at)),
                target,
                Operation::IssueSet {
                    fields: BTreeMap::from([("$at".to_owned(), Value::String(row.updated_at.clone()))]),
                },
            )?);
        }
        writer.group(format!("genesis {}", row.key), operations);
    }
    Ok(())
}

fn comments(connection: &Connection, writer: &mut Writer) -> AppResult<()> {
    let rows = connection
        .prepare(
            "SELECT c.uid,i.uid,i.key,c.body_md,c.created_at,c.updated_at,c.source,c.external_id
             FROM comments c JOIN issues i ON i.key=c.issue_key
             ORDER BY c.created_at,c.id",
        )?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (uid, issue, key, body, created_at, updated_at, source, external_id) in rows {
        let target: EntityUid = parse(&uid, "comment uid")?;
        let mut operations = vec![writer.op(
            None,
            &At::Time(Some(&created_at)),
            target,
            Operation::CommentAdd {
                issue: parse(&issue, "issue uid")?,
                body: body.clone(),
                // `local` is the column's default and is not written.
                source: source.filter(|source| source != "local"),
                external_id,
            },
        )?];
        if updated_at != created_at {
            operations.push(writer.op(None, &At::Time(Some(&updated_at)), target, Operation::CommentEdit { body })?);
        }
        writer.group(format!("genesis comment {key}"), operations);
    }
    Ok(())
}

fn links(connection: &Connection, writer: &mut Writer) -> AppResult<()> {
    let rows = connection
        .prepare(
            "SELECT t.source_uid,t.link_type,t.target_uid,t.tag,t.removed,t.added,
                    (SELECT l.created_at FROM links l JOIN issues s ON s.key=l.source_key JOIN issues d ON d.key=l.target_key
                     WHERE s.uid=t.source_uid AND d.uid=t.target_uid AND l.link_type=t.link_type),
                    (SELECT key FROM issues WHERE uid=t.source_uid),
                    COALESCE(t.external_id,(SELECT l.external_id FROM links l WHERE l.uid=t.tag))
             FROM link_tags t ORDER BY t.source_uid,t.link_type,t.target_uid,t.tag",
        )?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, Option<String>>(8)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut grouped: BTreeMap<(String, String, String), Vec<_>> = BTreeMap::new();
    for (source, link_type, target, tag, removed, added, created_at, key, external_id) in rows {
        grouped
            .entry((source, link_type, target))
            .or_default()
            .push((tag, removed, added, created_at, key, external_id));
    }
    for ((source, link_type, target), tags) in grouped {
        let source_uid: EntityUid = parse(&source, "issue uid")?;
        let link: EntityUid = parse(&target, "issue uid")?;
        let mut operations = Vec::new();
        let mut key = String::new();
        for (tag, removed, added, created_at, source_key, external_id) in tags {
            key = source_key.unwrap_or_default();
            let tag: OpId = parse(&tag, "link tag")?;
            operations.push(writer.op(
                Some(tag),
                &At::Stored(added.as_deref(), created_at.as_deref()),
                source_uid,
                Operation::LinkAdd {
                    link_type: link_type.clone(),
                    link,
                    external_id,
                },
            )?);
            if let Some(removed) = removed {
                operations.push(writer.op(
                    None,
                    &At::Stored(Some(&removed), None),
                    source_uid,
                    Operation::LinkRemove {
                        link_type: link_type.clone(),
                        link,
                        tags: BTreeSet::from([tag]),
                    },
                )?);
            }
        }
        writer.group(format!("genesis link {key} {link_type}"), operations);
    }
    Ok(())
}

fn sprints(connection: &Connection, writer: &mut Writer) -> AppResult<()> {
    let rows = connection
        .prepare(
            "SELECT s.uid,p.uid,s.seq,s.name,s.state,s.start_date,s.end_date,s.goal,s.created_at,s.completed_at,s.external_id
             FROM sprints s JOIN projects p ON p.key=s.project_key ORDER BY s.seq,s.uid",
        )?
        .query_map([], |row| {
            let text = |index: usize| -> rusqlite::Result<Value> { Ok(row.get::<_, Option<String>>(index)?.map_or(Value::Null, Value::String)) };
            let mut fields = BTreeMap::new();
            fields.insert("name".to_owned(), text(3)?);
            fields.insert("state".to_owned(), text(4)?);
            fields.insert("start_date".to_owned(), text(5)?);
            fields.insert("end_date".to_owned(), text(6)?);
            fields.insert("goal".to_owned(), text(7)?);
            fields.insert("$at".to_owned(), text(8)?);
            fields.insert("completed_at".to_owned(), text(9)?);
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(8)?,
                fields,
                row.get::<_, Option<String>>(10)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (uid, project, seq, created_at, fields, external_id) in rows {
        let target: EntityUid = parse(&uid, "sprint uid")?;
        let seq = u64::try_from(seq).map_err(|_| AppError::Internal(format!("negative sprint number of {uid}")))?;
        let operation = writer.op(
            None,
            &At::Time(Some(&created_at)),
            target,
            Operation::SprintCreate {
                project,
                seq,
                fields,
                external_id,
            },
        )?;
        writer.group(format!("genesis sprint {seq}"), vec![operation]);
    }
    Ok(())
}

/// A membership's removal: issue, tag, the tag's stored removal clock, and whether it was a
/// retraction.
type Removal = (String, String, String, bool);

/// Sprint memberships. A membership's `added_at` / `removed_at` is the time of the command that
/// added or removed it, so the memberships of a sprint that changed at one time form one group
/// whose clock is that time.
fn memberships(connection: &Connection, writer: &mut Writer) -> AppResult<()> {
    let rows = connection
        .prepare(
            "SELECT t.sprint_uid,t.issue_uid,t.tag,t.removed,si.added_at,si.removed_at,s.seq,s.created_at,
                    EXISTS(SELECT 1 FROM field_clock c WHERE c.entity_uid=t.tag AND c.field='$sprint_member_retract')
             FROM sprint_member_tags t LEFT JOIN sprint_issues si ON si.tag=t.tag LEFT JOIN sprints s ON s.uid=t.sprint_uid
             ORDER BY t.sprint_uid,t.tag",
        )?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<i64>>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, bool>(8)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    // (sprint, time) -> memberships added at that time; (sprint, time) -> removals.
    let mut added: BTreeMap<(String, String), Vec<(String, String)>> = BTreeMap::new();
    let mut removed: BTreeMap<(String, String), Vec<Removal>> = BTreeMap::new();
    let mut numbers = BTreeMap::new();
    for (sprint, issue, tag, tag_removed, added_at, removed_at, seq, created_at, retracted) in rows {
        numbers.insert(sprint.clone(), seq);
        let added_time = added_at.or(created_at).unwrap_or_default();
        added.entry((sprint.clone(), added_time)).or_default().push((issue.clone(), tag.clone()));
        if let Some(tag_removed) = tag_removed {
            // The removal's time: the stored row's `removed_at`, else the tag's removal clock.
            let time = removed_at.unwrap_or_else(|| {
                tag_removed
                    .parse::<Hlc>()
                    .ok()
                    .and_then(|hlc| i64::try_from(hlc.wall_ms).ok())
                    .and_then(chrono::DateTime::<chrono::Utc>::from_timestamp_millis)
                    .map(crate::clock::format_timestamp)
                    .unwrap_or_else(|| tag_removed.clone())
            });
            removed.entry((sprint, time)).or_default().push((issue, tag, tag_removed, retracted));
        }
    }
    let mut groups = Vec::new();
    for ((sprint, time), members) in added {
        groups.push((
            time,
            0,
            sprint,
            members.into_iter().map(|(issue, tag)| (issue, tag, None, false)).collect::<Vec<_>>(),
        ));
    }
    for ((sprint, time), members) in removed {
        groups.push((
            time,
            1,
            sprint,
            members
                .into_iter()
                .map(|(issue, tag, stored, retracted)| (issue, tag, Some(stored), retracted))
                .collect(),
        ));
    }
    groups.sort();
    for (time, kind, sprint, members) in groups {
        let target: EntityUid = parse(&sprint, "sprint uid")?;
        let mut operations = Vec::new();
        for (issue, tag, stored, retract) in members {
            let issue: EntityUid = parse(&issue, "issue uid")?;
            let tag: OpId = parse(&tag, "sprint membership tag")?;
            if kind == 0 {
                operations.push(writer.op(Some(tag), &At::Time(Some(&time)), target, Operation::SprintMemberAdd { issue })?);
            } else {
                // The tag keeps its stored removal clock; a removal from before the log is clocked
                // at the removal time, which is also the group's time.
                let at = At::Stored(stored.as_deref(), Some(&time));
                operations.push(writer.op(
                    None,
                    &at,
                    target,
                    Operation::SprintMemberRemove {
                        issue,
                        tags: BTreeSet::from([tag]),
                        retract,
                    },
                )?);
            }
        }
        let number = numbers
            .get(&sprint)
            .copied()
            .flatten()
            .map_or_else(|| sprint.clone(), |seq| seq.to_string());
        let verb = if kind == 0 { "add" } else { "remove" };
        writer.group(format!("genesis sprint {number} {verb}"), operations);
    }
    Ok(())
}

fn views(connection: &Connection, writer: &mut Writer) -> AppResult<()> {
    let rows = connection
        .prepare(
            "SELECT v.uid,p.uid,v.name,v.definition,v.created_at,v.updated_at FROM views v JOIN projects p ON p.key=v.project_key
             ORDER BY v.created_at,v.id",
        )?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (uid, project, name, stored, created_at, updated_at) in rows {
        let target: EntityUid = parse(&uid, "view uid")?;
        let parsed = serde_json::from_str::<Value>(&stored).unwrap_or(Value::String(stored.clone()));
        // A row written through the log already holds the definition in its sync form.
        let definition = if parsed.get("project").is_some() && parsed.get("definition").is_some() {
            parsed
        } else {
            json!({"project": project, "name": name, "definition": parsed})
        };
        let mut operations = vec![writer.op(
            None,
            &At::Time(Some(&created_at)),
            target,
            Operation::ViewPut {
                definition: definition.clone(),
            },
        )?];
        if updated_at != created_at {
            operations.push(writer.op(None, &At::Time(Some(&updated_at)), target, Operation::ViewPut { definition })?);
        }
        writer.group(format!("genesis view {name}"), operations);
    }
    Ok(())
}

fn rules(connection: &Connection, writer: &mut Writer) -> AppResult<()> {
    let rows = connection
        .prepare("SELECT id,uid,name,sync_definition,created_at,updated_at FROM recur_rules ORDER BY created_at,id")?
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (id, uid, name, stored, created_at, updated_at) in rows {
        let target: EntityUid = parse(&uid, "recurrence rule uid")?;
        let definition = match stored {
            Some(stored) => serde_json::from_str(&stored)?,
            None => super::recur::genesis_definition(connection, id)?,
        };
        let mut operations = vec![writer.op(
            None,
            &At::Time(Some(&created_at)),
            target,
            Operation::RecurPut {
                definition: definition.clone(),
            },
        )?];
        if updated_at != created_at {
            operations.push(writer.op(None, &At::Time(Some(&updated_at)), target, Operation::RecurPut { definition })?);
        }
        writer.group(format!("genesis recur {name}"), operations);
    }
    Ok(())
}

fn occurrences(connection: &Connection, writer: &mut Writer) -> AppResult<()> {
    // Claims written through the log are kept as they are (duplicates included); occurrences from
    // before the log become one claim each.
    let rows = connection
        .prepare(
            "SELECT c.rule_uid,c.date,c.issue_uid,c.hlc,c.seq,NULL FROM occurrence_claims c
             UNION ALL
             SELECT r.uid,o.occurrence_date,i.uid,NULL,o.seq,o.created_at FROM recur_occurrences o
               JOIN recur_rules r ON r.id=o.rule_id JOIN issues i ON i.key=o.issue_key
             WHERE NOT EXISTS(SELECT 1 FROM occurrence_claims c WHERE c.rule_uid=r.uid)
             ORDER BY 1,2,4,3",
        )?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<i64>>(4)?,
                row.get::<_, Option<String>>(5)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (rule, date, issue, hlc, seq, created_at) in rows {
        let target: EntityUid = parse(&rule, "recurrence rule uid")?;
        let seq = seq
            .map(u64::try_from)
            .transpose()
            .map_err(|_| AppError::Internal("negative occurrence seq".to_owned()))?;
        let operation = writer.op(
            None,
            &At::Stored(hlc.as_deref(), created_at.as_deref()),
            target,
            Operation::RecurOccur {
                date: date.clone(),
                issue: parse(&issue, "issue uid")?,
                seq,
            },
        )?;
        writer.group(format!("genesis occurrence {date}"), vec![operation]);
    }
    Ok(())
}

fn tombstones(connection: &Connection, writer: &mut Writer) -> AppResult<()> {
    let rows = connection
        .prepare("SELECT entity_uid,hlc,kind FROM tombstones WHERE kind IN ('comment','sprint') ORDER BY hlc,entity_uid")?
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (uid, hlc, kind) in rows {
        let target: EntityUid = parse(&uid, "deleted entity uid")?;
        let action = if kind == "comment" {
            Operation::CommentDelete
        } else {
            Operation::SprintDelete
        };
        let operation = writer.op(None, &At::Stored(Some(&hlc), None), target, action)?;
        writer.group(format!("genesis delete {kind}"), vec![operation]);
    }
    Ok(())
}

/// Clears the sync bookkeeping of a database before its own genesis is applied to it: the clocks,
/// tags, claims, and tombstones are then those the genesis gives, exactly as in a database
/// rebuilt from the genesis alone.
pub(crate) fn reset_sync_metadata(connection: &Connection) -> AppResult<()> {
    connection.execute_batch(
        "DELETE FROM field_clock;
         DELETE FROM project_values;
         DELETE FROM tombstones;
         DELETE FROM occurrence_claims;
         DELETE FROM label_tags;
         DELETE FROM link_tags;
         DELETE FROM sprint_member_tags;
         DELETE FROM applied_ops;
         DELETE FROM pending_ops;
         DELETE FROM quarantined_ops;
         DELETE FROM replica_state;
         DELETE FROM local_replica;",
    )?;
    Ok(())
}

/// Issue key aliases that the genesis cannot carry: an alias is derived from a project alias and
/// the issue's sequence number (07 §3.3 M8), so any other alias would be lost.
pub(crate) fn underivable_issue_aliases(connection: &Connection) -> AppResult<Vec<String>> {
    Ok(connection
        .prepare(
            "SELECT a.alias FROM issue_key_aliases a JOIN issues i ON i.key=a.issue_key
             WHERE NOT EXISTS(SELECT 1 FROM project_aliases p WHERE p.project_key=i.project_key AND a.alias=p.alias||'-'||i.seq)
             ORDER BY a.alias",
        )?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?)
}
