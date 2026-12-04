# Methodology: segment-first, sized, falsifiable

`discovery` is a harness for one discipline: finding out where a digital experience loses conversions, for whom, how many per month, why, and what would prove us wrong. This document explains the discipline for humans. The same rules, in a form written for LLM agents, live in [`knowledge/`](../crates/discovery-profile/knowledge/README.md), starting with [`core/methodology`](../crates/discovery-profile/knowledge/core/methodology.md). The contracts that carry it are in [architecture.md](architecture.md) and `crates/discovery-core/src/model.rs`.

## 1. Why this way

Most optimization backlogs fail in the same four ways.

1. **They start from ideas, not from a gap.** "Add trust badges" has no size, so it ranks by whoever argues best.
2. **They average.** A store at parity can hide a mobile loss offset by desktop; a checkout that "converts at 3.4%" is several different checkouts. The average hides opposite effects, so every observation and hypothesis here targets a segment.
3. **They trust the ruler.** In practice most findings die at measurement, not statistics: an event that fires from a minicart, a purchase event that never fires for redirect payment methods, a tag manager that loads late in one arm, users counted twice, a split that changed mid-window. Before comparing anything we write down exactly what is being counted and test it.
4. **They cannot lose.** A hypothesis with no falsifier and no size can never be wrong, so it can never be learned from.

The method replaces these with five commitments:

- **Segment-first.** Who is in the experience, cut by fixed dimensions first, then free ones.
- **Sized.** Every hypothesis closes with a size: incremental conversions per month, low/central/high, with a label saying how the number was obtained (`measured`, `estimate`, `ceiling`, `transferred`) and the arithmetic written out. **No size, no rank.** There are no ICE/PIE/RICE scores and no "confidence 7/10": a number with no method behind it reads as measurement and is not one. Cost (hours, days, weeks) sits next to impact and never divides it.
- **Falsifiable.** Each hypothesis states what result would prove it wrong and carries a prediction in numbers written before the data is cut.
- **Honest.** "Observed" and "inferred" are separate fields. "No cause" is a valid result. The unexplained remainder is reported, not hidden.
- **Independently checked.** A critic that sees the data and the conclusion, but never the generator's reasoning, hunts for the measurement artifact first.

The goal is not to produce many ideas. It is to produce a few that survive, ranked by what they are worth, with a clear account of what was not explained.

## 2. The loop

```mermaid
flowchart TD
  A[0 Context check<br/>what exists, rules, history] --> B[1 Measurement ruler<br/>KPI, unit, window, checks]
  B -->|check fails| M[Measurement item<br/>verdicts blocked]
  B -->|pass| C[2 Gap as N missing conversions/month]
  C --> D[3 Bugs first<br/>size each, subtract from N]
  D --> E[4 Segment contributions<br/>fixed levels, then free levels]
  E --> F[5 Mechanism<br/>data, replays, synthetic shoppers]
  F -->|N not yet accounted| E
  F --> G[6 Sized, falsifiable hypotheses]
  G --> H[7 Independent critic]
  H -->|revise / reject| G
  H -->|accept| I[8 Prototype and draft]
  I --> J[9 One recommendation]
  J --> K[Human review marks]
  K -. calibrates prompts, checks, sizing .-> G
```

**0. Context check.** Before data: what exists on the target (flags, components, configuration), which business rules apply (mandatory login, stock policy, thresholds), what earlier rounds concluded, what was refuted. Generated hypotheses fail most often by proposing what already exists or by assuming a rule nobody verified.

**1. Measurement ruler.** Each KPI gets a numerator, denominator, unit (user, session, checkout session, order), window and sources, and a list of what the sources cannot see. Checks run next: reproduce the reported number, compare group shares with the configured split, measure event capture against the order system, test the cart event with an empty and a full cart, census contamination (bots, internal traffic, staging hosts, non-web channels). If a check fails in a way that changes the headline KPI, verdicts are blocked and the findings become `measurement` items.

**2. Gap as N.** Take the gap to a reference inside the target's own funnel (previous stable period, a control arm, the best sibling segment) and convert it to missing conversions per month: `N = (rate_ref - rate_target) x exposure x 30 / window_days`. Everything that follows is accounting against N.

**3. Bugs first.** Bugs are the cheapest wins and are not hypotheses: deterministic failures (error codes, a payment method at zero paid, a success screen on an unpaid order) need a size and a fix, not an experiment. Each gets two bounds: the paid-rate difference between sessions with and without the bug, and an upper bound from shoppers who hit it and never bought. Sized bugs are subtracted from N.

