---
name: core/measurement-ruler
description: How to define KPIs (numerator, denominator, unit, window, sources), the catalog of measurement traps that corrupt conclusions, the checks to run, and when verdicts must be blocked. Read before computing any rate, gap or lift.
phases: [data, hypothesize, judge]
roles: [data_analyst, strategist, judge]
industries: [any]
always: false
audience: public
priority: 90
tags: [measurement, ruler, kpi, data-quality, traps]
---
<!-- audience: public — portable method, no merchant, store or data-source specifics -->

# The measurement ruler

Most false findings die at measurement, not at statistics. "Write the ruler and use it until the end": define each KPI once, never switch its definition or source mid-series, and gate every verdict on checks.

## KPI definition (one per KPI, recorded in the ruler)

| Field | Rule |
|---|---|
| `key`, `label` | stable id (`conversion_rate`, `step_completion:shipping`, `aov`) |
| `numerator` | what counts as success, exactly: "paid orders, deduplicated by order-group id" |
| `denominator` | who could have succeeded: "unique users who viewed the cart page" |
| `unit` | `user`, `session`, `checkout_session`, `order`. Say which, and why |
| `window` | dates, days, time zone, regime (e.g. one allocation period) |
| `sources` | every source used; coverage of each (what it does NOT see) |
| `value` | computed from raw counts, never from rounded rates |

Also state: the time zone of the day boundary, the maturity of the last day, and what the source cannot see (an order table sees only buyers; an analytics tag sees only visitors whose tag loaded).

## Choosing the unit and denominator

- **Prefer the stable (or randomized) unit**: unique users over the whole window in one query. Summed daily uniques are a different metric, not an approximation.
- **Sessions are post-treatment**: if a change alters how often people return, per-session rates move without any change in buying. Show sessions as a diagnostic, with the identity `conv/user = conv/session x sessions/user`.
- **Numerator is paid, not created.** Orders can exist before payment (instant bank transfers, redirects, offline methods); "completed" flags can stay true on orders later rejected by anti-fraud. Use final paid status.
- **A denominator at a different funnel point can flip the sign of a gap.** Place the denominator in the funnel and measure the passage between the two candidate points; the gap usually lives there.
- **Share is not conversion.** "% of card orders that are brand X" is mix, zero-sum. Substitution (switches method, still buys) and loss (leaves) produce the same share.
- **Anchor every funnel step on arrival** (step viewed, page view), never on action events (shipping submitted). Action-anchored rates hide the loss on that screen: a step can read 94% on the action event and 58% on arrival.
- **Window**: at least 7 days and whole weeks; baseline at least 7-10 days of stable regime (no split change, big deploy, structural promo). Mark promos and holidays first. Aggregate baseline counts, do not average daily rates. Never include an immature day: slow outcomes (async payments, cancellations) are incomplete in the last days.

## Trap catalog (classes that already corrupted conclusions)

**Events**
- Purchase/confirmation events do not fire for redirect or asynchronous payment methods (the shopper pays in a bank or wallet app and never returns). Take outcomes from the order system by id, never from the event alone. Measure event capture = events ÷ orders over the window, per group, per device, per ticket band.
- Cart-view events fired by minicarts, drawers or empty carts inflate the denominator; one platform fires on an empty cart, another does not. Test the ruler with an empty cart and a full cart in every group compared.
- Express and wallet flows skip steps, so rates anchored on a skipped step are inflated: use them to compare groups, not as absolute rates.
- Exceptions and console errors: third-party scripts fire them on every page load; filter by signature before counting. Replay/error counts duplicate when logged twice; count distinct trace or session ids.
- Tag managers loading late (inside deferred bundles, behind consent) never count shoppers who leave early, inflating the group that loads late. Mobile batching delays hits by seconds. Compare tag load times across groups.
- Consent managers can delete assignment cookies, re-drawing people into another arm.

**Units and identity**
- Users vs sessions vs checkout sessions: pick one per KPI. Identity mixing (the same shopper sometimes with a login id, sometimes with a device cookie) becomes two users in one group and inflates it. Signature: one group mixed 60/40 on the id, the other at 0%.
- A user-scoped property keeps the last value written by any tag; it is not an assignment. Assignment must come from an event-scoped dimension read at every hit.
- Cross-tool ratios (orders from one system ÷ visitors from another) flip signs when coverage differs by group. Measure each tool's coverage per group before dividing.

**Allocation and traffic**
- Mixed traffic splits and allocation epochs: a split change or re-draw makes pooled windows invalid (Simpson's paradox). Estimate per period, then combine with weights. After a dial increase without re-draw, returning visitors keep their old group (holdovers): analyze visitors drawn after the change.
- Sample ratio mismatch: compare observed share with configured share (z). A divergent source is not a denominator until the cause closes.
- Cookie re-draws: equal loss dilutes the effect toward zero; unequal loss biases against the group losing cookies.
- Exclude only by what existed before assignment (store-network IPs, internal traffic). "Only people who reached payment" or "without instant payments" are post-treatment filters: use them as bounds, never as the result.

**Contamination**
- Bots, internal/staff traffic, load tests, assisted sales typed by staff, non-web channels (point of sale, call center, marketplace, app) that exist on only one side. Measure their volume; do not presume it small.
- Staging, preview and draft hosts in production data; multi-tenant analytics projects aggregating several stores (always anchor the store or host, then group-by sanity check). An unclosed prefix in a LIKE filter has multiplied totals several-fold.
- Orphan duplicates (timeouts that created twice) inflate "incomplete" rates; abnormally high completeness on one day suggests missing incompletes in ingestion, not improvement.

**Time and values**
- Day boundaries in UTC vs store time zone shift orders across days. Use the store's zone.
- Cart value from analytics often embeds estimated tax/shipping: near a value threshold use a buffer or the order subtotal. Same-direction mismeasurement in both groups attenuates effects.
- Survivorship: order-only data describes who survived. Cart value, ticket band and behavior come from step events, never from orders.
- Fill rates: compare per group; null vs empty string; a field at zero reads as clean at full volume (empty means skipped).

## Checks (record each as `pass | warn | fail | skipped` with detail)

1. Reproduce the reported number from raw data before hunting a cause.
2. Group share vs configured split (SRM z); allocation epochs listed.
3. Event capture ratio (events ÷ orders by id) per group and per segment under analysis.
4. Empty-cart/full-cart test of the cart event; arrival-vs-action anchoring of each step.
5. Identity consistency (id coverage per group); users in both groups.
6. Contamination census (bots, internal, non-web, staging hosts, other tenants).
7. Time zone and mature-day check; promo/holiday calendar.
8. Log identity closes with zero residual on raw counts (see `core/gap-accounting`).
9. Ingestion sanity: absolute counts per day, no impossible 100% days.

## When verdicts are blocked

Set `verdicts_blocked: true` when a failed check changes the denominator or numerator of the headline KPI (capture ratio outside its CI, SRM fail, identity split, wrong unit). Then findings become `measurement` items sized as "uncertainty in the KPI", and segment or experience hypotheses are withheld. A `warn` allows proceeding with the affected number reported as a bound and the check named next to it.

## Example (fictional)

Store A reports conversion down 11%. Reproducing from raw counts gives 7%: the denominator (cart-view users) is inflated by a minicart that fires the cart event on every page, after a theme update. Capture of `purchase` is 96% before, 78% after on mobile (a redirect wallet). Ruler result: check 3 `fail` (mobile), check 4 `warn`. Verdicts blocked for mobile; the first deliverable is a `measurement` item, then a `bug` for the wallet return path.
