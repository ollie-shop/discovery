---
name: commerce/demand-and-serviceability
description: Check who arrives (campaign, channel, visitor region) and whether the store can serve each cart at all (delivery area, stock, pickup reach) before reading any device, step or payment gap; how to size unserviceable demand, who owns it, and what part of it is still a checkout problem. Read before the segment tree, when a shipping-step loss appears, and when a store trails a sibling.
phases: [recon, data, hypothesize, judge, report]
roles: [recon, data_analyst, strategist, judge, reporter]
industries: [commerce]
always: false
audience: public
priority: 83
tags: [acquisition, campaign, region, serviceability, shipping, stock, coverage, traffic-mix]
---
<!-- audience: public — portable method, no merchant, store or data-source specifics -->

# Demand and serviceability

A checkout converts only the carts the store is able to deliver or hand over. A cart with no
delivery and no pickup option leaves at the shipping step whatever the interface does. Until
that share is known, every gap measured downstream (device, step, payment, new vs returning)
is partly a statement about who arrived, not about the experience.

It matters most where fulfilment depends on the shopper's area or on local stock (see the
reasoning under the next table). Elsewhere the two cuts below are still cheap: run them and
record them, even when they come back clean.

## Three kinds of cart no interface converts

| Kind | What happened | Typical owner |
|---|---|---|
| Out-of-area demand | the shopper is outside the area the store delivers to or has pickup in | marketing: campaign and listing targeting |
| In-area, no stock | the area is served, but no fulfilment point that serves the channel has the item | catalog and supply: stock shown vs stock real |
| Method mismatch | only pickup exists where the shopper expected delivery, or the reverse | logistics: network and carrier coverage |

**Reasoning, not a measured benchmark:** regional stores, stores fulfilled from physical shops,
perishable or regulated goods and marketplaces with local sellers may be especially exposed. A
national store with one warehouse may face less out-of-area demand but still lack stock. Check
both on the target; store type alone does not establish either share.

## Two cuts that are never skipped

Run them before the fixed segment levels and record each in the coverage ledger with its
number, also when it is clean.

1. **Acquisition.** Sessions and conversions by campaign, then by channel and by visitor
   region. Flag any source with a meaningful volume (at least 100 sessions in the window) and a
   conversion rate under a quarter of the store's. These thresholds are a reasoned default, not
   a benchmark: on a low-traffic store or a short window, use the intervals in
   `core/validation-and-stats` instead.
2. **Serviceability.** Share of carts that received no fulfilment option after the address or
   postal code, overall and by campaign and region. Sources, best first: a per-cart read of the
   offered options; an event that reports what the shipping step had to offer; the shipping
   step's completion rate by region as a proxy (label it inferred).

If either cut cannot be computed, record which one is missing and why in the coverage ledger
and the first lines of the report. When serviceability cannot be computed, treat every
shipping-step finding as unsplit between coverage and interface.

## Reading the result

- A campaign whose sessions concentrate outside the served area and almost never convert is
  paid traffic the store cannot serve. Sibling campaigns that name a region make the contrast.
- A served region with a high no-option share points to stock or network, not to the page.
- Recompute the device and step gaps without the flagged sources and report both versions. A
  gap that shrinks was traffic mix. A gap that survives is a candidate for the experience, not
  yet its cause: stock, delivery coverage and product mix can still differ between devices, so
  it stays unexplained until a mechanism is located.
- The interface cannot tell "no carrier reaches here" from "nothing in stock": the store's
  logistics and inventory configuration can. Ask for it, do not guess.

## Sizing

Unserviceable carts are sized in **sessions and spend**, not in recovered orders.

- Removing out-of-area traffic recovers zero orders by itself. It raises the conversion rate by
  arithmetic and frees spend. Orders gained = freed spend / cost per order of the campaigns that
  do convert, labelled `estimate`. The rate the freed traffic would reach if it all landed in
  the served area is a `ceiling`.
- In-area carts with no option: the ceiling is those carts times the conversion of in-area
  carts that had an option. What is recoverable depends on stock and network decisions outside
  the checkout.
- Never add these to a UI hypothesis's size: a change to the shipping step can only act on
  carts that have an option to choose.

## What is still a checkout item

The dead end itself. Judge it with the journey rule that restrictions surface before effort:
is the shopper told as early as the store can know (product page, cart) that the area is not
served; does the no-option state say why and offer the next step (another address, pickup
nearby, a similar item in stock); does anything else on the page change in that state (totals,
discounts, promises of free shipping) in a way the shopper will read as a penalty. Size it on
no-option carts as a ceiling. Reasoning, not a measured rate: expect a small recoverable share,
because most of these shoppers are outside the area or want an item that is not in stock.

## When the goal compares the store with another

A store that trails a sibling on the same platform may differ only in who arrives and what it
can serve. Compare on carts that had an option, on the same ruler, with the sibling's data
loaded. Without that data the comparison is not measured: say so, and do not present an
internal contrast (mobile vs desktop) as the answer.

## Example (fictional)

Store A, a regional grocery chain, converts 12% of checkout sessions (720 of 6,000); its sister
Store B, same checkout, converts 25%, a 13-point gap. Sessions with no shipping option convert
almost nothing, so each rate is the share of sessions that got an option times the conversion
of those sessions: Store A 55% × 21.8% (720 of 3,300), Store B 96% × 26%. Split on the
original denominator:

- option share: (96% − 55%) × 26% ≈ 10.7 points;
- conversion among sessions with an option: 55% × (26% − 21.8%) ≈ 2.3 points.

Of Store A's 2,700 sessions with no option, 1,400 come from one national campaign (out of area,
owner marketing) and 1,300 are in the area (stock or network, owner supply). Reading: about 11
of the 13 points are carts Store A cannot serve, roughly half from the campaign; the 2.3 points
among carts with an option stay unexplained. Without the campaign, mobile converts 14% and
desktop 20%: that 6-point gap is a candidate to investigate in the checkout, unexplained until
a mechanism is found. The no-option screen is a dead end worth fixing for the shoppers who are
in the area.

## Anti-patterns

- Sizing a shipping-step redesign on all sessions that stalled there.
- Calling a campaign bad without the region cut, or a region bad without the campaign cut.
- Proposing new instrumentation for the no-option state before checking that the shipping
  events do not already carry it.
- Reporting the conversion rise from removing traffic as orders gained.
