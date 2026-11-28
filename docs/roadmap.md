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

## Ollie profile (private) track

- Target resolution: store UUID ↔ host ↔ VTEX account registry (needs an authoritative
  list); scraping fallback.
- Data: PostHog (store-scoped, allowlisted properties), order lake (paid orders as the
  numerator), error logs; measurement checks for known traps.
- Knowledge: platform extension points (slots, components, flags, versions), event dictionary,
  store context files, cross-store "what worked" library.
- Draft: Ollie draft mode / WebMCP tools once gated tokens allow it on production hosts;
  store-version clones as the full-fidelity preview.
- Experiment: version / flag experiments through an admin API endpoint.
