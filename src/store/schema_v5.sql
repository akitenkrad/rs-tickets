CREATE TABLE recur_rules (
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
  UNIQUE(project_key, name)
);

CREATE TABLE recur_occurrences (
  rule_id         INTEGER NOT NULL REFERENCES recur_rules(id) ON DELETE CASCADE,
  occurrence_date TEXT NOT NULL,
  seq             INTEGER NOT NULL,
  issue_key       TEXT NOT NULL,
  created_at      TEXT NOT NULL,
  PRIMARY KEY(rule_id, occurrence_date)
);
