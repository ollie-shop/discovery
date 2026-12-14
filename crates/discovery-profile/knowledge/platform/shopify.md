---
name: platform/shopify
description: >-
  Signs that a store runs on Shopify (window.Shopify, /cart.js, cdn.shopify.com, *.myshopify.com) and what to do when
  the run isn't using the shopify profile. Read during recon of any commerce target.
phases: [recon]
roles: [recon]
industries: [commerce]
audience: public
priority: 4
tags: [shopify, platform, detection]
---
<!-- audience: public — portable method, no merchant, store or data-source specifics -->
# Is this a Shopify store?

Recognition only. The Shopify checkout notes ship with the `shopify` profile and load only when the run uses it.

## Signals
- `GET /cart.js` (or `/{locale}/cart.js`) returns the cart as JSON: it is Shopify's Ajax Cart API
  ([Cart API reference](https://shopify.dev/docs/api/ajax/reference/cart)). This is the strongest signal.
- A `window.Shopify` object. Shopify's own cart examples build URLs from `window.Shopify.routes.root`
  ([Cart API reference](https://shopify.dev/docs/api/ajax/reference/cart)); its other fields (`Shopify.shop`,
  `Shopify.theme`) are *observed*, not documented.
- Every store gets a `myshopify.com` address when it signs up
  ([Domains](https://help.shopify.com/en/manual/domains)). *Observed*: it usually still answers when a custom domain
  is primary, and assets load from `cdn.shopify.com`.

Two or more signals, one of them `/cart.js`, settle it.

## When it is Shopify and the run isn't using `-p shopify`
- Record it with `add_note`: "platform: Shopify" plus the signals you saw (request URL, global, asset host).
- Say in the note that a rerun with `-p shopify` adds Shopify target resolution and the Shopify checkout notes.
- Keep going with the commerce method. Don't guess Shopify specifics this pack doesn't state; they are in the
  profile.

Exception (reasoning): a headless storefront (its own front end on Shopify's APIs) may expose none of the theme signals while
the checkout is still Shopify's. Name which part runs on Shopify.
