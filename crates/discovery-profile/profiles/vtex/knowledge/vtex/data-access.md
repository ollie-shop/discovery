---
name: vtex/data-access
description: >-
  Where VTEX data lives and how to get it into the canonical tables: the session-bound orderForm, the public
  cart simulation (verify test CEPs), order lists and exports (limits, auth, status mapping), and GA4.
  Read when planning data for a VTEX run, mapping an order export, or checking a test CEP.
phases: [recon, data, judge]
industries: [commerce]
audience: public
priority: 5
tags: [vtex, data, orders, oms, simulation, ga4]
---
<!-- audience: public — portable method, no merchant, store or data-source specifics -->
# VTEX data access

## In the browser (no credentials)
- **orderForm** (`GET /api/checkout/pub/orderForm`): the current shopper's cart, bound to the checkout cookie.
  Good for reading what the shopper sees (totals, SLAs, payment systems, `messages`); it is one session, not data.
- **Cart simulation** (`POST /api/checkout/pub/orderForms/simulation`,
  [Checkout API](https://developers.vtex.com/docs/api-reference/checkout-api)): items, seller, country and a
  postal code in, shipping options and prices out
  ([regular order guide](https://developers.vtex.com/docs/guides/creating-a-regular-order-with-the-checkout-api)).
  It sits under the public `pub` path; the reference does not state its auth, so check that it answers without
  credentials. Recon uses it to verify each test CEP before tasters rely on it: a CEP with no SLA means "outside
  coverage", not "bug".

## Orders (the numerator)
- **List orders** (`GET /api/oms/pvt/orders`) needs an AppKey/AppToken with order permissions. It paginates
  with `page` and `per_page`, is capped at 30 pages per query, and filters by `f_creationDate`, `f_status` and
  other Admin filters ([filters in API](https://developers.vtex.com/docs/guides/using-orders-management-filters-in-api)).
  Slice long windows by date to stay under the page cap. The All Orders admin shows orders from the last two
  years ([All Orders](https://help.vtex.com/tutorial/orders-list--tutorials_200)).
- The harness `http` source cannot paginate yet (ollie-shop/discovery#30), so the API cannot be bound directly.
  Use an export instead.
- **Export** from the All Orders admin, then load the file with the `vtex-orders` example profile
  (`examples/profiles/vtex-orders`, copied into a private profile that extends `vtex`). The export is
  `;`-separated with one line per SKU, and carries customer, address and card fields (observed in exports).
  The example's mapping follows these rules:
  - `conversion_id` = the **order group** (`Order` without its `-01` suffix), not the per-seller order
    (`vtex/traps`), with `distinct_on = "conversion_id"` so the SKU lines and split orders fold into one row;
  - `value` = `Payment Value`, what the shopper paid for the group (`Total Value` is per order);
  - `status` mapped explicitly (`CASE … THEN 'paid' | 'pending' | 'cancelled'`) from the raw English status,
    with payment approved, cancellation window, ready for handling, handling and invoiced as `paid`
    ([order flow](https://help.vtex.com/en/docs/tutorials/order-flow-and-status));
  - `payment_method` from the payment system, `shipping_type` from the address type (`pickup`), and the sales
    channel, origin, installments and SLA type kept in `props` so non-storefront orders can be filtered;
  - `unmapped = "drop"`: the scrubber drops names, documents, emails, phones and postal codes by column name,
    but not card digits, TID, NSU or address fragments (number, complement, neighbourhood). Dropping every
    unmapped column keeps them out.
- **Paid only.** Funnels count every conversion that is not `cancelled`, `pending` included. When sizing,
  filter `status = 'paid'` and say how many pending orders (Pix, boleto) the window holds.
- Orders cannot be joined to sessions without a shared id: an export gives `aggregates` coverage
  (conversions without sessions). Say so when sizing.

## Analytics
- **GA4** is the analytics source most VTEX stores have. A GA4 path (official Google Analytics MCP with a
  reshape) is tracked in ollie-shop/discovery#30. Until then, a GA4 or BigQuery export loads through `files` or
  `command` with a mapping that keeps the full `page_location` (with its `#/` fragment) in `path`
  (`vtex/tracking`).
- **PostHog**: `--source posthog` maps `path` from `$pathname`, which drops the `#/` fragment, so the
  hash-step funnel stays empty with it (the source has no `columns`). For the funnel, export page views
  with `properties.$current_url AS path` and load the file through `files` or `command`. Say which one the
  run used: an empty funnel on `--source posthog` is the mapping, not 0 % conversion.

## Not data sources
VTEX's Developer MCP searches VTEX documentation and the API reference
([Developer MCP](https://developers.vtex.com/docs/guides/vtex-developer-mcp)); it does not read store data.
Use it to check a platform fact, not to size a finding.
