---
name: shopify-checkout-structure
description: >-
  How a Shopify store's cart and checkout are structured, which surfaces can be customized at each rung of the
  implementation ladder, and how Shopify customer events map to the checkout funnel. Read when scouting or tasting a
  Shopify store and before proposing a checkout change, to pick the cheapest rung that can ship it.
phases: [recon, taste, hypothesize, prototype]
industries: [commerce]
audience: public
priority: 5
tags: [shopify, checkout, platform, extensions]
---
# Shopify checkout: structure and extension points

Public-level orientation, not a substitute for Shopify's documentation. Plan limits and APIs change: verify
against the current docs before promising a change.

## Recognizing a Shopify store
- A global `window.Shopify` object (`Shopify.shop`, `Shopify.theme`), assets on `cdn.shopify.com`.
- `GET /cart.js` returns the cart as JSON; `/products.json` and `/collections/all` usually exist.
- The shop is reachable at `<handle>.myshopify.com` even when a custom domain is primary.

## Journey and pages
1. **Product / collection pages** are theme-rendered (Liquid templates, Online Store 2.0 sections).
2. **Cart** at `/cart` (or a cart drawer in the theme), driven by the AJAX Cart API (`/cart/add.js`,
   `/cart/change.js`, `/cart/update.js`, `/cart.js`).
3. **Checkout** is hosted by Shopify, not by the theme: contact/identification → shipping address → shipping
   method → payment (→ review), either as a few steps or as one page depending on the store's settings.
4. **Thank-you / order status** page after payment.
Accelerated options (Shop Pay, Apple Pay, Google Pay, dynamic checkout buttons) can start checkout from product
and cart pages, skipping the form steps entirely: segment shoppers by whether they used them.

## What can be changed, by rung of the ladder
| Rung | Surface | Notes |
|---|---|---|
| config | Admin settings: shipping zones/rates, discounts, payment methods, checkout form options (optional/required fields), customer accounts, markets/languages | Fastest, merchant-owned, reversible. |
| theme | Theme Liquid/CSS/JS for product, collection and cart pages; cart drawer; announcement and trust sections | Does not reach the hosted checkout pages. |
| component | Checkout UI extensions (checkout and thank-you surfaces), theme app extensions, checkout branding settings | Shipped as app extensions; the set of available surfaces depends on the plan (advanced checkout customization is largely a Shopify Plus capability). |
| backend | Shopify Functions (discount logic, delivery and payment customization, cart transforms, validation), custom apps, webhooks | Needs a developer and an app; changes business rules, not layout. |
| platform | The hosted checkout's core flow and markup | Not editable; a request to Shopify, or a different strategy. `checkout.liquid` is legacy and being retired in favour of extensions. |

## Measuring it
Shopify's standard **customer events** (web pixels) map onto the commerce `checkout` funnel:
`cart_viewed` → `checkout_started` → `checkout_contact_info_submitted` (identification) →
`checkout_address_info_submitted` / `checkout_shipping_info_submitted` (shipping) → `payment_info_submitted`
(payment) → `checkout_completed` (confirmation). If your export uses other names, override the funnel steps in a
child profile.

## Measurement traps
- The hosted checkout can live on a different domain than the storefront: without cross-domain tracking, sessions
  restart at checkout and the funnel looks like it loses everyone at the hand-off.
- Ad blockers and consent banners drop pixel events unevenly across devices and browsers.
- Accelerated checkouts skip steps: a "missing" shipping step is not a drop-off.
- Orders created outside the storefront (draft orders, POS, subscriptions) inflate conversions relative to sessions.

## Tasting tips
Add an item through the cart page, then go through checkout up to (never including) the payment confirmation;
test a guest and a returning customer, a discount code, a second shipping method and a mobile viewport.
