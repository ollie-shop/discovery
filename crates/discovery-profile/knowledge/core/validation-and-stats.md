---
name: core/validation-and-stats
description: Statistics for discovery and validation - two-proportion z, Wilson CI, lift CI, difference CI (Newcombe), MDE, sample size and days, Benjamini-Hochberg, peeking, novelty, low-traffic strategy and validation design choices, with formulas and a worked example.
phases: [data, hypothesize, judge]
roles: [data_analyst, strategist, judge]
industries: [any]
always: false
audience: public
priority: 70
tags: [statistics, z-test, sample-size, mde, fdr, validation]
---
<!-- audience: public — portable method, no merchant, store or data-source specifics -->

# Validation and statistics

Use `data_compare` and `data_sample_size` when available; the formulas below let you check them by hand. Statistics protect a verdict; they never replace a mechanism or a ruler.

## Formulas

Two groups with successes `x1, x2`, sizes `n1, n2`, rates `p1 = x1/n1`, `p2 = x2/n2`, pooled `p = (x1 + x2)/(n1 + n2)`.

- **Two-proportion z**: `z = (p1 - p2) / sqrt(p (1 - p) (1/n1 + 1/n2))`. |z| >= 1.96 is p < 0.05 two-sided.
- **Wilson CI** for one rate (z = 1.96): `center = (p + z^2/2n) / (1 + z^2/n)`, `half = z sqrt(p(1-p)/n + z^2/4n^2) / (1 + z^2/n)`. Use for small n or extreme p; use it for allocation shares (distinct coin flips, not repeated users).
- **Lift (ratio) and its CI**: `lift = p1/p2 - 1`; `SE(ln(p1/p2)) = sqrt(1/x1 - 1/n1 + 1/x2 - 1/n2)`; CI = `exp(ln(p1/p2) +- 1.96 SE) - 1`.
- **Difference and its CI (Newcombe)**: `d = p1 - p2`; with the Wilson CIs `[l1, u1]` and `[l2, u2]`, lower = `d - sqrt((p1 - l1)^2 + (u2 - p2)^2)`, upper = `d + sqrt((u1 - p1)^2 + (p2 - l2)^2)`. It holds for small counts and zero events, where the lift CI fails (Newcombe 1998, method 10). Compare an absolute falsifier or guardrail with this CI, a relative one with the lift CI.
- **Zero events and a relative threshold**: with zero events in either arm the lift CI is undefined. Convert the threshold to points at the control rate (threshold × p2) and compare it with the Newcombe CI. If the control has zero events too, a relative threshold cannot be judged: say so, and use an absolute threshold if the plan has one.
- **Fisher exact**, two-sided, for the table `a, b` (group 1: successes, failures) and `c, d` (group 2): `P(table) = C(a+b, a) x C(c+d, c) / C(n, a+c)`. Keep the row and column totals fixed, list every table with them, and add P over the tables with `P <= P(observed)`. Use it when any expected cell (row total x column total / n) is below 5.
- **Sigma of a p**: `z = Φ⁻¹(1 - p/2)`; p = 0.17 is about 1.4 sigma.
- **Welch, for a difference in means**: `d = m1 - m2`, `SE = sqrt(s1^2/n1 + s2^2/n2)`, `t = d / SE`, CI = `d +- 1.96 SE` (Welch 1947). Below 30 units per arm, use the t quantile with Welch-Satterthwaite df; skewed values, such as order value, need more units. Use per-unit values; an average over orders depends on who orders.
- **Sample size per arm** for absolute difference `d` (alpha 0.05 two-sided, power 80%): `n = 15.7 x p(1-p) / d^2` with `p` the mean of the two rates. For relative effect `r` at baseline `p`: **paid conversions needed per arm = 15.7 x (1 - p) / r^2**. At `r` = 20% that is about 380 conversions per arm, independent of traffic; at `r` = 10% about 1,500.
- **Duration**: `days = 2 x n_per_arm / eligible_users_per_day` for a 50/50 split; round up to whole weeks (at least two full weekly cycles).
- **Minimum detectable effect** for a fixed `n`: invert the formula: `r = sqrt(15.7 (1 - p) / conversions_per_arm)`.
- **Benjamini-Hochberg at FDR q = 10%**: sort the m p-values ascending `p(1) <= ... <= p(m)`; find the largest `k` with `p(k) <= (k/m) q`; reject hypotheses 1..k. Feed *every* cell tested at every depth, in one pass.
- **Funnel log-split**: see `core/gap-accounting`.

