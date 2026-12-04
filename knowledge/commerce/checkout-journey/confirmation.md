---
name: commerce/checkout-journey/confirmation
description: >-
  Confirmation stage of the checkout journey: outcome first, order number, what is still owed, per-package next step, no dead end; states and items (rich confirmation, pending instant payment) with defaults and signals. Read when tasting, judging or prototyping the order page.
phases: [taste, hypothesize, judge, prototype, draft]
roles: [taster, strategist, judge, prototyper, drafter]
industries: [commerce]
always: false
audience: public
priority: 65
tags: [checkout, journey, confirmation, order-page, instant-payment, status]
---
<!-- audience: public — portable stage reference, no merchant or template specifics -->

# Confirmation

**The shopper's question:** "Did it work, and what happens now?"

**Settled when:** the order number is visible and copyable, the payment status
is unambiguous, and each package says what happens next and when.

**Carries forward:** nothing inside the checkout. Outside it: the confirmation
e-mail, order tracking, and the shopper's trust for the next purchase.

## What the stage must show

In reading order:

1. **The outcome first.** Paid, waiting for payment, or failed, in words. A
   thank-you headline is not a status.
2. **The order number**, copyable, and the e-mail the confirmation goes to.
3. **What is still owed, if anything.** For an instant payment still pending,
   the code, the QR on wide screens, the time left and the amount. For a bank
   slip, the code, the due date and a way to save it.
4. **Each package:** delivery or pickup, the date or window, the address or
   store, who receives it, and what happens next (for pickup: when it is ready,
   what to bring, the store address and hours).
5. **Items and totals**, reachable without hunting.
6. **Where to go next:** order tracking or the account's orders, help or
   contact, back to the store.

## Rules specific to confirmation

- **The status must match the money.** "Thank you for your purchase" over a
  payment that is still pending reads as done; the shopper closes the page and
  the order expires. Waiting states lead the page.
- **A pending payment keeps its code reachable** until it expires, and its
  expiry names the next step (pay again, choose another method), not only
  "time is up".
- **Every package gets its own next step.** One order can mix delivery and
  pickup, and several orders can come out of one checkout; status, payment and
  dates are per order, not taken from the first one.
- **Dates are dates the system can keep.** "Arrives in 3 business days" with
  no date is weaker than "Arrives by Thu, Dec 11"; a date that is not kept is
  a support ticket.
- **No dead end.** The page offers tracking and help, not only "continue
  shopping".

## States

| State | What the shopper must see | Must not |
| --- | --- | --- |
| Paid | Paid, order number, next step per package | Bury the status under a generic thanks |
| Waiting for instant payment | Code, QR (wide screens), time left, amount, what happens after paying | Show "thank you" as if done |
| Instant payment expired | That it expired, whether the order still exists, and the way to pay again | Close silently, leave an English or technical word |
| Waiting for a bank slip | Code, due date, save or copy | Hide it behind a link |
| Redirect payment being verified | That it is being checked, then the result | Land on "thank you" before the result is known |
| Payment refused after redirect | Why, if known, and the way back to payment with the cart kept | Lose the cart |
| Several orders from one checkout | Each order number, each status and payment | Show only the first order's status |
| Loading | The layout in place | A blank page |
| Order cannot be loaded | What happened and a way forward (retry, sign in, help) | Only "something went wrong" |

## Items

### Rich confirmation

**What it is for:** the shopper knows what they bought and what happens next,
package by package, and where to turn if something goes wrong.

**Always true:**
- Copyable order number; payment status in words; per-package next step.
- For pickup: when it is ready, what to bring, the store address.
- Help or contact reachable from the page.

**Decided per store:**
- Which help channels and texts.
- Whether next steps are shown per delivery method.
- Whether items are listed inline or behind a per-package link.

**Default:** Per-package next step on; items behind a per-package link; help points to the store's contact page.

**Signals:** share of pickup orders, contact volume after purchase ("where is
my order"), share of shoppers who open their orders from this page.

**How to measure:** clicks to tracking or orders from the page, contacts per
order in the first days, repeat purchase rate.

### Pending instant payment on the confirmation

**What it is for:** a shopper who chose an instant payment pays it, instead of
leaving with an unpaid order.

**Always true:**
- The code and time left stay visible until payment or expiry.
- The page updates by itself when the payment arrives.
- On expiry, the page says what to do next.

**Decided per store:**
- Whether the shopper can switch method from here.

**Default:** Switching method allowed until expiry.

**Signals:** share of instant-payment orders, expiry rate.

**How to measure:** paid over created instant-payment orders; expiry rate;
code copies per pending order.
