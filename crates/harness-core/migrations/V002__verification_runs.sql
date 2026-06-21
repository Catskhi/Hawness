CREATE TABLE verification_runs (
  id TEXT PRIMARY KEY,
  task_id TEXT,
  command TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('passed', 'failed', 'skipped', 'unknown')),
  exit_code INTEGER,
  duration_ms INTEGER,
  summary TEXT NOT NULL DEFAULT '',
  created_at TEXT NOT NULL
);

CREATE INDEX verification_runs_task_created_idx
ON verification_runs(task_id, created_at DESC);

CREATE INDEX verification_runs_status_idx
ON verification_runs(status);

CREATE VIRTUAL TABLE verification_runs_fts USING fts5(
  verification_id UNINDEXED,
  command,
  summary
);
