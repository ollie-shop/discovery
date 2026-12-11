---
name: vtex-native-features
description: >-
  Read before proposing or judging any VTEX checkout change, and before blaming a store for a behavior: what VTEX
  already does without custom code (promotions, logistics, payment conditions, orderForm settings, item services
  and attachments, custom fields), which behaviors are platform defaults rather than store bugs, and which of
  VTEX's agent skills cover implementation.
phases: [taste, hypothesize, judge, prototype]
industries: [commerce]
audience: public
priority: 62
tags: [vtex, checkout, native, configuration, ladder, skills]
---
<!-- audience: public — portable platform method, no merchant or store specifics -->
# VTEX: native features and platform defaults

Before proposing code for a VTEX checkout, check whether VTEX already does it. A native answer sits on the cheapest
rung of the ladder in `vtex-checkout-structure`: the merchant owns it, can reverse it, and platform updates don't
break it. VTEX doesn't support custom checkout scripts (its customization guide says so), so code is the last
resort, not the default ([customization guide](https://developers.vtex.com/docs/guides/checkout-customization-guide)).
And before calling a behavior a store bug, check whether it is VTEX's default.

This is orientation, not documentation: confirm the current behavior in VTEX's Help Center or developer portal
before promising a change, and link the page you used.

## Native answers to common requests
| Request | Native answer | Rung |
|---|---|---|
| Discounts, coupons, buy-together, progressive or free-shipping offers | Promotions and coupons ([promotions](https://help.vtex.com/en/docs/tutorials/regular-promotion)); the cart shows them in the totalizers and in the orderForm's `ratesAndBenefitsData` | config |
| Delivery options, pickup points, scheduled delivery | Logistics: shipping policies, [pickup points](https://help.vtex.com/en/docs/tutorials/pickup-points), [delivery windows](https://help.vtex.com/en/docs/tutorials/scheduled-delivery) | config |
| Installments, interest, which methods appear and when | [Payment conditions](https://help.vtex.com/en/docs/tutorials/how-to-configure-payment-conditions) per payment method | config |
| Minimum order value or quantity | orderForm settings `minimumValueAccumulated` and `minimumQuantityAccumulatedForItems` ([orderForm configuration](https://developers.vtex.com/docs/guides/update-an-account-orderform-configuration)) | config |
| Only logged-in customers can buy | orderForm setting `requiresLoginToPlaceOrder` (same guide) | config |
| Extra data saved with the order (delivery notes, a purchase-order number) | Custom app fields declared in the orderForm settings `apps`, written to the cart's `customData` ([custom information](https://developers.vtex.com/docs/guides/add-and-handle-custom-information-in-the-order)) | config, plus a small UI change to collect it |
| Gift wrap, warranty, installation | Catalog [services](https://help.vtex.com/tutorial/creating-service-for-a-sku--tutorials_252), offered per item in the cart (`offerings`, [cart guide](https://developers.vtex.com/docs/guides/add-service-to-the-cart)) | config |
| Per-item personalization (engraving, a message) | Catalog [attachments](https://help.vtex.com/en/tutorial/what-is-an-attachment--aGICk0RVbqKg6GYmQcWUm), filled per item (`attachments`) | config |
| Header, footer, brand colors | Code tab: `checkout-header` and `checkout-footer` templates, `checkout6-custom.css` ([customization guide](https://developers.vtex.com/docs/guides/checkout-customization-guide)) | theme |
| Layout options without code | [Checkout UI Custom](https://developers.vtex.com/docs/apps/vtex.checkout-ui-custom), unmaintained since June 2023: for new work, write CSS through Checkout UI Settings | theme |

The orderForm settings are account-wide and set through the Checkout API's private configuration endpoint
(`/api/checkout/pvt/configuration/orderForm`): a hypothesis that uses them needs the merchant's credentials and
one API call, not a code change.

When a customization you found in `vtex-checkout-customizations` does what a native feature does, say so in the
rule, and say what the native feature would not cover: "gift wrap added by custom code; catalog services offer it
per item natively, but not the custom preview the store shows".

## Platform defaults, not store bugs
- **Email first.** Identification asks for the email before anything else. A returning shopper who isn't logged in
  gets the profile filled in but partly masked, and must log in to change it
  ([VTEX field reference](https://developers.vtex.com/docs/guides/orderform-fields)). Friction there is the platform's;
  the store can only change the copy and layout around it, or push login earlier.
- **One page, hash routes.** The steps are hash routes in one page, and each step change fires a Google Analytics
  page view, once per tracker (see `vtex-checkout-structure`). Duplicated step page views are the platform's, not
  a tracking bug of the store.
- **Fixed body.** The checkout's HTML body can't be edited, only the header, footer and customization files
  ([customization guide](https://developers.vtex.com/docs/guides/checkout-customization-guide)): a request there is
  on the `platform` rung.
- **Shipping needs a location.** Delivery options and prices appear only after a postal code or address, in the
  cart or in the shipping step (observed on live stores).
- **Payment list as configured.** Methods and installments come from payment conditions; a wrong list is a
  configuration finding.

When a friction comes from a default, write the hypothesis so it says what the store can and cannot change:
copy and layout around the behavior, a component, a configuration, or a request to VTEX.

## Implementation references
VTEX publishes agent skills for building on its platform at `github.com/vtex/skills` (pin a release). Point
prototypers and implementers to the matching skill instead of restating it:

| Change | Skills |
|---|---|
| FastStore storefront sections, overrides, styles | `faststore-storefront` |
| Store Framework blocks, theme app, React components | `vtex-io-storefront-react`, `vtex-io-storefront-theme-app`, `vtex-io-render-runtime-and-blocks` |
| IO back-end apps, routes, Master Data | `vtex-io-service-apps`, `vtex-io-http-routes`, `vtex-io-masterdata` |
| Headless storefronts and checkout behind a proxy | `headless-checkout-proxy`, `headless-bff-architecture` |
| Payment connectors | `payment-provider-protocol`, `payment-provider-framework` |

None of them covers Checkout v6 customization files: `vtex-checkout-customizations` does.

## Example (fictional)
A pharmacy store's custom code blocks the payment step when the cart is under a minimum value and shows its own
modal. The strategist notes that `minimumValueAccumulated` does the same natively, at the config rung, and
proposes switching. The judge checks what the native message says and where it appears before accepting it as
"no worse for the shopper".
