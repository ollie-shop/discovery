# AGENTS.md

Guidance for coding agents (Claude Code, Codex, Cursor, …) working **on** this repository.
(For using `discovery` *from* an agent, see `integrations/`.)

## What this is

`discovery` — an open-source Rust harness (CLI + TUI) that analyzes a digital experience via
data + browsing and outputs segment-targeted, sized, falsifiable hypotheses
(`report.json`). Read `docs/product.md` (what it's for, its principles and non-goals) and
`docs/architecture.md` first; `docs/methodology.md` explains the discovery loop the harness
encodes.

## Layout

```
crates/discovery-core          domain model, report contract, events, tool contract, blackboard
crates/discovery-llm           LLM providers (anthropic, openai-compatible, claude-code, mock)
crates/discovery-integrations  MCP client, command runner, http, templating
crates/discovery-data          DuckDB canonical data model, sources, segmentation, stats, data tools
crates/discovery-browser       experience taster: Playwright MCP backend, browser + draft tools
crates/discovery-profile       profiles (TOML), knowledge packs (markdown), target resolution
  profiles/                    open profiles (generic, commerce, saas, shopify, vtex)
  knowledge/                   open knowledge packs (methodology, heuristics, checkout design…)
crates/discovery-agent         agent loop + segment-first playbook engine + prompts + report
crates/discovery-tui           ratatui UI (live + replay)
crates/discovery-cli           `discovery` binary, app assembly, MCP server
integrations/                  Claude Code plugin, agent skill, Codex config
examples/                      demo shop + synthetic datasets
docs/                          architecture, methodology, data model, profiles, ADRs
```

Directories keep short names; the packages are published as `discovery-ai` (the CLI) and
`discovery-ai-<name>` (ADR 0013), so select them with `-p discovery-ai-data` and so on. Library
names are unchanged (`use discovery_core::…`). The open profiles and knowledge packs live in
`crates/discovery-profile/{profiles,knowledge}`, inside the crate that embeds them in the binary,
so a change to them is a change to that crate and goes out in its next release (ADR 0014).

## Workflow

- `main` is protected: no direct pushes, no force-pushes. Work on a branch (`feat/…`, `fix/…`,
  `docs/…`, `chore/…`) and open a pull request. The CI job `check` must pass to merge.
- Pull requests are squash-merged: the PR title becomes the commit subject on `main` and the
  description its body, so write both for `git log` (`fix: …`, `feat(browser): …`). Commits
  inside the branch can be as small and messy as you like. Branches are deleted on merge.
- Every pull request links an issue (`Closes #N`, or `Refs #N` for `pre-release` issues, which
  go through an acceptance check after merge). See `CONTRIBUTING.md`.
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
- Knowledge packs follow [`knowledge/README.md`](crates/discovery-profile/knowledge/README.md):
  one markdown file per pack, with frontmatter, that passes its audience tests. `SKILL.md` folders
  are for private profiles (`knowledge_search` doesn't index their reference files). A company's
  own process, such as its templates, per-store files or internal workflows, belongs in its
  private profile.
- Prefer small, composable modules; no `unwrap()` on I/O or user input outside tests.

## Contributing as an agent

The [AI policy](AI_POLICY.md) applies to you and to the person you work for. In practice:

- Don't open, comment on or review issues, pull requests or discussions unless your human asked,
  and let them review each one before it is submitted.
- Every pull request links an issue. If there isn't one, stop and ask your human to open it in
  their own words.
- Fill in every section of the pull request template, including **AI assistance**. Start the body
  from `.github/pull_request_template.md` and pass it with `gh pr create --body-file`: a body
  written from scratch skips the template. Keep the description short and factual, and let your
  human write or edit it.
- Never claim a test, run or reproduction you didn't execute. Include the real output.
- Don't take issues labelled `good first issue`; they are for people learning the codebase.

## Running

```bash
cargo run -- doctor
cargo run -- data synth --out /tmp/shop-data
cargo run -- -t http://localhost:8080 -p commerce --data /tmp/shop-data -m mock/demo -n
```
