---
name: core/evidence-standards
description: What counts as evidence - kinds, the confidence enum (verified_firsthand, verified_secondary, inferred, unknown), windows and replication, units, small excerpts, citing evidence ids, and the rules for observed vs inferred claims.
phases: [all]
roles: [recon, data_analyst, taster, strategist, judge, reporter]
industries: [any]
always: false
audience: public
priority: 80
tags: [evidence, confidence, citations, provenance]
---
<!-- audience: public — portable method, no merchant, store or data-source specifics -->

# Evidence standards

Every claim carries a source. Evidence is a record on the board (`E-001`...) that other records cite by id; observations (`O-...`) and hypotheses (`H-...`) must cite real ids.

## Evidence record

| Field | Rule |
|---|---|
| `kind` | `sql_query`, `metric`, `screenshot`, `page_snapshot`, `console_log`, `network_log`, `replay`, `quote`, `url`, `benchmark`, `knowledge`, `note` |
| `summary` | One or two sentences: what this proves. Every number carries its unit |
| `source` | The data source id or tool that produced it |
| `confidence` | closed set below |
| `window` | `YYYY-MM-DD..YYYY-MM-DD` of the data |
| `replicated_in` | A second window or independent source where the number was re-checked |
| `path` | File under the run directory for large results, screenshots, snapshots |
| `query` | The SQL/API call that produced it, so anyone can re-run |
| `data` | A **small** excerpt (a few rows); large results go to `path` |
| `url` | Public URL when relevant |

## Confidence (closed set)

- `verified_firsthand`: seen directly by this run: own query on the data, own browsing, own screenshot.
- `verified_secondary`: from a trusted secondary source: a profile benchmark, a platform report, a vendor dashboard. Name the source.
- `inferred`: reasoning from other evidence. Always the weaker claim, always labelled.
- `unknown`: source unclear. Do not build conclusions on it.

Confidence is about **how it was verified**, not how big the effect is. The 0-1 `confidence` on an observation means how sure we are it is real, not how large it is.

## Windows and replication

- State the window on every data-derived item. A number without a window is not evidence.
- A number that headlines must repeat in a second window (holdout days, earlier period) or an independent source. Record it in `replicated_in`. If it does not repeat, say so and demote it. A deterministic bug (an error code in the affected sessions) needs no second window.
- Mature days only; mark promo and holiday days.
- Two independent sources converging (orders and analytics) compensates for a small n; say which.

## Units

Always write the unit: `orders/month`, `users`, `sessions`, `pp` (percentage points), `%` (relative). Percentages need their base ("18% of 4,100 carts"). Currency needs its code. Do not mix users and sessions in one calculation. Do not report rounded rates that you then recombine; keep raw counts.

## Observed vs inferred

- **Observed**: counts, step counts, what a screenshot shows, what a console log says, what a replay timeline shows.
- **Inferred**: why. Label it and, when possible, name what would distinguish competing explanations.
- Qualitative sources (replays, interviews, reviews) support hypotheses; three replays showing the same hesitation is "3 of 8 recordings", not a rate.
- **"The user did not see X" is a layout claim, not a DOM claim.** Page text reconstructed from a replay proves content existed in the tree at an instant, not that it was visible: stylesheets are not applied and overlays can cover elements. Render the page or open the real player. A single instant does not prove absence; render several moments around the event.
- A subagent's or tool's finding is a hypothesis until you verify it first-hand.

## Small excerpts, no PII

Keep excerpts small and aggregate. Never store emails, names, phone numbers, tax ids, addresses, card fragments, tokens, gateway transaction ids or free-text error bodies. Select named columns, never whole property bags. Reference replays by id or link plus derived fields (url, status, error code, timing), never by input values. Reports contain aggregates and evidence excerpts only.

## Citing

- In `because`, in `observed`, in contributions: cite ids (`E-014`, `O-007`). The critic will check that the id says what you claim.
- In summaries, write the number with its unit and window, then the id.
- Knowledge evidence (`kind: knowledge`) cites the pack id (`core/sizing`) when a rule justifies a step; it does not prove a fact about the target.
- A benchmark of other stores is `kind: benchmark`, `verified_secondary` at best. A pattern every competitor shares is the market norm, not a candidate. A competitor that blocked the browser is recorded as blocked, never filled in from memory or search.

## Coverage entries

Evidence supports a coverage ledger: `area`, `status` (`checked | no_issue | ruled_out | skipped | needs_follow_up`), `conclusion`, `number`, `created_by`. "Checked, found nothing" has a number (the smallest cell with volume). "Skipped" has a reason.
