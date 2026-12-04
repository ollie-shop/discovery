---
name: commerce/checkout-journey/cart
description: >-
  Cart stage of the checkout journey: what it must show, cart-specific rules, states, branches, how to measure it, and items (free-shipping progress, shipping price and date, cross-sell, unavailable items, coupon wallet, installments, empty cart) with defaults and signals. Read when tasting, judging or prototyping anything on a cart.
phases: [taste, hypothesize, judge, prototype, draft]
roles: [taster, strategist, judge, prototyper, drafter]
industries: [commerce]
always: false
audience: public
priority: 65
tags: [checkout, journey, cart, coupon, free-shipping, cross-sell, unavailable]
---
<!-- audience: public — portable stage reference, no merchant or template specifics -->

# Cart

**The shopper's question:** "Is this what I want, and roughly what will it cost?"

**Settled when:** items, quantities and coupon are final, and every cost that
is already knowable has been shown. Shipping is knowable as soon as there is a
postal code; until then it is named as deferred, never left out.

**Carries forward:** items, coupon, postal code if given, chosen shipping
method if chosen. Shipping must open pre-filled with both.

## What the stage must show

In reading order on a wide screen: items (main column), then the summary
(side column) with subtotal, discounts, shipping, total and the primary
action. On a phone: items, then the summary, with a fixed bar holding the
total and the primary action.

- **Each item:** image, name, the variant in words (size, colour, voltage),
  unit price with the previous price when discounted, quantity control,
  remove. Anything that changes the price or the date of this item (a fee, a
  pre-order, a restriction) is said on the item, not only in the total.
- **Summary:** subtotal, each discount by origin, shipping (value, "free", or
  "calculated at shipping"), total. The total is the same sum the payment
  stage will charge before payment-method discounts.
- **Coupon:** a field or a link that opens one. Its result is said under the
  field, not in a toast.
- **Primary action:** one, labelled with what happens next ("Continue",
  "Go to checkout"). If something blocks it, the label or a line next to it
  says what.

## Rules specific to the cart

- **One entry point per scope.** Shipping options reached from several places
  (title, summary row, package header, a modal) tend to run different
  behaviours behind different labels. Keep one control per scope, placed so
  its position says what it affects: inside a package for that package, in
  the summary for the order.
- **Count what the shopper counts.** "3 items" for three units of one product,
  or say "1 product, 3 units". A count of lines reads as a lost unit.
  *Exception:* stores selling by weight or by measure count products, and
  say the unit.
- **The same option reads the same in the cart and in shipping.** Same order,
  same words ("Arrives tomorrow" does not become "Tomorrow"), same price.
- **Never choose for the shopper.** Typing a postal code does not switch the
  cart to pickup or pre-select a store; a choice the shopper did not make is
  a surprise about consequence.
- **A discount never disappears silently.** If a change (postal code, item,
  coupon) removes a discount, the cart says which and why at the moment it
  happens.
- **Restrictions show up in the cart, not later.** A prescription, a cold
  chain or a business-only item is named on the item with what it will
  require, before the shopper invests in shipping and identification. Two
  restrictions with different exits never share one look.
- **Coupon feedback stays under the field.** A toast that disappears leaves a
  coloured pill with no explanation; a rejected code gets a reason and a way
  out (try another, see the available ones).

## States

| State | What the shopper must see | Must not |
| --- | --- | --- |
| Empty | Why it is empty if known, and a way back to shopping | Be a dead end, look like an error |
| Loading | The layout already in place, the values that will change skeletoned | Show a previous total as current |
| Quantity changing | The line pending, the total updating once | Let two quick changes race and settle on the wrong count |
| Item unavailable | Which item, why (out of stock, not delivered to this postal code, not sold to this customer type), and an action | Remove it silently, block with a toast |
| Coupon applied | The code, the amount it took off, a way to remove it | Show success when the total did not move |
| Coupon accepted, no discount | That the code is valid but does not apply yet, and why if known | Look identical to "applied" |
| Coupon invalid | The reason in plain words, the code still in the field | Clear the field, blame the shopper |
| Shipping estimate loading | The row pending, the rest usable | Block the cart |
| Shipping estimate failed | That the postal code was not found or not served, and a way to try another | Leave an empty row |
| Below a minimum order | How much is missing, and the action disabled with that reason | A disabled button with no reason |
| Restored or shared cart | Prices, stock and shipping updated, and what changed since | Present stale values as current |

## Branches to walk

Before calling any cart change done, walk it through these flows from
`commerce/checkout-scenarios`: `flow:no_postal`, `flow:simulated_only`,
`flow:returning_saved`, `flow:mixed` (delivery and pickup in one cart),
`flow:pickup`, `flow:express`, `flow:unavailable`, `flow:coupon`,
`flow:low_ticket`, `flow:returning_cart`. A cart-level control must also hold
with several packages and with several sellers.

Also covered by each item, or stated as not applying:

- **Business buyer** (tax id, invoice): restrictions and prices may differ.
- **Marketplace**: several sellers, packages and shipping per seller.
- **Pickup-only store**: no shipping estimate, a store choice instead.
- **Returning, logged-in shopper**: saved postal code, so shipping can show
  on arrival.
- **Accessibility**: totals and changes announced as text, focus kept after a
  quantity change or a removal, targets of at least 44 px.

## How to measure the cart

The stage's job is to move a shopper to the next stage with a cart they still
want. Read it as:

- **Cart to next stage**: sessions that reach identification or shipping over
  sessions that viewed the cart, split by device. The base rate every cart
  change is judged against.
- **Where the cart loses people**: share of sessions that saw an unavailable
  item, a rejected coupon, or a shipping estimate failure, and their
  progression against those that did not.
- **What the cart changes**: average order value and items per order, for
  changes meant to add (cross-sell, free-shipping progress).

Each item below names its own measure in the same terms.

## Items

The cart's items (free-shipping progress, shipping price and date, cross-sell,
unavailable items, coupon wallet, installments, empty cart) are in
`commerce/checkout-journey/cart-items`.
