---
name: vtex-stack-detection
description: >-
  Read first in recon on a VTEX store, before reading checkout customizations or saying where a change would ship:
  which stack serves it (FastStore, Store Framework, legacy CMS, headless), whether the checkout is native Checkout
  v6, replaced, or doubled by a third-party checkout, and the account name. Headers first, request URLs and HTML
  as fallback.
phases: [recon, taste, hypothesize]
industries: [commerce]
audience: public
priority: 60
tags: [vtex, detection, platform, checkout, faststore, store-framework]
---
<!-- audience: public — portable platform method, no merchant or store specifics -->
# VTEX: detecting the stack

On VTEX the storefront and the checkout are separate systems. Any storefront can sit in front of the same native
checkout, and a store can replace the checkout while keeping its storefront. Detect both: together they decide
which rungs of the ladder in `vtex-checkout-structure` a change can use, and which customizations to read
(`vtex-checkout-customizations`).

## Headers first
VTEX responses carry router headers. `x-vtex-janus-router-backend-app` names the backend that served the response,
which classifies a store from two requests (a HEAD is enough):

| Request | Header | Means |
|---|---|---|
| `/` | `faststore-…`, usually with `x-powered-by: Next.js` | FastStore storefront |
| `/` | `io-production-vstore-…`, with `x-vtex-renderer: render@…` and `x-vtex-product: store` | Store Framework (VTEX IO) storefront |
| `/` | `portal-…`, with `powered: vtex` | Legacy CMS (portal) storefront |
| `/checkout/` | `prtlv2-…` | VTEX's native checkout, whatever the storefront |
| `/checkout/` | a redirect | Follow it before deciding: a native checkout can live on a `secure.` or `checkout.` subdomain. Native if the destination answers with `prtlv2-…` and loads `checkout-ui/v6` |
| `/checkout/` | any other backend, at the end of any redirects | The checkout was replaced (see below) |

Any `x-vtex-*` header confirms VTEX. VTEX doesn't document these values: the mapping above was observed on seven
live stores (FastStore, Store Framework, legacy CMS, native and replaced checkouts) in December 2026. They can
change without notice, and a proxy in front of the store can strip them. When they are missing or ambiguous, fall back to
the signals below, which a browser session also shows in its network log.

## Request URLs and HTML
| Stack | Signals |
|---|---|
| FastStore | Assets under `/_next/static/`, a `__NEXT_DATA__` script, VTEX's `io2.vtex.com/rc/rc.js` |
| Store Framework | Assets on `<account>.vtexassets.com/_v/public/assets/…`, `vtex.render-runtime@8.x` bundles, a `__RUNTIME__` object with `"account":"<account>"` |
| Legacy CMS | Assets on `<account>.vteximg.com.br/arquivos/` and `/scripts/`, `io.vtex.com.br/portal-ui/…` scripts |
| Native checkout | `/checkout/` loads `io2.vtex.com/checkout-ui/v6.<version>/script/init.js` and requests `/files/checkout6-custom.js` and `/files/checkout6-custom.css`; its HTML sets `vtex.accountName = "<account>"` |

The account name is often not the host name: a custom domain fronts an account with another name. The checkout
HTML and the `vtexassets` host give it away; record it, because app vendors in customization files are matched
against it.

## When the checkout was replaced
`/checkout/` not served by the native checkout means one of:
- **A checkout built on VTEX IO**: a Store Framework route (often under another path) whose runtime lists checkout
  apps such as `vtex.checkout-container` and `vtex.checkout-resources` next to the store's own `<account>.checkout…`
  apps. Its headers look like any other Store Framework page; only the runtime shows it is a checkout.
- **A checkout built in the legacy CMS**: a portal page that drives the cart with `vtex.js`
  (`io.vtex.com.br/vtex.js/…`) and the Checkout API.
- **A headless checkout or a proxy**: another backend answers on `/checkout/`, or its redirects end somewhere
  that isn't the native checkout. The storefront may still be VTEX.

In all three, the native structure, the `checkout6-custom.*` files and the ladder in `vtex-checkout-structure`
apply only partly. Walk the real flow, note which steps and states differ from native, and say so in the context
check instead of assuming VTEX defaults. Headless storefronts built on FastStore but hosted by the store follow
the same rule: confirm the checkout separately.

## A third-party checkout on top of the native one
Some stores keep the native checkout and add a second way to pay through a third-party app: a button in the cart
or the payment step that opens the vendor's own checkout in an iframe or overlay. Signals: an iframe or requests to
a `checkout.` host of another company, scripts from the same vendor, and CSS classes or JS globals carrying the
vendor's name in `checkout6-custom.*` (often without a source marker). Record it as a second checkout path: who
runs it, where it starts, and which shoppers see it. Walk both paths when you can; until then, mark the vendor's
path as not walked, and size findings on the native path only.

## What to record
One `add_note` with: storefront stack and the signal that proved it, checkout (native v6 with its version,
replaced and how, or doubled by a third-party checkout), account name, and anything you could not confirm, such
as headers you could not read. Later phases use it to place changes on the
ladder.

## Example (fictional)
Store A answers `/` with `faststore-…` and `/checkout/` with `prtlv2-…`; the checkout loads `checkout-ui/v6.156.1`
and sets `vtex.accountName = "storea"`. Note: "FastStore storefront (header), native Checkout v6.156.1, account
`storea`. Checkout changes go through checkout customizations, storefront changes through FastStore sections."
