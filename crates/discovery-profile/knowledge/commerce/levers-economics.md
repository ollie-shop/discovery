---
name: commerce/levers-economics
description: Business levers for commerce (free-shipping threshold, shipping price and method, installments, payment-method discounts, coupons, bundles, pickup incentives, subscriptions) with net per month and break-even lift math, worked examples, the loss-by-lever matrix, benchmarks and a strategy library format.
phases: [hypothesize, judge]
roles: [strategist, judge]
industries: [commerce]
always: false
audience: public
priority: 50
tags: [levers, economics, break-even, pricing, shipping, promotions]
---
<!-- audience: public — portable method, no merchant specifics; all figures fictional -->

# Lever economics

A lever changes the business offer (price, fee, threshold, terms), not the screen. It pays only if the extra orders it brings cover what it gives away on every order that takes it. **Break-even is the lift a test must beat, never a verdict.** A lever with no located loss has no size and stays unranked.

## Inputs (ask once, label the rest)

- Margin per order by category (`m`, in money = margin rate x cohort mean ticket); real carrier cost per order and per shipping method; payment-processing fee by method; financing cost of interest-free installments.
- If unknown: ask the operator once. Still unknown: estimate from public filings of same-vertical retailers, label `assumed` with the source, and **print each business row at the low and the high end** of the range.
- Eligible monthly orders `E` for the cohort and band the lever acts on.

## Formulas

```
c   = take-up x cost per taker, averaged over eligible orders (print take-up at today's share and at 100%)
net = m x dO - c x (E + dO)             dO = incremental orders/month
break-even lift = dO/E = c / (m - c)
threshold change: add  margin_rate x d_ticket x orders  to net  (c/(m-c) covers order count only)
lever ceiling: dO = the located loss (band x step); rank by net at that ceiling, label ceiling
```

A benefit is paid on **every eligible order that takes it**, not only the incremental ones. Print `E` beside the break-even and say whether the audience can read that lift before the deadline (`core/validation-and-stats`).

| margin `m` | cost `c` | break-even lift |
|---|---|---|
| 40 | 8 | 25% |
| 22 | 7 | 46.7% |
| 30 | 2.5 | 9.1% |
| 30 | 6 | 25% |

## Lever catalogue with cost mechanics

- **Free-shipping threshold**: cost is the waived fee on all orders newly above it, plus carrier cost; the threshold also moves the ticket (add the margin on `d_ticket`). Check what share of users sit within a small gap of the threshold (a progress bar helps only them). For a shopper far below it, the bar confirms the cost instead of removing it: consider "shipping from X, free above Y" for small carts.
- **Shipping price or method by cohort**: price the fee against `m`; cost = the cut on orders already paying plus the carrier cost difference on orders that switch.
- **Installments / interest-free**: cost = financing cost x takers (watch approval on high tickets: exposing a longer interest-free option early can change both installments taken and approval; measure both).
- **Payment-method discount** (e.g. instant bank transfer): cost = discount on orders already using it (pure giveaway) + (discount - processing fee saved) on orders that switch. Often a switching saving; always compute substitution.
- **Coupons and promotions**: cost on all redeemers; a visible curated list vs hidden field trades hunters against discount leakage. Size on redemption rate and conversion with vs without (a ceiling, early adopters buy anyway).
- **Pickup incentive**: can have **negative** `c` if pickup saves carrier cost greater than the incentive; the lever may pay with no lift at all.
- **Bundles and cross-sell**: effect on ticket; margin on the added item; guard against cannibalization.
- **Subscription / recurring**: first-order discount vs retention; read on retained orders, not first conversion.
- **Minimum order gates, express shipping, returns promise** ("free returns next to the total" is cheap; its cost is returns volume).
- **UI levers**: steps, fields, components shown to a segment that does not need them. Cost is effort (S/M/L), not money per order.

## Worked example 1: waive a shipping fee (fictional)

Band 60-80, `m = 22`, fee/carrier cost `c = 7` paid on every eligible order, `E = 600`/month, located loss for the band at shipping `dO = 60` (10% lift).
Break-even lift `7/15 = 46.7%`. Net at ceiling = `22 x 60 - 7 x 660 = -3,300`/month. Conclusion printed as-is: it loses money even if it closes the whole loss. Try a partial discount `c = 2`: break-even 10%, net at ceiling `1,320 - 1,320 = 0`. Not worth a test.

## Worked example 2: instant-payment discount (fictional)

Eligible orders `E = 1,000`/month, ticket 100, margin 30, discount 5, processing fee saved when switching 2.5. 40% already use the method (cost 5 each, pure giveaway = 2,000), and 10% more (100 orders) switch from card: cost per switcher `5 - 2.5 = 2.5` (250 in total), while the 400 existing users cost 2,000. `c` averaged = `(2,000 + 250)/1,000 = 2.25`. Break-even lift `2.25/(30 - 2.25) = 8.1%`. Worth testing only if located losses at payment for this segment plausibly yield that lift, or if the switch share is much higher (switchers cost less than existing users, so `c` falls).

## Cross losses with levers (the matrix)

For every located loss (band x step), list every lever that acts at that step and size each cell (variants: free, partial, token price; for a threshold, its value) or state why it does not apply:

| Step | Levers that act there |
|---|---|
| Cart | threshold messaging, shipping estimate, coupon visibility, recommendations |
| Shipping | threshold, price of each method for that band, pickup incentive, delivery date promise |
| Payment | installments, method discounts, wallet/express, trust and decline recovery |
| Post-purchase | returns promise, subscription, loyalty |

**A loss row with an empty cell is unfinished.** The row carries the variant whose break-even sits furthest below the lift that closing the loss gives. The share of the band that already pays for an option is that option's demand and today's take-up.

## Natural experiments and benchmarks

- Past promotions, threshold changes and price moves in the order history are natural experiments when the before and after sit in one regime and pass the placebo and back-test gates: label `estimate`. Date a promo change by hour from the orders themselves. Buyers just above vs just below a threshold is selection: `ceiling`.
- Same-vertical benchmarks (threshold / ticket, shipping share of order, payment mix) from a profile's cross-store data inform a lever; label `transferred` or `verified_secondary`.
- Competitor walks only with the operator's OK, 3-4 same-vertical stores in a clean profile, from the product page to the last step reachable without personal data. Capture price, shipping fee and promise, payment options and installments, help channel, any offer the target lacks. A blocked store is recorded as blocked. A pattern every competitor shares is the market norm, not a candidate. A difference is an unsized candidate until a located loss sizes it.

## Strategy library entry (profile packs)

`id`, type (component, promo, shipping, price, config), segment, mechanism, precondition, signal, evidence (one line per store, level `measured | observed | unmeasured`), reuse, watch out, validate (unit, primary metric, guardrail). Check preconditions on the target; a match is a candidate, sized on local data, labelled `transferred`.

## Anti-patterns

Free shipping for everyone; a discount aimed at a segment that already converts (giveaway); copying a competitor's lever with no located loss; reporting revenue lift without margin; ignoring substitution; treating break-even as a pass; proposing during a change freeze.
