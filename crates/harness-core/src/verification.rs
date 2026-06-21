use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationStatus {
    Passed,
    Failed,
    Skipped,
    Unknown,
}

impl VerificationStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Display for VerificationStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for VerificationStatus {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "passed" => Ok(Self::Passed),
            "failed" => Ok(Self::Failed),
            "skipped" => Ok(Self::Skipped),
            "unknown" => Ok(Self::Unknown),
            _ => Err(format!("unknown verification status: {value}")),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewVerificationRun {
    pub task_id: Option<Uuid>,
    pub command: String,
    pub status: VerificationStatus,
    pub exit_code: Option<i32>,
    pub duration_ms: Option<u64>,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerificationRun {
    pub id: Uuid,
    pub task_id: Option<Uuid>,
    pub command: String,
    pub status: VerificationStatus,
    pub exit_code: Option<i32>,
    pub duration_ms: Option<u64>,
    pub summary: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProofState {
    pub task_id: Option<Uuid>,
    pub runs: Vec<VerificationRun>,
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
    pub unknown: usize,
}

impl ProofState {
    pub fn from_runs(task_id: Option<Uuid>, runs: Vec<VerificationRun>) -> Self {
        let passed = runs
            .iter()
            .filter(|run| run.status == VerificationStatus::Passed)
            .count();
        let failed = runs
            .iter()
            .filter(|run| run.status == VerificationStatus::Failed)
            .count();
        let skipped = runs
            .iter()
            .filter(|run| run.status == VerificationStatus::Skipped)
            .count();
        let unknown = runs
            .iter()
            .filter(|run| run.status == VerificationStatus::Unknown)
            .count();

        Self {
            task_id,
            runs,
            passed,
            failed,
            skipped,
            unknown,
        }
    }
}
