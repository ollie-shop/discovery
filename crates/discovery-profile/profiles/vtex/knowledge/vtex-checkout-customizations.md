---
name: vtex-checkout-customizations
description: >-
  Read in recon once the checkout is native Checkout v6, and before blaming the platform for a checkout behavior:
  where a store's customizations live (checkout6-custom.js and .css, Checkout UI Settings, Checkout UI Custom,
  third-party apps), how to read them without loading megabytes of minified code, and how to record the business
  rules they implement with owner, confidence and source.
phases: [recon, taste, hypothesize]
industries: [commerce]
audience: public
priority: 58
tags: [vtex, checkout, customization, business-rules, checkout6-custom]
---
<!-- audience: public — portable platform method, no merchant or store specifics -->
# VTEX Checkout v6: customizations and business rules

Every store on the native checkout (see `vtex-stack-detection`) runs the same template. What differs is
configuration, set in the admin, and customization, the code the store adds on top. Business rules hide in both.
This pack covers the code; `vtex-native-features` covers what configuration and the platform do by themselves.

## Where customizations live
The checkout loads two public files on every step: `/files/checkout6-custom.js` and `/files/checkout6-custom.css`.
According to VTEX's [checkout customization guide](https://developers.vtex.com/docs/guides/checkout-customization-guide),
they are written in one of these ways:
- **Admin, Checkout settings, Code tab**: the two files plus `checkout-header` and `checkout-footer` HTML
  templates. The HTML body of the checkout cannot be edited.
