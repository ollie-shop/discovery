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

`core/validation-and-stats` covers planning a test; this pack covers reading one. Use its formulas and status vocabulary.

A readout gives each metric a verdict and a next step for the test. It never recommends shipping a variant: the team decides (reasoning: a readout reports evidence, not a decision).

## Before you read

Find the validation plan written before launch: the prediction, the primary metric, the randomized unit, the slices, the windows, the read date and the declared test.

- **The plan exists.** Read with what it declared. Do not change the metric, the slices or the test after you see the data (the Fisher switch in Check 2 is a validity rule, not a choice).
- **The plan is missing or incomplete.** Fill the gaps with this pack's fixed rules, and name them in the readout. Never choose an option by looking at the results.
- **The read date has not come.** Report the numbers as interim, with no verdict. A significant day before it is not a result (`core/validation-and-stats`: peeking).

Measure the counts per randomized unit with `data_query`. `data_compare` compares sessions: use it only when the session is the randomized unit. What the user says about traffic is context, not a count.

## Check 1: allocation and balance

1. **Sample ratio.** Compare the units per arm with the planned split: a chi-square goodness of fit, `x2 = Σ (observed − expected)² / expected` with expected = total × planned share, 1 df for two arms. Count the randomized unit, not sessions or orders. p < 0.001 means the allocation or the measurement is broken: every metric is `blocked`.
2. **Balance before assignment.** Compare the mix of variables fixed before the arm was drawn: device, new vs returning, traffic source, cart value at test entry. Use a chi-square on the arm × category table, df = categories − 1; merge categories with an expected count below 5. An imbalance does not block: with several variables, one at p < 0.05 is expected by chance. Read the primary metric within each category of that variable, and report it beside the total. One at p < 0.001 means broken randomization: every metric is `blocked`.

A mix measured after assignment, such as the cart-value mix at payment when the arm is drawn at checkout entry, is not a balance check: the variant can change who reaches payment. Read it under Secondary metrics.

## Check 2: the primary metric

Use the test the plan declared, unless any expected cell is below 5: then use Fisher exact and say so. A declared Fisher stays Fisher. Without a declaration, choose by the **expected** counts of the 2×2 table (arm × success). An expected count uses the totals, not the difference between arms, so the result cannot choose the test.

- Expected count of a cell = row total × column total / grand total.
- **Every expected cell is 5 or more:** two-proportion z.
- **Any expected cell is below 5:** Fisher exact, two-sided. Typical cases: rare events (an attach rate, a coupon) or a short window. Compute it with the formula in `core/validation-and-stats`, show the arithmetic, and convert its p to sigma there.

Fisher exact gives a valid p where z is unreliable. It does not add evidence: with few events the usual outcome is still below 2 sigma. Report the rate per arm with its Wilson CI next to every p.

## Check 3: slices fixed in advance

Read each slice in its exposed cell (`core/validation-and-stats`). Apply Benjamini-Hochberg at q = 0.10 across every slice tested, planned or not, in one pass.

- **Planned slices** can reach any status.
- **Unplanned slices** are exploratory: `leading` at best. Cut them only by the profile's fixed categories (device, new vs returning, the profile's value bands), never at a cut point found in the data.

## Check 4: stability over time

Use the windows the plan declared. Without them, split the test into two halves by calendar; with two full weeks or more, split by whole weeks, so both halves hold the same weekdays. With an odd number of weeks, leave the middle week out.

Require the same direction in both halves, not significance in each: each half has half the sample. A half that reverses the direction turns `confirmed` into `leading`.

A cumulative line is not a basis for the verdict: it hides a reversal and invites peeking.

## Secondary metrics and guardrails

Read a secondary rate (an attach rate) with Checks 2 to 4. A rate over orders depends on who orders: if orders per user differ between arms, read it per user. An average, such as order value, needs a test for means (Welch, on per-unit values), not z or Fisher. One added after launch is exploratory: `leading` at best, as in Check 3. Apply Benjamini-Hochberg across all secondary metrics in one pass.

