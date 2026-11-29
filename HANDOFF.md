# Handoff — discovery harness v0.1 (autonomous session, 2026-11-28)

Hi Bruno — this is where things stand after the session you left me with. Start here, then
`README.md` → `docs/architecture.md` → `docs/methodology.md`.

## TL;DR

- **`discovery` works end to end.** It is a Rust CLI + TUI (`discovery -t <target> -p <profile>`).
  It runs a segment-first playbook (recon → data → synthetic shoppers → hypotheses →
  independent judge → prototype → draft → report) and writes `report.json` (versioned
  contract) + `report.md`.
- **Models.** Any model works: Anthropic API, OpenAI-compatible (OpenRouter, DeepSeek, Gemini,
  Ollama…), **Claude Code headless** (`-m claude-code/…`, uses your `claude` login — no API key
  needed), and an offline `mock/demo` driver.
- **Modules.** The data module (DuckDB canonical model + PostHog/Plausible/files/command/MCP/HTTP
  sources), the experience taster (Playwright MCP, one isolated browser per shopper,
  transaction guard), prototyping (CSS/JS/HTML sketch/recipe) and draft mode (runtime injection
  with before/after screenshots) are implemented. **A/B test launch is designed, not built.**
- **Open core.** Harness + methodology + knowledge + 8 open profiles are Apache-2.0. The
  **closed `ollie` profile** lives in `private/ollie-profile/` (a separate git repo, ignored by
  the OSS repo) with private knowledge, store registry, PostHog/lake sources and Ollie
  conventions.
- **Integrations.** Claude Code plugin (`/discovery`, `/discovery-implement`, skill, MCP),
  `discovery mcp` server for Codex/any MCP client, and a harness-agnostic `SKILL.md`.
- **Repo state.** Two private GitHub repos (2026-11-29): `ollie-shop/discovery` (this repo,
  becomes public at launch) and `ollie-shop/discovery-profile-ollie` (`private/`, stays closed).

## Try it (2 minutes)

```bash
cargo build --release            # binary at target/release/discovery (first build ~5 min: DuckDB)
alias discovery=$PWD/target/release/discovery
discovery doctor

# offline: bundled demo shop + synthetic data with 5 planted issues + deterministic demo model
python3 -m http.server 8765 -d examples/demo-shop &
discovery -t http://localhost:8765 -p files --data examples/datasets/demo-shop -m mock/demo

# real model through your Claude Code login (no API key)
discovery -t http://localhost:8765 -p files --data examples/datasets/demo-shop \
  -m claude-code/claude-sonnet-5-5 --tasters 2 -g "Find where mobile shoppers lose orders"

# a real Ollie store (read-only browsing; PostHog needs POSTHOG_PERSONAL_API_KEY)
discovery -t www.tena.com.br -p private/ollie-profile -m claude-code/claude-sonnet-5-5

discovery replay latest          # re-watch any run in the TUI
discovery report latest          # print report.md
discovery review latest          # mark hypotheses: would_test / already_known / too_small / wrong
```

## What the research changed (please read)

I mined the internal skill repos, the Slack threads (André, Guilherme, Murilo, Fabiano),
the platform monorepo and PostHog (read-only). Notes are in `private/research/` (5 files,
~20k words). The parts that changed the design:

1. **No ICE/PIE scores.** The team explicitly bans invented scores. Hypotheses are **sized** in
   orders/month low–central–high (25/50/100% of the located gap) with a label
   (`measured | estimate | ceiling | transferred`) and the arithmetic shown. Cost (S/M/L/?) sits
   next to impact and never divides it. Ranking = judge verdict, then central size (ADR 0003).
2. **Measurement ruler first** (numerator/denominator/unit/window + trap checks). A failed check
   blocks verdicts.
3. **Gap → N missing orders**, decomposed into bugs first, then segment contributions, until
   they sum to N. "No cause" is a valid residual.
4. **Bugs are not hypotheses.** Every item has a `kind` (bug · measurement · loss · experience ·
   strategy · lever), a **falsifier**, a validation plan written before cutting data, and a
   "check what already exists" field. These address the three failure modes in Fabiano's
   round-1 review: an assumed store rule, a proposal that already existed, a bug treated as a
   hypothesis.
5. **Human review marks** (Testaria / Já sabíamos / Pequena / Errada) are part of the contract
   (`discovery review`), to calibrate the harness later.
6. **Your persona vocabulary** (promo hunter, pickup-only, high-value item…) isn't written down
   anywhere. The team segments by **dimensions** (device → new×returning → browser → step →
   payment/ticket band/coupon/shipping type). I support both: fixed/free dimensions plus personas
   and flow types as *candidate generators* that need a size and a falsifier.
7. **The synthetic taster already existed** (`/ollie-test-synthetic`: 24/27 findings real, 0 false
   alarms). The taste phase generalizes it: profiles from real distributions, a behavior trait,
   never pay, ≤5 findings each.
8. **Ollie draft mode already exists** (`?draft=on&webmcp=true`, `window.ollie`, WebMCP
   `push_component`…), but it only arms on localhost/`*.vercel.app` today. The Ollie profile
   turns WebMCP draft on for exactly those hosts (`-t <preview>/<storeId>/cart`). Production
   targets get CSS/JS injection. Vercel previews sit behind Vercel SSO: set
   `VERCEL_AUTOMATION_BYPASS_SECRET` (web project → Deployment Protection → Protection Bypass for
   Automation) and the browser sends it as a header, to the preview host only.

## Decisions I made for you (review these)