- **Checkout UI Settings** (`vtex.checkout-ui-settings`): an IO app published under the store's own vendor; the
  files come from its `checkout-ui-custom` folder, are versioned with the app, and override what the admin holds
  ([guide](https://developers.vtex.com/docs/guides/vtex-checkout-ui-settings)).
- **Checkout UI Custom** (`vtex.checkout-ui-custom`): an admin screen with predefined options (colors, text sizes,
  unit prices…). Installing it replaces both files with generated ones. VTEX stopped maintaining it in June 2023
  ([app](https://developers.vtex.com/docs/apps/vtex.checkout-ui-custom)).
- **Other IO apps**, VTEX's and third parties', can add their own code to the same files.

`checkout-instore-custom.*` files belong to VTEX's in-store Sales App, not to the online checkout.

## Read the outline first
The files range from a few hundred bytes to several megabytes of minified code. Never pull a large file into
context whole.
1. **Size.** Note the bytes of each file.
2. **Sections.** Files assembled by IO apps carry one marker per app: `/* source: <vendor.app@version> */`
   (observed on live stores, not documented). Split there. A file without markers was pasted in the admin: it is the store's code, but it can carry other vendors'
   code pasted in with it. CSS class prefixes, JS globals or function names, hosts and iframes that carry another
   company's name mark those parts: attribute them to that vendor, not to the store.
3. **Owner, from the vendor** (the part before the first dot):

   | Vendor | Owner | What to do |
   |---|---|---|
   | The account name | The store's own code | The main source of business rules |
   | `vtex` | A standard VTEX app | Name the app; don't extract rules from its code. `vtex.checkout-ui-custom` means the store uses the predefined options: judge their effect on screen, not the code |
   | Anything else | A third-party app | At least one rule per app: infer its purpose from the name and from what it changes on screen |

4. **Budget.** Read sections under about 50 KB. Larger ones usually bundle libraries (React, Vue, jQuery,
   polyfills): search them for the signals below and read only the lines around each hit.

If your tools can't open a file in parts, don't load it whole. Use what the checkout's network log shows
instead: IO app bundles named `vendor.app@version`, the `/_v/` routes and third-party hosts it calls, and iframes.
Record the files as not read, with their size when known, so later phases see the gap.

## Signals worth searching for
In the JS:
- **Cart writes**: `vtexjs.checkout.` calls such as `addToCart`, `updateItems`, `removeItems`, `sendAttachment`,
  `addDiscountCoupon`, `calculateShipping` ([vtex.js for Checkout](https://developers.vtex.com/docs/guides/vtexjs-for-checkout)),
  and requests to `/api/checkout/pub/orderForm`.
- **Reactions to the checkout**: listeners on `orderFormUpdated.vtex` (fired by vtex.js when the orderForm
  changes), on `hashchange`, or on step routes (`#/cart`, `#/email`, `#/profile`, `#/shipping`, `#/payment`).
- **Other endpoints**: `/api/dataentities/` (Master Data), `/_v/` (IO app routes), other `/api/` modules and
  external hosts. Each one is an integration.
- **Inserted UI**: HTML strings, `append`, `prepend`, `insertAdjacentHTML`, and shopper-facing copy in string
  literals (banners, messages, labels).
- **Conditions**: branches on payment system ids, seller, delivery option, postal code, cart value or quantity,
  and logged-in state.

In the CSS:
- `display: none` on a native element removes a feature from the shopper (the coupon field, a payment method,
  gift options).
- The reverse also happens: some native options ship hidden and a stylesheet turns them on, such as the
  foreign-document option in the profile step (seen in VTEX's own demo store).
- Restyled steps, moved blocks and brand colors are interface, not rules, unless they hide or add content.

## What counts as a business rule
A deliberate change to what the shopper can do, sees or pays, that a product manager would document:
- steps added, skipped, reordered or gated;
- payment methods restricted or shown on conditions, custom providers;
- shipping validations, free-shipping thresholds, pickup changes;
- cart restrictions or features (minimums, maximums, merge, share, gift wrap);
- validations beyond the native form (document lookups, postal code APIs);
- integrations that change the experience (loyalty, cashback, pharmacy benefits, personalization);
- UI added or hidden that carries business content (banners, progress bars, modals, extra fields).

Don't report bundled libraries or framework internals, VTEX's default behavior, or tracking the shopper never
sees. Exception: when tracking is the only trace of an integration, record one rule in `analytics`.

Consolidate: one rule per feature, not per function. Describe what it does to the shopper, not how the code does
it.

## Record each rule
One `add_note` per rule, in this shape, so later phases can filter them:

`Rule [category] (owner, confidence): name — what the shopper meets — source — status`

- **category**: shipping, payment, catalog, user-experience, interface, profile, analytics, integration, other.
- **owner**: store code, VTEX app, third-party app, or native config.
- **confidence**: high (clear business intent), medium (likely a rule, could be standard), low (inferred from a
  name).
- **source**: file and section (`checkout6-custom.js`, `<vendor.app@version>`) or an evidence id.
- **status**: `verified (E-…)` only when the walk showed it on screen; `seen in code` otherwise. Code that never
  shows up may be dead: say so instead of counting it as a rule the shopper meets.

## Example (fictional)
Store B (account `storeb`) has a 320 KB `checkout6-custom.js` in three sections: `vtex.checkout-ui-custom@0.20.2`
(290 KB), `partnerco.loyalty-widget@1.0.1` (6 KB) and `storeb.checkout-ui-settings@1.4.0` (24 KB). The last is the
store's own code: it listens to `orderFormUpdated.vtex` and inserts a banner with the amount left for free
shipping. The store's section of the CSS hides the coupon field. Notes:
- "Store uses Checkout UI Custom predefined options (VTEX app, unmaintained since 2023)."
- "Rule [shipping] (store code, high): cart banner with the amount left for free shipping — source
  `storeb.checkout-ui-settings@1.4.0` — verified (E-003)."
- "Rule [user-experience] (store code, high): no coupon entry in the checkout — source `checkout6-custom.css`,
  `storeb.checkout-ui-settings@1.4.0` — verified (E-004)."
- "Rule [integration] (third-party app, medium): loyalty points shown in the cart — source
  `partnerco.loyalty-widget@1.0.1` — seen in code, not seen on screen."
