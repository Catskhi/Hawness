use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    UserRequest,
    ModelTurn,
    ToolCall,
    ToolResult,
    FileRead,
    PatchApplied,
    VerificationStarted,
    VerificationResult,
    Decision,
    Error,
    Blocker,
    FinalSummary,
}

impl EventKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UserRequest => "user_request",
            Self::ModelTurn => "model_turn",
            Self::ToolCall => "tool_call",
            Self::ToolResult => "tool_result",
            Self::FileRead => "file_read",
            Self::PatchApplied => "patch_applied",
            Self::VerificationStarted => "verification_started",
            Self::VerificationResult => "verification_result",
            Self::Decision => "decision",
            Self::Error => "error",
            Self::Blocker => "blocker",
            Self::FinalSummary => "final_summary",
        }
    }
}

impl fmt::Display for EventKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for EventKind {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "user_request" => Ok(Self::UserRequest),
            "model_turn" => Ok(Self::ModelTurn),
            "tool_call" => Ok(Self::ToolCall),
            "tool_result" => Ok(Self::ToolResult),
            "file_read" => Ok(Self::FileRead),
            "patch_applied" => Ok(Self::PatchApplied),
            "verification_started" => Ok(Self::VerificationStarted),
            "verification_result" => Ok(Self::VerificationResult),
            "decision" => Ok(Self::Decision),
            "error" => Ok(Self::Error),
            "blocker" => Ok(Self::Blocker),
            "final_summary" => Ok(Self::FinalSummary),
            _ => Err(format!("unknown event kind: {value}")),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewEvent {
    pub task_id: Option<Uuid>,
    pub kind: EventKind,
    pub title: String,
    pub body: String,
    pub metadata: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    pub id: Uuid,
    pub task_id: Option<Uuid>,
    pub kind: EventKind,
    pub title: String,
    pub body: String,
    pub metadata: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub event: Event,
    pub snippet: String,
}

/// Token spend for a single event kind, read from event `metadata.tokens`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KindTokens {
    pub kind: EventKind,
    pub input: u64,
    pub output: u64,
}

/// Aggregated token spend for a task — the basis for measuring savings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenUsage {
    pub task_id: Option<Uuid>,
    pub input: u64,
    pub output: u64,
    pub by_kind: Vec<KindTokens>,
}

/// Whether a file still matches the digest recorded at its last `FileRead`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileChangeStatus {
    /// Digest matches the last recorded read — safe to skip re-reading.
    Unchanged,
    /// Digest differs from the last recorded read.
    Changed,
    /// No prior read recorded for this path.
    NeverRead,
    /// A read exists but no digest was supplied to compare against.
    Unknown,
}

impl FileChangeStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unchanged => "unchanged",
            Self::Changed => "changed",
            Self::NeverRead => "never-read",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Display for FileChangeStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileCheck {
    pub path: String,
    pub status: FileChangeStatus,
    pub last_digest: Option<String>,
    pub last_read_at: Option<DateTime<Utc>>,
}
