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

/// Aggregated edit activity for a single file across recorded patches.
///
/// Used by the file heatmap to tell an agent where the work is concentrated
/// without re-scanning the tree.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileStat {
    pub path: String,
    pub edits: u64,
    pub additions: u64,
    pub deletions: u64,
}

pub fn parse_git_numstat(input: &str) -> Result<Vec<NewPatchFile>, String> {
    input
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(parse_git_numstat_line)
        .collect()
}

fn parse_git_numstat_line(line: &str) -> Result<NewPatchFile, String> {
    let mut parts = line.splitn(3, '\t');
    let additions = parts
        .next()
        .ok_or_else(|| format!("invalid git numstat line: {line}"))?;
    let deletions = parts
        .next()
        .ok_or_else(|| format!("invalid git numstat line: {line}"))?;
    let path = parts
        .next()
        .ok_or_else(|| format!("invalid git numstat line: {line}"))?;

    Ok(NewPatchFile {
        path: path.to_string(),
        additions: parse_numstat_count(additions)?,
        deletions: parse_numstat_count(deletions)?,
    })
}

fn parse_numstat_count(value: &str) -> Result<u64, String> {
    if value == "-" {
        return Ok(0);
    }

    value
        .parse::<u64>()
        .map_err(|_| format!("invalid git numstat count: {value}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_git_numstat() {
        let files =
            parse_git_numstat("10\t2\tcrates/harness-core/src/store.rs\n").expect("parse numstat");

        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "crates/harness-core/src/store.rs");
        assert_eq!(files[0].additions, 10);
        assert_eq!(files[0].deletions, 2);
    }

    #[test]
    fn parses_binary_git_numstat() {
        let files = parse_git_numstat("-\t-\tassets/logo.png\n").expect("parse numstat");

        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "assets/logo.png");
        assert_eq!(files[0].additions, 0);
        assert_eq!(files[0].deletions, 0);
    }

    #[test]
    fn rejects_malformed_git_numstat() {
        let error = parse_git_numstat("10\tmissing-path\n").expect_err("reject numstat");

        assert!(error.contains("invalid git numstat line"));
    }

    #[test]
    fn empty_git_numstat_returns_no_files() {
        let files = parse_git_numstat("\n").expect("parse numstat");

        assert!(files.is_empty());
    }
}
