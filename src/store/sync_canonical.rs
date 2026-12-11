//! Canonical projection of the SQLite materialization for convergence tests.

use std::collections::{BTreeMap, BTreeSet};

use chrono::DateTime;
use rusqlite::Connection;
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::sync::EntityUid;

use crate::sync::canonical as c;
use crate::sync::{ISSUE_COLUMNS, NameKind, NameRow, SPRINT_COLUMNS, normalize_issue_value};

/// The SQLite materialization in the canonical form of the reference model
/// ([`crate::sync::canonical_json`]), so that the two can be compared byte for byte.
pub fn sqlite_canonical_json(connection: &Connection) -> AppResult<String> {
    let (occurrences, duplicate_occurrences) = occurrences(connection)?;
    let canonical = c::State {
        issues: issues(connection)?,
        labels: labels(connection)?,
        comments: comments(connection)?,
        links: links(connection)?,
        sprints: sprints(connection)?,
        sprint_members: sprint_members(connection)?,
        views: definitions(connection, "views", "definition")?,
        recurrences: definitions(connection, "recur_rules", "sync_definition")?,
        occurrences,
        duplicate_occurrences,
        projects: projects(connection)?,
        view_rows: dated(connection, "views")?,
        recur_rows: dated(connection, "recur_rules")?,
        project_rows: project_rows(connection)?,
        project_aliases: project_aliases(connection)?,
        issue_key_aliases: issue_key_aliases(connection)?,
        occurrence_rows: occurrence_rows(connection)?,
        label_rows: label_rows(connection)?,
        link_rows: link_rows(connection)?,
        link_external_ids: link_external_ids(connection)?,
        member_rows: member_rows(connection)?,
    };
    Ok(c::to_json(&canonical))
}

fn issue_column(field: &str) -> &'static str {
    match field {
        "summary" => "i.summary",
        "description" => "i.description_md",
        "status" => "i.status",
        "priority" => "i.priority",
        "start_date" => "i.start_date",
        "due_date" => "i.due_date",
        "story_points" => "i.story_points",
        "parent" => "parent.uid",
        "issue_type" => "i.issue_type",
        "archived_at" => "i.archived_at",
        "resolved_at" => "i.resolved_at",
        _ => "NULL",
    }
}

