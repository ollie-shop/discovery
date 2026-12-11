# vtex

Extends [`commerce`](../commerce). For VTEX stores: Store Framework, FastStore or legacy CMS in
front of VTEX's own checkout.

## First run in five minutes

**1. Browser only** (no data, no credentials):

```bash
discovery -t https://www.mystore.com.br -p vtex
discovery -t acme -p vtex            # a bare account resolves to acme.myvtex.com
```

Recon identifies the storefront and checkout customisations, reads the `orderForm` and checks test
CEPs with the public cart simulation. Synthetic shoppers walk the checkout and stop before the
final action: the labels VTEX uses for it are in `[browser].forbidden`. The default three are the
profile's Pix, boleto and installments shoppers; `--tasters 4` adds the recognised email. Recon is
asked to keep those missions when it defines its own shoppers. Findings are sized by reasoning
only.

**2. + orders.** Export orders from the All Orders admin (CSV) and copy
[`examples/profiles/vtex-orders`](../../../../examples/profiles/vtex-orders/profile.toml) into a
private profile:

```bash
VTEX_ORDERS_EXPORT=./orders.csv discovery -t https://www.mystore.com.br -p ./vtex-orders
```

Its mapping keeps one conversion per order group (the export has one line per SKU), maps every
status to `paid`, `pending` or `cancelled`, and drops every column it does not map, so card
digits, transaction ids and addresses never load. The rules are in the `vtex/data-access` pack.
An export has no sessions, so the run reaches `aggregates` coverage.

**3. + analytics.** Add page views whose `path` keeps the `#/` fragment (GA4 `page_location`, or
PostHog `$current_url`) and the primary funnel, `vtex_checkout_pageviews`, fills in. Load them as
an export with `files` or `command`, mapping `path` from the full URL. `--source posthog` doesn't
fill this funnel yet: it maps `path` from `$pathname`, which drops the fragment. GA4 through the
official MCP waits on ollie-shop/discovery#30.

## What's in it

- **Target resolution.** A bare account (`acme`) resolves to `acme.myvtex.com`. VTEX-owned hosts
  (`myvtex.com`, `vtexcommercestable.com.br`, with an optional `workspace--` prefix) set
  `ids.vtex_account`. Any host gets `attributes.platform = vtex` and the cart as an extra entry
  point. Custom domains cannot be mapped to an account without a registry: pass the account
  yourself, or write a resolver that calls one (see `docs/profiles.md`).
- **Funnel.** `vtex_checkout_pageviews` (primary): page views on `#/cart`, `#/email`, `#/profile`,
  `#/shipping`, `#/payment`, then orders. The commerce `checkout` funnel needs a custom event VTEX
  never emits. The `ga4` funnel is usually empty between `begin_checkout` and `purchase` on VTEX.
- **Segmentation.** Dimensions `sales_channel`, `installments` and `split_order`, and flows
  `pix`, `boleto`, `split_order` and `non_storefront`, on top of the commerce ones. The dimensions
  and the last two flows read `props` keys your mapping writes (`sc` or `sales_channel`,
  `installments`, `packages_count`), on the session or on a conversion linked to it (the
  `vtex-orders` example writes them on the conversion).
- **Shoppers.** `pix_mobile_new`, `boleto_desktop_price_sensitive`, `installments_high_ticket`
  and `returning_email_masked`, listed before the inherited commerce shoppers (pickup included),
  so they are the ones the taste phase samples first.
- **Prompts.** Recon, taster, prototyper (builtin CSS/JS maps to `checkout6-custom.css/js`, the
  theme rung) and drafter.
- **Knowledge** (public; every platform fact links VTEX's documentation):
  - `vtex/checkout`: recognition, routes, the `orderForm`, masked recognised shoppers, and the
    ladder by rung;
  - `vtex/tracking`: step page views, GA4 events from VTEX's GTM app, and funnel checks;
  - `vtex/data-access`: the cart simulation, order lists and exports, the status mapping, and GA4;
  - `vtex/traps`: order groups, incomplete orders, Pix and boleto maturity, channels, and judging.

Store-specific rules and data bindings belong in a private profile with `extends = ["vtex"]`.
