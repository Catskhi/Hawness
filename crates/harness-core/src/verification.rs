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

/// Whether a recorded verification can be trusted as still valid for the
/// latest patch — the basis for skipping a redundant re-run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProofFreshness {
    /// A passing run exists and is newer than the latest patch — safe to skip.
    FreshPass,
    /// The newest run for the command is up to date but not passing.
    Failing,
    /// The newest run for the command predates the latest patch.
    Stale,
    /// No run has ever been recorded for the command.
    NeverRun,
}

impl ProofFreshness {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FreshPass => "fresh-pass",
            Self::Failing => "failing",
            Self::Stale => "stale",
            Self::NeverRun => "never-run",
        }
    }
}

impl fmt::Display for ProofFreshness {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProofCheck {
    pub task_id: Option<Uuid>,
    pub command: String,
    pub freshness: ProofFreshness,
    pub last_run: Option<VerificationRun>,
    pub latest_patch_at: Option<DateTime<Utc>>,
}

impl ProofCheck {
    pub fn evaluate(
        task_id: Option<Uuid>,
        command: String,
        last_run: Option<VerificationRun>,
        latest_patch_at: Option<DateTime<Utc>>,
    ) -> Self {
        let freshness = match &last_run {
            None => ProofFreshness::NeverRun,
            Some(run) => {
                let stale = latest_patch_at.is_some_and(|patch_at| run.created_at < patch_at);
                if stale {
                    ProofFreshness::Stale
                } else if run.status == VerificationStatus::Passed {
                    ProofFreshness::FreshPass
                } else {
                    ProofFreshness::Failing
                }
            }
        };

        Self {
            task_id,
            command,
            freshness,
            last_run,
            latest_patch_at,
        }
    }
}
