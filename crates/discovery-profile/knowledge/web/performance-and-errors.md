---
name: web/performance-and-errors
description: Performance and JavaScript errors for any web experience - Core Web Vitals thresholds, how to measure per segment, when an error is a bug, how to size performance and error losses, and traps.
phases: [data, taste, hypothesize]
roles: [data_analyst, taster, strategist]
industries: [any]
always: false
audience: public
priority: 50
tags: [web, performance, core-web-vitals, errors, bugs]
---
<!-- audience: public — portable method, no target-specific content -->

# Performance and errors

## Core Web Vitals (field data, 75th percentile)

| Metric | Good | Needs work | Poor |
|---|---|---|---|
| LCP (largest content paint) | <= 2.5 s | 2.5-4 s | > 4 s |
| INP (interaction to next paint) | <= 200 ms | 200-500 ms | > 500 ms |
| CLS (layout shift) | <= 0.1 | 0.1-0.25 | > 0.25 |

Measure per segment (device, connection class, browser, step), not only the average: a median can look fine while the 75th percentile on mobile is poor. Field (real user) data decides; lab runs find causes. Often only some metrics are instrumented (frequently only LCP): say which are missing.

## Performance as a cause: how to size

- Compare conversion across latency bins **within the same device and step**; across devices the slow group also differs in everything else. Label `ceiling`: `(rate_fast_bin - rate_slow_bin) x exposure_slow x 30/window_days`.
- Check dose-response (conversion falls as latency rises) and a placebo (a step with no added latency does not move).
- A dated regression after a deploy is a back-test: the metric moved on the deploy date, not before; type it `bug` or `measurement` depending on whether shoppers were affected.
- Typical causes: oversized images, third-party scripts late in the flow, hydration cost, layout shift from late-arriving blocks (reserve space), render-blocking requests, chatty APIs for lookups (postal code, quotes).

## JavaScript errors

- **An error is a bug when it blocks a step** (an action fails, a control is dead, a payment frame never loads). Otherwise it is volume: one coverage line.
- Filter before counting: third-party scripts fire exceptions on every page load; group by signature (message with digits masked, source file, step), never by error class alone. Count distinct sessions or trace ids, not log lines (errors are often logged twice).
- Anchor on the host/store: rage clicks, dead clicks and autocapture may not carry the store id; a filter on the wrong property returns zero and reads as "no rage clicks". Exclude pages from other apps on the same host.
- Size a blocking error as a bug: `sessions_with_error x (paid_rate_without - paid_rate_with)`, with the upper bound (shoppers with the error and no later paid order). Group by the mechanism one fix removes.
- Errors in browsers with low share may still dominate a segment (a wallet failing on one in-app browser): cut by browser and payment method before dismissing.
- Replay evidence is a link plus derived fields; never copy input values or bodies to disk.

## Traps

Bot traffic and headless monitors inflate error counts; consent banners suppress instrumentation unevenly; sampled data hides small segments; tag-manager load order skews LCP timing between groups; staging hosts in production data; layout claims from reconstructed page text (see `core/evidence-standards`).

## Taster checks

Console errors and failed requests at each step, layout shift while totals load, loading states for lookups, time to interactive on a throttled mobile profile, tap targets, behavior on slow networks and in embedded browsers. Record as `technical` observations with the request or message as evidence (no personal data).
