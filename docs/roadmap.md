# Roadmap

## v0.1 — MVP (this repo today)

| Module | Status | Notes |
|---|---|---|
| CLI + TUI + replay | ✅ | `discovery -t … -p …`, headless `-n`, `replay`, `report`, `review`, `doctor` |
| LLM layer | ✅ | anthropic, openai-compatible presets, claude-code headless, mock/demo |
| Profiles + knowledge packs | ✅ | TOML profiles with `extends`, markdown packs (Agent-Skills compatible), embedded builtins |
| Data analysis | ✅ | DuckDB canonical model; files / PostHog / Plausible / command / MCP / HTTP sources; segment tree, taxonomies, clusters, funnels, stats |
| Experience taster | ✅ | Playwright MCP, one isolated browser per synthetic shopper, transaction guard, evidence screenshots |
| Hypothesize + judge | ✅ | sized, falsifiable, typed hypotheses; independent critic; ranking by central size |
| Prototyping | ✅ (builtin) | CSS / JS / HTML sketch / recipe files per hypothesis; profile-provided prototypers via MCP |
| Draft mode | ✅ (builtin) | runtime CSS/JS injection with before/after screenshots; WebMCP mode experimental |
| Test (A/B) | ⏳ designed | `experiment` capability binding exists; launch/read not implemented |
| MCP server | ✅ | `discovery mcp` for Claude Code / Codex / any MCP client |
| Claude Code plugin + skill | ✅ | `/discovery`, `/discovery-implement`, `skills/discovery` |

## Known gaps in v0.1

- **A/B tests**: the `experiment` capability is designed, but launching and reading tests is
  not built (v0.3).
- **Judge revisions**: hypotheses the judge sends back for revision are not re-proposed and
  re-judged automatically ([#7](https://github.com/ollie-shop/discovery/issues/7)).
- **Data adapters**: the PostHog adapter is tested against a mock server only, not a real
  project ([#8](https://github.com/ollie-shop/discovery/issues/8)).
- **Run time**: the `claude-code` provider starts one `claude -p` process per turn with no cache
  reads, and the reporter phase is slow; use an API key for real runs
  ([#9](https://github.com/ollie-shop/discovery/issues/9)).

## v0.2 — quality loop

- **Evaluation harness** (the "LOOP" method): frozen fixture runs (synthetic shop + anonymized
  golden cases), deterministic checkers per phase (schema, sizing arithmetic, falsifier present,
  segments non-empty, evidence ids resolve), paired blind comparison between pipeline
  versions, `pass^3` stability, tokens beside quality.
- **Human review loop**: `discovery review` marks (would_test / already_known / too_small /
  wrong) stored per run and aggregated into calibration reports; feed "already known" items
  back as context ("check what exists") on the next run.
- **Coverage-driven planning**: the recon agent plans which segment × step cells to cover; the
  engine re-runs tasters on uncovered high-value cells.
- **Replication step** built in: every data observation re-checked in a second window
  automatically.
- **Resume** interrupted runs from `blackboard.json` + transcripts.

## v0.3 — test module

- `experiment` capability: create an experiment from an accepted hypothesis (audience =
  segment, primary KPI + guardrails from the validation plan), read results, write the outcome
  back (`won` / `lost`), and append to the profile's benchmarks ("what worked").
- Sequential testing / Bayesian readouts with guardrails; "ship as fix + monitor" reports for
  low-traffic targets.

## Later

- Native CDP browser backend (no Node dependency); session-replay sources (rrweb/PostHog
  replays → evidence); heatmaps; qualitative feedback sources.
- Playbooks as data (custom phase graphs per profile).
- Web viewer for runs (`discovery view`).
- More open profiles: GA4, BigQuery export, Shopify Analytics, Amplitude, Mixpanel.

## Private profiles

Closed profiles, such as Ollie's own, keep their roadmaps in their own repositories. Harness
changes they need land here like any other feature, through an issue.
