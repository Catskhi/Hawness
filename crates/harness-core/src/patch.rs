use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewPatchFile {
    pub path: String,
    pub additions: u64,
    pub deletions: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewPatch {
    pub task_id: Option<Uuid>,
    pub summary: String,
    pub diff_stat: String,
    pub files: Vec<NewPatchFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PatchFile {
    pub path: String,
    pub additions: u64,
    pub deletions: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PatchRecord {
    pub id: Uuid,
    pub task_id: Option<Uuid>,
    pub summary: String,
    pub diff_stat: String,
    pub files: Vec<PatchFile>,
    pub created_at: DateTime<Utc>,
}
