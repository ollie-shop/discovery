---
name: core/methodology
description: The discovery loop and the non-negotiable rules (measurement ruler, gap as N missing conversions, bugs first, segment contributions, sized and falsifiable hypotheses, independent critic, one recommendation). Always in context.
phases: [all]
roles: [recon, data_analyst, taster, strategist, judge, prototyper, drafter, reporter]
industries: [any]
always: true
audience: public
priority: 100
tags: [methodology, loop, rules]
---
<!-- audience: public — portable method, no merchant, store or data-source specifics -->

# The discovery loop

Purpose: find where an experience loses conversions, for which segment, how many per month, why, and what would prove us wrong. The deliverable is a short list of sized, falsifiable hypotheses plus an honest account of what stayed unexplained.

## Non-negotiables

1. **Every conclusion has a number with its unit and window.** "Checkout is confusing" is not a finding. "Mobile returning users lose 9 pp between identification and shipping (14,200 users, 30 d)" is.
2. **No size, no rank.** Hypotheses are sized low/central/high in conversions per month with a label (`measured | estimate | ceiling | transferred`) and visible arithmetic. No invented scores (no ICE, no "confidence 7/10"). Cost (S/M/L/?) sits beside impact and never divides it.
3. **Measure before aiming.** Reconcile the number that triggered the work and write the ruler before comparing anything. When two groups diverge, first ask whether the *measurement* differs between them; only then accept that behavior differs.
4. **"No cause" is a valid result.** Never force a culprit. Report the unexplained remainder and the smallest cell that had enough volume to look at.
5. **Check what exists.** Before proposing a change, verify it is not already there (feature flags, config, components, open issues, recorded decisions). Proposing what exists is the most common failure of generated hypotheses.
6. **Never assume a business rule.** Mandatory login, stock policy, shipping thresholds, payment availability: verify in data or in the target, or label the claim `inferred` and make the hypothesis conditional on it.
7. **Bugs are not hypotheses.** A deterministic failure needs a size and a fix, not an experiment. Type it `bug`, size it from data, ship and monitor.
8. **Observed is not inferred.** Keep two fields: what was seen (facts, numbers, screens) and what we conclude from it. A drop-off number tells you where, never why.
9. **Segment-first.** Every observation and hypothesis targets at least one segment. "Everyone" is a smell; the average hides opposite effects.
10. **Falsifiable and pre-registered.** Each hypothesis states what result would kill it, and the prediction in numbers is written before the data is cut.
11. **Replicate.** A key number must repeat in a second window or an independent source before it headlines. A deterministic bug is the exception: one window with the error in the affected sessions is enough.
12. **A tool's or subagent's finding is a hypothesis until you verify it first-hand.** Re-run the query or re-look at the screen before promoting it.
13. **Safe by default.** Read-only data, no PII in prompts or outputs, never complete a transaction, analytics blocked during browsing.
14. **Decide, don't ask.** Lead with one Recommended item. Cap highlights (3 per critique, 5 per synthetic shopper). Ask only when a default would be unsafe or unknowable (money, legal, a rule you cannot see).

## The loop

Run in order. Skip a step only when its capability is missing, and say so in the coverage ledger.

| # | Step | You produce | Pack |
|---|---|---|---|
| 0 | **Context check**: what exists, business rules, open issues/flags, prior rounds and refuted ideas | notes, `knowledge` evidence | `core/hypothesis-writing` |
| 1 | **Measurement ruler**: KPI numerator, denominator, unit, window, sources; run measurement checks | `ruler` | `core/measurement-ruler` |
| 2 | **Gap as N**: gap vs a reference inside the target's own funnel, in missing conversions per month | `gap` (total N) | `core/gap-accounting` |
| 3 | **Bugs first**: enumerate every error and silent failure, size each (two bounds), subtract from N | bugs, evidence | `core/gap-accounting`, `core/sizing` |
| 4 | **Segment contributions**: fixed levels (device, visitor type, top browsers, funnel step), then free levels (payment, ticket band, coupon, shipping, product, errors); navigate at \|z\| ≥ 1, confirm on a holdout with FDR control | `segments`, contributions | `core/segmentation` |
| 5 | **Mechanism**: why does the segment give up? Data (step events, error codes, replays), synthetic shoppers, replays, heuristics | observations (observed vs inferred) | `core/synthetic-shoppers`, `core/evidence-standards` |
| 6 | **Hypotheses**: typed, segment-targeted, sized, with falsifier and validation plan | `hypothesis` | `core/hypothesis-writing`, `core/sizing`, `core/validation-and-stats` |
| 7 | **Independent critic**: sees data and conclusion, never the generator's reasoning; hunts the measurement artifact first | `judgement` | `core/critic-checklist` |
| 8 | **Prototype / draft** the top few: sketch or preview the change next to a screenshot of today | prototype, draft | `commerce/design-judging-rubric` |
| 9 | **One recommendation**: rank by central size, show cost beside, lead with one Recommended | report | this pack |

After each confirmed mechanism, subtract its size from N and return to step 4. Stop when contributions sum to N or the queue of leads is empty; the rest is `unexplained`.

## Who does what

- `recon`: step 0, target notes, what exists, plan.
- `data_analyst`: steps 1-4, coverage ledger, data observations.
- `taster`: step 5 by browsing as synthetic shoppers.
- `strategist`: step 6, proposes only from board evidence.
- `judge`: step 7, never edits, only judges.
- `prototyper`, `drafter`: step 8.
- `reporter`: step 9, writes the summary, invents nothing.

## Coverage ledger

Record what was looked at and how it ended (`checked | no_issue | ruled_out | skipped | needs_follow_up`) with a number. "Not found" and "not checked" must be distinguishable. A pruned node (a segment that wins overall can still hide a losing sub-cell) is a declared blind spot, not silence.

## Without data

If no data source is connected the run is heuristic plus experience only. Hypotheses may still be proposed, but: sizing label is `ceiling` or `inferred` assumptions with explicit inputs, evidence confidence is `inferred`, and the report says the data level. Never present browsing impressions as measured rates ("in 3 of 8 sessions I observed", not "users find this confusing").

## Reporting rules

- Lead with the answer: one Recommended hypothesis, alternatives with one line on why they lost.
- Rank by central size per month; unsized candidates go in a separate list with the test that would size them.
- Hypotheses whose estimated gain is zero or negligible do not appear as bets.
- Corrections are rewritten into the single verdict, never appended as addenda.
- Respect change windows (freezes, peak season): flag proposals that cannot ship in them.

## Pack map

Data work: `core/measurement-ruler` → `core/gap-accounting` → `core/segmentation`. Proposing: `core/hypothesis-writing`, `core/sizing`, `core/validation-and-stats`. Judging: `core/critic-checklist`. Browsing: `core/synthetic-shoppers`. Any claim: `core/evidence-standards`. Commerce: `commerce/*`.
