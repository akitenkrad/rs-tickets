//! Canonical projection of the SQLite materialization for convergence tests.

use std::collections::{BTreeMap, BTreeSet};

use chrono::DateTime;
use rusqlite::{Connection, OptionalExtension as _};
use serde::Serialize;
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::sync::EntityUid;

#[derive(Clone, Debug, Default, Serialize)]
struct CanonicalIssue {
    exists: bool,
    project: Option<String>,
    seq: Option<u64>,
    fields: BTreeMap<String, Value>,
    updated_at: Option<u64>,
}

#[derive(Clone, Debug, Default, Serialize)]
struct CanonicalComment {
    exists: bool,
    issue: Option<EntityUid>,
    body: Option<String>,
    deleted: bool,
}

#[derive(Clone, Debug, Default, Serialize)]
struct CanonicalSprint {
    exists: bool,
    project: Option<String>,
    seq: Option<u64>,
    fields: BTreeMap<String, Value>,
    deleted: bool,
}

#[derive(Clone, Debug, Serialize)]
struct CanonicalDuplicate {
    rule: EntityUid,
    date: String,
    winner: EntityUid,
    duplicate: EntityUid,
}

#[derive(Serialize)]
struct CanonicalState {
    issues: BTreeMap<EntityUid, CanonicalIssue>,
    labels: BTreeMap<EntityUid, BTreeSet<String>>,
    comments: BTreeMap<EntityUid, CanonicalComment>,
    links: BTreeMap<EntityUid, BTreeSet<(String, EntityUid)>>,
    sprints: BTreeMap<EntityUid, CanonicalSprint>,
    sprint_members: BTreeMap<EntityUid, BTreeSet<EntityUid>>,
    views: BTreeMap<EntityUid, Value>,
    recurrences: BTreeMap<EntityUid, Value>,
    occurrences: BTreeMap<String, EntityUid>,
    duplicate_occurrences: Vec<CanonicalDuplicate>,
    projects: BTreeMap<EntityUid, BTreeMap<String, Value>>,
}

pub fn sqlite_canonical_json(connection: &Connection) -> AppResult<String> {
    let canonical = CanonicalState {
        issues: issues(connection)?,
        labels: labels(connection)?,
        comments: comments(connection)?,
        links: links(connection)?,
        sprints: sprints(connection)?,
        sprint_members: sprint_members(connection)?,
        views: definitions(connection, "views", "definition")?,
        recurrences: definitions(connection, "recur_rules", "sync_definition")?,
        occurrences: occurrences(connection)?.0,
        duplicate_occurrences: occurrences(connection)?.1,
        projects: projects(connection)?,
    };
    let mut value = serde_json::to_value(canonical)?;
    remove_nulls(&mut value);
    Ok(serde_json::to_string(&value)?)
}

