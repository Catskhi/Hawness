use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use hawness_core::{
    parse_git_numstat, EventKind, EventStore, NewEvent, NewPatch, NewPatchFile, NewVerificationRun,
    PatchRecord, ProofState, VerificationStatus,
};
use std::{path::PathBuf, process::Command as ProcessCommand};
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
    Verify {
        #[command(subcommand)]
        command: VerifyCommand,
    },
    Patch {
        #[command(subcommand)]
        command: PatchCommand,
    },
    Proof {
        #[arg(long)]
        task: Option<Uuid>,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
}

#[derive(Debug, Subcommand)]
enum VerifyCommand {
    Record {
        #[arg(long)]
        command: String,
        #[arg(long, value_enum)]
        status: StatusArg,
        #[arg(long)]
        exit_code: Option<i32>,
        #[arg(long)]
        duration_ms: Option<u64>,
        #[arg(long, default_value = "")]
        summary: String,
        #[arg(long)]
        task: Option<Uuid>,
        #[arg(long)]
        patch: Option<Uuid>,
        #[arg(long)]
        latest_patch: bool,
    },
}

#[derive(Debug, Subcommand)]
enum PatchCommand {
    Record {
        #[arg(long)]
        summary: String,
        #[arg(long, default_value = "")]
        diff_stat: String,
        #[arg(long = "file")]
        files: Vec<String>,
        #[arg(long)]
        task: Option<Uuid>,
    },
    RecordGit {
        #[arg(long)]
        summary: String,
        #[arg(long)]
        staged: bool,
        #[arg(long)]
        task: Option<Uuid>,
    },
    List {
        #[arg(long)]
        task: Option<Uuid>,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    Show {
        id: Uuid,
    },
    LinkVerification {
        #[arg(long)]
        patch: Uuid,
        #[arg(long)]
        verification: Uuid,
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

#[derive(Debug, Clone, ValueEnum)]
enum StatusArg {
    Passed,
    Failed,
    Skipped,
    Unknown,
}

impl From<StatusArg> for VerificationStatus {
    fn from(value: StatusArg) -> Self {
        match value {
            StatusArg::Passed => Self::Passed,
            StatusArg::Failed => Self::Failed,
            StatusArg::Skipped => Self::Skipped,
            StatusArg::Unknown => Self::Unknown,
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
        Command::Verify { command } => match command {
            VerifyCommand::Record {
                command,
                status,
                exit_code,
                duration_ms,
                summary,
                task,
                patch,
                latest_patch,
            } => {
                if patch.is_some() && latest_patch {
                    anyhow::bail!("use --patch or --latest-patch, not both");
                }

                let task_id = task
                    .or(store.latest_task_id()?)
                    .or_else(|| Some(Uuid::new_v4()));
                let run = store.record_verification_run(NewVerificationRun {
                    task_id,
                    command,
                    status: status.into(),
                    exit_code,
                    duration_ms,
                    summary,
                })?;

                let patch_id = if latest_patch {
                    Some(
                        store
                            .latest_patch_id(task_id)?
                            .context("no latest patch found to link verification")?,
                    )
                } else {
                    patch
                };

                if let Some(patch_id) = patch_id {
                    store.link_patch_verification(patch_id, run.id)?;
                    println!("linked patch {}", patch_id);
                }

                println!("recorded verification {} {}", run.status, run.id);
                if let Some(task_id) = run.task_id {
                    println!("task {}", task_id);
                }
            }
        },
        Command::Patch { command } => match command {
            PatchCommand::Record {
                summary,
                diff_stat,
                files,
                task,
            } => {
                let patch = store.record_patch(NewPatch {
                    task_id: task
                        .or(store.latest_task_id()?)
                        .or_else(|| Some(Uuid::new_v4())),
                    summary,
                    diff_stat,
                    files: parse_patch_files(files)?,
                })?;

                println!("recorded patch {}", patch.id);
                if let Some(task_id) = patch.task_id {
                    println!("task {}", task_id);
                }
            }
            PatchCommand::RecordGit {
                summary,
                staged,
                task,
            } => {
                let patch = store.record_patch(git_patch(
                    summary,
                    staged,
                    task.or(store.latest_task_id()?)
                        .or_else(|| Some(Uuid::new_v4())),
                )?)?;

                println!("recorded patch {}", patch.id);
                if let Some(task_id) = patch.task_id {
                    println!("task {}", task_id);
                }
            }
            PatchCommand::List { task, limit } => {
                let patches = store.latest_patches(task, limit)?;
                if patches.is_empty() {
                    println!("no patches recorded");
                    return Ok(());
                }

                println!("patches");
                for patch in patches {
                    print_patch_summary(&patch);
                }
            }
            PatchCommand::Show { id } => {
                let Some(patch) = store.patch(id)? else {
                    println!("patch not found");
                    return Ok(());
                };
                print_patch(&patch);
            }
            PatchCommand::LinkVerification {
                patch,
                verification,
            } => {
                store.link_patch_verification(patch, verification)?;
                println!("linked patch {} to verification {}", patch, verification);
            }
        },
        Command::Proof { task, limit } => {
            let proof = store.proof_state(task, limit)?;
            print_proof_state(&proof);
        }
    }

    Ok(())
}

fn parse_patch_files(files: Vec<String>) -> Result<Vec<NewPatchFile>> {
    files
        .into_iter()
        .map(|value| {
            let mut parts = value.rsplitn(3, ':');
            let deletions = parts
                .next()
                .context("patch file must use path:additions:deletions")?
                .parse::<u64>()
                .context("invalid patch file deletions")?;
            let additions = parts
                .next()
                .context("patch file must use path:additions:deletions")?
                .parse::<u64>()
                .context("invalid patch file additions")?;
            let path = parts
                .next()
                .context("patch file must use path:additions:deletions")?
                .to_string();

            Ok(NewPatchFile {
                path,
                additions,
                deletions,
            })
        })
        .collect()
}

fn git_patch(summary: String, staged: bool, task_id: Option<Uuid>) -> Result<NewPatch> {
    let diff_stat = git_diff_output(staged, "--stat")?;
    let numstat = git_diff_output(staged, "--numstat")?;
    let files = parse_git_numstat(&numstat).map_err(anyhow::Error::msg)?;

    if files.is_empty() {
        anyhow::bail!("no git diff changes to record");
    }

    Ok(NewPatch {
        task_id,
        summary,
        diff_stat: diff_stat.trim().to_string(),
        files,
    })
}

fn git_diff_output(staged: bool, stat_arg: &str) -> Result<String> {
    let mut command = ProcessCommand::new("git");
    command.arg("diff");
    if staged {
        command.arg("--cached");
    }
    command.arg(stat_arg);

    let output = command.output().context("failed to run git diff")?;
    if !output.status.success() {
        anyhow::bail!(
            "git diff failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }

    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn print_patch_summary(patch: &PatchRecord) {
    let task = patch
        .task_id
        .map(|id| id.to_string())
        .unwrap_or_else(|| "no-task".to_string());
    println!("- {} [{}] {}", patch.id, task, patch.summary);
}

fn print_patch(patch: &PatchRecord) {
    print_patch_summary(patch);
    if !patch.diff_stat.is_empty() {
        println!("  {}", patch.diff_stat.replace('\n', " "));
    }
    if !patch.files.is_empty() {
        println!("  files:");
        for file in &patch.files {
            println!(
                "  - {} (+{}, -{})",
                file.path, file.additions, file.deletions
            );
        }
    }
}

fn print_proof_state(proof: &ProofState) {
    println!("proof state");
    match proof.task_id {
        Some(task_id) => println!("task: {}", task_id),
        None => println!("task: none"),
    }

    println!(
        "counts: {} passed, {} failed, {} skipped, {} unknown",
        proof.passed, proof.failed, proof.skipped, proof.unknown
    );

    if proof.runs.is_empty() {
        println!("status: no verification recorded");
        return;
    }

    println!("runs:");
    for run in &proof.runs {
        let exit_code = run
            .exit_code
            .map(|code| code.to_string())
            .unwrap_or_else(|| "no-exit".to_string());
        println!("- {} ({}) {}", run.command, exit_code, run.status);
        if !run.summary.is_empty() {
            println!("  {}", run.summary.replace('\n', " "));
        }
    }

    if proof.failed > 0 {
        println!("status: failing verification present");
    } else if proof.passed > 0 {
        println!("status: passing verification present");
    } else {
        println!("status: no passing verification");
    }
}
