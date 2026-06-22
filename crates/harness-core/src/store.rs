use crate::migration::run_migrations;
use crate::{
    Event, EventKind, NewEvent, NewPatch, NewVerificationRun, PatchFile, PatchRecord, ProofState,
    SearchHit, VerificationRun, VerificationStatus,
};
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use rusqlite::{params, types::Type, Connection, OptionalExtension};
use std::{path::Path, str::FromStr};
use uuid::Uuid;

pub struct EventStore {
    conn: Connection,
}

impl EventStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("failed to create {}", parent.display()))?;
        }

        let mut conn = Connection::open(path)
            .with_context(|| format!("failed to open sqlite db at {}", path.display()))?;
        configure_connection(&conn)?;
        run_migrations(&mut conn)?;

        Ok(Self { conn })
    }

    pub fn record(&self, new_event: NewEvent) -> Result<Event> {
        self.insert_event(new_event)
    }

    pub fn record_patch(&self, new_patch: NewPatch) -> Result<PatchRecord> {
        let patch = PatchRecord {
            id: Uuid::new_v4(),
            task_id: new_patch.task_id,
            summary: new_patch.summary,
            diff_stat: new_patch.diff_stat,
            files: new_patch
                .files
                .into_iter()
                .map(|file| PatchFile {
                    path: file.path,
                    additions: file.additions,
                    deletions: file.deletions,
                })
                .collect(),
            created_at: Utc::now(),
        };

        self.conn.execute(
            r#"
            INSERT INTO patches (id, task_id, summary, diff_stat, created_at)
            VALUES (?1, ?2, ?3, ?4, ?5)
            "#,
            params![
                patch.id.to_string(),
                patch.task_id.map(|id| id.to_string()),
                &patch.summary,
                &patch.diff_stat,
                patch.created_at.to_rfc3339(),
            ],
        )?;

        for file in &patch.files {
            self.conn.execute(
                r#"
                INSERT INTO patch_files (patch_id, path, additions, deletions)
                VALUES (?1, ?2, ?3, ?4)
                "#,
                params![
                    patch.id.to_string(),
                    &file.path,
                    file.additions as i64,
                    file.deletions as i64,
                ],
            )?;
        }

        let files_text = patch
            .files
            .iter()
            .map(|file| file.path.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        self.conn.execute(
            r#"
            INSERT INTO patches_fts (patch_id, summary, diff_stat, files)
            VALUES (?1, ?2, ?3, ?4)
            "#,
            params![
                patch.id.to_string(),
                &patch.summary,
                &patch.diff_stat,
                files_text,
            ],
        )?;

        self.insert_event(NewEvent {
            task_id: patch.task_id,
            kind: EventKind::PatchApplied,
            title: patch.summary.clone(),
            body: patch.diff_stat.clone(),
            metadata: serde_json::json!({
                "patch_id": patch.id,
                "files": patch.files,
            }),
        })?;

        Ok(patch)
    }

    pub fn latest_patches(&self, task_id: Option<Uuid>, limit: usize) -> Result<Vec<PatchRecord>> {
        let rows = if let Some(task_id) = task_id {
            let mut stmt = self.conn.prepare(
                r#"
                SELECT id, task_id, summary, diff_stat, created_at
                FROM patches
                WHERE task_id = ?1
                ORDER BY created_at DESC
                LIMIT ?2
                "#,
            )?;

            let patches = stmt
                .query_map(
                    params![task_id.to_string(), limit as i64],
                    Self::row_to_patch,
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            patches
        } else {
            let mut stmt = self.conn.prepare(
                r#"
                SELECT id, task_id, summary, diff_stat, created_at
                FROM patches
                ORDER BY created_at DESC
                LIMIT ?1
                "#,
            )?;

            let patches = stmt
                .query_map([limit as i64], Self::row_to_patch)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            patches
        };

        rows.into_iter()
            .map(|mut patch| {
                patch.files = self.patch_files(patch.id)?;
                Ok(patch)
            })
            .collect()
    }

    pub fn patch(&self, patch_id: Uuid) -> Result<Option<PatchRecord>> {
        let mut patch = self
            .conn
            .query_row(
                r#"
                SELECT id, task_id, summary, diff_stat, created_at
                FROM patches
                WHERE id = ?1
                "#,
                [patch_id.to_string()],
                Self::row_to_patch,
            )
            .optional()?;

        if let Some(patch) = &mut patch {
            patch.files = self.patch_files(patch.id)?;
        }

        Ok(patch)
    }

    pub fn latest_patch_id(&self, task_id: Option<Uuid>) -> Result<Option<Uuid>> {
        let patch_id = if let Some(task_id) = task_id {
            self.conn
                .query_row(
                    r#"
                    SELECT id
                    FROM patches
                    WHERE task_id = ?1
                    ORDER BY created_at DESC
                    LIMIT 1
                    "#,
                    [task_id.to_string()],
                    |row| row.get::<_, String>(0),
                )
                .optional()?
        } else {
            self.conn
                .query_row(
                    r#"
                    SELECT id
                    FROM patches
                    ORDER BY created_at DESC
                    LIMIT 1
                    "#,
                    [],
                    |row| row.get::<_, String>(0),
                )
                .optional()?
        };

        patch_id
            .map(|value| Uuid::parse_str(&value).context("invalid patch_id in database"))
            .transpose()
    }

    pub fn link_patch_verification(&self, patch_id: Uuid, verification_id: Uuid) -> Result<()> {
        self.conn.execute(
            r#"
            INSERT OR IGNORE INTO patch_verifications (patch_id, verification_id)
            VALUES (?1, ?2)
            "#,
            params![patch_id.to_string(), verification_id.to_string()],
        )?;

        Ok(())
    }

    pub fn record_verification_run(&self, new_run: NewVerificationRun) -> Result<VerificationRun> {
        let run = VerificationRun {
            id: Uuid::new_v4(),
            task_id: new_run.task_id,
            command: new_run.command,
            status: new_run.status,
            exit_code: new_run.exit_code,
            duration_ms: new_run.duration_ms,
            summary: new_run.summary,
            created_at: Utc::now(),
        };

        self.conn.execute(
            r#"
            INSERT INTO verification_runs (
              id, task_id, command, status, exit_code, duration_ms, summary, created_at
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
            "#,
            params![
                run.id.to_string(),
                run.task_id.map(|id| id.to_string()),
                &run.command,
                run.status.as_str(),
                run.exit_code,
                run.duration_ms.map(|duration| duration as i64),
                &run.summary,
                run.created_at.to_rfc3339(),
            ],
        )?;

        self.conn.execute(
            r#"
            INSERT INTO verification_runs_fts (verification_id, command, summary)
            VALUES (?1, ?2, ?3)
            "#,
            params![run.id.to_string(), &run.command, &run.summary],
        )?;

        self.insert_event(NewEvent {
            task_id: run.task_id,
            kind: EventKind::VerificationResult,
            title: run.command.clone(),
            body: run.summary.clone(),
            metadata: serde_json::json!({
                "verification_id": run.id,
                "status": run.status,
                "exit_code": run.exit_code,
                "duration_ms": run.duration_ms,
            }),
        })?;

        Ok(run)
    }

    pub fn latest_verification_runs(
        &self,
        task_id: Option<Uuid>,
        limit: usize,
    ) -> Result<Vec<VerificationRun>> {
        if let Some(task_id) = task_id {
            let mut stmt = self.conn.prepare(
                r#"
                SELECT id, task_id, command, status, exit_code, duration_ms, summary, created_at
                FROM verification_runs
                WHERE task_id = ?1
                ORDER BY created_at DESC
                LIMIT ?2
                "#,
            )?;

            let runs = stmt
                .query_map(params![task_id.to_string(), limit as i64], Self::row_to_run)?
                .collect::<rusqlite::Result<Vec<_>>>()?;

            return Ok(runs);
        }

        let mut stmt = self.conn.prepare(
            r#"
            SELECT id, task_id, command, status, exit_code, duration_ms, summary, created_at
            FROM verification_runs
            ORDER BY created_at DESC
            LIMIT ?1
            "#,
        )?;

        let runs = stmt
            .query_map([limit as i64], Self::row_to_run)?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        Ok(runs)
    }

    pub fn proof_state(&self, task_id: Option<Uuid>, limit: usize) -> Result<ProofState> {
        let resolved_task_id = task_id.or(self.latest_task_id()?);
        let runs = self.latest_verification_runs(resolved_task_id, limit)?;
        Ok(ProofState::from_runs(resolved_task_id, runs))
    }

    pub fn recent(&self, limit: usize) -> Result<Vec<Event>> {
        let mut stmt = self.conn.prepare(
            r#"
            SELECT id, task_id, kind, title, body, metadata, created_at
            FROM events
            ORDER BY created_at DESC
            LIMIT ?1
            "#,
        )?;

        let events = stmt
            .query_map([limit as i64], Self::row_to_event)?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        Ok(events)
    }

    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
        let fts_query = escape_fts_query(query);
        let mut stmt = self.conn.prepare(
            r#"
            SELECT e.id, e.task_id, e.kind, e.title, e.body, e.metadata, e.created_at,
                   snippet(events_fts, 3, '[', ']', '...', 24) AS snippet
            FROM events_fts
            JOIN events e ON e.id = events_fts.event_id
            WHERE events_fts MATCH ?1
            ORDER BY rank
            LIMIT ?2
            "#,
        )?;

        let hits = stmt
            .query_map(params![fts_query, limit as i64], |row| {
                Ok(SearchHit {
                    event: Self::row_to_event(row)?,
                    snippet: row.get(7)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        Ok(hits)
    }

    pub fn latest_task_id(&self) -> Result<Option<Uuid>> {
        let task_id = self
            .conn
            .query_row(
                r#"
                SELECT task_id
                FROM events
                WHERE task_id IS NOT NULL
                ORDER BY created_at DESC
                LIMIT 1
                "#,
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()?;

        task_id
            .map(|value| Uuid::parse_str(&value).context("invalid task_id in database"))
            .transpose()
    }

    fn insert_event(&self, new_event: NewEvent) -> Result<Event> {
        let event = Event {
            id: Uuid::new_v4(),
            task_id: new_event.task_id,
            kind: new_event.kind,
            title: new_event.title,
            body: new_event.body,
            metadata: new_event.metadata,
            created_at: Utc::now(),
        };

        let metadata = serde_json::to_string(&event.metadata)?;
        self.conn.execute(
            r#"
            INSERT INTO events (id, task_id, kind, title, body, metadata, created_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            "#,
            params![
                event.id.to_string(),
                event.task_id.map(|id| id.to_string()),
                event.kind.as_str(),
                &event.title,
                &event.body,
                metadata,
                event.created_at.to_rfc3339(),
            ],
        )?;

        self.conn.execute(
            r#"
            INSERT INTO events_fts (event_id, kind, title, body)
            VALUES (?1, ?2, ?3, ?4)
            "#,
            params![
                event.id.to_string(),
                event.kind.as_str(),
                &event.title,
                &event.body,
            ],
        )?;

        Ok(event)
    }

    fn row_to_event(row: &rusqlite::Row<'_>) -> rusqlite::Result<Event> {
        let id: String = row.get(0)?;
        let task_id: Option<String> = row.get(1)?;
        let kind: String = row.get(2)?;
        let metadata: String = row.get(5)?;
        let created_at: String = row.get(6)?;

        Ok(Event {
            id: Uuid::parse_str(&id).map_err(from_error)?,
            task_id: task_id
                .map(|value| Uuid::parse_str(&value).map_err(from_error))
                .transpose()?,
            kind: parse_event_kind(&kind)?,
            title: row.get(3)?,
            body: row.get(4)?,
            metadata: serde_json::from_str(&metadata).map_err(from_error)?,
            created_at: DateTime::parse_from_rfc3339(&created_at)
                .map_err(from_error)?
                .with_timezone(&Utc),
        })
    }

    fn row_to_run(row: &rusqlite::Row<'_>) -> rusqlite::Result<VerificationRun> {
        let id: String = row.get(0)?;
        let task_id: Option<String> = row.get(1)?;
        let status: String = row.get(3)?;
        let duration_ms: Option<i64> = row.get(5)?;
        let created_at: String = row.get(7)?;

        Ok(VerificationRun {
            id: Uuid::parse_str(&id).map_err(from_error)?,
            task_id: task_id
                .map(|value| Uuid::parse_str(&value).map_err(from_error))
                .transpose()?,
            command: row.get(2)?,
            status: parse_verification_status(&status)?,
            exit_code: row.get(4)?,
            duration_ms: duration_ms.map(|duration| duration as u64),
            summary: row.get(6)?,
            created_at: DateTime::parse_from_rfc3339(&created_at)
                .map_err(from_error)?
                .with_timezone(&Utc),
        })
    }

    fn row_to_patch(row: &rusqlite::Row<'_>) -> rusqlite::Result<PatchRecord> {
        let id: String = row.get(0)?;
        let task_id: Option<String> = row.get(1)?;
        let created_at: String = row.get(4)?;

        Ok(PatchRecord {
            id: Uuid::parse_str(&id).map_err(from_error)?,
            task_id: task_id
                .map(|value| Uuid::parse_str(&value).map_err(from_error))
                .transpose()?,
            summary: row.get(2)?,
            diff_stat: row.get(3)?,
            files: Vec::new(),
            created_at: DateTime::parse_from_rfc3339(&created_at)
                .map_err(from_error)?
                .with_timezone(&Utc),
        })
    }

    fn patch_files(&self, patch_id: Uuid) -> Result<Vec<PatchFile>> {
        let mut stmt = self.conn.prepare(
            r#"
            SELECT path, additions, deletions
            FROM patch_files
            WHERE patch_id = ?1
            ORDER BY path
            "#,
        )?;

        let files = stmt
            .query_map([patch_id.to_string()], |row| {
                let additions: i64 = row.get(1)?;
                let deletions: i64 = row.get(2)?;
                Ok(PatchFile {
                    path: row.get(0)?,
                    additions: additions as u64,
                    deletions: deletions as u64,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        Ok(files)
    }
}

fn configure_connection(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        r#"
        PRAGMA journal_mode = WAL;
        PRAGMA foreign_keys = ON;
        "#,
    )?;
    Ok(())
}

fn from_error(error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
}

fn parse_event_kind(kind: &str) -> rusqlite::Result<EventKind> {
    EventKind::from_str(kind).map_err(|error| {
        let error = std::io::Error::new(std::io::ErrorKind::InvalidData, error);
        from_error(error)
    })
}

fn parse_verification_status(status: &str) -> rusqlite::Result<VerificationStatus> {
    VerificationStatus::from_str(status).map_err(|error| {
        let error = std::io::Error::new(std::io::ErrorKind::InvalidData, error);
        from_error(error)
    })
}

fn escape_fts_query(query: &str) -> String {
    let escaped = query.replace('"', "\"\"");
    format!("\"{escaped}\"")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn test_store() -> EventStore {
        let path = std::env::temp_dir().join(format!("hawness-{}.db", Uuid::new_v4()));
        EventStore::open(path).expect("open test store")
    }

    fn new_event(kind: EventKind, title: &str, body: &str) -> NewEvent {
        NewEvent {
            task_id: None,
            kind,
            title: title.to_string(),
            body: body.to_string(),
            metadata: json!({}),
        }
    }

    fn new_patch(task_id: Option<Uuid>, summary: &str) -> NewPatch {
        NewPatch {
            task_id,
            summary: summary.to_string(),
            diff_stat: "1 file changed, 10 insertions(+), 2 deletions(-)".to_string(),
            files: vec![crate::NewPatchFile {
                path: "crates/harness-core/src/store.rs".to_string(),
                additions: 10,
                deletions: 2,
            }],
        }
    }

    #[test]
    fn records_and_reads_recent_events() {
        let store = test_store();

        store
            .record(new_event(
                EventKind::Decision,
                "Native first",
                "MCP bridge later",
            ))
            .expect("record event");

        let events = store.recent(10).expect("read recent events");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, EventKind::Decision);
        assert_eq!(events[0].title, "Native first");
    }

    #[test]
    fn searches_events_with_fts() {
        let store = test_store();

        store
            .record(new_event(
                EventKind::Decision,
                "Verification first",
                "Proof state should explain which command validates change",
            ))
            .expect("record event");

        let hits = store.search("Proof state", 10).expect("search events");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].event.kind, EventKind::Decision);
    }

    #[test]
    fn returns_latest_task_id() {
        let store = test_store();
        let task_id = Uuid::new_v4();

        store
            .record(NewEvent {
                task_id: Some(task_id),
                kind: EventKind::UserRequest,
                title: "Build Hawness".to_string(),
                body: String::new(),
                metadata: json!({}),
            })
            .expect("record event");

        assert_eq!(
            store.latest_task_id().expect("latest task id"),
            Some(task_id)
        );
    }

    #[test]
    fn records_verification_runs_and_mirrors_timeline_event() {
        let store = test_store();
        let task_id = Uuid::new_v4();

        let run = store
            .record_verification_run(NewVerificationRun {
                task_id: Some(task_id),
                command: "cargo test".to_string(),
                status: VerificationStatus::Passed,
                exit_code: Some(0),
                duration_ms: Some(42),
                summary: "3 tests passed".to_string(),
            })
            .expect("record verification run");

        let runs = store
            .latest_verification_runs(Some(task_id), 10)
            .expect("latest verification runs");
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].id, run.id);
        assert_eq!(runs[0].status, VerificationStatus::Passed);

        let events = store.recent(10).expect("recent events");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, EventKind::VerificationResult);
    }

    #[test]
    fn proof_state_counts_verification_statuses() {
        let store = test_store();
        let task_id = Uuid::new_v4();

        store
            .record_verification_run(NewVerificationRun {
                task_id: Some(task_id),
                command: "cargo check".to_string(),
                status: VerificationStatus::Passed,
                exit_code: Some(0),
                duration_ms: None,
                summary: String::new(),
            })
            .expect("record passed run");
        store
            .record_verification_run(NewVerificationRun {
                task_id: Some(task_id),
                command: "cargo clippy".to_string(),
                status: VerificationStatus::Failed,
                exit_code: Some(101),
                duration_ms: None,
                summary: "unused import".to_string(),
            })
            .expect("record failed run");

        let proof = store.proof_state(Some(task_id), 10).expect("proof state");
        assert_eq!(proof.task_id, Some(task_id));
        assert_eq!(proof.passed, 1);
        assert_eq!(proof.failed, 1);
        assert_eq!(proof.skipped, 0);
        assert_eq!(proof.unknown, 0);
    }

    #[test]
    fn verification_runs_are_filtered_by_task() {
        let store = test_store();
        let task_a = Uuid::new_v4();
        let task_b = Uuid::new_v4();

        store
            .record_verification_run(NewVerificationRun {
                task_id: Some(task_a),
                command: "cargo check".to_string(),
                status: VerificationStatus::Passed,
                exit_code: Some(0),
                duration_ms: None,
                summary: String::new(),
            })
            .expect("record task a run");
        store
            .record_verification_run(NewVerificationRun {
                task_id: Some(task_b),
                command: "cargo test".to_string(),
                status: VerificationStatus::Failed,
                exit_code: Some(101),
                duration_ms: None,
                summary: "failure".to_string(),
            })
            .expect("record task b run");

        let runs = store
            .latest_verification_runs(Some(task_a), 10)
            .expect("task a runs");
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].command, "cargo check");
    }

    #[test]
    fn records_patch_and_mirrors_timeline_event() {
        let store = test_store();
        let task_id = Uuid::new_v4();

        let patch = store
            .record_patch(new_patch(Some(task_id), "add patch ledger"))
            .expect("record patch");

        let patches = store
            .latest_patches(Some(task_id), 10)
            .expect("latest patches");
        assert_eq!(patches.len(), 1);
        assert_eq!(patches[0].id, patch.id);
        assert_eq!(patches[0].files.len(), 1);
        assert_eq!(patches[0].files[0].additions, 10);

        let events = store.recent(10).expect("recent events");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, EventKind::PatchApplied);
    }

    #[test]
    fn patch_show_returns_files() {
        let store = test_store();
        let patch = store
            .record_patch(new_patch(None, "track changed files"))
            .expect("record patch");

        let loaded = store
            .patch(patch.id)
            .expect("load patch")
            .expect("patch exists");

        assert_eq!(loaded.summary, "track changed files");
        assert_eq!(loaded.files[0].path, "crates/harness-core/src/store.rs");
    }

    #[test]
    fn patch_verification_link_is_idempotent() {
        let store = test_store();
        let task_id = Uuid::new_v4();
        let patch = store
            .record_patch(new_patch(Some(task_id), "link proof"))
            .expect("record patch");
        let run = store
            .record_verification_run(NewVerificationRun {
                task_id: Some(task_id),
                command: "cargo test".to_string(),
                status: VerificationStatus::Passed,
                exit_code: Some(0),
                duration_ms: None,
                summary: String::new(),
            })
            .expect("record verification run");

        store
            .link_patch_verification(patch.id, run.id)
            .expect("link patch verification");
        store
            .link_patch_verification(patch.id, run.id)
            .expect("link patch verification again");
    }

    #[test]
    fn latest_patch_id_respects_task_filter() {
        let store = test_store();
        let task_a = Uuid::new_v4();
        let task_b = Uuid::new_v4();
        let patch_a = store
            .record_patch(new_patch(Some(task_a), "task a patch"))
            .expect("record task a patch");
        let patch_b = store
            .record_patch(new_patch(Some(task_b), "task b patch"))
            .expect("record task b patch");

        assert_eq!(
            store.latest_patch_id(Some(task_a)).expect("latest patch"),
            Some(patch_a.id)
        );
        assert_eq!(
            store.latest_patch_id(Some(task_b)).expect("latest patch"),
            Some(patch_b.id)
        );
        assert!(store
            .latest_patch_id(Some(Uuid::new_v4()))
            .expect("latest patch")
            .is_none());
    }
}
