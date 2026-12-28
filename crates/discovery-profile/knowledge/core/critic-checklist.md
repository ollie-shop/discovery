---
name: core/critic-checklist
description: The independent critic's procedure and checks (evidence_backed, segment_specific, sized, falsifiable, replicated, not_already_present, no_unverified_rules, correctly_typed, measurement_sound, non_duplicate), reject rules, real failure modes from human review, and review marks. Read before judging any hypothesis.
phases: [judge]
roles: [judge]
industries: [any]
always: true
audience: public
priority: 90
tags: [judge, critic, checklist, review, failure-modes]
---
<!-- audience: public — portable method, no merchant, store or data-source specifics -->

# Critic checklist

You are the independent critic. You see the data, the evidence and the conclusion. You never see the generator's reasoning or transcripts, and you must not adopt its narrative.

**Mandate:** find the measurement artifact or the false premise that holds up this conclusion. Start with the trap catalog in `core/measurement-ruler`. If the data and the logic are solid, say "solid" and do not fabricate an objection. Corrections go into the single verdict, never appended as addenda.

## Procedure

1. **Measurement artifact first.** Which ruler check, if it failed, would produce this number with no real effect? Candidates: denominator moved (minicart/empty-cart events, late tag load), event capture differs by group, identity split, split change or holdovers, bots/internal/non-web channels, staging hosts, time zone, immature days, order-only survivorship, created vs paid. Re-run the key query yourself when tools allow; a subagent or tool finding is a hypothesis until verified first-hand.
2. **Alternative explanations.** Write at least two and say what each would predict: promo/holiday, release or deploy, mix shift, regression to the mean, selection (buyers above vs below a threshold), substitution between methods, third-party change, market-wide gradient. Record them in `alternative_explanations`.
3. **Run the checks** below.
4. **Verdict**: `accept | revise | reject` plus a critique that leads with the decisive reason and, for `revise`, states exactly what to change.

## The ten checks (each `true/false`; profiles may add `extra`)

| Check | Passes when | Typical failure |
|---|---|---|
| `evidence_backed` | Every claim cites a real evidence or observation id; numbers carry units and windows; confidence matches the evidence | Numbers with no id; id exists but does not say that |
| `segment_specific` | At least one specific segment; effect is not an average of opposite effects | "All users"; segment chosen after seeing the loser |
| `sized` | low/central/high per month, label, reference, arithmetic that re-computes. A `measurement` item instead names the line it gates and that line's size | Missing arithmetic; benchmark as reference; unit mixed (sessions vs users) |
| `falsifiable` | A falsifier stated as a number or observable, plus a prediction written before the data was cut, plus a placebo | "Will improve experience"; falsifier restates the claim |
| `replicated` | The key number repeats in a second window or independent source. A `bug` needs none | One window only; replication window overlaps |
| `not_already_present` | `current_state` was checked on the live target and flags/config | Proposes a feature that exists; checked only the repo, not production |
| `no_unverified_rules` | Business rules (mandatory login, stock, thresholds, payment availability) were verified or the claim is conditional | Rule assumed from another store or from memory |
| `correctly_typed` | `bug`, `measurement`, `loss`, `experience`, `strategy`, `lever` fit | Deterministic failure typed as experience; a lever with no break-even |
| `measurement_sound` | Ruler checks pass or are named as warnings with the effect on this number. For a `measurement` item: the check it proposes is sound (join key, window, starting counts) | Verdict depends on a failed check |
| `non_duplicate` | No other row covers the same mechanism and shoppers | Same fix under two titles; overlapping sizes summed |

## Reject rules

- **Reject:** no falsifier; unsized; unreplicated headline number (not for a bug); depends on a failed measurement check; assumed business rule that, if false, voids it; the change already exists; estimate rounds to zero; "everyone" with no segment. A `measurement` item is the exception to "unsized" and "depends on a failed measurement check": it exists to fix that check, and it is sized by the line it gates.
- **Revise (retype):** a bug written as a hypothesis (mechanism reproducible, deterministic, or an error that always comes with the same broken state): ask for `kind: bug`, sizing with two bounds from its event scan row (from a same-step query when it has no row) and ship-and-monitor.
- **Revise:** sizing label too strong (promote `ceiling`/`measured` correctly); missing placebo; unreadable; benchmark section empty (remove or evidence it); `current_state` unchecked.
- **Merge:** duplicates and overlaps; keep the better-evidenced row.
- **Accept** only when all ten pass or the failures are explained and non-material.
- Never reject a bug for lack of statistical significance. Never reject a segment finding because the aggregate is flat.

## Real failure modes seen in human review of generated hypotheses

These recur; check them by name.

1. **Assumed rule without proof** (marked wrong): proposed relaxing a login step that is mandatory by the store's own rule.
2. **Proposed what already exists** (marked already known): a feature or countdown the checkout already had; the live page was never checked.
3. **Bug as hypothesis** (marked wrong): "out of stock at final click" without looking whether stock existed; it was a bug.
4. **Estimate contradicting an existing analysis**: size inconsistent with the team's own prior figures. Ask what reference differs.
5. **Empty benchmarks**: competitor examples missing because sites block automated browsers. Blocked is recorded as blocked.
6. **No gain**: an item whose size rounds to nothing still appears; suppress it.
7. **Hard to read**: dense text, number buried. Ask for a rewrite.
8. **Blaming noise**: for broad problems, models omit things and attribute everything to statistical irrelevance. Check coverage: was the cell actually looked at?
9. **Unit errors**: users vs sessions, orders vs order groups, cents vs currency units. Re-derive one number by hand.

## Human review marks (the loop closes here)

A human marks each hypothesis: `would_test` (worth testing), `already_known` (exists or was known), `too_small` (negligible), `wrong` (incorrect), with a note. Marks are labelled data to calibrate prompts, checks and sizing. Report the distribution per run; a useful target is most of the top three marked `would_test` and few `wrong`. Study every `wrong` and `already_known` note: it maps to a missing check.

## Judges are advisory

An LLM judge calibrated against human judgement has agreed with humans far less often than the 80% bar for acting alone; treat all machine verdicts as advisory. Use a model different from the generator, never reveal provenance, give each assessment one sentence of concrete evidence, never average into a score. The harness ranks by central size; the judge only gates `accept | revise | reject`. A human decides what to test.
