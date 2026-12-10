---
name: discovery
description: Use when asked to analyze a website, checkout, storefront or web app experience to find improvement opportunities, conversion problems, friction, broken flows or A/B test ideas — or to read/implement a discovery report (report.json). Drives the `discovery` harness (CLI or MCP) or pilots its methodology with your own model.
---

# discovery — experience discovery skill

`discovery` is an open-source harness that analyzes a digital experience through **data**
and **browsing** and outputs **segment-targeted, sized, falsifiable hypotheses** in
`report.json`. You can use it in two ways.

## Mode A — delegate to the harness (preferred)

The harness runs its own agents (recon → data → synthetic shoppers → hypotheses → critic →
prototype/draft) with whatever LLM it is configured for.

- MCP (if the `discovery` server is connected): `discovery_run {target, profile?, goal?,
  phases?, data_dir?, sources?}` → `discovery_status {run_id}` until finished → `discovery_report
  {run_id, format: "json"|"md"}`. Other tools: `discovery_runs`, `discovery_profiles`,
  `discovery_knowledge_search`, `discovery_knowledge_read`, `discovery_data_query`,
  `discovery_schema`, `discovery_review`, and `discovery_profile_validate {profile}` /
  `discovery_profile_test {profile, target, data_dir?, sources?, range?}` to check a profile and
  what its data sources load (no model) before a run.
- CLI: `discovery run -t <target> -p <profile> -g "<goal>" -n` (headless; prints the report
  path), then read `<run>/report.json`. `discovery report latest --format md` prints the
  human report. `discovery doctor` diagnoses setup (LLM key, browser, node).

Targets: a URL, a host (`www.store.com`), an id a profile can resolve, or a local app
(`http://localhost:3000`). Profiles: `generic`, `commerce`, `saas`, `shopify`, `vtex`, or private
ones. Data: `--source posthog` / `--source plausible` (credentials from the environment) or
`--data DIR` with exported files, with any profile.

## Mode B — pilot the methodology yourself

When you must do the analysis with your own tools (no harness LLM), follow the same loop and
produce the same output shape. Read the methodology first:
`discovery knowledge show core/methodology` (or `discovery_knowledge_read {id:
"core/methodology"}`), then `core/measurement-ruler`, `core/gap-accounting`, `core/sizing`,
`core/hypothesis-writing`, `core/critic-checklist`, `core/synthetic-shoppers`.

The loop, in one breath:
1. **Context check** — what already exists on the target; business rules you verified
   (never assume one).
2. **Measurement ruler** — for each KPI: numerator, denominator, unit, window; run the
   trap checks. A failed check blocks verdicts.
3. **Gap → N** missing conversions vs a reference inside the target's own funnel.
4. **Bugs first** (size them: sessions with bug × paid-rate difference), then **segment
   contributions**: device → visitor type → top-3 browsers → funnel step, then free levels
   (payment, ticket band, coupon, shipping type, user type…). Navigate at |z| ≥ 1, confirm in
   a second window. "No cause" is a valid residual.
5. **Mechanism** — browse as synthetic shoppers (profile from real distributions + a trait:
   hurried / detail_checker / distrustful / price_sensitive), never pay, ≤5 findings each
   with screenshots.
6. **Hypotheses** — typed (bug | measurement | loss | experience | strategy | lever);
   "If we … then … because …"; falsifier; segments; size low/central/high per month with a
   label (measured | estimate | ceiling | transferred) and explicit arithmetic; cost S/M/L/?;
   validation plan (prediction, primary KPI, guardrails, placebo, sample size/duration).
7. **Critic** — independent pass that tries measurement artifacts and alternative
   explanations first; reject unsized or assumption-based items.
8. **One recommendation**, at most three highlights, the rest in the backlog.

Validate your output against `discovery schema report`.

## Reading a report

`report.json` top-level: `run`, `target`, `data_coverage`, `summary`, `recommended`,
`measurement` (ruler), `gap`, `segments`, `observations`, `hypotheses` (ranked),
`coverage`, `evidence`, `next_steps`. Each hypothesis carries `kind`, `statement`
(`if_we`, `then`, `because`, `for_whom`), `falsifier`, `segments`, `segment_path`,
`journey_step`, `change` (`current_state`, `surfaces`, `level`, `owner`,
`implementation_hints`, `cost`), `sizing`, `validation`, `evidence`, `judgement`,
`priority`, `prototype`, `draft`, `review`, `status`.

To implement one: bugs/measurement → fix directly; others → implement behind a flag or
experiment targeted at the hypothesis segments, keeping the primary KPI and guardrail
instrumentation intact.

## Safety

Read-only data access; no PII in prompts or outputs; never complete purchases or type real
payment/personal data while browsing.