| Decision | Where | Why |
|---|---|---|
| Fixed phase playbook (not a free-form root agent like strix) | ADR 0004 | method adherence + comparable reports |
| Sizing instead of scores; `Hypothesis` contract shaped after the team's backlog row + Fabiano's JSON | ADR 0003, `crates/discovery-core/src/model.rs` | research |
| DuckDB canonical model, all tables optional, `DataLevel` adapts analysis | ADR 0006, `docs/data-model.md` | any source, SQL with guardrails |
| Playwright MCP (pinned 0.0.85) for the browser; needs Node | ADR 0007 | best LLM-friendly snapshots now; native CDP later |
| Profiles = TOML dirs + markdown + MCP servers; Ollie profile closed in `private/` | ADR 0002/0008 | open core |
| Knowledge packs = markdown + frontmatter, Agent-Skills compatible | ADR 0011 | team skills drop in |
| Append-only agent transcripts (cap images instead of trimming) | ADR 0010 | Opus 5.5 preserved thinking + caching |
| `claude-code` provider (shells out to `claude -p`) | ADR 0005 | zero-config for Claude Code users |
| Apache-2.0, vocabulary `hypothesis/segment/profile` (vs site's "rule/profile/signal") | ADR 0012 (accepted) | decided 2026-11-29 |
| Default model `anthropic/claude-opus-5-5` when a key exists, else `claude-code/…` | `discovery-llm` | |

## Validation done

- **Workspace:** `cargo fmt --check` clean, `cargo clippy --workspace --all-targets -D warnings`
  clean, **~275 tests passing**: unit tests, TestBackend TUI renders, a mock-server PostHog adapter,
  an MCP echo server, and an engine end-to-end run with the demo provider.
- **Browser e2e (gated):** Playwright MCP against the demo shop, desktop and mobile in parallel.
  All five planted issues are reproducible. The guard blocks "Place order" and card typing; the
  draft survives navigation.
- **Offline full run** (`-m mock/demo`, synthetic data, real browser): ~7 s, complete report.
- **Live full run with a real model.** `claude-code/claude-haiku-5-5`, 1 shopper: 37 min,
  $0.70. The report is committed at `examples/reports/demo-shop-haiku/`.
  - It found planted issue #4 (Safari bug) in the data **and** reproduced it in the browser. It
    typed it as a bug, sized it at 60–120–239 orders/month and recommended it first.
  - It found issue #1 (returning mobile login wall) as a 246/month segment loss. The judge asked
    for revision.
  - The judge rejected one hypothesis for a selection artifact it found with its own query.
  - The gap (N = 702) decomposed exactly, with a "no cause" residual.
  - Issues #2, #3 and #5 weren't reached with a single shopper.
  - **Bug found and fixed:** text-protocol tool calls with a missing closing brace became
    misleading "missing field" errors. The parser now repairs them and gives a clear error;
    committed after the run.
  - **Perf note:** the reporter phase took 13 of the 37 minutes on this provider, worth
    capping.
- **Ollie profile dry run** (`-t www.tena.com.br -p private/ollie-profile -m mock/demo`): the
  registry resolved store id + VTEX account + currency, and the browser reached the real store
  read-only. PostHog warned (no key) as expected.

## Known gaps / next steps (in order)

1. **Test module** (A/B launch/read) — designed as the `experiment` capability, not built. For
   Ollie it needs an experiments endpoint in the admin API (starting one is staff-only today).
2. **Evaluation loop** — golden cases (anonymized WWG/Animale-style studies), deterministic
   per-phase checkers, paired comparisons (the "LOOP" method). Planned in `docs/roadmap.md`.
3. **Judge "revise" loop** — revised items are not re-proposed and re-judged automatically.
4. **PostHog adapter** tested against a mock server only. Run it once with a real key on a
   small store with `--range 7d` (it caps at `max_rows`).
5. **claude-code provider is slow** (one `claude -p` process per turn, no cache reads). Fine for
   trying it; use an API key for real runs.
6. Open-source polish before publishing: CI workflow, release binaries/installer, crates.io
   naming (`discovery` is likely taken), a demo GIF of the TUI, a CONTRIBUTING.md.

## Decided on 2026-11-29

- **Vocabulary**: keep the open-source contract (`hypothesis/segment/profile`). ADR 0012 accepted.
- **Store registry**: PostHog is the source for now. `registry.toml` is a PostHog snapshot, and
  `resolve-target` asks PostHog live (host ↔ store_id) for anything missing when
  `POSTHOG_PERSONAL_API_KEY` is set. The platform DB stays the authority for later.
- **Data access / harness identity**: later, through a data lake exposed by download, MCP or REST.
- **Draft mode**: `*.vercel.app` previews arm it (`?draft=on`). The profile uses WebMCP there and
  injection on production (see 8 above).
- **Experiments API**: yes, but postponed.
- **Repos**: two private repos in `ollie-shop` (see TL;DR).

## Still open

1. **`customerEmail` on every PostHog event** (seen again on 2026-11-29): fix at the source. The
   profile allowlists properties so it never enters the harness.
2. **"Paid" definition and denominators**: `isCompleted` vs the lake's effective status;
   GA4 users vs proxy visitors. Which ruler should the Ollie profile use by default?
3. **Draft mode on production**: when will the signed, store-scoped token gate land?
4. **VTEX session on `*.vercel.app`**: does a real store's cart/session work on a preview host?
   Needs the bypass secret to check.

More detailed open questions are in each `private/research/*.md` and in
`private/ollie-profile/README.md`.

## Process notes

- I hit the 5-hour usage limit twice; agents were resumed when it reset. To stretch usage, the
  TUI, profile, knowledge and Ollie-profile agents ran on Sonnet 5.5. The rest ran on Opus 5.5.
- Every agent worked in its own crate with its own target dir; I integrated and committed. Each
  commit is a coherent area (see `git log`).
