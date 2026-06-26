use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use hawness_core::{
    parse_git_numstat, BriefOptions, EventKind, EventStore, FileChangeStatus, FileCheck, FileStat,
    NewEvent, NewPatch, NewPatchFile, NewVerificationRun, PatchRecord, ProofCheck, ProofFreshness,
    ProofState, TokenUsage, VerificationStatus,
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
        #[arg(long)]
        input_tokens: Option<u64>,
        #[arg(long)]
        output_tokens: Option<u64>,
        /// File path this event concerns (recorded for `changed` lookups).
        #[arg(long)]
        path: Option<String>,
        /// Content digest of the file (recorded for `changed` lookups).
        #[arg(long)]
        digest: Option<String>,
    },
    Flight {
        #[arg(long, default_value_t = 20)]
        limit: usize,
        #[arg(long)]
        max_tokens: Option<usize>,
    },
    Search {
        query: String,
        #[arg(long, default_value_t = 10)]
        limit: usize,
        #[arg(long)]
        max_tokens: Option<usize>,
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
        /// Check whether the latest run for this exact command still proves the
        /// latest patch. Exits non-zero unless the proof is a fresh pass.
        #[arg(long)]
        check: Option<String>,
    },
    /// Build a compact, injectable context packet for the current task.
    Brief {
        #[arg(long)]
        task: Option<Uuid>,
        #[arg(long, value_enum, default_value_t = BriefFormat::Md)]
        format: BriefFormat,
        #[arg(long)]
        max_tokens: Option<usize>,
        #[arg(long, default_value_t = 5)]
        patches: usize,
        #[arg(long, default_value_t = 5)]
        events: usize,
        #[arg(long, default_value_t = 8)]
        files: usize,
    },
    /// Rank files by edit activity across recorded patches.
    Files {
        #[arg(long)]
        task: Option<Uuid>,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Aggregate token spend recorded in event metadata.
    Tokens {
        #[arg(long)]
        task: Option<Uuid>,
    },
    /// Has a file changed since its last recorded read? Exits non-zero unless
    /// the supplied digest matches (i.e. unless re-reading can be skipped).
    Changed {
        path: String,
        #[arg(long)]
        digest: Option<String>,
    },
}

#[derive(Debug, Clone, ValueEnum)]
enum BriefFormat {
    Md,
    Json,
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
            input_tokens,
            output_tokens,
            path,
            digest,
        } => {
            let event = store.record(NewEvent {
                task_id: task
                    .or(store.latest_task_id()?)
                    .or_else(|| Some(Uuid::new_v4())),
                kind: kind.into(),
                title,
                body,
                metadata: build_metadata(input_tokens, output_tokens, path, digest),
            })?;

            println!("recorded {} {}", event.kind, event.id);
            if let Some(task_id) = event.task_id {
                println!("task {}", task_id);
            }
        }
        Command::Flight { limit, max_tokens } => {
            let events = store.recent(limit)?;
            if events.is_empty() {
                println!("no events recorded");
                return Ok(());
            }

            // Build blocks newest-first so the budget keeps the most recent.
            let blocks: Vec<String> = events
                .iter()
                .map(|event| {
                    let task = event
                        .task_id
                        .map(|id| id.to_string())
                        .unwrap_or_else(|| "no-task".to_string());
                    let mut block = format!(
                        "- {} [{}] {}: {}",
                        event.created_at.to_rfc3339(),
                        task,
                        event.kind,
                        event.title
                    );
                    if !event.body.is_empty() {
                        block.push_str(&format!("\n  {}", event.body.replace('\n', " ")));
                    }
                    block
                })
                .collect();

            let (kept, truncated) = trim_to_budget(blocks, max_tokens);
            println!("recent flight events");
            if truncated {
                println!("(older events truncated to fit token budget)");
            }
            for block in kept.into_iter().rev() {
                println!("{block}");
            }
        }
        Command::Search {
            query,
            limit,
            max_tokens,
        } => {
            let mut blocks: Vec<String> = Vec::new();
            for hit in store.search(&query, limit)? {
                blocks.push(format!(
                    "[event] {} {}: {}\n  {}",
                    hit.event.kind,
                    hit.event.id,
                    hit.event.title,
                    hit.snippet.replace('\n', " ")
                ));
            }
            for (patch, snippet) in store.search_patches(&query, limit)? {
                blocks.push(format!(
                    "[patch] {}: {}\n  {}",
                    patch.id,
                    patch.summary,
                    snippet.replace('\n', " ")
                ));
            }
            for (run, snippet) in store.search_verifications(&query, limit)? {
                blocks.push(format!(
                    "[verify] {} {}: {}\n  {}",
                    run.status,
                    run.id,
                    run.command,
                    snippet.replace('\n', " ")
                ));
            }

            if blocks.is_empty() {
                println!("no matches");
                return Ok(());
            }

            let (kept, truncated) = trim_to_budget(blocks, max_tokens);
            for block in kept {
                println!("{block}");
            }
            if truncated {
                println!("(matches truncated to fit token budget)");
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
        Command::Proof { task, limit, check } => {
            if let Some(command) = check {
                let result = store.proof_check(task, &command)?;
                print_proof_check(&result);
                if result.freshness != ProofFreshness::FreshPass {
                    std::process::exit(1);
                }
            } else {
                let proof = store.proof_state(task, limit)?;
                print_proof_state(&proof);
            }
        }
        Command::Brief {
            task,
            format,
            max_tokens,
            patches,
            events,
            files,
        } => {
            let brief = store.build_brief(
                task,
                BriefOptions {
                    patch_limit: patches,
                    event_limit: events,
                    file_limit: files,
                    ..BriefOptions::default()
                },
            )?;
            match format {
                BriefFormat::Md => println!("{}", brief.to_markdown(max_tokens)),
                BriefFormat::Json => println!("{}", serde_json::to_string_pretty(&brief)?),
            }
        }
        Command::Files { task, limit } => {
            let stats = store.file_heatmap(task, limit)?;
            if stats.is_empty() {
                println!("no files recorded");
                return Ok(());
            }

            println!("file heatmap");
            for stat in stats {
                print_file_stat(&stat);
            }
        }
        Command::Tokens { task } => {
            let usage = store.token_usage(task)?;
            print_token_usage(&usage);
        }
        Command::Changed { path, digest } => {
            let check = store.check_file_change(&path, digest.as_deref())?;
            print_file_check(&check);
            if check.status != FileChangeStatus::Unchanged {
                std::process::exit(1);
            }
        }
    }

    Ok(())
}