**4. Segment contributions.** The remainder of N is split down a tree. Fixed levels come first, in order: device, new vs returning, the target's top three browsers (fixed before looking), funnel step (anchored on arrival, split by an exact log identity). Free levels follow: payment method, ticket band, coupon, shipping type, user type, product, errors. Navigation is generous (a child opens at |z| >= 1 against its siblings), confirmation is strict (a holdout window, persistence across periods, Benjamini-Hochberg false discovery control at 10%). Personas and flow types (promo hunter, pickup-only, high-ticket) are *candidate generators*: each must be sized on the target's data and carries a falsifier. Pruned nodes are written down as blind spots.

**5. Mechanism.** A located, sized loss still needs a *why*. Evidence comes from step events and error codes, replays read as timelines, and synthetic shoppers: robot customers with profiles drawn from the target's real distributions, driving a real browser, never paying, never using real personal data, with analytics blocked. Findings are capped (five per robot), grouped by who owns the fix, and recorded as observed facts separate from inferred causes.

**6. Hypotheses.** The strategist proposes typed items (`bug`, `measurement`, `loss`, `experience`, `strategy`, `lever`) from board evidence only. Business levers carry break-even math: `net = m x dO - c x (E + dO)` and `break-even lift = c / (m - c)`, a lift a test must beat, never a verdict.

**7. Critic.** An independent judge runs ten checks (evidence backed, segment specific, sized, falsifiable, replicated, not already present, no unverified rules, correctly typed, measurement sound, non duplicate), writes down alternative explanations, and returns `accept`, `revise` or `reject`. If the work is solid it says so and invents no objection.

**8. Prototype and draft.** The top few hypotheses get a sketch, a component or a preview rendered next to a screenshot of today's screen. A functional gate and a six-pillar rubric judge the result, advisory only.

**9. One recommendation.** Rank by judge status then central size; show cost beside size; lead with one Recommended item; cap highlights; put sized-but-unmechanized and signal-but-unsized items in separate lists, each with the test that would resolve it. Decide, do not ask: questions that can be answered by reading are not questions.

After each confirmed mechanism, its size is subtracted from N and the queue reopens. The loop stops when contributions sum to N or the queue is empty; what remains is `unexplained`, and "we found nothing" is true only down to the smallest cell that had volume.

## 3. How harness phases map to the loop

| Phase | Role(s) | Loop steps | Produces |
|---|---|---|---|
| `recon` | `recon` | 0 | target notes, context check (what exists, business rules), plan |
| `data` | `data_analyst` | 1-4 | ruler and checks, segments, gap account (N), bug sizing, data observations, coverage |
| `taste` | `taster` x N in parallel | 5 | experience observations with screenshots, coverage |
| `hypothesize` | `strategist` | 6 | typed, sized, falsifiable hypotheses with validation plans |
| `judge` | `judge` | 7 | verdicts and checks; the harness ranks by central size and picks one recommended |
| `prototype` | `prototyper` x top K | 8 | CSS/JS/HTML sketches, components, draft manifests, recipes |
| `draft` | `drafter` | 8 | before/after screenshots, `DraftResult` |
| `report` | `reporter` + code | 9 | executive summary, `report.json`, `report.md` |

Phases are skipped when their capability is missing. No data source means a heuristic-plus-experience run (`DataLevel::None`): hypotheses may still be proposed, but sizes are `ceiling` with explicit assumptions and evidence confidence is `inferred`.

Knowledge packs deliver the method to each role: `core/methodology` and `core/critic-checklist` are always in context; the rest are searched and read on demand.

## 4. What is in `report.json`

`report.json` is the contract for any downstream agent or human (`discovery schema report` prints its JSON Schema).

| Field | Meaning |
|---|---|
| `run`, `target`, `data_coverage` | who ran what, against what, with how much data (`none`, `aggregates`, `behavioral`, `commerce`, `full`) |
| `summary`, `recommended` | executive summary and the single hypothesis to do first |
| `measurement` | KPI definitions (numerator, denominator, unit, window, sources), checks (`pass/warn/fail/skipped`), `verdicts_blocked` |
| `gap` | KPI, unit, reference, total N, contributions typed `bug | segment | step | measurement | unexplained`, arithmetic |
| `segments` | namespaced ids (`device:mobile`, `persona:promo_hunter`, `flow:pickup`, `cluster:3`), size, metrics, deltas, z-score, source, falsifier for persona-like |
| `observations` | `observed` and `inferred` kept apart, segments, journey step, severity, confidence, evidence ids |
| `evidence` | raw proof: kind, summary with units, source, `confidence` (`verified_firsthand | verified_secondary | inferred | unknown`), window, `replicated_in`, query, small excerpt |
| `coverage` | what was looked at and how it ended, so "not found" differs from "not checked" |
| `hypotheses` | see below; ranked accepted, then revise, then rejected, each by central size |
| `next_steps` | what to do after reading |