fn issues(connection: &Connection) -> AppResult<BTreeMap<EntityUid, c::Issue>> {
    let columns = ISSUE_COLUMNS.iter().map(|(field, _)| issue_column(field)).collect::<Vec<_>>().join(",");
    let mut statement = connection.prepare(&format!(
        "SELECT i.uid,p.uid,i.seq,i.key,i.created_at,i.updated_at,{columns}
         FROM issues i LEFT JOIN projects p ON p.key=i.project_key LEFT JOIN issues parent ON parent.key=i.parent_key
         WHERE i.uid IS NOT NULL ORDER BY i.uid"
    ))?;
    let rows = statement
        .query_map([], |row| {
            let mut fields = BTreeMap::new();
            for (index, (field, _)) in ISSUE_COLUMNS.iter().enumerate() {
                let value = row.get_ref(index + 6).map(sql_ref_to_json)?;
                if !value.is_null() {
                    fields.insert((*field).to_owned(), normalize_issue_value(field, value));
                }
            }
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                fields,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut result = BTreeMap::new();
    for (uid, project, seq, key, created, updated, fields) in rows {
        result.insert(
            parse_uid(&uid)?,
            c::Issue {
                exists: true,
                project,
                seq: Some(u64::try_from(seq).map_err(|_| AppError::Internal("negative issue sequence".to_owned()))?),
                key: Some(key),
                fields,
                created_at: Some(timestamp_ms(&created)?),
                updated_at: Some(timestamp_ms(&updated)?),
            },
        );
    }
    Ok(result)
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

fn comments(connection: &Connection) -> AppResult<BTreeMap<EntityUid, c::Comment>> {
    let mut result = BTreeMap::new();
    let mut statement = connection.prepare(
        "SELECT c.uid,i.uid,c.body_md,c.created_at,c.source,c.external_id FROM comments c LEFT JOIN issues i ON i.key=c.issue_key
         WHERE c.uid IS NOT NULL ORDER BY c.uid",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (uid, issue, body, created, source, external_id) in rows {
        result.insert(
            parse_uid(&uid)?,
            c::Comment {
                exists: true,
                issue: issue.as_deref().map(parse_uid).transpose()?,
                body: Some(body),
                deleted: false,
                created_at: Some(timestamp_ms(&created)?),
                source: c::comment_source(source.as_deref()),
                external_id,
            },
        );
    }
    let mut tombstones = connection.prepare("SELECT entity_uid FROM tombstones WHERE kind='comment' ORDER BY entity_uid")?;
    for uid in tombstones.query_map([], |row| row.get::<_, String>(0))? {
        result.insert(
            parse_uid(&uid?)?,
            c::Comment {
                deleted: true,
                ..c::Comment::default()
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

fn sprints(connection: &Connection) -> AppResult<BTreeMap<EntityUid, c::Sprint>> {
    let mut result = BTreeMap::new();
    let columns = SPRINT_COLUMNS.iter().map(|(field, _)| format!("s.{field}")).collect::<Vec<_>>().join(",");
    let mut statement = connection.prepare(&format!(
        "SELECT s.uid,p.uid,s.seq,s.created_at,s.external_id,{columns} FROM sprints s LEFT JOIN projects p ON p.key=s.project_key
         WHERE s.uid IS NOT NULL ORDER BY s.uid"
    ))?;
    // The sprint that keeps each shared number (05 §6.2): the earliest claim, its latest
    // `sprint.rekey` else its earliest create.
    let keepers = connection
        .prepare(
            "SELECT s.seq,s.uid FROM sprints s
             LEFT JOIN field_clock c ON c.entity_uid=s.uid AND c.field='$create'
             LEFT JOIN field_clock r ON r.entity_uid=s.uid AND r.field='$rekey'
             WHERE s.uid IS NOT NULL ORDER BY s.seq DESC,COALESCE(r.hlc,c.hlc,'') DESC,s.uid DESC",
        )?
        .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))?
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    let rows = statement
        .query_map([], |row| {
            let mut fields = BTreeMap::new();
            for (index, (field, _)) in SPRINT_COLUMNS.iter().enumerate() {
                let value = row.get_ref(index + 5).map(sql_ref_to_json)?;
                if !value.is_null() {
                    fields.insert((*field).to_owned(), value);
                }
            }
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                fields,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (uid, project, seq, created, external_id, fields) in rows {
        let provisional = (keepers.get(&seq) != Some(&uid)).then(|| format!("{seq}~{}", &uid[uid.len().saturating_sub(4)..]));
        result.insert(
            parse_uid(&uid)?,
            c::Sprint {
                provisional,
                exists: true,
                project,
                seq: Some(u64::try_from(seq).map_err(|_| AppError::Internal("negative sprint sequence".to_owned()))?),
                fields,
                deleted: false,
                created_at: Some(timestamp_ms(&created)?),
                external_id,
            },
        );
    }
    let mut tombstones = connection.prepare("SELECT entity_uid FROM tombstones WHERE kind='sprint' ORDER BY entity_uid")?;
    for uid in tombstones.query_map([], |row| row.get::<_, String>(0))? {
        result.insert(
            parse_uid(&uid?)?,
            c::Sprint {
                deleted: true,
                ..c::Sprint::default()
            },
        );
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

fn occurrences(connection: &Connection) -> AppResult<(BTreeMap<String, EntityUid>, Vec<c::Duplicate>)> {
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
            duplicates.push(c::Duplicate {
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
    let mut statement =
        connection.prepare("SELECT entity_uid,field,value FROM project_values WHERE field NOT LIKE '$%' ORDER BY entity_uid,field")?;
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

fn dated(connection: &Connection, table: &str) -> AppResult<BTreeMap<EntityUid, c::Dated>> {
    let mut statement = connection.prepare(&format!(
        "SELECT t.uid,p.uid,t.created_at,t.updated_at FROM {table} t LEFT JOIN projects p ON p.key=t.project_key
         WHERE t.uid IS NOT NULL ORDER BY t.uid"
    ))?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut result = BTreeMap::new();
    for (uid, project, created, updated) in rows {
        result.insert(
            parse_uid(&uid)?,
            c::Dated {
                project: project.unwrap_or_default(),
                created_at: timestamp_ms(&created)?,
                updated_at: timestamp_ms(&updated)?,
            },
        );
    }
    Ok(result)
}

fn project_rows(connection: &Connection) -> AppResult<BTreeMap<EntityUid, c::ProjectRow>> {
    let rows = connection
        .prepare("SELECT uid,key,name,created_at,next_seq FROM projects WHERE uid IS NOT NULL ORDER BY uid")?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut result = BTreeMap::new();
    for (uid, key, name, created, next_seq) in rows {
        let names = |kind: NameKind| -> AppResult<BTreeMap<String, NameRow>> {
            let sql = match kind {
                NameKind::Status => "SELECT name,category,NULL,position,pinned FROM statuses WHERE project_key=?1",
                NameKind::Priority => "SELECT name,NULL,NULL,position,0 FROM priorities WHERE project_key=?1",
                NameKind::IssueType => "SELECT name,NULL,hierarchy,position,0 FROM issue_types WHERE project_key=?1",
            };
            Ok(connection
                .prepare(sql)?
                .query_map([&key], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        NameRow {
                            category: row.get(1)?,
                            hierarchy: row.get(2)?,
                            position: row.get(3)?,
                            pinned: row.get::<_, i64>(4)? != 0,
                        },
                    ))
                })?
                .collect::<Result<BTreeMap<_, _>, _>>()?)
        };
        let transitions = connection
            .prepare("SELECT from_status,to_status,name FROM transitions WHERE project_key=?1")?
            .query_map([&key], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<Result<BTreeSet<_>, _>>()?;
        let required_fields = connection
            .prepare("SELECT issue_type,field FROM required_fields WHERE project_key=?1")?
            .query_map([&key], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<BTreeSet<_>, _>>()?;
        let issue_type_aliases = connection
            .prepare("SELECT alias,type_name FROM issue_type_aliases WHERE project_key=?1")?
            .query_map([&key], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        result.insert(
            parse_uid(&uid)?,
            c::ProjectRow {
                statuses: names(NameKind::Status)?,
                priorities: names(NameKind::Priority)?,
                issue_types: names(NameKind::IssueType)?,
                key,
                name,
                created_at: Some(timestamp_ms(&created)?),
                next_seq: u64::try_from(next_seq).map_err(|_| AppError::Internal("negative next_seq".to_owned()))?,
                transitions,
                required_fields,
                issue_type_aliases,
            },
        );
    }
    Ok(result)
}

fn project_aliases(connection: &Connection) -> AppResult<BTreeMap<String, c::ProjectAlias>> {
    let rows = connection
        .prepare("SELECT a.alias,p.uid,a.created_at FROM project_aliases a JOIN projects p ON p.key=a.project_key WHERE p.uid IS NOT NULL")?
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(alias, project, created)| {
            Ok((
                alias,
                c::ProjectAlias {
                    project: parse_uid(&project)?,
                    created_at: timestamp_ms(&created)?,
                },
            ))
        })
        .collect()
}

fn issue_key_aliases(connection: &Connection) -> AppResult<BTreeMap<String, EntityUid>> {
    let rows = connection
        .prepare("SELECT a.alias,i.uid FROM issue_key_aliases a JOIN issues i ON i.key=a.issue_key WHERE i.uid IS NOT NULL")?
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter().map(|(alias, uid)| Ok((alias, parse_uid(&uid)?))).collect()
}

fn occurrence_rows(connection: &Connection) -> AppResult<BTreeMap<String, (EntityUid, Option<u64>)>> {
    let rows = connection
        .prepare(
            "SELECT r.uid,o.occurrence_date,i.uid,o.seq FROM recur_occurrences o
             JOIN recur_rules r ON r.id=o.rule_id JOIN issues i ON i.key=o.issue_key
             WHERE r.uid IS NOT NULL AND i.uid IS NOT NULL",
        )?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<i64>>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(rule, date, issue, seq)| {
            Ok((
                format!("{rule}/{date}"),
                (
                    parse_uid(&issue)?,
                    seq.map(u64::try_from)
                        .transpose()
                        .map_err(|_| AppError::Internal("negative occurrence seq".to_owned()))?,
                ),
            ))
        })
        .collect()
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

fn label_rows(connection: &Connection) -> AppResult<BTreeMap<EntityUid, BTreeSet<String>>> {
    let rows = connection
        .prepare("SELECT i.uid,l.label FROM labels l JOIN issues i ON i.key=l.issue_key WHERE i.uid IS NOT NULL")?
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut result: BTreeMap<EntityUid, BTreeSet<String>> = BTreeMap::new();
    for (uid, label) in rows {
        result.entry(parse_uid(&uid)?).or_default().insert(label);
    }
    Ok(result)
}

fn link_rows(connection: &Connection) -> AppResult<BTreeSet<(String, EntityUid, EntityUid)>> {
    let rows = connection
        .prepare(
            "SELECT l.link_type,s.uid,t.uid FROM links l
             JOIN issues s ON s.key=l.source_key JOIN issues t ON t.key=l.target_key
             WHERE s.uid IS NOT NULL AND t.uid IS NOT NULL",
        )?
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(link_type, source, target)| Ok((link_type, parse_uid(&source)?, parse_uid(&target)?)))
        .collect()
}

fn link_external_ids(connection: &Connection) -> AppResult<BTreeMap<String, String>> {
    let rows = connection
        .prepare(
            "SELECT l.link_type,s.uid,t.uid,l.external_id FROM links l
             JOIN issues s ON s.key=l.source_key JOIN issues t ON t.key=l.target_key
             WHERE s.uid IS NOT NULL AND t.uid IS NOT NULL AND l.external_id IS NOT NULL",
        )?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(link_type, source, target, external_id)| Ok((format!("{link_type}/{}/{}", parse_uid(&source)?, parse_uid(&target)?), external_id)))
        .collect()
}

fn member_rows(connection: &Connection) -> AppResult<BTreeMap<EntityUid, BTreeSet<EntityUid>>> {
    let rows = connection
        .prepare(
            "SELECT s.uid,i.uid FROM sprint_issues m
             JOIN sprints s ON s.id=m.sprint_id JOIN issues i ON i.key=m.issue_key
             WHERE m.removed_at IS NULL AND s.uid IS NOT NULL AND i.uid IS NOT NULL",
        )?
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut result: BTreeMap<EntityUid, BTreeSet<EntityUid>> = BTreeMap::new();
    for (sprint, issue) in rows {
        result.entry(parse_uid(&sprint)?).or_default().insert(parse_uid(&issue)?);
    }
    Ok(result)
}