fn build_metadata(
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    path: Option<String>,
    digest: Option<String>,
) -> serde_json::Value {
    let mut metadata = serde_json::Map::new();
    if input_tokens.is_some() || output_tokens.is_some() {
        metadata.insert(
            "tokens".to_string(),
            serde_json::json!({
                "input": input_tokens.unwrap_or(0),
                "output": output_tokens.unwrap_or(0),
            }),
        );
    }
    if let Some(path) = path {
        metadata.insert("path".to_string(), serde_json::json!(path));
    }
    if let Some(digest) = digest {
        metadata.insert("digest".to_string(), serde_json::json!(digest));
    }
    serde_json::Value::Object(metadata)
}

/// Keep blocks (in priority order) while their estimated tokens fit `budget`.
fn trim_to_budget(blocks: Vec<String>, max_tokens: Option<usize>) -> (Vec<String>, bool) {
    let Some(budget) = max_tokens else {
        return (blocks, false);
    };

    let mut used = 0;
    let mut kept = Vec::new();
    for block in blocks {
        let cost = hawness_core::estimate_tokens(&block);
        if used + cost > budget {
            return (kept, true);
        }
        used += cost;
        kept.push(block);
    }
    (kept, false)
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

fn print_token_usage(usage: &TokenUsage) {
    println!("token usage");
    match usage.task_id {
        Some(task_id) => println!("task: {}", task_id),
        None => println!("task: none"),
    }
    println!(
        "total: {} input, {} output, {} combined",
        usage.input,
        usage.output,
        usage.input + usage.output
    );

    if usage.by_kind.is_empty() {
        println!("no token metadata recorded");
        return;
    }

    println!("by kind:");
    for kind in &usage.by_kind {
        println!(
            "- {}: {} input, {} output",
            kind.kind, kind.input, kind.output
        );
    }
}

fn print_file_check(check: &FileCheck) {
    println!("file change: {}", check.path);
    println!("status: {}", check.status);
    if let Some(digest) = &check.last_digest {
        println!("last digest: {}", digest);
    }
    if let Some(read_at) = check.last_read_at {
        println!("last read at: {}", read_at.to_rfc3339());
    }

    let advice = match check.status {
        FileChangeStatus::Unchanged => "unchanged since last read — safe to skip",
        FileChangeStatus::Changed => "changed since last read — re-read",
        FileChangeStatus::NeverRead => "never read — read it",
        FileChangeStatus::Unknown => "pass --digest to confirm; re-read if unsure",
    };
    println!("advice: {advice}");
}

fn print_file_stat(stat: &FileStat) {
    println!(
        "- {} ({} edits, +{}/-{})",
        stat.path, stat.edits, stat.additions, stat.deletions
    );
}

fn print_proof_check(check: &ProofCheck) {
    println!("proof check: {}", check.command);
    match check.task_id {
        Some(task_id) => println!("task: {}", task_id),
        None => println!("task: none"),
    }
    println!("freshness: {}", check.freshness);

    match &check.last_run {
        Some(run) => println!(
            "last run: {} at {}",
            run.status,
            run.created_at.to_rfc3339()
        ),
        None => println!("last run: none"),
    }
    if let Some(patch_at) = check.latest_patch_at {
        println!("latest patch at: {}", patch_at.to_rfc3339());
    }

    let advice = match check.freshness {
        ProofFreshness::FreshPass => "safe to skip re-running",
        ProofFreshness::Stale => "stale — re-run before trusting",
        ProofFreshness::Failing => "failing — fix and re-run",
        ProofFreshness::NeverRun => "never run — run it",
    };
    println!("advice: {advice}");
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
