---
name: vtex-checkout-structure
description: >-
  Read when scouting or tasting a VTEX store and before proposing a checkout change, to pick the cheapest rung that
  can ship it: how VTEX's native Checkout v6 is structured (steps, orderForm), which surfaces each rung of the
  implementation ladder can change, and measurement traps.
phases: [recon, taste, hypothesize, prototype]
industries: [commerce]
audience: public
priority: 55
tags: [vtex, checkout, orderform, steps, ladder, platform, extensions]
---
<!-- audience: public — portable platform method, no merchant or store specifics -->
# VTEX checkout: structure and extension points

Public-level orientation, not a substitute for VTEX's documentation. Verify against the current docs before
promising a change.

## Recognizing a VTEX store
- `x-vtex-*` response headers, globals such as `window.vtex`, `window.vtexjs` or `__RUNTIME__`, assets on
  `*.vtexassets.com`, requests to `/api/checkout/pub/orderForm`; hosts like `<account>.myvtex.com` or
  `*.vtexcommercestable.com.br` (a custom domain usually fronts them).
- Storefronts come in flavours: FastStore, Store Framework (VTEX IO) and the legacy CMS portal. Most stores keep
  VTEX's native Checkout v6 behind any of them, but some replace it. `vtex-stack-detection` tells them apart.
- This pack describes the native Checkout v6. `vtex-checkout-customizations` covers what a store added on top of
  it, and `vtex-native-features` what VTEX does without code.

## Journey and pages
1. Product and category pages: storefront-specific (theme blocks, FastStore components).
2. **Minicart / cart** and **checkout** at `/checkout`, a single-page app with hash routes. `#/cart` is documented;
   the step routes `#/email` (identification) → `#/profile` → `#/shipping` → `#/payment` are observed in the code,
   not documented, so a store can differ.
3. **Order placed** at `/checkout/orderPlaced/?og=<order group>`.
The checkout may be served from a separate subdomain (for example `secure.` or `checkout.` + the store domain).
An item can be added through the classic add-to-cart URL `/checkout/cart/add?sku=<id>&qty=1&seller=1&sc=1`
(when enabled), which is handy for tasting.

## Data model
Everything the checkout shows comes from the **`orderForm`** (`GET /api/checkout/pub/orderForm`): `items`,
`totalizers`, `value`, `clientProfileData`, `shippingData` (address, `logisticsInfo` with `slas`: delivery and
pickup options), `paymentData` (payment systems, installment options), `marketingData` (coupon, UTMs) and
`messages` (errors and warnings, often the best clue for a failing step). The checkout cookie holds the orderForm
id, so sessions that change domain can lose the cart.

## What can be changed, by rung of the ladder
| Rung | Surface | Notes |
|---|---|---|
| config | Admin settings: promotions and coupons, shipping policies (carriers, pickup points, scheduled delivery), payment conditions and installment rules, required profile fields, gift options | Fastest, merchant-owned, reversible. Many "checkout problems" are rules, not layout. |
| theme | Checkout customization files (`checkout6-custom.css`, `checkout6-custom.js`, header and footer templates) and storefront theme CSS. Checkout UI Custom, unmaintained since 2023-06-01, is a layout editor at this rung | CSS is cheap; JS in the checkout is unsupported by VTEX and fragile against platform updates. |
| component | Checkout code versioned in an IO app (Checkout UI Settings); storefront blocks and FastStore sections. Checkout v6 has no supported component slots | Needs a VTEX IO / frontend developer; versioned and reviewable. |
| backend | VTEX IO apps and services, custom payment connectors (Payment Provider Protocol), Master Data, orchestration around the Checkout API | Changes business logic and integrations. |
| platform | The checkout core: step order, validations, the HTML body | Not editable; a request to VTEX or a different strategy. |

## Measurement traps
- A checkout on another subdomain splits sessions: without cross-domain tracking the funnel "loses" everyone at
  the cart hand-off.
- Checkout v5 and v6 fire a Google Analytics page view on every hash-step change, multiplied per tracker
  ([known issue](https://help.vtex.com/en/known-issues/checkout-firing-google-analytics-pageview-events-multiplied-per-tracker)).
  Step page views are the best step signal VTEX gives, but deduplicate them per session before reading step
  completion.
- Orders can be placed outside the storefront (marketplaces, assisted sales, B2B): align the numerator with the
  denominator before reading conversion.
- `orderForm` messages and payment errors are rarely tracked unless the tracking plan includes them.

## Tasting tips
Add an item, open `/checkout/#/cart`, then walk identification, shipping and payment up to (never including) the
payment confirmation. Test a guest and a logged-in customer, a coupon, pickup vs delivery, an unavailable item and
a mobile viewport.
