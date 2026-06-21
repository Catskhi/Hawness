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

## First Tool

`hawness flight` answers:

- what happened in current task
- what agent recorded
- what decisions/errors/verifications exist
- what can be searched later

Next tools: patch ledger, proof state, and context packet builder.
