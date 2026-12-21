---
name: core/gap-accounting
description: Turn a gap into N missing conversions per month and decompose it into contributions (bugs, segments, steps, measurement, unexplained) until they sum to N. Reference choice, bug sizing, log-split of steps, stop rule, worked example.
phases: [data, hypothesize, judge]
roles: [data_analyst, strategist, judge]
industries: [any]
always: false
audience: public
priority: 88
tags: [gap, accounting, contribution-tree, bugs, sizing]
---
<!-- audience: public — portable method, no merchant, store or data-source specifics -->

# Gap accounting

Convert "we convert worse" into a count: **N conversions per month are missing**, then account for N until the contributions add up. This keeps analysis honest: every cause arrives with a size, and the remainder is named.

## 1. Pick the reference (inside the target's own funnel)

Preferred, in order:
1. **Previous stable period** of the same regime (dated drop). Baseline of at least 7-10 stable days; never 1-2 good days.
2. **Control arm** of a running split, when one exists.
3. **Best sibling segment** (desktop vs mobile, logged-in vs guest, band above vs band below).
4. A **before/after** around a dated change, with a placebo segment.

Avoid external benchmarks as the reference: they differ in audience, mix and measurement. Use them to suggest candidates, never to size. A reference that will cease to exist (a temporary control) is a poor base for a lasting backlog.

**When the goal names a reference that is not loaded** (a sibling store, a competitor, last year) the question is not answered by one of the references above. Say in the first line of the summary that the comparison was not measured and what data would measure it. An internal contrast may still be accounted, labelled as internal: its N is the size of that contrast, not of the gap the goal asked about. Before any internal contrast, check who arrives (the acquisition cut in `core/segmentation`) and, for a store, whether it can serve them (`commerce/demand-and-serviceability`, when it is loaded). Reasoning, not a measured rule: a traffic-mix difference between the target and the named reference is a likely candidate for the gap, except when both draw on the same audience (two brands selling to the same region through the same campaigns).

Classify first: a **dated drop** (has a good baseline; the cause must be absent on good days) vs a **structural gap** (no good day; decompose by step and segment, not by day). A gap that already existed in the baseline is a different problem, not background noise: it enters the queue as its own row.

## 2. Compute N

```
N = (rate_ref - rate_target) x exposure_target x 30 / window_days     [conversions/month]
```
`exposure` is the denominator in the ruler's unit. Use raw counts. If a segment mix changed, apply the reference rate per segment and sum (otherwise mix shift masquerades as a rate gap).

## 3. Contribution tree

Root = N. Children are typed `bug | segment | step | measurement | unexplained`; every contribution has `label`, `value` (conversions/month), `share` of N, `segment`, `evidence` ids.

Order of work:
1. **Measurement**: a gap that comes from the ruler is not a loss. Subtract it first (kind `measurement`).
2. **Bugs** (deterministic failures). Enumerate every error code and silent failure, not just known ones (steps, section 4). Bug losses come off the root and off the node they sit in; if overlap with a segment cannot be removed, mark it. No "% of root" may read above 100.
3. **Segments**, fixed levels then free levels (`core/segmentation`).
4. **Steps** inside a located node (section 5).
5. **Unexplained**: what remains.

**Gross vs net.** The gross root sums children that are behind beyond noise; a store at parity can hide a mobile loss offset by desktop. Never sum every negative cell (noise grows with cell count).

## 4. Bug track (first, cheapest)

A bug is a failure with a deterministic mechanism: error code, a payment method at zero paid, a field that never reaches a downstream system, a success screen on an unpaid order. It needs a size, not a significance test; a small bug stays on the list with its small number.

