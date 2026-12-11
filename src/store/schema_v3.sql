CREATE TABLE operations (
  id        INTEGER PRIMARY KEY AUTOINCREMENT,
  at        TEXT NOT NULL,
  actor     TEXT NOT NULL,
  kind      TEXT NOT NULL,
  summary   TEXT NOT NULL,
  -- Retained for schema compatibility; undo was removed and these columns are unused.
  undone_by INTEGER REFERENCES operations(id),
  undoes    INTEGER REFERENCES operations(id)
);

ALTER TABLE events ADD COLUMN operation_id INTEGER REFERENCES operations(id);
CREATE INDEX events_operation ON events(operation_id);
