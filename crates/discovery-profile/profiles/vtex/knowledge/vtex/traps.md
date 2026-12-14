---
name: vtex/traps
description: >-
  Measurement and tasting traps specific to VTEX: order group vs order, incomplete and payment-pending
  orders, Pix and boleto maturity, marketplace and non-storefront sales channels, secure-subdomain sessions
  and masked recognised shoppers. Read before sizing, comparing segments or accepting a finding on a VTEX store.
phases: [data, taste, hypothesize, judge]
industries: [commerce]
audience: public
priority: 5
tags: [vtex, traps, orders, pix, boleto, measurement]
---
<!-- audience: public — portable method, no merchant, store or data-source specifics -->
# VTEX traps

Each trap says what goes wrong and what to do instead. General Brazilian payment behaviour (Pix, boleto,
installments, CEP) belongs to the market, not to VTEX: this pack covers only how VTEX surfaces it.

## Orders
- **Order group vs order.** One purchase (`og=` on the order-placed page) can produce several orders, one per
  seller or package, with ids like `<group>-01`, `<group>-02` (observed id shape). Count purchases by order
  group: counting orders inflates conversion on multi-seller and split carts.
- **Incomplete orders.** When a payment is refused, or the shopper gives up after clicking to finish, VTEX
  records an incomplete order that is never processed; external payments stay incomplete until approval
  ([incomplete orders](https://help.vtex.com/en/docs/tutorials/understanding-incomplete-orders)). Exclude them
  from conversions; they are a useful error signal for the payment step.
- **Status is a lifecycle, not a flag.** After payment approval there is a cancellation window (30 minutes by
  default), then ready for handling, handling, invoiced
  ([order flow](https://help.vtex.com/en/docs/tutorials/order-flow-and-status)). Map every status explicitly
  to `paid`, `pending` or `cancelled`; the harness only recognises a few English words by itself.
- **Maturity.** Pix and boleto orders confirm asynchronously, and boleto takes days. A window that ends today
  undercounts paid Pix and boleto orders: end the window a few days back, or compare placed orders, not paid.

## Channels
- **Non-storefront orders.** Marketplaces, assisted sales and other sales channels create orders that never
  went through the storefront checkout. Filter conversions to the storefront sales channel (and origin) before
  dividing by storefront sessions.
- **Secure subdomain.** When the checkout runs on another subdomain, sessions split at the hand-off without
  cross-domain tracking: the funnel "loses" everyone at the cart.

## Tasting
- **Masked recognised shoppers.** An email that already bought brings back masked data
  ([orderForm fields](https://developers.vtex.com/docs/guides/orderform-fields)). A taster must never type a
  real email or CPF; with a made-up email this path is not reachable. Report it as untested, not as absent.
- **CEPs.** Shipping options depend on the postal code. A CEP outside the store's coverage shows "no delivery"
  and looks like a bug. Use CEPs recon checked against the cart simulation (`vtex/data-access`).
- **Pix with split checkouts.** VTEX's Pix integration guide says Pix "isn't available for marketplaces that use
  Checkout Split" ([Pix guide](https://developers.vtex.com/docs/guides/payments-integration-pix-instant-payments-in-brazil)).
  A missing Pix option may be a configuration limit, not a bug.

## Judging
Reject or downgrade a VTEX finding when:
- its funnel counts raw page views instead of units (step page views are multiplied per tracker, `vtex/tracking`);
- the numerator counts orders instead of order groups, or includes incomplete or cancelled orders;
- it calls a layout problem what `orderForm.messages` or the cart simulation show is a rule (`config` rung);
- it proposes Checkout UI Custom or a "component slot" in the native checkout (`vtex/checkout`).
