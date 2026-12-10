<div align="center">

# discovery

[![Status: alpha](https://img.shields.io/badge/status-alpha-orange)](#status-alpha)

**An open-source harness for experience discovery.**
Point it at a checkout, a storefront or any web app. It reads the data, browses like your
real shoppers, and hands you **segment-targeted, sized, falsifiable hypotheses** — ready for a
test, a human, or another agent.

`discovery -t www.your-store.com -p commerce`

[Product](docs/product.md) · [Methodology](docs/methodology.md) · [Architecture](docs/architecture.md) · [Profiles](docs/profiles.md) · [Data model](docs/data-model.md) · [Claude Code plugin](integrations/claude-code) · [ADRs](docs/adr)

</div>

![discovery's TUI replaying a real run on the demo shop: recon, a data analyst querying 8,000 sessions, a mobile Safari synthetic shopper walking the checkout, then the run summary recommending a Safari bug fix sized at 60–120–239 orders per month](docs/demo.gif)

<sub>A real 37-minute run (Claude Haiku 5.5 through Claude Code, $0.70) replayed at 10×:
`discovery replay examples/reports/demo-shop-haiku --speed 10`.</sub>

---

## Status: alpha

discovery 0.1 is an alpha. It runs end to end, but it is early:

- **Things will change:** the `report.json` schema (versioned by `SCHEMA_VERSION`;
  `discovery schema report` prints the current one), CLI flags, the profile and knowledge-pack
  formats, and defaults such as which phases run.
- **The analysis can be wrong.** Treat hypotheses as leads that need human review, not as
  findings. Mark them with `discovery review` (would_test / already_known / too_small / wrong):
  the marks are stored with the run, and they help us calibrate the harness.

`discovery --version`, `discovery doctor`, the TUI header and the `report.md` footer all carry
the label.

## Why

Most conversion advice is one-size-fits-all ("simplify your checkout"). Real wins come from
small changes aimed at **specific segments** — returning mobile shoppers hitting a login wall,
pickup-only buyers who can't find the pickup option, promo hunters whose coupon error wipes the
payment form — **sized** in conversions per month and **tested fast**.

`discovery` encodes the loop practitioners actually run, so an agent can do the heavy lifting:

```text
context check → measurement ruler → gap = N missing conversions → bugs first
   → segment contributions → mechanism (data + synthetic shoppers) → sized hypotheses
   → independent critic → prototype / draft preview → one recommendation
```

## What you get

A run produces `report.json` (a versioned contract — `discovery schema report`) and a
readable `report.md`:

- **Measurement ruler** — numerator / denominator / unit / window per KPI, plus trap checks.
  No ruler, no verdict.
- **Gap account** — the gap as *N missing conversions per month*, decomposed into bugs and
  segment contributions. "No cause" is a valid residual.
- **Segments** — dimension tree (device → visitor type → browser → step → payment, ticket band…),
  personas and flow types as candidate generators, data-driven clusters.
- **Hypotheses**, each with:
  - `kind`: bug · measurement · loss · experience · strategy · lever (bugs are fixes, not experiments)
  - *If we … then … because …*, a **falsifier**, the target segments
  - **size**: low / central / high conversions per month, labelled measured · estimate · ceiling · transferred, with the arithmetic
  - **cost** (S/M/L) shown next to impact — never dividing it
  - a **validation plan** written before cutting data (prediction, primary KPI, guardrails, placebo, sample size)
  - an **independent judge** verdict, and optionally a prototype and a before/after draft preview
- **Coverage ledger** — what was checked and how it ended, so "not found" ≠ "not looked".

See a real one: [`examples/reports/demo-shop-haiku/report.md`](examples/reports/demo-shop-haiku/report.md)
(the cheapest Claude model, through Claude Code, on the bundled demo shop).

## Install

> [!WARNING]
> **Alpha: there's no stable release yet.** Until `0.1.0`, every release is a release candidate,
> and GitHub's `latest` links below skip those (they return 404). Copy the install command from
> the newest release candidate on the [releases page](https://github.com/ollie-shop/discovery/releases)
> instead, or use the `cargo install` line, which already picks release candidates.

macOS and Linux:

```bash
curl -LsSf https://github.com/ollie-shop/discovery/releases/latest/download/discovery-ai-installer.sh | sh
```

Windows (PowerShell):

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/ollie-shop/discovery/releases/latest/download/discovery-ai-installer.ps1 | iex"
```

The installers put `discovery` in `~/.local/bin`. With Rust, `cargo install discovery-ai --locked
--version '^0.1.0-rc'` works too: the version range takes the newest release candidate, which
cargo skips otherwise. It compiles DuckDB from source (a few minutes).
Binaries and checksums for every release are on the
[releases page](https://github.com/ollie-shop/discovery/releases).

The synthetic shoppers drive Google Chrome through Playwright MCP. You don't install Node or
Playwright: the first run (or `discovery doctor`) downloads a pinned `playwright-core` (about
3 MB) into your cache folder and runs it on your `node` when it is version 20 or later, or on a
pinned Node.js (about 50 MB more) when it isn't. Downloads are checked against hashes built into
`discovery` before anything is unpacked. No Chrome, for example in a Linux container? Run
`discovery browser install` to add Playwright's Chromium (about 150 MB; `--with-deps` also
installs its system libraries on Linux).

To turn automatic downloads off, set `DISCOVERY_BROWSER_AUTO_DOWNLOAD=0` or add this to
`~/.config/discovery/config.toml` (`~/Library/Application Support/shop.ollie.discovery/config.toml`
on macOS):

```toml
[browser]
auto_download = false
```

Runs then use what is already installed and say what is missing; `discovery browser install`
still downloads when you run it. `discovery doctor` shows which Node and Playwright a run uses.

## Quick start

```bash
# check your setup (LLM, browser runtime, Chrome); downloads the pinned runtime once
discovery doctor

# offline demo: the demo shop and synthetic data from this repo + a deterministic demo model
git clone --depth 1 https://github.com/ollie-shop/discovery && cd discovery
python3 -m http.server 8080 -d examples/demo-shop &
discovery -t http://localhost:8080 -p commerce --data examples/datasets/demo-shop -m mock/demo

# real run with your own key
export ANTHROPIC_API_KEY=...                  # or OPENAI_API_KEY, OPENROUTER_API_KEY, …
discovery -t https://www.example-store.com -p commerce -g "why do mobile users drop at payment?"

# add your analytics: POSTHOG_PROJECT_ID + POSTHOG_PERSONAL_API_KEY, or PLAUSIBLE_API_KEY
discovery -t https://www.example-store.com -p vtex --source posthog
```

No API key but you use Claude Code? `-m claude-code/claude-opus-5-5` runs the agents through
your local `claude` login (or `CLAUDE_CODE_OAUTH_TOKEN` from `claude setup-token`).

Working on discovery itself? Build from source with the
[development quick start](CONTRIBUTING.md#development-quick-start).

## How it works

```text
            ┌──────── profile (TOML + markdown + MCP servers) ────────┐
--target ──▶│ resolve target · data sources · knowledge · taxonomies │
            └───────────────────────────┬─────────────────────────────┘
                                        ▼
        DuckDB workspace (canonical model: sessions, events, conversions, errors, …)
                                        ▼
  recon ─▶ data analyst ─▶ synthetic shoppers ×N (parallel browsers) ─▶ strategist ─▶ judge
                                                         ─▶ prototyper ─▶ drafter ─▶ report
                 all agents write typed findings to a shared blackboard; every step is an event
```

- **Your model.** `anthropic/…`, `openai/…`, `openrouter/…`, `deepseek/…`, `ollama/…`,
  `gemini/…`, `claude-code/…`, `mock/demo`.
- **Your data.** PostHog and Plausible (`--source`), files (CSV/JSON/Parquet, `--data DIR`),
  any warehouse via a command, or any system via an MCP server — mapped into one
  [canonical data model](docs/data-model.md). PII is scrubbed at ingestion.
- **Your experience.** A Playwright-driven browser per synthetic shopper, mobile or desktop,
  with a transaction guard: it never places orders or types payment data.
- **Your knowledge.** Markdown knowledge packs (Agent-Skills compatible) for methodology,
  checkout heuristics, scenarios, copy, design judging — extend or override them per profile.
- **A TUI** that shows every agent, tool call and finding live — and `discovery replay` for any
  past run.

## Profiles: the extension point

A profile is a directory that plugs a platform or a company into the harness — no recompiling:

```toml
[profile]
name = "my-store"
extends = ["commerce"]

[[data.sources]]                # credentials from POSTHOG_* env vars, events from the target's hosts
type = "posthog"
id = "posthog"

[mcp.servers.catalog]           # anything proprietary, in any language
command = "./bin/catalog-mcp"
```

Bundled: `generic`, `commerce`, `saas`, `shopify`, `vtex`. A profile describes the experience;
data comes from `--source`, `--data DIR` or the profile's own `[[data.sources]]`.
Write your own in minutes: `discovery profiles new my-store`. See [docs/profiles.md](docs/profiles.md).

**Open core.** The harness, data model, methodology and knowledge are open (Apache-2.0).
Proprietary data and know-how live in private profiles — Ollie's own profile adds cross-store
results, a component catalog, design principles and no-deploy draft previews on Ollie checkouts.

## Use it from your agent

- **Claude Code:** `/plugin marketplace add ollie-shop/discovery` → `/plugin install discovery@discovery`
  → `/discovery www.store.com commerce "why do returning users drop?"` and
  `/discovery-implement H-003`.
- **Any MCP client** (Codex, Cursor, Claude Desktop…): `discovery mcp`.
- **Any agent with skills:** [`integrations/skills/discovery/SKILL.md`](integrations/skills/discovery/SKILL.md).
- **CI / scripts:** `discovery run -t … -n` prints progress lines and writes `report.json`.

## Commands

```text
discovery -t <target> [-p profile] [-g goal]     run (interactive TUI; -n for headless)
discovery replay [run|latest]                     replay a run in the TUI
discovery report [run|latest] [--format md|json]  print a report
discovery review [run|latest]                     mark hypotheses: would_test / already_known / too_small / wrong
discovery profiles list|show|validate|new
discovery knowledge list|show|search
discovery data synth|import|query
discovery schema report|profile
discovery doctor
discovery browser install [--with-deps]          Node/Playwright now; Chromium if Chrome is missing
discovery mcp
```

## Status

v0.1 — working MVP: data, taste, hypothesize, judge, prototype and draft phases; A/B test
launch is designed (experiment capability) but not implemented yet. See
[docs/roadmap.md](docs/roadmap.md).

## Contributing

Contributions are welcome, especially profiles and knowledge packs. Every pull request starts
from an issue: read [CONTRIBUTING.md](CONTRIBUTING.md) and the [AI policy](AI_POLICY.md) first.
Ideas and questions go to [Discussions](https://github.com/ollie-shop/discovery/discussions).

## Credits

Built by [Ollie](https://ollie.shop/discovery-ai). The methodology is derived from practitioner
playbooks used to run checkout experiments for large retailers. Inspired by
[strix](https://github.com/usestrix/strix)'s take on agent harnesses.

Licensed under [Apache-2.0](LICENSE).
