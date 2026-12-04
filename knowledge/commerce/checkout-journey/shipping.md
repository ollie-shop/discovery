---
name: commerce/checkout-journey/shipping
description: >-
  Shipping stage of the checkout journey: postal code first, delivery or pickup as the shopper's choice, dates and prices, address and receiver; states and items (pickup, complete address, operational notices, cut-off time) with defaults and signals. Read when tasting, judging or prototyping shipping, pickup or address.
phases: [taste, hypothesize, judge, prototype, draft]
roles: [taster, strategist, judge, prototyper, drafter]
industries: [commerce]
always: false
audience: public
priority: 65
tags: [checkout, journey, shipping, pickup, address, postal-code, delivery-date]
---
<!-- audience: public — portable stage reference, no merchant or template specifics -->

# Shipping

**The shopper's question:** "Where and when does it arrive, and for how much?"

**Settled when:** every package has one method (delivery or pickup) with its
price and date shown, the address or store is complete, and the person who
receives it is known.

**Carries forward:** address, method per package, delivery window, receiver,
shipping cost in the total.

## What the stage must show

1. **Where:** postal code first (it decides the options), then the full
   address only if it is not complete. A postal code given in the cart is not
   asked again.
2. **How:** delivery or pickup, as a choice the shopper makes; per package
   when packages differ.
3. **When and how much:** each option with its date (an absolute date beats
   "in 3 days") and price; the cheapest and the fastest easy to find.
4. **Who receives:** name and phone, with why the phone is asked; for pickup,
   who collects and what to bring.
5. **The total, updated** with the chosen shipping.

## Rules specific to shipping

- **Never choose for the shopper.** Typing a postal code does not switch the
  cart to pickup or pick a store. If the only way to get the items is a
  change of method, say so and offer it.
- **Ask for the postal code before anything that depends on it**, and don't
  ask for what the postal code already answered. When the postal code covers a
  whole city, ask for the street and number explicitly and say why.
- **Validate on blur; an empty required field says "required", not
  "invalid".** *Exception:* fields that depend on each other (postal code and
  number, document and its type) are checked once both are filled.
- **What is typed is kept**, going back and forth between stages.
- **Restrictions surface before effort.** If an item cannot be delivered to
  this postal code or needs a prescription, say so at the postal code, not
  after the address.
- **The button says where it goes** ("Continue to address" when the next
  screen is the address).
- **Scheduled delivery is a decision**, asked when the option is chosen, not
  as a gate at the end.

## States

| State | What the shopper must see | Must not |
| --- | --- | --- |
| No postal code | The field, labelled, the keyboard that fits the country's format (numeric where codes are digits only; full keyboard for letter codes such as UK or Canada), and a way to look it up | A placeholder as the only label |
| Looking up options | The package area skeletoned | Block the page |
| Invalid postal code | Why (format or not found) and a way to try again | A toast only |
| No option for this postal code | Which items, why, and the exits (another postal code, pickup, remove) | A dash or an empty list |
| One option | It, already applied, with date and price | A selector with one choice |
| Many options | Grouped by kind, best of each easy to find | A long list of carriers |
| Delivery and pickup mixed | Each package with its own method and next step | One cart-wide method that hides the split |
| Scheduled option chosen | Date and window picked in place | A blocking modal at the continue button |
| Saving failed | What failed, the choice kept | A generic or foreign-language toast |
| Unavailable items | Which, why, and the actions | Remove them silently |

## Items

### Retirada (pickup) done well

**What it is for:** a shopper who picks up knows how long it takes and who can
collect, and finds the right store fast.

**Always true:**
- Each store shows when the order is ready, distance and address.
- The person collecting is validated before moving on.
- Pickup is never pre-selected for a shopper who did not choose it.

**Decided per store:**
- Order of stores (distance, readiness, favourite).
- Whether to remember a favourite store.
- Which details of the person collecting are asked.

**Default:** Stores ordered by distance; no favourite store; the collector's name asked only when it differs from the buyer.

**Signals:** share of pickup orders, number of stores, distance distribution.

**How to measure:** share choosing pickup; method changes per session;
progression from shipping.

### Complete address before paying

**What it is for:** the order is not lost to an address without a number or
a wrong neighbourhood.

**Always true:**
- The fields the country's address format requires are required, also when
  the postal code is generic (for example, a house number where addresses
  have one; a building name or "no number" accepted where they don't);
  validated when the shopper moves on, not only at the end.

**Decided per store:**
- Whether to ask for an explicit address confirmation; which fields beyond the
  number are required.

**Default:** The country's required address fields; where house numbers exist,
the number is required with a "no number" option. No extra confirmation
checkbox.

**Signals:** share of generic postal codes, delivery failures for address.

**How to measure:** address-step progression; validation errors per field.

### Operational notices near the action

**What it is for:** the shopper learns a constraint (cold chain, prescription,
business-only, a method rule) before committing, not at payment.

**Always true:**
- A notice has a condition and says what it means for this order.

**Decided per store:**
- Which notices, in which stages, informative or warning.

**Default:** None until the store has a constraint; informative tone, warning only when it blocks the order.

**Signals:** support contacts about the constraint, failures at payment caused
by it.

**How to measure:** progression of sessions that saw the notice.

### Cut-off time

**What it is for:** an honest delivery expectation ("order by 2 pm to receive
tomorrow").

**Always true:**
- The cut-off comes from the platform, disappears once passed, and is never a
  fake countdown.

**Decided per store:**
- Whether to show it, and for which methods.

**Default:** Shown for same-day and next-day methods when the platform provides the cut-off; hidden otherwise.

**Signals:** share of same-day or next-day options.

**How to measure:** share of fast options chosen; progression.
