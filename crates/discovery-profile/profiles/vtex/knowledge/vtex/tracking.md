---
name: vtex/tracking
description: >-
  What a VTEX checkout really emits: a page view per hash step (multiplied per tracker), which GA4 ecommerce
  events VTEX's GTM app sends, and how to build the checkout funnel from step page views. Read before computing
  or judging a funnel on a VTEX store.
phases: [data, hypothesize, judge]
industries: [commerce]
audience: public
priority: 5
tags: [vtex, tracking, ga4, gtm, funnel, pageview]
---
<!-- audience: public — portable method, no merchant, store or data-source specifics -->
# VTEX tracking: what the checkout emits

## Step page views are the step signal
VTEX documents that in Checkout v5/v6 "each checkout step (declared in the URL with a different #hash)
triggers a pageview to GA", and that with several trackers the page views are multiplied per tracker
([known issue](https://help.vtex.com/en/known-issues/checkout-firing-google-analytics-pageview-events-multiplied-per-tracker)).
Consequences:

- **Page views are the best step signal VTEX gives.** The profile's primary funnel,
  `vtex_checkout_pageviews`, matches page views whose path ends in `#/cart`, `#/email`, `#/profile`,
  `#/shipping`, `#/payment`, then counts orders from `conversions`.
- **Counts per step are inflated**: several trackers, back-and-forth between steps, and re-renders. Count units
  (sessions or visitors) that reached a step, never raw page views. The funnel already does.
- The fragment must survive ingestion. PostHog's `$pathname` and many exports drop everything after `#`; keep
  the full URL and map `path` so the fragment stays (see `vtex/data-access`). If no row has a `#/` path, the
  funnel is empty: say so, do not read it as 0 % conversion.
- The route names are *observed*, not documented: confirm them on the store during recon.

## GA4 ecommerce events
VTEX's GTM app maps `vtex:*` storefront events to GA4. Its changelog marks `view_cart`, `begin_checkout`,
`add_shipping_info` and `add_payment_info` as "not being sent yet", while `purchase` (on `vtex:orderPlaced`)
carries no such mark; GA4 events are also opt-in in the app settings ("Send Google Analytics 4 Events")
([CHANGELOG, 3.5.0](https://github.com/vtex-apps/google-tag-manager/blob/master/CHANGELOG.md)). The changelog
describes intent, not what a given store sends. In practice:

- Expect the commerce `ga4` funnel to be empty or partial between `begin_checkout` and `purchase` unless the
  store pushes those events itself (custom GTM tags, a third-party pixel app). Check event counts per name
  before using it.
- A funnel that jumps from `view_cart` straight to `purchase` measures the tracking plan, not the shopper.

## Other signals
- `orderFormUpdated.vtex` is a jQuery event fired by vtex.js when the orderForm changes (observed in
  vtex.js usage). It reaches analytics only if a tag listens to it.
- `orderForm.messages` (errors and warnings) are rarely tracked; when they are, they are the best error signal.
- **`purchase` is not "paid".** Pix and boleto confirm later; card payments can be denied after the
  order is placed. Size outcomes on paid orders from the order system when available (`vtex/data-access`,
  `vtex/traps`).

## Checklist before reading a VTEX funnel
1. Which signal feeds each step: step page views, GA4 events, or custom events?
2. Does `path` keep the `#/` fragment? How many sessions have one?
3. Is the numerator orders from the order system, or a `purchase` event? Which statuses count?
4. Is the checkout on another subdomain? Without cross-domain tracking, sessions split at the cart hand-off.
