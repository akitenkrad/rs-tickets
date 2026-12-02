CREATE TABLE projects (
  key        TEXT PRIMARY KEY CHECK (key GLOB '[A-Z]*' AND key NOT GLOB '*[^A-Z0-9]*'),
  name       TEXT NOT NULL,
  next_seq   INTEGER NOT NULL DEFAULT 1 CHECK (next_seq >= 1),
  created_at TEXT NOT NULL
);

CREATE TABLE issue_types (
  project_key TEXT NOT NULL REFERENCES projects(key),
  name        TEXT NOT NULL,
  hierarchy   INTEGER NOT NULL CHECK (hierarchy IN (-1, 0, 1)),
  position    INTEGER NOT NULL,
  PRIMARY KEY (project_key, name)
);

CREATE TABLE issue_type_aliases (
  project_key TEXT NOT NULL,
  alias       TEXT NOT NULL,
  type_name   TEXT NOT NULL,
  PRIMARY KEY (project_key, alias),
  FOREIGN KEY (project_key, type_name) REFERENCES issue_types(project_key, name)
);

CREATE TABLE statuses (
  project_key TEXT NOT NULL REFERENCES projects(key),
  name        TEXT NOT NULL,
  category    TEXT NOT NULL CHECK (category IN ('new', 'indeterminate', 'done')),
  position    INTEGER NOT NULL,
  pinned      INTEGER NOT NULL DEFAULT 0 CHECK (pinned IN (0, 1)),
  PRIMARY KEY (project_key, name)
);

CREATE TABLE transitions (
  id          INTEGER PRIMARY KEY,
  project_key TEXT NOT NULL REFERENCES projects(key),
  from_status TEXT,                -- NULL = どこからでも
  to_status   TEXT NOT NULL,
  name        TEXT
);

CREATE TABLE required_fields (
  project_key TEXT NOT NULL,
  issue_type  TEXT NOT NULL,
  field       TEXT NOT NULL CHECK (field IN ('due_date', 'start_date', 'priority', 'story_points', 'description')),
  PRIMARY KEY (project_key, issue_type, field),
  FOREIGN KEY (project_key, issue_type) REFERENCES issue_types(project_key, name)
);

CREATE TABLE issues (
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
  UNIQUE (project_key, seq),
  FOREIGN KEY (project_key, issue_type) REFERENCES issue_types(project_key, name),
  FOREIGN KEY (project_key, status) REFERENCES statuses(project_key, name)
);
CREATE INDEX issues_parent ON issues(parent_key);
CREATE INDEX issues_status ON issues(project_key, status);
CREATE INDEX issues_due ON issues(due_date);

CREATE TABLE labels (
  issue_key TEXT NOT NULL REFERENCES issues(key),
  label     TEXT NOT NULL CHECK (length(label) > 0 AND label NOT GLOB '*[ ,]*'),
  PRIMARY KEY (issue_key, label)
);

CREATE TABLE comments (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  issue_key   TEXT NOT NULL REFERENCES issues(key),
  body_md     TEXT NOT NULL,
  created_at  TEXT NOT NULL,
  updated_at  TEXT NOT NULL,
  source      TEXT NOT NULL DEFAULT 'local',      -- local | jira
  external_id TEXT UNIQUE                         -- 取り込み元の ID（P3）
);

-- 向きの決まりは «source_key <動詞> target_key»: Blocks なら source が target を止める．
-- Relates は対称なので，source_key < target_key（文字列順ではなく (project, seq) 順）に正規化して入れる．
CREATE TABLE links (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  link_type   TEXT NOT NULL CHECK (link_type IN ('Relates', 'Blocks', 'Duplicate', 'Cloners')),
  source_key  TEXT NOT NULL REFERENCES issues(key),
  target_key  TEXT NOT NULL REFERENCES issues(key),
  created_at  TEXT NOT NULL,
  external_id TEXT UNIQUE,
  CHECK (source_key <> target_key),
  UNIQUE (link_type, source_key, target_key)
);

CREATE TABLE sprints (
  id           INTEGER PRIMARY KEY AUTOINCREMENT,
  project_key  TEXT NOT NULL REFERENCES projects(key),
  name         TEXT NOT NULL,
  state        TEXT NOT NULL CHECK (state IN ('future', 'active', 'closed')),
  start_date   TEXT,
  end_date     TEXT,                              -- その日を含む
  goal         TEXT NOT NULL DEFAULT '',
  created_at   TEXT NOT NULL,
  completed_at TEXT,
  external_id  TEXT UNIQUE
);
CREATE UNIQUE INDEX sprints_one_active ON sprints(project_key) WHERE state = 'active';

CREATE TABLE sprint_issues (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  sprint_id  INTEGER NOT NULL REFERENCES sprints(id),
  issue_key  TEXT NOT NULL REFERENCES issues(key),
  added_at   TEXT NOT NULL,
  removed_at TEXT
);
CREATE UNIQUE INDEX sprint_issues_open ON sprint_issues(sprint_id, issue_key) WHERE removed_at IS NULL;

CREATE TABLE events (
  id        INTEGER PRIMARY KEY AUTOINCREMENT,
  at        TEXT NOT NULL,
  actor     TEXT NOT NULL,
  issue_key TEXT,
  sprint_id INTEGER,
  kind      TEXT NOT NULL,
  field     TEXT,
  old_value TEXT,
  new_value TEXT
);
CREATE INDEX events_issue ON events(issue_key, id);

CREATE TABLE import_raw (
  source     TEXT NOT NULL,
  entity     TEXT NOT NULL,
  entity_id  TEXT NOT NULL,
  fetched_at TEXT NOT NULL,
  json       TEXT NOT NULL,
  PRIMARY KEY (source, entity, entity_id)
);
