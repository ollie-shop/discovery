---
name: vtex/checkout
description: >-
  VTEX checkout (window.vtex, /api/checkout/pub/orderForm, *.vtexassets.com): structure, hash-routed steps,
  orderForm data model, masked recognised shoppers, and which surface each rung of the ladder can change.
  Read when scouting or tasting a VTEX store and before proposing or drafting a checkout change.
phases: [recon, taste, hypothesize, judge, prototype, draft]
industries: [commerce]
audience: public
priority: 5
tags: [vtex, checkout, platform, orderform, ladder]
---
<!-- audience: public — portable method, no merchant, store or data-source specifics -->
# VTEX checkout: structure and extension points

Public-level orientation, not a substitute for VTEX's documentation. Each platform fact links its source;
behaviour marked *observed* is not documented by VTEX and can change without notice.

## Recognizing a VTEX store
- Globals `window.vtex` / `window.vtexjs`; on Store Framework also `window.__RUNTIME__` (an implementation
  detail, not a contract). Assets on `{account}.vtexassets.com`.
- Requests to `/api/checkout/pub/orderForm`; hosts like `<account>.myvtex.com` or `*.vtexcommercestable.com.br`
  behind the custom domain.
- Storefront flavours: Store Framework (VTEX IO, React), FastStore (headless) and the legacy CMS portal. The
  checkout is VTEX's own in all three; FastStore hands the shopper to it, usually on a separate subdomain.
  A fully headless checkout talks to the Checkout API directly and none of the surfaces below apply.

## Journey and pages
1. **Cart** at `/checkout/#/cart` (the cart link in VTEX's own header sample,
   [Checkout UI Custom](https://developers.vtex.com/docs/apps/vtex.checkout-ui-custom)).
2. **Checkout**, a single-page app on the same path. The step routes `#/email` → `#/profile` →
   `#/shipping` → `#/payment` are *observed*, not documented. Each step change fires a page view
   ([known issue](https://help.vtex.com/en/known-issues/checkout-firing-google-analytics-pageview-events-multiplied-per-tracker));
   see `vtex/tracking`.
3. **Order placed** at `/checkout/orderPlaced/?og=<order group>`. One order group can hold several orders
   (one per seller or package); see `vtex/traps`.

Add items with the cart URL `/checkout/cart/add?sku=<id>&qty=1&seller=1&sc=1` (repeat `sku`, `qty`,
`seller` per item; `sc` once) ([cart URL](https://help.vtex.com/en/docs/tutorials/how-to-assemble-the-cart-url)).

| Commerce stage (`commerce/checkout-journey`) | VTEX route |
|---|---|
| cart | `#/cart` |
| identification | `#/email`, then `#/profile` (personal data, CPF) |
| shipping | `#/shipping` |
| payment | `#/payment` |
| confirmation | `/checkout/orderPlaced/` |

## Data model
Everything the checkout shows comes from the **orderForm** (`GET /api/checkout/pub/orderForm`,
[fields](https://developers.vtex.com/docs/guides/orderform-fields)): `items`, `totalizers`, `value`,
`clientProfileData` (the CPF is `clientProfileData.document`), `shippingData` (address, `logisticsInfo[].slas`:
delivery and pickup options), `paymentData` (payment systems, installment options), `marketingData` (coupon,
UTMs) and `messages`. Read `messages` first when a step fails: it often names the rule that fired.

**Recognised shoppers.** When the shopper is not authenticated, personal data (names, documents, phones,
addresses) is partially masked with asterisks ([fields](https://developers.vtex.com/docs/guides/orderform-fields)).
Typing an email that already bought can bring back a masked profile and address; editing it may ask for login.
Record it as a finding when seen; never try to unmask it.

Whether the CPF is mandatory depends on the store's settings and the payment system
(`paymentSystems[].requiresDocument`): check it on the store, do not assume it.

## What can be changed, by rung of the ladder
| Rung | Surface | Notes |
|---|---|---|
| config | Admin rules: promotions and coupons, shipping policies (carriers, pickup points, scheduled delivery), payment conditions and installments, required profile fields | Fastest, merchant-owned, reversible. Many "checkout problems" are rules, not layout: check `messages` and the cart simulation before calling something a UI bug. |
| theme | `checkout6-custom.css` / `checkout6-custom.js` in Admin > Checkout > Code (legacy CMS: `checkout-custom.css/js`), or the Checkout UI Settings app, which overrides those files ([guide](https://developers.vtex.com/docs/guides/checkout-customization-guide)) | CSS is cheap. VTEX "doesn't support the use of custom scripts" (same guide): JS here is the merchant's risk and breaks on platform updates. |
| component | A custom VTEX IO app around the checkout, or storefront blocks / FastStore components before the hand-off | VTEX's checkout has **no supported component slots**. Checkout UI Custom is a predefined-options editor that writes the theme files, and is no longer maintained since June 1st 2023 ([app](https://developers.vtex.com/docs/apps/vtex.checkout-ui-custom)): never propose it. |
| backend | VTEX IO services, payment connectors, orchestration around the Checkout API | Changes business logic and integrations. |
| platform | The checkout core: step order, validations, markup | Not editable; a request to VTEX or a different strategy. |

## Drafting on VTEX
A builtin draft (`change.css` / `inject.js`) maps to the **theme** rung: the shipped version is
`checkout6-custom.css` (or `.js`). Prefer CSS. The checkout re-renders on every route change, so a draft must
reapply after navigation, and before/after captures must be taken on the same route.
