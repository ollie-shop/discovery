---
name: platform/vtex
description: >-
  Signs that a store runs on VTEX (window.vtex, /api/checkout/pub/orderForm, *.vtexassets.com) and what to do when
  the run isn't using the vtex profile. Read during recon of any commerce target.
phases: [recon]
roles: [recon]
industries: [commerce]
audience: public
priority: 4
tags: [vtex, platform, detection]
---
<!-- audience: public — portable method, no merchant, store or data-source specifics -->
# Is this a VTEX store?

Recognition only. The deep VTEX knowledge (checkout structure, tracking, data access, traps) ships with the `vtex`
profile and loads only when the run uses it.

## Signals
- Requests to `/api/checkout/pub/orderForm`, the Checkout API's "get current or create a new cart" endpoint
  ([Checkout API](https://developers.vtex.com/docs/api-reference/checkout-api)). This is the strongest signal;
  *observed*: VTEX cart and checkout pages request it as they load.
- *Observed, not documented by VTEX*: globals `window.vtex` or `window.vtexjs`, assets served from
  `*.vtexassets.com`, and hosts such as `<account>.myvtex.com` or `*.vtexcommercestable.com.br` behind the custom
  domain. They can change without notice, so treat any one of them alone as a hint, not proof.
- A checkout at `/checkout/` with hash routes (`#/cart`, `#/email`, `#/shipping`, `#/payment`) is consistent with
  VTEX but not proof (reasoning: other single-page checkouts route the same way).

Two or more signals, one of them the `orderForm` request, settle it.

## When it is VTEX and the run isn't using `-p vtex`
- Record it with `add_note`: "platform: VTEX" plus the signals you saw (request URL, global, asset host).
- Say in the note that a rerun with `-p vtex` adds VTEX target resolution and the VTEX knowledge packs.
- Keep going with the commerce method. Don't guess VTEX specifics this pack doesn't state; they are in the profile.

Exception (reasoning): a store can serve its storefront on VTEX and its checkout elsewhere (a headless or
third-party checkout), or the reverse. Name which part runs on VTEX.
