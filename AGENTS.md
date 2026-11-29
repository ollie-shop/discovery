# AGENTS.md

Guidance for coding agents (Claude Code, Codex, Cursor, …) working **on** this repository.
(For using `discovery` *from* an agent, see `integrations/`.)

## What this is

`discovery` — an open-source Rust harness (CLI + TUI) that analyzes a digital experience via
data + browsing and outputs segment-targeted, sized, falsifiable hypotheses
(`report.json`). Read `docs/architecture.md` first; `docs/methodology.md` explains the
discovery loop the harness encodes.

## Layout

```
crates/discovery-core          domain model, report contract, events, tool contract, blackboard
crates/discovery-llm           LLM providers (anthropic, openai-compatible, claude-code, mock)
crates/discovery-integrations  MCP client, command runner, http, templating
crates/discovery-data          DuckDB canonical data model, sources, segmentation, stats, data tools
crates/discovery-browser       experience taster: Playwright MCP backend, browser + draft tools
crates/discovery-profile       profiles (TOML), knowledge packs (markdown), target resolution
crates/discovery-agent         agent loop + segment-first playbook engine + prompts + report
crates/discovery-tui           ratatui UI (live + replay)
crates/discovery-cli           `discovery` binary, app assembly, MCP server
profiles/                      open profiles (generic, commerce, files, posthog, plausible, …)
knowledge/                     open knowledge packs (methodology, heuristics, checkout design…)
integrations/                  Claude Code plugin, agent skill, Codex config
examples/                      demo shop + synthetic datasets
docs/                          architecture, methodology, data model, profiles, ADRs
```

## Workflow

- `main` is protected: no direct pushes, no force-pushes. Work on a branch (`feat/…`, `fix/…`,
  `docs/…`, `chore/…`) and open a pull request. The CI job `check` must pass to merge.
- Pull requests are squash-merged: the PR title becomes the commit subject on `main` and the
  description its body, so write both for `git log` (`fix: …`, `feat(browser): …`). Commits
  inside the branch can be as small and messy as you like. Branches are deleted on merge.
- CI runs fmt, clippy, the tests and an offline demo run, linking DuckDB's prebuilt library.
  The same locally, without the long DuckDB C++ build:

  ```bash
  export DUCKDB_DOWNLOAD_LIB=1
  cargo fmt --all --check
  cargo clippy --workspace --all-targets --no-default-features -- -D warnings
  cargo test --workspace --no-default-features
  ```

## Rules

- `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` must pass.
- `discovery-core` is the shared contract. Changing a public type there is a breaking change
  for every crate and for `report.json` consumers: bump `SCHEMA_VERSION` when the report
  shape changes and record an ADR.
- `discovery-agent` must not depend on data/browser/profile crates — pass tools in.
- Tools: describe *when* to call them; validate input with `parse_input`; return
  `ToolError` for model-recoverable failures; keep outputs small (truncate, save large
  payloads under the run dir and reference the path).
- Never put secrets, raw customer rows or PII in prompts, fixtures, snapshots or reports.
- Nothing proprietary in this repo: merchant names, store ids, private data schemas and
  closed knowledge belong in private profiles.
- Prefer small, composable modules; no `unwrap()` on I/O or user input outside tests.

## Running

```bash
cargo run -- doctor
cargo run -- data synth --out /tmp/shop-data
cargo run -- -t http://localhost:8080 -p commerce --data /tmp/shop-data -m mock/demo -n
```
