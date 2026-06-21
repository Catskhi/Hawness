use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};
use hawness_core::{EventKind, EventStore, NewEvent};
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Debug, Parser)]
#[command(name = "hawness")]
#[command(about = "Local-first agent harness awareness layer")]
struct Cli {
    #[arg(long, default_value = ".harness/harness.db")]
    db: PathBuf,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    Init,
    Record {
        #[arg(long, value_enum)]
        kind: KindArg,
        #[arg(long)]
        title: String,
        #[arg(long, default_value = "")]
        body: String,
        #[arg(long)]
        task: Option<Uuid>,
    },
    Flight {
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    Search {
        query: String,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
}

#[derive(Debug, Clone, ValueEnum)]
enum KindArg {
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

impl From<KindArg> for EventKind {
    fn from(value: KindArg) -> Self {
        match value {
            KindArg::UserRequest => Self::UserRequest,
            KindArg::ModelTurn => Self::ModelTurn,
            KindArg::ToolCall => Self::ToolCall,
            KindArg::ToolResult => Self::ToolResult,
            KindArg::FileRead => Self::FileRead,
            KindArg::PatchApplied => Self::PatchApplied,
            KindArg::VerificationStarted => Self::VerificationStarted,
            KindArg::VerificationResult => Self::VerificationResult,
            KindArg::Decision => Self::Decision,
            KindArg::Error => Self::Error,
            KindArg::Blocker => Self::Blocker,
            KindArg::FinalSummary => Self::FinalSummary,
        }
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let store = EventStore::open(&cli.db)?;

    match cli.command {
        Command::Init => {
            println!("initialized {}", cli.db.display());
        }
        Command::Record {
            kind,
            title,
            body,
            task,
        } => {
            let event = store.record(NewEvent {
                task_id: task
                    .or(store.latest_task_id()?)
                    .or_else(|| Some(Uuid::new_v4())),
                kind: kind.into(),
                title,
                body,
                metadata: serde_json::json!({}),
            })?;

            println!("recorded {} {}", event.kind, event.id);
            if let Some(task_id) = event.task_id {
                println!("task {}", task_id);
            }
        }
        Command::Flight { limit } => {
            let events = store.recent(limit)?;
            if events.is_empty() {
                println!("no events recorded");
                return Ok(());
            }

            println!("recent flight events");
            for event in events.into_iter().rev() {
                let task = event
                    .task_id
                    .map(|id| id.to_string())
                    .unwrap_or_else(|| "no-task".to_string());
                println!(
                    "- {} [{}] {}: {}",
                    event.created_at.to_rfc3339(),
                    task,
                    event.kind,
                    event.title
                );
                if !event.body.is_empty() {
                    println!("  {}", event.body.replace('\n', " "));
                }
            }
        }
        Command::Search { query, limit } => {
            let hits = store.search(&query, limit)?;
            if hits.is_empty() {
                println!("no matches");
                return Ok(());
            }

            for hit in hits {
                println!("- {} {}: {}", hit.event.kind, hit.event.id, hit.event.title);
                println!("  {}", hit.snippet.replace('\n', " "));
            }
        }
    }

    Ok(())
}
