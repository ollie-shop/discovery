---
name: core/sizing
description: How to size a hypothesis in conversions/month with low/central/high, the four labels, formulas (segment loss, behind-best-sibling ceiling, bug loss, behavior ceiling, lever net and break-even), an arithmetic template, and cost S/M/L/?. Read before proposing or judging any hypothesis.
phases: [data, hypothesize, judge]
roles: [data_analyst, strategist, judge]
industries: [any]
always: false
audience: public
priority: 85
tags: [sizing, prioritization, formulas, break-even]
---
<!-- audience: public — portable method, no merchant, store or data-source specifics -->

# Sizing

**A hypothesis only closes with a size.** The ranking key is central conversions per month. No invented scores, no weighted formulas. Cost sits next to impact and never divides it: the order of attack is a human decision.

## What a size contains

`unit` (orders, signups...), `per_month {low, central, high}`, optional `value_per_month` and `currency` (GMV/revenue), `pct_of_revenue` at central, `label`, `reference` (the comparison, inside the target's own funnel), `arithmetic` (explicit, with units), and for levers `break_even_lift` and `eligible_per_month`.

## Labels (closed set)

| Label | Use when |
|---|---|
| `measured` | Directly counted: bug sessions x paid-rate difference; an executed test's result. |
| `estimate` | The counterfactual is a control arm, a natural experiment (a past promo, a threshold change) or a dated before/after that passes the validation gates. |
| `ceiling` | **Default.** An upper bound: best sibling, threshold comparisons, behavior contrasts. Whoever behaves better may differ for reasons the change does not own. |
| `transferred` | The effect was measured elsewhere (another store, another period); set `transferred_from`. Never headline it above the local ceiling. |

Rules: upgrade a label only with counterfactual evidence. Buyers just above vs just below a threshold is selection: `ceiling`. A label is never decorative: a `ceiling` row says it can be lower.

## Formulas (all in conversions per month unless stated)

Convert windows with `x 30 / window_days`. Value = conversions x cohort mean paid value (not store AOV).

| What | Formula | Label |
|---|---|---|
| Segment loss | `lost = rate_ref x exposure_seg - actual_seg` | `estimate` if ref is a control/prior regime, else `ceiling` |
| Behind best sibling | `(rate_sibling - rate_seg) x exposure_seg`; for a step, apply to the passage rate and multiply by the downstream paid rate | `ceiling` |
| Funnel step | `node loss x step's share of the log gap` (see `core/gap-accounting`) | inherits node |
| Ordered band (ticket) | low: trend of the lower bands extended; high: the band just below held flat. Never the best band | `ceiling` |
| Bug | `sessions_with_bug x (paid_rate_without - paid_rate_with)`; upper bound: shoppers with the bug and no later paid order | `measured`, two bounds |
| Behavior (coupon applied, method chosen) | `gain <= (rate_ref - rate_target) x entrants x (conv_with - conv_without)` | `ceiling` (early adopters would buy anyway) |
| Lever | `net = m x dO - c x (E + dO)`; **break-even lift = c / (m - c)** on eligible orders | `ceiling` unless a natural experiment |
| Threshold change | add `margin_rate x d_ticket x orders` to net; `c/(m-c)` covers order-count lift only | |

Symbols: `E` eligible baseline orders/month, `dO` incremental orders, `m` margin per order (money), `c` benefit cost averaged over eligible orders (take-up x cost per taker; print take-up at today's share and at 100%).

## Low / central / high

- Located losses and ceilings: **25% / 50% / 100% of the located gap closed**, high = the full ceiling. State the convention in `arithmetic`.
- Bugs: low = formula, high = upper bound; central = formula unless a mechanism says otherwise. Low may equal central; do not invent a spread. The bug's `data_event_scan` row gives both: low = its lost conversions, high = sessions × (1 − conv with). A failure the scan cannot see (no row) takes the same two from a query at the same step.
- `transferred`: low/central/high from the source's interval, shrunk toward zero; say by how much and why.
- A sum of hypotheses never exceeds N (the gap account). Overlapping rows (same shoppers, same step) are flagged, not added. Rows do not add when shoppers switch between methods.

## Arithmetic template (fill every line)

```
Segment / step: <path> > <step>          Window: <dates> (<days> d), unit: <user>
Exposure: <n> <unit> in window x 30/<days> = <n>/month
Reference: <rate_ref> (<what>, <window>)  Target: <rate_target>
Gap: <pp>  -> high (100%): <pp> x <exposure> x <downstream rate> = <orders>/month
Central (50%): <orders>   Low (25%): <orders>
Value: <orders> x <cohort mean paid value> = <currency>/month (<pct>% of monthly revenue)
Label: ceiling because <why>. Overlaps: <none | rows>
```

## Worked example A: experience (fictional)

Store A, mobile returning users at identification (the 82-order row in `core/gap-accounting`). Exposure 3,400 users/30 d reaching identification. Passage to shipping: 72% for the target vs 78% for the best sibling (desktop returning). Downstream shipping-to-paid rate 40%.
`gap 6 pp x 3,400 = 204 extra users x 0.40 = 82 orders/month` (high). Central 41, low 20. Value: 82 x 118 = 9,676/month. Label `ceiling`: desktop may differ for reasons the form does not own. Reference is in the store's own funnel.

## Worked example B: lever (fictional)

Waive a 7 shipping fee for carts in a 60-80 band. Margin `m = 22`, `c = 7`, eligible `E = 600` orders/month, located loss for the band at shipping 60 orders/month (ceiling).
Break-even lift = `7 / (22 - 7) = 46.7%` (= 280 orders). Ceiling lift = `60 / 600 = 10%`.
Net at ceiling = `22 x 60 - 7 x (600 + 60) = 1,320 - 4,620 = -3,300/month`. Read: this lever loses money even if it closes the whole loss. Print that, not a hopeful test. A partial 2 discount has break-even `2/20 = 10%`: still needs the entire ceiling. Always print monthly eligible volume next to break-even and say whether the test can read that lift before the deadline. **Break-even is the lift a test must beat, never a verdict.**

## Cost (separate field)

`S` hours (config, copy, CSS), `M` days (component change), `L` weeks (new feature, integration, platform work), `?` unknown (cause not located in code). Show it beside the size. Do not compute impact/cost, ROI scores or tiers. Small cheap changes are still ranked by size; the human picks the order.

## Ranking and unsized candidates

1. Order by judge status, then central size. Suppress items whose central size is zero or negligible ("no gain, it should not appear as a bet").
2. Rows with a signal and no size (benchmark difference, need signal, lever with no located loss) go to a separate list, each with the test that would size it.
3. Anti-patterns: sizing against an external benchmark; summing cells that overlap; using the best band or best day as the reference; headline numbers without unit; percentages without the base; "up to X%" from vendor case studies.
