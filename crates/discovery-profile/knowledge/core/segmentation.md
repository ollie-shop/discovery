---
name: core/segmentation
description: How to segment an experience - fixed levels, free levels, navigation at |z|>=1, replication and FDR control, placebo segments, personas and flow types as candidate generators with falsifiers, clusters, and Simpson's paradox. Read before cutting data or naming a segment.
phases: [data, hypothesize]
roles: [data_analyst, strategist]
industries: [any]
always: false
audience: public
priority: 82
tags: [segmentation, personas, flows, statistics, fdr]
---
<!-- audience: public — portable method, no merchant, store or data-source specifics -->

# Segmentation

The average hides opposite effects. Every observation and hypothesis targets segments. Segments come from data per target; named personas and flow types are *candidate generators* that must be sized and falsified on the target's own data.

## Segment ids and fields

Namespaced ids: `device:mobile`, `visitor:returning`, `browser:safari`, `band:300-600`, `payment:card`, `persona:coupon_seeker`, `flow:pickup`, `cluster:3`. Paths join levels: id `device:mobile>visitor:returning`, human path `mobile > returning > band:300-600`. Record per segment: `taxonomy` (dimension, persona, flow, cluster), `definition` (a rule), `size` (count in the ruler's unit, share), `metrics`, `deltas_vs_overall`, `z_score`, `source` (rule, cluster, heuristic, profile), `falsifier` (for persona-like).

## Before the levels: who arrives

Cut by acquisition first: campaign, channel and visitor region, one level each, not nested. These cuts are never skipped: a field the data lacks is recorded in coverage as a gap with its reason, never as clean. A source the target cannot serve or that never converts changes what every level below means, because it is unevenly spread across devices and visitor types. Record the cut in coverage even when clean, then walk the levels twice when a source was flagged: with and without it. When the target is a store and `commerce/demand-and-serviceability` is loaded, add its serviceability cut. If a turn or cost budget forces a choice, keep these cuts and skip a free level.

## Fixed levels (every branch walks them in order)

| Level | Dimension | Notes |
|---|---|---|
| 1 | device (mobile, desktop, tablet) | |
| 2 | visitor type: new vs returning | "New" is first visit to the property, usually before any assignment; a loss living only in returning users is read against time since first visit before it indicts the experience |
| 3 | browser: the target's top 3 + `other` | fix the list **before looking** (avoids picking the loser post hoc) |
| 4 | funnel step: cart view -> checkout begin -> ... -> paid | anchor on arrival; split by the log identity |

Unit: users over the whole window (sessions are post-treatment). Fix the holdout now: a disjoint earlier period of the same regime, else odd days navigate and even days confirm.

## Free levels (5+)

payment method/brand/installments, ticket band, coupon applied, shipping type (delivery, pickup, mixed), user type (guest, recognized-not-logged-in, logged-in), product (category, then top item), items count, geography, errors/rage clicks/replays (these are mechanisms, not populations).

- Ticket band: bands from the target's own ticket distribution; a free-shipping threshold is a cut. Cart value comes from step events, never from orders.
- Order fields see only buyers. A trend there leads only after step-event drop-offs show it.
- Fill rate per group before use; null vs empty; empty is skipped, not clean.
- Post-treatment dimensions (payment method chosen) can move shoppers between options: a method gap counts only if the family total falls too.
- Capture check inside every lead: a segment can be symmetric overall and skewed inside (a purchase event lost on one device only).

## Navigate liberally, confirm strictly

- **Navigate** into a child when its |z| >= 1 against siblings (not significance). A second gate on navigation only kills exploration; the holdout and FDR protect the verdict.
- **Persistence**: a lead stands only if it loses, by sign, in four periods (last day, 3, 7, all).
- **Replicate**: the key number must repeat in a second window (holdout days or an earlier period) or an independent source.
- **FDR**: feed every cell tested at every depth into one Benjamini-Hochberg pass at 10% (see `core/validation-and-stats`). Navigation is uncorrected; the verdict is corrected.
- **Volume**: check the cell can detect the relative gap of interest (default 20%); at low conversion that is roughly 350-400 paid orders per arm. Too little volume gives `inconclusive`, never `clean`.
- Status: `confirmed` >= 2 sigma or a mechanism in an independent source; 1-2 sigma `leading`; below `inconclusive`. Slow outcomes are immature in recent days.
- **Pruning has a ceiling**: a loss inside a node that wins overall (one browser losing while desktop wins) is not seen. Write every pruned node in coverage as a blind spot.

## Placebo segments

For every hypothesis name a segment where the mechanism predicts **no effect** (users who never see the changed element, a different step, a different device) and show it is clean. This is worth more than a p-value. A placebo that moves means the cause is something else (seasonality, a release, a measurement change).

## Personas and flow types as candidate generators

Use these to decide what to look for, never as findings. Each needs size from data and a falsifier.

| Candidate | Rule to define it from data | Falsifier |
|---|---|---|
| first-time visitor | no prior visit or order in N days | converts like returning in the same band |
| returning customer | prior order or visit | |
| recognized-not-logged-in | identified by email/cookie, no session login | same rate as logged-in at the same step |
| logged-in | authenticated session | |
| coupon seeker / promo hunter | opens the coupon field, leaves to search, returns | coupon-field openers convert like non-openers |
| price researcher / cart revisitor | multiple cart views, low depth per visit | single-visit buyers show the same pattern |
| high-ticket buyer | cart value above the target's top band | no step-rate break at that value |
| single-item purchase | items count = 1 | |
| reseller / bulk | repeated high-ticket orders from one identity | excluded segment changes totals under 1% |
| assisted-sale | agent code or staff-created | |
| pickup-only, mixed delivery, scheduled delivery, subscription, B2B/corporate | `shipping_type`, flags on order | see `commerce/checkout-scenarios` |

**Persona record**: "This is a hypothesis, not research. Based on: <what>. Written <date>." Add "How to prove this wrong". Tag each statement `[measured] [derived] [observed] [estimate]`. State what the numbers do NOT prove: completed orders describe survivors, analytics say where people leave, never who they are or what they came for. Derive what can be derived; date what cannot.

## Clusters

Unsupervised clusters over session features (steps reached, time, device, cart value, coupon use, errors) can surface unlabeled segments. Keep k small, standardize features, test stability across two windows, then **label by inspecting members** and write a falsifier. A cluster with no interpretation is not a segment; do not ship it.

## Simpson's paradox and mix

Pooling across allocation changes, traffic-mix shifts or promo periods can reverse a trend. Stratify by period and by the confounder (device, source) and combine with weights. If the sign of a gap changes after stratifying, the stratified number is the one to report and the pooled one is a measurement note.

## Cross-control

Within-target contrasts need a cross-reference before being called target-specific. A high-ticket collapse may be market-wide; a segment's gap may match the same gradient on another channel or comparable stores. Hypotheses that flip sign when the control is applied are common; test early.
