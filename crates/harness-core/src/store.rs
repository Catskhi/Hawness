use crate::{Event, EventKind, NewEvent, SearchHit};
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

        let conn = Connection::open(path)
            .with_context(|| format!("failed to open sqlite db at {}", path.display()))?;
        let store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    pub fn migrate(&self) -> Result<()> {
        self.conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS events (
              id TEXT PRIMARY KEY,
              task_id TEXT,
              kind TEXT NOT NULL,
              title TEXT NOT NULL,
              body TEXT NOT NULL,
              metadata TEXT NOT NULL DEFAULT '{}',
              created_at TEXT NOT NULL
            );

            CREATE VIRTUAL TABLE IF NOT EXISTS events_fts USING fts5(
              event_id UNINDEXED,
              kind,
              title,
              body
            );
            "#,
        )?;
        Ok(())
    }

    pub fn record(&self, new_event: NewEvent) -> Result<Event> {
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
}
