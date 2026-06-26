# Hawness

Rust-first local agent harness substrate.

Current MVP: **Agent Flight Recorder**. It records events, stores them in local SQLite, indexes them with FTS5, and exposes a small CLI for timeline/search.

## Commands

```bash
cargo run -p hawness -- init
cargo run -p hawness -- record --kind decision --title "Native extensions first" --body "MCP stays optional bridge, not core."
cargo run -p hawness -- flight
cargo run -p hawness -- search "MCP"
```

Default database path: `.harness/harness.db`.

## Token-saving tools

```bash
# Compact, injectable context packet for the current task (instead of re-exploring).
cargo run -p hawness -- brief
cargo run -p hawness -- brief --max-tokens 400      # trim lower-priority sections to fit
cargo run -p hawness -- brief --format json

# Is the latest run for a command still valid for the latest patch?
#   fresh-pass -> safe to skip re-running (exit 0); stale/never-run/failing -> exit 1
cargo run -p hawness -- proof --check "cargo test"

# Where is the work concentrated? Files ranked by edit activity.
cargo run -p hawness -- files

# Recall past work across events, patches and verification runs (one query).
cargo run -p hawness -- search "context packet" --max-tokens 300

# Measure the spend (record tokens on a turn, then aggregate).
cargo run -p hawness -- record --kind model-turn --title "plan" --input-tokens 1200 --output-tokens 300
cargo run -p hawness -- tokens

# Skip re-reading an unchanged file (record the digest on read, then check it).
cargo run -p hawness -- record --kind file-read --title "read store.rs" --path src/store.rs --digest <sha>
cargo run -p hawness -- changed src/store.rs --digest <sha>   # exit 0 if unchanged
```

`brief` answers "what is the state of this task" in one block: proof status (with a
`(fresh)`/`(stale)` marker per command), open blockers, key decisions, recent patches,
and the file heatmap — ordered by priority and budgeted by `--max-tokens` so the agent
injects it instead of re-reading the repo. `flight` and `search` also honor
`--max-tokens` to cap what the agent ingests.

## First Tool

`hawness flight` answers:

- what happened in current task
- what agent recorded
- what decisions/errors/verifications exist
- what can be searched later

Done: patch ledger, proof state, context packet builder (`brief`) with per-command
freshness, proof freshness (`proof --check`), file heatmap (`files`), unified search
(events + patches + verifications), token accounting (`tokens`), read deduplication
(`changed`), and `--max-tokens` budgets on `brief`/`flight`/`search`.

Next tools: task rollup, and an MCP bridge so an agent can call these in its loop.