Report a mix that differs after assignment (Check 1) as a possible mechanism, with its test.

Report each guardrail with its CI. When the whole CI lies on the harm side and past the declared tolerance, write "guardrail breached" next to the primary verdict. The primary status does not change; the team decides.

## Verdict

Give each metric one status from `core/validation-and-stats`, and one next step. Take the first row that matches. With a prediction, sigma counts only in its direction: an effect against it is `inconclusive` unless it meets the falsifier. Its mechanism route to `confirmed` does not apply here.

| Status | When | Next step for the test |
|---|---|---|
| `blocked` | A validity check failed (the sample ratio or a p < 0.001 imbalance in Check 1, or a ruler check that sets `verdicts_blocked` in `core/measurement-ruler`) | Fix the measurement or the allocation. No verdict until then. |
| `refuted` | The metric was in the plan, and the matching CI (`core/validation-and-stats`: Newcombe for an absolute falsifier, lift for a relative one) meets its declared falsifier (for a predicted rise: the whole CI below its threshold, or at or below zero without a threshold; mirror it for a fall). A CI better than predicted is not a refutation. | Stop. Record the falsifier as met. |
| `confirmed` | At the read date: at least 2 sigma, the metric or slice was in the plan and passes Benjamini-Hochberg, the checks pass, and both windows point the same way | Stop. Hand the result to the team with its CI. |
| `leading` | 1-2 sigma; or 2 sigma or more, but unplanned, failing Benjamini-Hochberg, or with windows that disagree | Report it as leading, not a result; to confirm it, propose a new test. |
| `inconclusive` | Below 1 sigma | Report the MDE at the sample reached. If the CI excludes the effect that matters, stop and say so. If the planned horizon cannot detect it, stop and propose another design (`core/validation-and-stats`: low-traffic strategy). |

Extend a test only when the plan declared how. An extension chosen after a look is peeking.

## Worked example (fictional)

Store A splits users 50/50 at checkout entry. The plan declares users with a paid order as the primary metric, two arms, and a read date at 14 days.

- **Check 1.** 2,010 vs 1,990 users: x2 = 0.10, p = 0.75. The allocation passes.
- **Primary metric.** 181/2,010 vs 174/1,990. Every expected cell is 5 or more, so z = 0.29, p = 0.77: `inconclusive`. Report the MDE.
- **A question after launch: the subscription attach rate.** 7/181 vs 2/174 orders (orders per user are equal). The smallest expected cell is 9 × 174 / 355 = 4.4, so Fisher exact: p = 0.17. The rates are 3.9% [1.9%, 7.8%] vs 1.1% [0.3%, 4.1%]. Both weeks point the same way (4/90 vs 1/88, 3/91 vs 1/86).
- **Verdict for the attach rate:** `leading`. It was not in the plan, and it is below 2 sigma. Next step: a new test with the attach rate as its metric, sized for it.
- **The cart-value mix at payment differs between arms.** It is measured after assignment: report it as a possible mechanism, not as broken randomization.

## Anti-patterns

- Calling a difference real because the cumulative line diverged.
- Choosing Fisher or z after seeing which one gives the smaller p.
- Reading a mix measured after assignment as a randomization failure.
- Extending the test after a look until p < 0.05.
- Taking a large Fisher p with few events as proof of no effect.

## Sources

Fisher's exact test and the expected-count rule: Agresti, *Categorical Data Analysis*. Sample ratio: Kohavi, Tang and Xu, *Trustworthy Online Controlled Experiments*. Benjamini and Hochberg (1995). Newcombe (1998) for the CI of a difference. The other thresholds (p < 0.001, q = 0.10, 2 sigma, the windows, the caps at `leading`) are conventions shared with `core/validation-and-stats`: reasoning, not findings.
