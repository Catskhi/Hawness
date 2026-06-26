use crate::{Event, FileStat, PatchRecord, ProofState, VerificationRun, VerificationStatus};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use uuid::Uuid;

/// How much of each section to pull when assembling a [`Brief`].
#[derive(Debug, Clone)]
pub struct BriefOptions {
    pub proof_limit: usize,
    pub patch_limit: usize,
    pub event_limit: usize,
    pub file_limit: usize,
}

impl Default for BriefOptions {
    fn default() -> Self {
        Self {
            proof_limit: 20,
            patch_limit: 5,
            event_limit: 5,
            file_limit: 8,
        }
    }
}

/// A compact, token-budgeted snapshot of a task's state that an agent injects
/// instead of re-exploring the repository.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Brief {
    pub task_id: Option<Uuid>,
    pub proof: ProofState,
    pub latest_patch_at: Option<DateTime<Utc>>,
    pub blockers: Vec<Event>,
    pub decisions: Vec<Event>,
    pub final_summary: Option<Event>,
    pub patches: Vec<PatchRecord>,
    pub files: Vec<FileStat>,
}

impl Brief {
    /// Render the brief as markdown, optionally trimming lower-priority
    /// sections to stay within `max_tokens` (proof is always kept).
    pub fn to_markdown(&self, max_tokens: Option<usize>) -> String {
        let task = self
            .task_id
            .map(|id| id.to_string())
            .unwrap_or_else(|| "none".to_string());

        let mut out = format!("# Brief — task {task}\n");
        out.push_str(&self.proof_section());

        // Lower-priority sections, most-important first.
        let sections = [
            self.blockers_section(),
            self.final_summary_section(),
            self.decisions_section(),
            self.patches_section(),
            self.files_section(),
        ];

        let mut truncated = false;
        for section in sections.into_iter().flatten() {
            match max_tokens {
                Some(budget) if estimate_tokens(&out) + estimate_tokens(&section) > budget => {
                    truncated = true;
                    break;
                }
                _ => out.push_str(&section),
            }
        }

        if truncated {
            out.push_str("\n_(truncated to fit token budget)_\n");
        }

        out
    }

    fn proof_section(&self) -> String {
        let mut s = String::from("\n## Proof\n");
        s.push_str(&format!(
            "{} passed, {} failed, {} skipped, {} unknown\n",
            self.proof.passed, self.proof.failed, self.proof.skipped, self.proof.unknown
        ));

        let status = if self.proof.runs.is_empty() {
            "no verification recorded"
        } else if self.proof.failed > 0 {
            "failing verification present"
        } else if self.proof.passed > 0 {
            "passing verification present"
        } else {
            "no passing verification"
        };
        s.push_str(&format!("status: {status}\n"));

        for run in self.latest_commands() {
            s.push_str(&format!(
                "- {} → {}{}\n",
                run.command,
                run.status,
                self.freshness_marker(run)
            ));
        }
        s
    }

    /// `(stale)` when a run predates the latest patch, `(fresh)` for an
    /// up-to-date pass — lets the agent see what it can skip re-running.
    fn freshness_marker(&self, run: &VerificationRun) -> &'static str {
        if self
            .latest_patch_at
            .is_some_and(|patch_at| run.created_at < patch_at)
        {
            " (stale)"
        } else if run.status == VerificationStatus::Passed {
            " (fresh)"
        } else {
            ""
        }
    }

    /// Latest status per distinct command (runs arrive newest-first).
    fn latest_commands(&self) -> Vec<&VerificationRun> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for run in &self.proof.runs {
            if seen.insert(run.command.as_str()) {
                out.push(run);
            }
        }
        out
    }

    fn blockers_section(&self) -> Option<String> {
        if self.blockers.is_empty() {
            return None;
        }
        let mut s = String::from("\n## Blockers\n");
        for event in &self.blockers {
            s.push_str(&format!("- {}\n", one_line(&event.title)));
            if !event.body.is_empty() {
                s.push_str(&format!("  {}\n", one_line(&event.body)));
            }
        }
        Some(s)
    }

    fn final_summary_section(&self) -> Option<String> {
        let event = self.final_summary.as_ref()?;
        let mut s = String::from("\n## Summary\n");
        s.push_str(&format!("{}\n", one_line(&event.title)));
        if !event.body.is_empty() {
            s.push_str(&format!("{}\n", one_line(&event.body)));
        }
        Some(s)
    }

    fn decisions_section(&self) -> Option<String> {
        if self.decisions.is_empty() {
            return None;
        }
        let mut s = String::from("\n## Decisions\n");
        for event in &self.decisions {
            s.push_str(&format!("- {}\n", one_line(&event.title)));
            if !event.body.is_empty() {
                s.push_str(&format!("  {}\n", one_line(&event.body)));
            }
        }
        Some(s)
    }

    fn patches_section(&self) -> Option<String> {
        if self.patches.is_empty() {
            return None;
        }
        let mut s = String::from("\n## Recent patches\n");
        for patch in &self.patches {
            s.push_str(&format!("- {}\n", one_line(&patch.summary)));
            let files = patch
                .files
                .iter()
                .map(|file| file.path.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            if !files.is_empty() {
                s.push_str(&format!("  files: {files}\n"));
            }
        }
        Some(s)
    }

    fn files_section(&self) -> Option<String> {
        if self.files.is_empty() {
            return None;
        }
        let mut s = String::from("\n## Files touched\n");
        for file in &self.files {
            s.push_str(&format!(
                "- {} ({} edits, +{}/-{})\n",
                file.path, file.edits, file.additions, file.deletions
            ));
        }
        Some(s)
    }
}

/// Rough token estimate (~4 chars per token) for budget trimming.
pub fn estimate_tokens(text: &str) -> usize {
    text.chars().count().div_ceil(4)
}

fn one_line(text: &str) -> String {
    text.replace('\n', " ").trim().to_string()
}
