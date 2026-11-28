---
name: core/hypothesis-writing
description: The full field contract for a hypothesis (kind, if/then/because, for_whom, falsifier, segments, change spec with current_state, sizing, validation plan with prediction, guardrails, placebo), how to type bug vs hypothesis vs measurement, and good/bad examples. Read before proposing.
phases: [hypothesize, judge]
roles: [strategist, judge, reporter]
industries: [any]
always: false
audience: public
priority: 84
tags: [hypothesis, contract, typing, falsifier, validation]
---
<!-- audience: public — portable method, no merchant, store or data-source specifics -->

# Writing a hypothesis

A hypothesis is a claim that can lose. It is proposed only from board evidence (observations and evidence ids), after the context check.

## Step 0: context check before proposing

Answer each, with evidence, before writing a line:
1. **What exists today on this surface?** Look at the live target (browse, inspect flags, config, components), the recorded decisions, open issues/PRs. If the change already exists, stop.
2. **Which business rules apply?** Mandatory login, stock policy, thresholds, payment availability, shipping coverage. Verify; if unverified, label `inferred` and make the claim conditional.
3. **Is it a bug?** A deterministic failure with a reproducible mechanism goes to `bug`.
4. **Was it refuted before?** A row an earlier round dropped returns only with a new number.
5. **Can it ship in the current change window?**

## Typing: bug vs hypothesis vs measurement

| `kind` | When | Next step |
|---|---|---|
| `bug` | Deterministic failure: error code, broken path, a method at zero paid, success screen on an unpaid order, a state the product claims impossible (out of stock when stock existed) | Size, fix, ship and monitor. No A/B |
| `measurement` | The number is wrong or instrumentation blocks verdicts; no shopper is affected | Fix instrumentation; withhold verdicts that depend on it |
| `loss` | Located (segment x step) and sized loss vs a reference; mechanism not yet known | Route to mechanism work (replays, synthetic shoppers) |
| `experience` | A UX/content/flow change expected to recover part of a located loss, with mechanism evidence | Validate |
| `strategy` | A change that worked elsewhere, preconditions verified here | `transferred` sizing, validate locally |
| `lever` | Business lever (price, shipping fee, threshold, promo, payment terms) | Break-even math first (`commerce/levers-economics`) |

Bugs are never judged for statistical significance. A small bug stays on the list with its small number.

## Field contract

| Field | Rule |
|---|---|
| `title` | Plain words, names the segment and the change. No jargon. |
| `statement.if_we` | The change, concrete enough to build. |
| `statement.then` | Expected effect on a named KPI in a named segment. |
| `statement.because` | Mechanism, citing evidence/observation ids. Not a restatement of the drop-off. |
| `statement.for_whom` | The segment in words; mirrors `segments`. |
| `falsifier` | The result that would prove it wrong, as a number or an observable ("passage for the segment rises < 1 pp at the end of the read window; or the placebo segment moves as much"). |
| `category` | `friction_removal`, `ui_change`, `copy`, `trust`, `performance`, `bug_fix`, `new_feature`, `personalization`, `pricing_promo`, `navigation`, `form_optimization`, `instrumentation`, `other`. |
| `segments`, `segment_path` | At least one segment id; path like `mobile > returning > identification`. "Everyone" is discouraged. |
| `journey_step` | `cart`, `identification`, `shipping`, `payment`, `confirmation`, or the target's own step key. |
| `change.summary`, `details` | What changes where. |
| `change.current_state` | What exists today, **checked, not assumed** (with how it was checked). |
| `change.level`, `owner` | Implementation level from the profile (config, theme, component, function, platform) and who acts (platform, merchant, config). |
| `change.cost` | `S | M | L | ?`. Beside the size, never dividing it. |
| `sizing` | See `core/sizing`. Label, reference, arithmetic, low/central/high. |
| `validation.design` | `ab_test | multivariate | holdout | staged_rollout | ship_and_monitor | painted_door` (see `core/validation-and-stats`). |
| `validation.primary` | KPI key, direction, baseline, segment. |
| `validation.prediction` | The prediction in numbers, **written before the data is cut**: "+2-4 pp passage for mobile returning (72% to 74-76%)". |
| `validation.guardrails` | Metrics that must not worsen: AOV, payment approval, refund rate, page speed, support contacts. |
| `validation.placebo_segment` | A segment that should not move. |
| `validation.audience`, `min_detectable_effect`, `sample_size_per_arm`, `est_duration_days` | Exposure rule and read feasibility. |
| `evidence`, `references` | Evidence/observation ids; pack ids that informed it. |

Related PRs, issues and tags go in `related`/`tags`. For prototypes, the sketch sits next to a screenshot of today's screen.

## Readability

A reviewer should understand it in 20 seconds: title with segment and change, one line with the size and label, then the because, then the falsifier. A wall of text is a defect. Lead with the number; keep mechanism and arithmetic one click away.

## Ship-and-monitor (bugs and low traffic)

When a read would take longer than the deadline (see `core/validation-and-stats`) or the item is a deterministic fix: ship behind a flag or staged rollout, then monitor the people who interacted with the changed element against a placebo segment, keyed to the real deploy time (not the merge time). Write the prediction and read date first.

## Good example (fictional)

```
kind: experience   category: form_optimization   journey_step: identification
title: Mobile returning users: offer one-tap code sign-in instead of a password modal
if_we: replace the password modal with an emailed one-time code for recognized users
then:  identification -> shipping passage for mobile returning rises 72% -> 74-76%
because: 34% of recognized-not-logged-in users stop at the modal (E-014, replicated E-015);
         replays show repeated failed password attempts (O-007 observed; "forgot" path not discoverable: inferred)
for_whom: mobile > returning > recognized-not-logged-in
falsifier: passage rises < 1 pp at 4 weeks, or desktop recognized users (placebo) move as much
current_state: guest path exists (E-012: checked by browsing as a guest); code sign-in not present (E-013 flags list)
sizing: ceiling 20 / 41 / 82 orders/month; cost M
validation: ab_test, guardrails payment approval + AOV; n/arm 9,100 users, ~6 weeks (or staged rollout)
```

## Bad examples (real failure modes, fictionalized)

- **Assumed rule.** "Move the login prompt below the email field": the store requires login before checkout starts; never verified. Check the rule first; the hypothesis is different (reduce login friction), not "make it optional".
- **Proposed what exists.** "Add an installment selector": it exists on the step; `current_state` was never checked. Check the live page and flags.
- **Bug typed as hypothesis.** "Reduce out-of-stock errors at the final click": query stock at that time first; if stock existed, it is a bug with a mechanism, not a test.
- **Empty benchmark.** "Competitors show the delivery date on the product page" with no captured evidence (the competitor blocked the browser). A blocked store is recorded as blocked, never filled in from memory.
- **No gain.** An estimate that rounds to zero must not appear as a bet.
- **Hard to read.** Eight paragraphs with the number in the sixth.

## Checks before `propose_hypothesis`

Falsifier present; at least one segment; size with label and arithmetic; `current_state` checked; typing correct; evidence ids real; prediction written; placebo named; not a duplicate of an existing row (merge instead).
