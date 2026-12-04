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

### Free-shipping progress

**What it is for:** the shopper knows how far they are from free shipping, from
the cart to payment, without a separate box competing with the total.

**Always true:**
- The remaining amount is calculated on what the shopper actually pays (after
  discounts), on the same base the platform uses to grant free shipping.
- It never contradicts the shipping that is charged. If the platform's
  promotion decides free shipping, the progress reads that promotion, not a
  number kept somewhere else.
- States: remaining amount, reached, does not apply (excluded item or
  delivery method), loading.
- The amount is announced in text, not only drawn as a bar.

**Decided per store:**
- Where: inside the summary under "Shipping", at the top of the cart, or both.
- How: progress bar, text only, or text with an icon.
- Which stages: cart only, or cart to payment.
- Where the threshold comes from: store setting, platform promotion, or one
  threshold per delivery method.
- Exclusions by item or seller.

**Default:** Inside the summary under "Shipping", text with a thin bar, from cart to payment, threshold read from the platform promotion.

**Signals:** average order value against the threshold (a cart that usually
lands just below it gains most from a prominent position), whether thresholds
differ by delivery method, share of sessions on phones.

**How to measure:** share of carts that start below the threshold and cross it; average order value of those carts; cart to next stage must not drop.

### Shipping price and date in the cart

**What it is for:** once a postal code is known, the shopper sees what each
package costs and when it arrives, still in the cart, where most leave.

**Always true:**
- Price and date come from the platform's real quote; nothing is estimated.
- Without a postal code, the cart shows a "calculate shipping" entry; with a
  known postal code (returning shopper, typed earlier), the result shows
  directly.
- The postal code and the chosen method carry to the shipping stage; the
  shopper is not asked again.
- One line per package: method, date, price, and a "change" action.

**Decided per store:**
- Grouping: by kind (economy, express, pickup) with the best price and date
  of each, or the full list when there are few options.
- Which option gets a highlight (fastest, cheapest, same day).
- Format: a summary line per package with "change", or the options open.

**Default:** One summary line per package with "change", options grouped by kind; highlight only a same-day or next-day option.

**Signals:** how many quotes the platform returns per package, share of
express or same-day delivery in orders, share of pickup.

**How to measure:** cart to next stage for sessions that saw a shipping price against those that did not; share that changes method in the cart; drop at the shipping stage (it should fall, not move).

### Cross-sell in the cart

**What it is for:** the shopper adds something relevant without leaving the
cart, choosing the variant in place.

**Always true:**
- Never suggest an item that is out of stock or already in the cart.
- Only suggest what ships with the order.
- Variant choice happens in place (a dialog or inline), never on a new page.
- The source of suggestions is pluggable (collection, recommendation engine).

**Decided per store:**
- Strategy: bought together, complete the free-shipping amount, best sellers.
- Price range of suggestions relative to the cart.
- Where (below the items or in the summary) and how many.
- Which stages show it.

**Default:** Off unless the source returns items related to the cart. When on: "bought together", below the items, up to 4, cart only, none priced above the cart total.

**Signals:** average order value and the free-shipping threshold (completing
the amount is the strongest reason to show it), catalogue breadth, whether
the source returns related items or only best sellers (unrelated, expensive
suggestions read as noise).

**How to measure:** add rate from the module, average order value; cart to next stage must not drop (a distraction shows up there first).

### Unavailable items

**What it is for:** a shopper with an unavailable item is unblocked without
guessing the reason.

**Always true:**
- Always say the reason; never only a toast.
- Never remove an item without the shopper's action.
- "Remove all unavailable" asks for confirmation.

**Decided per store:**
- Which reasons exist for this store (out of stock, not delivered to this
  postal code, not sold to this customer type, needs a prescription).
- The main action: move everything to a store that has it, swap for a similar
  item, or remove.
- Where: a dialog on entering the cart, or a notice on the item.

**Default:** A notice on the item with the reason and "remove"; "move everything to a store" only when one store has every item.

**Signals:** frequency of unavailability by reason, whether the store has
pickup points that could serve the order.

**How to measure:** progression of sessions that saw an unavailable item; which action they took (remove, move, swap, leave).

### Coupon wallet

**What it is for:** the shopper picks a coupon instead of guessing a code.

**Always true:**
- Each coupon shows its value and its condition; the best one for this cart is
  marked.
- Applying from the list uses the same flow and states as typing the code.

**Decided per store:**
- Where: open under the field, in a drawer, or a shortcut in the phone's fixed
  bar.
- What "best" means: largest discount, or most likely to apply.

**Default:** Open under the coupon field; "best" = the largest discount that applies to this cart now.

**Signals:** whether the store has a source of available coupons, share of
orders with a coupon.

**How to measure:** coupon success rate (applied over attempted) and rejected attempts per session; cart to next stage for coupon users.

### Installments before payment

**What it is for:** the shopper sees the installment amount before choosing a
method, and whether it holds for the total with shipping.

**Always true:**
- Show only an installment plan that exists at payment; without a real
  simulation, no line.

**Decided per store:**
- Where: on the item, in the summary, in the fixed bar.
- Which plan: the longest interest-free, or the longest overall.
- From which stage.

**Default:** The longest interest-free plan, in the summary, from the cart.

**Signals:** share of card orders paid in installments, average ticket.

**How to measure:** cart to next stage; share of card orders in installments at payment.

### Empty cart that brings the shopper back

**What it is for:** an empty cart is a way back, not a dead end.

**Always true:**
- A message, a main action and room for recommendations. Never an empty
  screen with no way forward.

**Decided per store:**
- Content: the last cart, buy again, or best sellers.
- Where the main action goes: home, a category, search.

**Default:** The last cart if the platform keeps it, otherwise best sellers; the action goes back to the store's home.

**Signals:** share of returning shoppers, whether the platform keeps the last
cart.

**How to measure:** share of empty-cart views followed by a return to shopping or a restored cart.
