//! Backfill stable identifiers and OR-Set tags for rows written outside the sync applier.

use rusqlite::{Connection, TransactionBehavior, params};

use crate::error::AppResult;
use crate::sync::{EntityUid, OpId, SystemUlidGenerator};

use super::migrate::SCHEMA_VERSION;

pub fn ensure_sync_metadata(connection: &mut Connection) -> AppResult<()> {
    let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version < SCHEMA_VERSION {
        return Ok(());
    }
    add_link_tag_external_id(connection)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut generator = SystemUlidGenerator;
    for table in ["projects", "issues", "comments", "links", "sprints", "views", "recur_rules"] {
        let mut statement = transaction.prepare(&format!("SELECT rowid FROM {table} WHERE uid IS NULL ORDER BY rowid"))?;
        let rows = statement.query_map([], |row| row.get::<_, i64>(0))?.collect::<Result<Vec<_>, _>>()?;
        drop(statement);
        for rowid in rows {
            let uid = EntityUid::generate(&mut generator).to_string();
            transaction.execute(&format!("UPDATE {table} SET uid=?1 WHERE rowid=?2 AND uid IS NULL"), params![uid, rowid])?;
        }
    }
    transaction.execute("UPDATE sprints SET seq=id WHERE seq IS NULL", [])?;

    let labels = {
        let mut statement = transaction.prepare(
            "SELECT i.uid,l.label FROM labels l JOIN issues i ON i.key=l.issue_key
             WHERE NOT EXISTS(SELECT 1 FROM label_tags t WHERE t.issue_uid=i.uid AND t.label=l.label)
             ORDER BY i.uid,l.label",
        )?;
        statement
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
            .collect::<Result<Vec<_>, _>>()?
    };
    for (issue_uid, label) in labels {
        transaction.execute(
            "INSERT INTO label_tags(issue_uid,label,tag) VALUES (?1,?2,?3)",
            params![issue_uid, label, OpId::generate(&mut generator).to_string()],
        )?;
    }

    let links = {
        let mut statement = transaction.prepare(
            "SELECT s.uid,l.link_type,t.uid,l.external_id FROM links l
             JOIN issues s ON s.key=l.source_key JOIN issues t ON t.key=l.target_key
             WHERE NOT EXISTS(
               SELECT 1 FROM link_tags x
               WHERE x.source_uid=s.uid AND x.link_type=l.link_type AND x.target_uid=t.uid
             ) ORDER BY s.uid,l.link_type,t.uid",
        )?;
        statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?
    };
    for (source_uid, link_type, target_uid, external_id) in links {
        transaction.execute(
            "INSERT INTO link_tags(source_uid,link_type,target_uid,tag,external_id) VALUES (?1,?2,?3,?4,?5)",
            params![source_uid, link_type, target_uid, OpId::generate(&mut generator).to_string(), external_id],
        )?;
    }

    let memberships = {
        let mut statement = transaction.prepare("SELECT id FROM sprint_issues WHERE tag IS NULL ORDER BY id")?;
        statement.query_map([], |row| row.get::<_, i64>(0))?.collect::<Result<Vec<_>, _>>()?
    };
    for id in memberships {
        transaction.execute(
            "UPDATE sprint_issues SET tag=?1 WHERE id=?2 AND tag IS NULL",
            params![OpId::generate(&mut generator).to_string(), id],
        )?;
    }
    transaction.execute(
        "INSERT OR IGNORE INTO sprint_member_tags(sprint_uid,issue_uid,tag,removed)
         SELECT s.uid,i.uid,si.tag,si.removed_at FROM sprint_issues si
         JOIN sprints s ON s.id=si.sprint_id JOIN issues i ON i.key=si.issue_key
         WHERE si.tag IS NOT NULL",
        [],
    )?;
    // A ledger made before P4 has no claims: give every issue the claim of its current number,
    // at the clock that set it, as the sync applier records it (05 §6.2). A sprint's claim is its
    // `$create` / `$rekey` clock, which it already has.
    transaction.execute(
        "INSERT OR IGNORE INTO field_clock(entity_uid,field,hlc)
         SELECT i.uid,'$claim:'||i.seq,fc.hlc FROM issues i
         JOIN field_clock fc ON fc.entity_uid=i.uid AND fc.field='$seq'
         WHERE i.uid IS NOT NULL",
        [],
    )?;
    transaction.commit()?;
    Ok(())
}

/// `link_tags.external_id` came after the first v6 databases: a database made before it gets the
/// column, and the tags of its links get the link's external id (P2).
fn add_link_tag_external_id(connection: &Connection) -> AppResult<()> {
    let present: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('link_tags') WHERE name='external_id')",
        [],
        |row| row.get(0),
    )?;
    if present {
        return Ok(());
    }
    connection.execute_batch(
        "BEGIN IMMEDIATE;
         ALTER TABLE link_tags ADD COLUMN external_id TEXT;
         UPDATE link_tags SET external_id=(
           SELECT l.external_id FROM links l JOIN issues s ON s.key=l.source_key JOIN issues t ON t.key=l.target_key
           WHERE s.uid=link_tags.source_uid AND t.uid=link_tags.target_uid AND l.link_type=link_tags.link_type);
         COMMIT;",
    )?;
    Ok(())
}