fn issues(connection: &Connection) -> AppResult<BTreeMap<EntityUid, CanonicalIssue>> {
    let rows = {
        let mut statement = connection.prepare(
            "SELECT i.uid,p.uid,i.seq,i.updated_at FROM issues i JOIN projects p ON p.key=i.project_key
             WHERE i.uid IS NOT NULL ORDER BY i.uid",
        )?;
        statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?
    };
    let mut result = BTreeMap::new();
    for (uid, project, seq, updated) in rows {
        let uid = parse_uid(&uid)?;
        let mut fields = BTreeMap::new();
        let field_names = {
            let mut statement = connection.prepare("SELECT field FROM field_clock WHERE entity_uid=?1 AND field NOT LIKE '$%' ORDER BY field")?;
            statement
                .query_map([uid.to_string()], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        for field in field_names {
            if let Some(value) = issue_field(connection, uid, &field)? {
                fields.insert(field, value);
            }
        }
        result.insert(
            uid,
            CanonicalIssue {
                exists: true,
                project: Some(project),
                seq: Some(u64::try_from(seq).map_err(|_| AppError::Internal("negative issue sequence".to_owned()))?),
                fields,
                updated_at: Some(timestamp_ms(&updated)?),
            },
        );
    }
    Ok(result)
}

fn issue_field(connection: &Connection, uid: EntityUid, field: &str) -> AppResult<Option<Value>> {
    let column = match field {
        "summary" => "summary",
        "description" => "description_md",
        "status" => "status",
        "priority" => "priority",
        "start_date" => "start_date",
        "due_date" => "due_date",
        "story_points" => "story_points",
        "issue_type" => "issue_type",
        "archived_at" => "archived_at",
        "resolved_at" => "resolved_at",
        "parent" => {
            let value: Option<String> = connection.query_row(
                "SELECT p.uid FROM issues i LEFT JOIN issues p ON p.key=i.parent_key WHERE i.uid=?1",
                [uid.to_string()],
                |row| row.get(0),
            )?;
            return Ok(value.map(Value::String));
        }
        _ => return Ok(None),
    };
    let value = connection.query_row(&format!("SELECT {column} FROM issues WHERE uid=?1"), [uid.to_string()], |row| {
        row.get_ref(0).map(sql_ref_to_json)
    })?;
    Ok(Some(value))
}

fn labels(connection: &Connection) -> AppResult<BTreeMap<EntityUid, BTreeSet<String>>> {
    let mut result = BTreeMap::new();
    let mut statement = connection.prepare("SELECT DISTINCT issue_uid FROM label_tags ORDER BY issue_uid")?;
    let uids = statement.query_map([], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    for uid in uids {
        let parsed = parse_uid(&uid)?;
        let mut labels = connection.prepare("SELECT DISTINCT label FROM label_tags WHERE issue_uid=?1 AND removed IS NULL ORDER BY label")?;
        let values = labels
            .query_map([uid], |row| row.get::<_, String>(0))?
            .collect::<Result<BTreeSet<_>, _>>()?;
        result.insert(parsed, values);
    }
    Ok(result)
}

fn comments(connection: &Connection) -> AppResult<BTreeMap<EntityUid, CanonicalComment>> {
    let mut result = BTreeMap::new();
    let mut statement = connection.prepare(
        "SELECT c.uid,i.uid,c.body_md FROM comments c JOIN issues i ON i.key=c.issue_key
         WHERE c.uid IS NOT NULL ORDER BY c.uid",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (uid, issue, body) in rows {
        result.insert(
            parse_uid(&uid)?,
            CanonicalComment {
                exists: true,
                issue: Some(parse_uid(&issue)?),
                body: Some(body),
                deleted: false,
            },
        );
    }
    let mut tombstones = connection.prepare("SELECT entity_uid FROM tombstones WHERE kind='comment' ORDER BY entity_uid")?;
    for uid in tombstones.query_map([], |row| row.get::<_, String>(0))? {
        result.insert(
            parse_uid(&uid?)?,
            CanonicalComment {
                deleted: true,
                ..CanonicalComment::default()
            },
        );
    }
    Ok(result)
}

fn links(connection: &Connection) -> AppResult<BTreeMap<EntityUid, BTreeSet<(String, EntityUid)>>> {
    let mut result = BTreeMap::new();
    let mut statement = connection.prepare("SELECT DISTINCT source_uid FROM link_tags ORDER BY source_uid")?;
    let sources = statement.query_map([], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    for source in sources {
        let mut values = connection.prepare(
            "SELECT DISTINCT link_type,target_uid FROM link_tags
             WHERE source_uid=?1 AND removed IS NULL ORDER BY link_type,target_uid",
        )?;
        let links = values
            .query_map([&source], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
            .map(|row| {
                let (kind, target) = row?;
                Ok((kind, parse_uid(&target)?))
            })
            .collect::<AppResult<BTreeSet<_>>>()?;
        result.insert(parse_uid(&source)?, links);
    }
    Ok(result)
}

fn sprints(connection: &Connection) -> AppResult<BTreeMap<EntityUid, CanonicalSprint>> {
    let mut result = BTreeMap::new();
    let mut statement = connection.prepare(
        "SELECT s.uid,p.uid,s.seq FROM sprints s JOIN projects p ON p.key=s.project_key
         WHERE s.uid IS NOT NULL ORDER BY s.uid",
    )?;
    let rows = statement
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    for (uid, project, seq) in rows {
        let parsed = parse_uid(&uid)?;
        let deleted = connection
            .query_row("SELECT 1 FROM tombstones WHERE entity_uid=?1", [&uid], |_| Ok(()))
            .optional()?
            .is_some();
        if deleted {
            result.insert(
                parsed,
                CanonicalSprint {
                    deleted: true,
                    ..CanonicalSprint::default()
                },
            );
            continue;
        }
        let mut fields = BTreeMap::new();
        for (field, column) in [
            ("name", "name"),
            ("state", "state"),
            ("start_date", "start_date"),
            ("end_date", "end_date"),
            ("goal", "goal"),
            ("completed_at", "completed_at"),
        ] {
            let clocked = connection
                .query_row(
                    "SELECT 1 FROM field_clock WHERE entity_uid=?1 AND field=?2",
                    rusqlite::params![uid, field],
                    |_| Ok(()),
                )
                .optional()?
                .is_some();
            if clocked {
                let value = connection.query_row(&format!("SELECT {column} FROM sprints WHERE uid=?1"), [&uid], |row| {
                    row.get_ref(0).map(sql_ref_to_json)
                })?;
                fields.insert(field.to_owned(), value);
            }
        }
        result.insert(
            parsed,
            CanonicalSprint {
                exists: true,
                project: Some(project),
                seq: Some(u64::try_from(seq).map_err(|_| AppError::Internal("negative sprint sequence".to_owned()))?),
                fields,
                deleted: false,
            },
        );
    }
    let mut tombstones = connection.prepare("SELECT entity_uid FROM tombstones WHERE kind='sprint' ORDER BY entity_uid")?;
    for uid in tombstones.query_map([], |row| row.get::<_, String>(0))? {
        let uid = parse_uid(&uid?)?;
        result.entry(uid).or_insert_with(|| CanonicalSprint {
            deleted: true,
            ..CanonicalSprint::default()
        });
    }
    Ok(result)
}

fn sprint_members(connection: &Connection) -> AppResult<BTreeMap<EntityUid, BTreeSet<EntityUid>>> {
    let mut result = BTreeMap::new();
    let mut statement = connection.prepare("SELECT DISTINCT sprint_uid FROM sprint_member_tags ORDER BY sprint_uid")?;
    let sprints = statement.query_map([], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    for sprint in sprints {
        let mut members = connection.prepare(
            "SELECT DISTINCT issue_uid FROM sprint_member_tags
             WHERE sprint_uid=?1 AND removed IS NULL ORDER BY issue_uid",
        )?;
        let values = members
            .query_map([&sprint], |row| row.get::<_, String>(0))?
            .map(|value| parse_uid(&value?))
            .collect::<AppResult<BTreeSet<_>>>()?;
        result.insert(parse_uid(&sprint)?, values);
    }
    Ok(result)
}

fn definitions(connection: &Connection, table: &str, column: &str) -> AppResult<BTreeMap<EntityUid, Value>> {
    let mut result = BTreeMap::new();
    let mut statement = connection.prepare(&format!(
        "SELECT uid,{column} FROM {table} WHERE uid IS NOT NULL AND {column} IS NOT NULL ORDER BY uid"
    ))?;
    let rows = statement
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    for (uid, definition) in rows {
        result.insert(parse_uid(&uid)?, serde_json::from_str(&definition)?);
    }
    Ok(result)
}

fn occurrences(connection: &Connection) -> AppResult<(BTreeMap<String, EntityUid>, Vec<CanonicalDuplicate>)> {
    let mut candidates = BTreeMap::<(EntityUid, String), Vec<(EntityUid, String)>>::new();
    let mut statement = connection.prepare("SELECT rule_uid,date,issue_uid,hlc FROM occurrence_claims ORDER BY rule_uid,date,hlc,issue_uid")?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (rule, date, issue, hlc) in rows {
        candidates.entry((parse_uid(&rule)?, date)).or_default().push((parse_uid(&issue)?, hlc));
    }
    let mut winners = BTreeMap::new();
    let mut duplicates = Vec::new();
    for ((rule, date), mut values) in candidates {
        values.sort_by_key(|(issue, hlc)| (hlc.clone(), *issue));
        let Some((winner, _)) = values.first().cloned() else { continue };
        winners.insert(format!("{rule}/{date}"), winner);
        for (duplicate, _) in values.into_iter().skip(1) {
            duplicates.push(CanonicalDuplicate {
                rule,
                date: date.clone(),
                winner,
                duplicate,
            });
        }
    }
    Ok((winners, duplicates))
}

fn projects(connection: &Connection) -> AppResult<BTreeMap<EntityUid, BTreeMap<String, Value>>> {
    let mut result: BTreeMap<EntityUid, BTreeMap<String, Value>> = BTreeMap::new();
    let mut statement = connection.prepare("SELECT entity_uid,field,value FROM project_values ORDER BY entity_uid,field")?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (uid, field, value) in rows {
        result.entry(parse_uid(&uid)?).or_default().insert(field, serde_json::from_str(&value)?);
    }
    Ok(result)
}

fn timestamp_ms(value: &str) -> AppResult<u64> {
    let millis = DateTime::parse_from_rfc3339(value)
        .map_err(|error| AppError::Internal(format!("invalid stored timestamp {value}: {error}")))?
        .timestamp_millis();
    u64::try_from(millis).map_err(|_| AppError::Internal("negative stored timestamp".to_owned()))
}

fn parse_uid(value: &str) -> AppResult<EntityUid> {
    value
        .parse()
        .map_err(|error| AppError::Internal(format!("invalid stored uid {value}: {error}")))
}

fn sql_ref_to_json(value: rusqlite::types::ValueRef<'_>) -> Value {
    match value {
        rusqlite::types::ValueRef::Null => Value::Null,
        rusqlite::types::ValueRef::Integer(value) => Value::from(value),
        rusqlite::types::ValueRef::Real(value) => Value::from(value),
        rusqlite::types::ValueRef::Text(value) => Value::String(String::from_utf8_lossy(value).into_owned()),
        rusqlite::types::ValueRef::Blob(_) => Value::Null,
    }
}

fn remove_nulls(value: &mut Value) {
    match value {
        Value::Object(object) => {
            object.retain(|_, value| !value.is_null());
            for value in object.values_mut() {
                remove_nulls(value);
            }
        }
        Value::Array(values) => {
            for value in values {
                remove_nulls(value);
            }
        }
        _ => {}
    }
}