- Enumerate: every error code by service, plus silent failures (events named `*_not_ready`, `*_failed`, `*denied*`); success screen vs final order status; payment methods at zero in one group while the other has dozens (a missing renderer until proven otherwise).
- Keep what blocks an order (create-order failures, or an action with no way forward). A failing recommendation shelf is volume, not a blocker.
- Group by **mechanism one fix removes**. Three codes from one wallet are one row; one code produced by two mechanisms is split. An error naming a state ("no inventory") is a symptom: find what produced the state.
- **Size with two bounds** (conversions in the window, then x 30/window_days):
  - formula: `lost = sessions_with_bug x (paid_rate_without_bug - paid_rate_with_bug)`, baseline = sessions that reached the same step without the bug, paid within 7 days;
  - upper bound: distinct shoppers with the bug and no later paid order in any channel.
  - Print distinct shoppers beside sessions (one shopper retries across sessions). Add the value of items dropped by shoppers who paid with fewer items.
- Compare the failure rate with the control group before calling it a bug: a refusal code at the same rate in both groups is baseline (issuer declines, insufficient funds).

## 5. Steps and the log identity

Conversion is a product of step rates, so the log gap splits exactly:
```
conv = (s1/users) x (s2/s1) x ... x (paid/sk)
ln(conv_A / conv_B) = sum ln(step_A / step_B)
```
Use raw counts. The sum must close with zero residual; a residual means a unit, denominator or rounding error. Contribution of a step = node loss x step's share of the log gap. Steps that do not chain to the node are refused. When two steps fire at different points per group, report them jointly.

## 6. Node cases and the queue

For a node's children: `concentrated` (a child differs from siblings beyond |z| 1: descend into it), `uniform` (same proportion everywhere: the dimension explains nothing, try the next level), `opposite` (one behind, one ahead: the net hides the loss, descend with gross weight), `thin` (fewer than two children with volume), `below_detection` (leaf).

Queue: open the heaviest **persistent** lead anywhere in the tree (it loses, by sign, in each of the last day, 3, 7 and all days). Non-persistent leads wait; they are not dropped. A lead becomes a leaf only after the free-level step ran on it and its result is in coverage ("nothing beyond the sibling gap" counts).

## 7. Stop rule and "no cause"

Stop when contributions sum to N or the queue is empty. The remainder is a contribution of kind `unexplained`. "We found nothing" is true only down to the smallest cell that had volume; state that cell size. A cause explaining 3% of the gap is not the answer, and saying so is the deliverable.

**Cross-control before blaming the target.** A within-target contrast (high-ticket carts convert worse) may be market-wide. Check the same gradient on an uninstrumented-by-us channel, a control arm or comparable stores before calling it target-specific.

## 8. Worked example (fictional)

Store A (home appliances), 30 days, KPI = paid orders per cart-view user. Reference: previous stable 30 days, rates applied per device.

| Device | Users | Prior rate | Expected | Actual | Loss |
|---|---|---|---|---|---|
| Desktop | 21,000 | 5.0% | 1,050 | 1,000 | 50 |
| Mobile | 29,000 | 3.4% | 986 | 790 | 196 |
| Tablet | 2,000 | 4.0% | 80 | 70 | 10 |
| Total | 52,000 | | 2,116 | 1,860 | **N = 256 orders/month** |

Measurement checks pass (purchase capture 97% in both periods). Bugs: a wallet renderer failing on one mobile browser, 150 sessions, paid rate 38% without vs 6% with: `150 x 0.32 = 48` (upper bound 128); an address-lookup timeout on desktop, 16. Segments on the remainder: mobile returning at the identification step 82 (log split: 70% of that node's gap sits there); mobile new at shipping 30; desktop returning at payment for carts above a ticket threshold 22. Tablet 10 is below detection.

| Contribution | Kind | Orders/month | Share |
|---|---|---|---|
| Wallet renderer, mobile browser | bug | 48 | 18.8% |
| Address lookup timeout, desktop | bug | 16 | 6.3% |
| Mobile > returning > identification | segment | 82 | 32.0% |
| Mobile > new > shipping | segment | 30 | 11.7% |
| Desktop > returning > payment, high ticket | segment | 22 | 8.6% |
| Unexplained (tablet 10 + residual 48) | unexplained | 58 | 22.7% |
| **Total** | | **256** | **100%** |

Next: mechanism for the 82 and 30 rows (replays, synthetic shoppers, `core/synthetic-shoppers`); the 22.7% stays on the report as unexplained.