A hypothesis carries: `kind`; `statement` (if / then / because / for whom); `falsifier`; `category`; `segments` and `segment_path`; `journey_step`; `change` (summary, **current_state checked**, surfaces, implementation level, owner, hints, cost S/M/L/?); `sizing` (unit, low/central/high per month, optional value and share of revenue, label, reference, arithmetic, break-even lift and eligible volume for levers); `validation` (design, primary KPI, guardrails, prediction written before the cut, placebo segment, audience, MDE, sample size, duration); `evidence` and `references` (pack ids); `judgement` (verdict, ten checks, alternative explanations); optional `prototype` and `draft`; `review` (human mark); and a `status` lifecycle from `candidate` through `accepted`, `picked`, `testing`, to `won`, `lost` or `dropped`.

## 5. How human review closes the loop

Machine judges are advisory. In calibration, LLM design judges agreed with a human reviewer on only a minority of pairs, far below the 80% needed to act alone, and a first human review of generated hypotheses found about half worth testing. The failures were not ranking math. They were unproven assumptions and things that already existed.

So the harness is built to learn from people. `discovery review` lets a reviewer mark each hypothesis:

| Mark | Meaning | What it teaches |
|---|---|---|
| `would_test` | worth testing | the pattern to reinforce |
| `already_known` | exists, or the team knew | a missing context check |
| `too_small` | negligible | a sizing or suppression threshold |
| `wrong` | incorrect | usually an assumed business rule, a bug typed as a hypothesis, or a measurement artifact |

Marks are stored with a note on the hypothesis and become labelled data: they tune prompts, sharpen critic checks (each recurring failure is named in `core/critic-checklist`), set thresholds for "too small", and select golden cases for regression. A useful target for a run is that most of the top three are marked `would_test` and few are `wrong`. Every `wrong` and `already_known` note maps to a missing check, and that is where the next improvement goes.

## 6. Safety and discipline

Read-only data, ingestion-time PII scrubbing, aggregates only in outputs, no secrets in prompts. The browser never completes a transaction unless explicitly allowed, blocks analytics hosts by default and uses an isolated profile. Query costs are real: day filters, row caps and byte limits are part of the method. Proposals respect change windows (freezes, peak season). A finding from a subagent or tool is a hypothesis until verified first-hand.

## 7. What is open and what stays private

The harness is open core. The *method* is open; the *data and merchant knowledge* are not.

| Open (this repo) | Private (profiles) |
|---|---|
| The loop, non-negotiables, formulas, labels, statistics | Data adapters to a company's warehouse, analytics projects, error logs, schemas, store registries |
| Measurement trap catalog (by class, no merchant numbers) | Per-merchant business rules, personas, decisions of record, `checkout-context` style documents |
| Segmentation levels, candidate personas and flow types with falsifiers | Cross-store results, benchmarks, win/loss history, strategy library entries |
| Checkout heuristics, scenario matrix, lever economics, copy craft, design rubric | Closed analyses and golden eval cases; competitor intelligence |
| Report schema, validation design, critic checks, review marks | Implementation ladders and platform-specific draft/preview integrations |

Profiles add or override packs by name, bring data sources and tools through MCP servers, and can be closed source. Knowledge packs carry an `audience` marker (`public` or `internal`) so a copy cannot silently cross the line. See [`knowledge/README.md`](../crates/discovery-profile/knowledge/README.md) and ADR 0002 (open core profiles).

## 8. Vocabulary

| Term | Meaning |
|---|---|
| ruler | the definition of what is counted and the checks that guard it |
| gap, N | the shortfall against a reference, in missing conversions per month |
| contribution | the part of N attributed to a bug, segment, step, measurement artifact or nothing |
| segment | a population: dimension cut, persona, flow type or cluster |
| observation | a recorded fact plus, separately, an inference |
| hypothesis | a sized, falsifiable, segment-targeted proposal (or a typed bug/measurement item) |
| falsifier | the result that would prove it wrong |
| placebo segment | a segment where the mechanism predicts no effect |
| ceiling | an upper-bound size (the default label) |
| break-even lift | for a lever, the order lift needed to cover its cost: `c / (m - c)` |
| coverage | the ledger of what was checked and how it ended |

## 9. Credits

The method is derived from practitioner playbooks developed at **Ollie Shop**, an extensible-checkout company whose team practiced it by hand with Claude Code skills across live A/B programs: the measurement-first investigation method, contribution-tree and bug-track accounting, money-based sizing with break-even for levers, the independent-critic mandate, the synthetic-shopper protocol, the checkout design bar and the design-judging rubric, and the human review marks that exposed the failure modes the harness now guards against. Ollie open-sources the modus operandi to give it authority and invite criticism; data, cross-store results and merchant specifics stay closed in private profiles. The design is also indebted to the open conventions around pentest-style agent harnesses (specialized agents, extensible knowledge packs, structured findings) and to the public checkout research literature that the heuristics point at.
