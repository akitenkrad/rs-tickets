PRAGMA defer_foreign_keys = ON;

ALTER TABLE projects ADD COLUMN uid TEXT;
CREATE UNIQUE INDEX projects_uid ON projects(uid) WHERE uid IS NOT NULL;

CREATE TABLE issues_v6 (
  key            TEXT PRIMARY KEY,
  project_key    TEXT NOT NULL REFERENCES projects(key),
  seq            INTEGER NOT NULL,
  issue_type     TEXT NOT NULL,
  parent_key     TEXT REFERENCES issues(key),
  summary        TEXT NOT NULL CHECK (length(trim(summary)) > 0),
  description_md TEXT NOT NULL DEFAULT '',
  status         TEXT NOT NULL,
  priority       TEXT CHECK (priority IS NULL OR priority IN ('Highest', 'High', 'Medium', 'Low', 'Lowest')),
  start_date     TEXT,
  due_date       TEXT,
  story_points   REAL,
  created_at     TEXT NOT NULL,
  updated_at     TEXT NOT NULL,
  resolved_at    TEXT,
  archived_at    TEXT,
  version        INTEGER NOT NULL DEFAULT 1,
  uid            TEXT UNIQUE,
  FOREIGN KEY (project_key, issue_type) REFERENCES issue_types(project_key, name),
  FOREIGN KEY (project_key, status) REFERENCES statuses(project_key, name)
);
INSERT INTO issues_v6(
  key,project_key,seq,issue_type,parent_key,summary,description_md,status,priority,
  start_date,due_date,story_points,created_at,updated_at,resolved_at,archived_at,version
)
SELECT key,project_key,seq,issue_type,parent_key,summary,description_md,status,priority,
       start_date,due_date,story_points,created_at,updated_at,resolved_at,archived_at,version
FROM issues;
DROP TABLE issues;
ALTER TABLE issues_v6 RENAME TO issues;
CREATE INDEX issues_parent ON issues(parent_key);
CREATE INDEX issues_status ON issues(project_key, status);
CREATE INDEX issues_due ON issues(due_date);

ALTER TABLE comments ADD COLUMN uid TEXT;
CREATE UNIQUE INDEX comments_uid ON comments(uid) WHERE uid IS NOT NULL;
ALTER TABLE links ADD COLUMN uid TEXT;
CREATE UNIQUE INDEX links_uid ON links(uid) WHERE uid IS NOT NULL;
ALTER TABLE sprints ADD COLUMN uid TEXT;
CREATE UNIQUE INDEX sprints_uid ON sprints(uid) WHERE uid IS NOT NULL;
ALTER TABLE sprints ADD COLUMN seq INTEGER;
DROP INDEX sprints_one_active;
ALTER TABLE sprint_issues ADD COLUMN tag TEXT;
CREATE UNIQUE INDEX sprint_issues_tag ON sprint_issues(tag) WHERE tag IS NOT NULL;
DROP INDEX sprint_issues_open;
CREATE INDEX sprint_issues_open ON sprint_issues(sprint_id, issue_key) WHERE removed_at IS NULL;

CREATE TABLE views_v6 (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  project_key TEXT NOT NULL REFERENCES projects(key) ON UPDATE CASCADE,
  name        TEXT NOT NULL,
  definition  TEXT NOT NULL,
  created_at  TEXT NOT NULL,
  updated_at  TEXT NOT NULL,
  uid         TEXT UNIQUE
);
INSERT INTO views_v6(id,project_key,name,definition,created_at,updated_at)
SELECT id,project_key,name,definition,created_at,updated_at FROM views;
DROP TABLE views;
ALTER TABLE views_v6 RENAME TO views;

