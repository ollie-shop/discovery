---
name: commerce/checkout-journey/cart-items
description: >-
  Items of the cart stage: free-shipping progress, shipping price and date in the cart, cross-sell, unavailable items, coupon wallet, installments before payment, empty cart. Each states what it is for, what is always true, what is decided per store, the default, signals and how to measure. Read when tasting, judging or prototyping one of these on a cart.
phases: [taste, hypothesize, judge, prototype, draft]
roles: [taster, strategist, judge, prototyper, drafter]
industries: [commerce]
always: false
audience: public
priority: 64
tags: [checkout, journey, cart, free-shipping, cross-sell, unavailable, coupon, installments, empty-cart]
---
<!-- audience: public — portable stage reference, no merchant or template specifics -->

# Cart items

Items of `commerce/checkout-journey/cart`, in the item shape of
`commerce/checkout-journey`.


### Free-shipping progress

**What it is for:** the shopper knows how far they are from free shipping, from
the cart to payment, without a separate box competing with the total.

**Always true:**
- The remaining amount uses the same base the platform uses to grant free
  shipping, confirmed on each store. Items that cannot ship by the free
  delivery method (another seller, pickup only) do not count, and the shopper
  is told so.
- "Reached" is what the platform applied, never the arithmetic: the delivery
  method costs zero in the quote. A cart over the amount with no postcode yet
  reads "enter your postcode to confirm"; a cart over the amount and still
  charged reads "free shipping does not apply to this order". It never
  contradicts the shipping that is charged.
- The threshold is read from somewhere that holds it before the cart reaches
  it. Reasoning: a promotion the cart lists only once it applies cannot tell
  the shopper how far they are. That is how VTEX's cart behaved where we
  checked (observation, not a documented rule).
- States: remaining amount, reached without a quote, reached (charged zero),
  does not apply (excluded item, delivery method or region), loading.
- The amount is announced in text, not only drawn as a bar.

**Decided per store:**
- Where: inside the summary under "Shipping", at the top of the cart, or both.
- How: progress bar, text only, or text with an icon.
- Which stages: cart only, or cart to payment.
- The threshold and the delivery method it frees; one threshold per customer
  group if the store has one. Where it comes from: a store setting by
  default, or the platform's promotion rule where the platform exposes it
  before it applies.
- The base the platform grants on. Reasoning, to confirm per store: often the
  item's own price (not the list price) × quantity of the items that can ship
  by the free method, before the coupon; a store may also grant before or
  after cart-level promotions.
- Exclusions by item or seller.

**Default:** Inside the summary under "Shipping", text with a thin bar, from cart to payment, threshold from a store setting.

**Signals:** average order value against the threshold (a cart that usually
lands just below it gains most from a prominent position), whether thresholds
differ by delivery method, share of sessions on phones.

**How to measure:** two events, `free_shipping_shown` (first render with a known state, not loading, with the state and the remaining amount) and `free_shipping_reached` (when the quote charges zero, not when the arithmetic crosses). From them: share of carts that start below the threshold and cross it; average order value of those carts; cart to next stage must not drop.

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
