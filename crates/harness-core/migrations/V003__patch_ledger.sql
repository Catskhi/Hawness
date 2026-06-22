CREATE TABLE patches (
    id TEXT PRIMARY KEY,
    task_id TEXT,
    summary TEXT NOT NULL,
    diff_stat TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL
);

CREATE INDEX idx_patches_task_created ON patches(task_id, created_at DESC);

CREATE TABLE patch_files (
    patch_id TEXT NOT NULL REFERENCES patches(id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    additions INTEGER NOT NULL DEFAULT 0,
    deletions INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (patch_id, path)
);

CREATE INDEX idx_patch_files_path ON patch_files(path);

CREATE TABLE patch_verifications (
    patch_id TEXT NOT NULL REFERENCES patches(id) ON DELETE CASCADE,
    verification_id TEXT NOT NULL REFERENCES verification_runs(id) ON DELETE CASCADE,
    PRIMARY KEY (patch_id, verification_id)
);

CREATE VIRTUAL TABLE patches_fts USING fts5(
    patch_id UNINDEXED,
    summary,
    diff_stat,
    files
);
