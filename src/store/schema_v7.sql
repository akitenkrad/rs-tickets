PRAGMA defer_foreign_keys = ON;

CREATE TABLE priorities (
  project_key TEXT NOT NULL REFERENCES projects(key) ON UPDATE CASCADE,
  name        TEXT NOT NULL,
  position    INTEGER NOT NULL,
  PRIMARY KEY (project_key, name)
);

INSERT INTO priorities(project_key,name,position)
SELECT key, 'Highest', 0 FROM projects
UNION ALL SELECT key, 'High', 1 FROM projects
UNION ALL SELECT key, 'Medium', 2 FROM projects
UNION ALL SELECT key, 'Low', 3 FROM projects
UNION ALL SELECT key, 'Lowest', 4 FROM projects;

CREATE TABLE issues_v7 (
  key            TEXT PRIMARY KEY,
  project_key    TEXT NOT NULL REFERENCES projects(key),
  seq            INTEGER NOT NULL,
  issue_type     TEXT NOT NULL,
  parent_key     TEXT REFERENCES issues_v7(key),
  summary        TEXT NOT NULL CHECK (length(trim(summary)) > 0),
  description_md TEXT NOT NULL DEFAULT '',
  status         TEXT NOT NULL,
  priority       TEXT,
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
INSERT INTO issues_v7(
  key,project_key,seq,issue_type,parent_key,summary,description_md,status,priority,
  start_date,due_date,story_points,created_at,updated_at,resolved_at,archived_at,version,uid
)
SELECT key,project_key,seq,issue_type,parent_key,summary,description_md,status,priority,
       start_date,due_date,story_points,created_at,updated_at,resolved_at,archived_at,version,uid
FROM issues;
DROP TABLE issues;
ALTER TABLE issues_v7 RENAME TO issues;
CREATE INDEX issues_parent ON issues(parent_key);
CREATE INDEX issues_status ON issues(project_key, status);
CREATE INDEX issues_due ON issues(due_date);
CREATE INDEX issues_project_seq ON issues(project_key, seq);
CREATE INDEX issues_type ON issues(project_key, issue_type);