CREATE TABLE recur_rules_v6 (
  id                   INTEGER PRIMARY KEY AUTOINCREMENT,
  project_key          TEXT NOT NULL REFERENCES projects(key) ON UPDATE CASCADE,
  name                 TEXT NOT NULL,
  summary_template     TEXT NOT NULL,
  issue_type           TEXT NOT NULL,
  parent_key           TEXT,
  priority             TEXT,
  labels               TEXT NOT NULL DEFAULT '[]',
  description_template TEXT NOT NULL DEFAULT '',
  story_points         REAL,
  frequency            TEXT NOT NULL CHECK (frequency IN ('daily','weekly','monthly')),
  interval             INTEGER NOT NULL DEFAULT 1 CHECK (interval >= 1),
  weekday              INTEGER,
  month_day            INTEGER,
  duration_days        INTEGER NOT NULL CHECK (duration_days >= 1),
  first_date           TEXT NOT NULL,
  until_date           TEXT,
  horizon_days         INTEGER NOT NULL DEFAULT 14,
  paused               INTEGER NOT NULL DEFAULT 0,
  created_at           TEXT NOT NULL,
  updated_at           TEXT NOT NULL,
  uid                  TEXT UNIQUE,
  sync_definition      TEXT
);
INSERT INTO recur_rules_v6(
  id,project_key,name,summary_template,issue_type,parent_key,priority,labels,
  description_template,story_points,frequency,interval,weekday,month_day,
  duration_days,first_date,until_date,horizon_days,paused,created_at,updated_at
)
SELECT id,project_key,name,summary_template,issue_type,parent_key,priority,labels,
       description_template,story_points,frequency,interval,weekday,month_day,
       duration_days,first_date,until_date,horizon_days,paused,created_at,updated_at
FROM recur_rules;
DROP TABLE recur_rules;
ALTER TABLE recur_rules_v6 RENAME TO recur_rules;

ALTER TABLE events ADD COLUMN op_id TEXT;
ALTER TABLE operations ADD COLUMN replica TEXT;
ALTER TABLE operations ADD COLUMN group_id TEXT;
CREATE UNIQUE INDEX operations_group_id ON operations(group_id) WHERE group_id IS NOT NULL;

CREATE TABLE label_tags (
  issue_uid TEXT NOT NULL REFERENCES issues(uid) ON UPDATE CASCADE ON DELETE CASCADE,
  label     TEXT NOT NULL,
  tag       TEXT NOT NULL UNIQUE,
  removed   TEXT,
  PRIMARY KEY(issue_uid, label, tag)
);
CREATE INDEX label_tags_element ON label_tags(issue_uid, label, removed);

CREATE TABLE link_tags (
  source_uid TEXT NOT NULL REFERENCES issues(uid) ON UPDATE CASCADE ON DELETE CASCADE,
  link_type  TEXT NOT NULL,
  target_uid TEXT NOT NULL REFERENCES issues(uid) ON UPDATE CASCADE ON DELETE CASCADE,
  tag        TEXT NOT NULL UNIQUE,
  removed    TEXT,
  PRIMARY KEY(source_uid, link_type, target_uid, tag)
);
CREATE INDEX link_tags_element ON link_tags(source_uid, link_type, target_uid, removed);

CREATE TABLE field_clock (
  entity_uid TEXT NOT NULL,
  field      TEXT NOT NULL,
  hlc        TEXT NOT NULL,
  PRIMARY KEY(entity_uid, field)
);

CREATE TABLE tombstones (
  entity_uid TEXT PRIMARY KEY,
  hlc        TEXT NOT NULL,
  kind       TEXT NOT NULL
);

CREATE TABLE occurrence_claims (
  rule_uid  TEXT NOT NULL,
  date      TEXT NOT NULL,
  issue_uid TEXT NOT NULL,
  hlc       TEXT NOT NULL,
  PRIMARY KEY(rule_uid, date, issue_uid)
);

CREATE TABLE applied_ops (
  op_id TEXT PRIMARY KEY,
  hlc   TEXT NOT NULL
);

CREATE TABLE replica_state (
  replica_id TEXT PRIMARY KEY,
  last_hlc   TEXT NOT NULL
);

-- This database's own replica identity and the last HLC it issued. Never exported: a restored or
-- rebuilt database creates a new identity on its first write. `replica_state` holds only the last
-- HLC received from each replica.
CREATE TABLE local_replica (
  id         INTEGER PRIMARY KEY CHECK (id = 1),
  replica_id TEXT NOT NULL,
  last_hlc   TEXT
);

CREATE TABLE pending_ops (
  op_id   TEXT PRIMARY KEY,
  op_json TEXT NOT NULL
);

CREATE TABLE project_values (
  entity_uid TEXT NOT NULL,
  field      TEXT NOT NULL,
  value      TEXT NOT NULL,
  PRIMARY KEY(entity_uid, field)
);

CREATE TABLE sprint_member_tags (
  sprint_uid TEXT NOT NULL,
  issue_uid  TEXT NOT NULL,
  tag        TEXT NOT NULL PRIMARY KEY,
  removed    TEXT
);
CREATE INDEX sprint_member_tags_element ON sprint_member_tags(sprint_uid, issue_uid, removed);
