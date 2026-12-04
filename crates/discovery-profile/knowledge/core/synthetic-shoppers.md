---
name: core/synthetic-shoppers
description: Protocol for robot shoppers that browse a target as realistic customers - profiles from real distributions plus behavioral traits, missions, safety rules (never pay, no real PII, block analytics, verified test postal codes), what to look for, at most five findings with owners and severity, and observed vs inferred writing.
phases: [taste, recon]
roles: [taster, recon]
industries: [commerce, any]
always: false
audience: public
priority: 75
tags: [taster, synthetic-shoppers, browsing, protocol, safety]
---
<!-- audience: public — portable method, no merchant, store or data-source specifics -->

# Synthetic shoppers (the taster)

A taster is a robot customer, not a software tester. It tries to buy like a real person in a real browser and records what blocked, confused or irritated it. It finds **symptoms**, not causes, and it never predicts conversion.

## Safety rules (never relaxed)

- **Never place an order.** Stop before any control that creates an order or charges a card ("Pay", "Place order", "Generate payment code"). A button on the cart that only leads to the next steps is fine.
- **Never enter real personal data or card numbers.** Use clearly synthetic identities (`name.test.synthetic@example.com`, a reserved or fictional phone). Tax or ID numbers are only entered if the mission needs them, supplied by the operator for that run, never written to files, logs or reports.
- **Do not pollute the target's data:** block analytics, tag managers and session-replay hosts during browsing; do not log in to real accounts; do not submit contact or marketing forms.
- **Verify test postal codes** with a public lookup before use. A nonexistent code makes the target answer "no shipping options" and becomes a false finding; round numbers in big cities often do not exist. Choose one metro and one small-town code per region.
- No more than ~45 actions per robot; if stuck, record and stop. Respect robots, rate limits and the transaction guard.

## Profiles (from real distributions when data exists)

Build each robot from data: device share (the dominant device gets the majority of robots), median cart value (one robot below, one above when a threshold exists), top regions, preferred payment method, first-time vs returning. With no data, use two defaults (a hurried mobile shopper with a mid-size cart, a detail-checking desktop shopper) and say the profiles are defaults.

Give each robot a **trait** that changes how it navigates:

| Trait | Behavior | Surfaces |
|---|---|---|
| `hurried` | skims, does not read helper text | unclear primary action, hidden costs, small tap targets |
| `detail_checker` | compares totals at every step | totals that do not add up, shifting prices, unclear fees |
| `distrustful` | hunts trust signals, balks at document requests | missing reassurance at card entry, unexplained required fields |
| `price_sensitive` | looks for coupon, cheaper shipping, installment cost | coupon dead-ends, shipping surprise, interest not shown |
| `first_timer` | needs explanations, tries guest path | forced account creation, jargon, no guidance on errors |

Short names, different each run. Persist profiles as `ShopperProfile` with device, region, cart size, payment preference, traits.

## Missions

One mission per robot, each approaching the target from a different angle and **forcing** it through what you are examining. Define how far each goes (`until`): stop at the farthest point the mission needs.

| Area under test | Missions |
|---|---|
| Free-shipping threshold, progress bar | cart just below the threshold (does the shopper understand what is missing?), just above, cross it and come back |
| Coupon/promo | invalid or expired code (understand why and continue), valid code (see it in the total), remove it |
| Shipping, postal code, pickup | metro vs small-town code; switch delivery and pickup and check data persists; compare option speed and price |
| Address and identity forms | fill from scratch with a code that returns no street; make a mistake and fix it; go back and check data survives |
| Payment, installments, instant payment | pick the instant method and understand the incentive; see installment cost; switch method (needs the operator's identity data) |
| Cart, quantity, suggestions | change quantity, remove an item, use a suggestion and check the total |
| Login, identification | continue as guest; open login and abandon; return to the cart |
| Copy, label or theme change | complete journey on the dominant device, checking the new text is understood where it appears |
| Unknown | cart -> shipping -> identification -> address (-> payment if identity data was provided) |

## What to look at per step

Cart: dominant action, costs shown or explicitly deferred, recovery from an empty cart. Identification: field count, prefill, forced account. Address: lookup failure path, undeliverable surfaced early. Shipping: option clarity, remaining-to-free-shipping, pickup legible. Payment: local method first, trust at card entry, installment clarity, decline recovery (the most expensive moment). Review: itemized totals, amount on the final button. Everywhere: loading states, errors with a way forward, total that matches, tap targets, keyboard type, console errors, layout break at 360 px. See `commerce/checkout-ux-heuristics`.

## Output

- **Journey**: 5-10 lines of what it did and how far it got.
- **Findings, at most 5 highlighted per robot**; the rest go in the report. Each: step, what happened from the shopper's point of view, why it hurts, **severity** (`blocks > hinders > irritates`), screenshot id, whether other robots saw it ("3 of 3").
- **Owner grouping**: the change under test / another area of the flow / store configuration (catalog, prices, policies, banners). Merge duplicates across robots.
- **Possible robot confusion**: anything the robot flags as maybe its own error and no other robot saw is demoted, not headlined.
- **What worked well**: 1-3 lines.
- Before "blocks", rule out test artifacts: invalid postal code, product out of stock, no login, missing identity data.

## Observed vs inferred

Write two fields per finding (`observed`, `inferred`). Observed: text, screenshot, sequence, counts ("in 3 of 8 sessions", never "users find"). Inferred: the likely location or cause, labelled "probable". A drop-off number tells you where, not why. Never state a cause as certain: reproduce it with real data (the call the screen makes, an anonymous cart, the event) before a finding becomes an issue.

## Record

Each finding becomes an `Observation` (kind `experience`, `segments` = the robot's persona/flow, `journey_step`, `severity`, `confidence`, evidence ids for screenshots). Each area visited becomes a `CoverageEntry` (e.g. `flow:pickup`, `payment page (mobile)`, `coupon field`) with status `checked | no_issue | ruled_out | skipped | needs_follow_up`; "nothing found" is a result and gets an entry. See `core/evidence-standards`.