## Status vocabulary

`confirmed`: >= 2 sigma, or a mechanism demonstrated in an independent source. `leading`: 1-2 sigma. `inconclusive`: below, with the MDE reported so "no evidence" is not read as "no effect". `refuted`: with the number. `blocked`: a validity check failed (an allocation check in `core/experiment-readout`, or a ruler check in `core/measurement-ruler`), so no verdict until it is fixed. "Not significant" never means "the effect is gone": to say a gap closed, the post-change CI must exclude the old effect size, after at least 2-3 full days (more for slow outcomes).

## Rules that prevent false results

- **Prediction before the cut.** Write what the mechanism predicts (segment, size, days) before querying. A pattern found afterwards is curve fitting.
- **Placebo segment** where no effect is predicted; **back-test** a dated drop on good and bad days (the cause is present on bad days and absent on good ones).
- **Read in the exposed cell, never the aggregate**: a collapse in a small slice vanishes in the total, and diluted lifts need exposure-weighted reading.
- **Reach first**: who is exposed (device, band, step, share of sessions). Uniform loss between exposed and unexposed refutes the mechanism.
- **Choose the test before launch.** From the planned users per arm and the baseline, compute the expected successes and failures per arm. If any of them is below 5, declare Fisher exact in the validation plan; otherwise the two-proportion z. If the MDE at the planned horizon is larger than the effect that matters, declare another design instead (see Low-traffic strategy). Reading the test is in `core/experiment-readout`.
- **Peeking**: fix the read date and horizon before launch. Do not stop on the first significant day. A readout that labels a result "decisive" with no stopping rule is not evidence. If sequential monitoring is needed, use a method designed for it (alpha spending), not repeated z-tests.
- **Novelty and primacy**: compare week 1 vs later weeks and new vs returning users; short tests over-read novelty.
- **Read the right unit**: randomized unit (user), paid orders joined by order id; report the join rate between the experiment's events and the order system. A per-session event count is not revenue.
- **Guardrails** are read with the same discipline (AOV, payment approval, refund rate, support contacts, page speed).
- **Multiple hypotheses**: confirm with BH, not by taking the best of many looks.
- **Slow outcomes** (async payments, cancellations) are immature in recent days; exclude or lag the read.

## Choosing a validation design

| Design | Use when |
|---|---|
| `ab_test` | Enough traffic, a stable unit, a UI/content change to a segment |
| `multivariate` | Only with many times the traffic of an A/B and independent factors |
| `holdout` | A permanent change you want to keep measuring (hold back 5-10%) |
| `staged_rollout` | Risky change; expand exposure while watching guardrails |
| `ship_and_monitor` | Bugs, deterministic fixes, or reads longer than the deadline: ship, then compare interacting users before/after with a placebo, keyed to deploy time |
| `painted_door` | Demand test for a feature that does not exist yet: measure clicks into a stub |
| before/after, geo split, alternate days | Allowed when randomization is impossible; state the confounds |

## Low-traffic strategy

If `days > ~56` or the lift under test is below ~0.5% relative (e.g. a change that moves 0.1% of orders needs a year), do not propose an A/B. Ship as a fix behind a flag and measure by the people who interacted with the changed element, with a prediction and read date, plus a placebo cohort. Report the MDE so the reader knows what could never be detected. Prefer changes that are small, reversible and flag-gated; the strongest causal results often come from turning something off.

## Worked example (fictional)

Store A, mobile returning, passage 72%. Test target +4% relative (72% to 74.9%).
- Required users per arm for a passage metric at `p` = 0.72: use the absolute formula with `d = 0.029`, `p = 0.7345`, `n = 15.7 x 0.7345 x 0.2655 / 0.029^2 = 3,640` users per arm.
- Eligible users per day (mobile returning reaching identification): 115. `days = 2 x 3,640 / 115 = 63` days, nine full weeks. Too long: either test a larger change, widen the audience (all recognized users), or ship-and-monitor with a placebo.
- If the read shows 74.1% vs 72.0% on 3,700 per arm: `p = 0.7305`, `se = sqrt(0.7305 x 0.2695 x (2/3,700)) = 0.0103`, `z = 0.021/0.0103 = 2.0`: `confirmed` at the border; replicate in the second window before headlining.
