---
name: core/experiment-readout
description: How to read an A/B test that has results - the validity checks before any verdict, the right test for the counts (two-proportion z, or Fisher exact when counts are small), slices fixed in advance, split-window stability, the verdict per metric and what to do with the test next. Read when a run is asked whether a difference between arms is noise or a trend.
phases: [data, hypothesize, judge, report]
roles: [data_analyst, strategist, judge, reporter]
industries: [any]
always: false
audience: public
priority: 70
tags: [experiment, ab-test, readout, fisher, balance, small-sample, noise]
---
<!-- audience: public — portable method, no merchant, store or data-source specifics -->

# Reading an experiment

`core/validation-and-stats` covers planning a test: sample size, MDE, duration, design and the choice of test. This pack covers reading one. Use its formulas and status vocabulary; do not repeat them here.

A readout ends with two things for each metric: a verdict, and what to do with the test next. It never recommends shipping a variant. That decision belongs to the team (`core/methodology`: leads, not results).

## Before you read

Find the validation plan written before launch: the prediction, the primary metric, the randomized unit, the slices, the windows, the read date and the declared test.

- **The plan exists.** Read with what it declared. Do not change the metric, the slices or the test after you see the data.
- **The plan is missing or incomplete.** Fill the gaps with the fixed rules of this pack, and say in the readout which rules you applied. Do not choose among options by looking at the results.
- **The read date has not come.** Report the numbers as interim, with no verdict. A significant day before the read date is not a result (`core/validation-and-stats`: peeking).

Measure the counts from the target's data (`data_sample_size`, `data_compare`, `data_query`). What the user says about traffic is context, not a count.

## Check 1: allocation and balance

Two parts, in this order.

1. **Sample ratio.** Compare the units per arm with the planned split: a chi-square goodness of fit, `x2 = Σ (observed − expected)² / expected` with expected = total × planned share, 1 df for two arms. Count the randomized unit, not sessions or orders. p < 0.001 means the allocation or the measurement is broken: every metric is `blocked`.
2. **Balance before assignment.** Compare the mix of variables fixed before the arm was drawn: device, new vs returning, traffic source, cart value at test entry. Use a chi-square on the arm × category table, df = categories − 1. An imbalance does not block: with several variables, one at p < 0.05 is expected by chance. Read the primary metric within each category of the imbalanced variable, and report the total and the per-category reading side by side.

A mix measured after assignment is not a balance check. Example: the cart-value mix at the payment step, when the arm was drawn at checkout entry. The variant can change who reaches payment, so the mix can be an effect. Read it under Secondary metrics.

## Check 2: the primary metric

Use the test the plan declared. Without a declaration, choose by the **expected** counts of the 2×2 table (arm × success). An expected count depends only on the totals, not on the difference between arms, so this rule does not let the result choose the test.

- Expected count of a cell = row total × column total / grand total.
- **Every expected cell is 5 or more:** two-proportion z (`data_compare`).
- **Any expected cell is below 5:** Fisher exact, two-sided. Typical cases are rare events (an attach rate, a coupon, a high-value band) or a short window. Until a data tool computes it, compute it from `data_query` counts with the formula below, and show the arithmetic.

Fisher exact, for the table a, b (arm A: successes, failures) and c, d (arm B): P(table) = C(a+b, a) × C(c+d, c) / C(n, a+c). Keep the row and column totals fixed, list every table with them, and add P over the tables with P ≤ P(observed). That sum is the two-sided p.

Fisher exact gives a correct p where z gives a wrong one. It does not add evidence: with few events the usual outcome is still `inconclusive`. Report the rate per arm with its Wilson CI next to every p.

## Check 3: slices fixed in advance

Read each slice in its exposed cell (`core/validation-and-stats`). Apply Benjamini-Hochberg at q = 0.10 across every slice tested, planned or not, in one pass.

- **Planned slices** can reach any status.
- **Unplanned slices** are exploratory: `leading` at best. Cut them only by the profile's fixed categories (device, new vs returning, the profile's value bands), never at a cut point found in the data. To confirm one, propose a new test with that slice in its plan.

## Check 4: stability over time

Use the windows the plan declared. Without them, split the test into two halves by calendar; with two full weeks or more, split by whole weeks, so both halves hold the same weekdays.

Require the same direction of effect in both halves, not significance in each: each half has half the sample, and Check 2 already tests the whole period. A half that reverses the direction caps the status at `leading`.

A cumulative line tells the story of the test. It is not a basis for the verdict: it hides a reversal and invites peeking. Judge stability on the windows.

## Secondary metrics and guardrails

Read a secondary metric (an attach rate, the average order value) with Checks 2 to 4. A secondary metric the plan declared can reach any status. One added after launch is exploratory: `leading` at best, as an unplanned slice in Check 3. Apply Benjamini-Hochberg across all secondary metrics in one pass.

A mix that differs after assignment (Check 1) is a possible effect of the variant: report it as a signal of mechanism, with its test, not as proof that the arms differ by chance.

Report each guardrail with its CI. When the whole CI lies on the harm side and past the tolerance the plan declared, write "guardrail breached" next to the primary verdict. The primary status does not change; the team decides.

## Verdict

Give each metric one status from `core/validation-and-stats`, and one next step.

| Status | When | Next step for the test |
|---|---|---|
| `blocked` | A validity check failed (Check 1, or a ruler check in `core/measurement-ruler`) | Fix the measurement or the allocation. No verdict until then. |
| `confirmed` | At the read date: at least 2 sigma (`core/validation-and-stats`), the checks pass, and both windows point the same way | Stop. Hand the result to the team with its CI. |
| `leading` | 1-2 sigma, or the windows disagree | Run to the planned horizon if it is not reached. Else report it as leading, not as a result. |
| `inconclusive` | Below 1 sigma | Report the MDE at the sample reached. If the planned horizon cannot detect the effect that matters, stop and propose another design (`core/validation-and-stats`: low-traffic strategy). |
| `refuted` | The CI excludes the predicted effect | Stop. Record the falsifier as met. |

Extend a test only when the plan declared how. An extension chosen after a look is peeking.

## Worked example (fictional)

Store A splits users 50/50 at checkout entry. The plan declares paid orders per user as the primary metric, two arms, and a read date at 14 days.

- **Check 1.** 2,010 vs 1,990 users: x2 = 0.10, p = 0.75. The allocation passes.
- **Primary metric.** 181/2,010 vs 174/1,990. Every expected cell is 5 or more, so z = 0.29, p = 0.77: `inconclusive`. Report the MDE.
- **A question after launch: the subscription attach rate.** 7/181 vs 2/174 orders. The smallest expected cell is 9 × 181 / 355 = 4.6, so Fisher exact: p = 0.17. The rates are 3.9% [1.9%, 7.8%] vs 1.1% [0.3%, 4.1%]. Both weeks point the same way (4/90 vs 1/88, 3/91 vs 1/86).
- **Verdict for the attach rate:** `leading`. It was not in the plan, and it is below 2 sigma. Next step: a new test with the attach rate as its metric, sized for it.
- **The cart-value mix at payment differs between arms.** It is measured after assignment: report it as a possible mechanism, not as broken randomization.

## Anti-patterns

- Calling a difference real because the cumulative line diverged.
- Choosing Fisher or z after seeing which one gives the smaller p.
- Reading a mix measured after assignment as a randomization failure.
- Promoting an unplanned metric or slice to `confirmed`.
- Extending the test after a look until p < 0.05.
- Taking a large Fisher p with few events as proof of no effect.
