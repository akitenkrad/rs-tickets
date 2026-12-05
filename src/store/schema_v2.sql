CREATE TABLE project_aliases (
  alias       TEXT PRIMARY KEY,
  project_key TEXT NOT NULL REFERENCES projects(key),
  created_at  TEXT NOT NULL
);

CREATE TABLE issue_key_aliases (
  alias      TEXT PRIMARY KEY,
  issue_key  TEXT NOT NULL REFERENCES issues(key),
  created_at TEXT NOT NULL
);
