---
name: commerce/checkout-journey/payment
description: >-
  Payment stage of the checkout journey: methods and their advantage, total as charged, declines and unknown outcomes, instant payment, primary action; states and items (method order, instant-payment total, next-best method, trust) with defaults and signals. Read when tasting, judging or prototyping payment.
phases: [taste, hypothesize, judge, prototype, draft]
roles: [taster, strategist, judge, prototyper, drafter]
industries: [commerce]
always: false
audience: public
priority: 65
tags: [checkout, journey, payment, installments, instant-payment, decline]
---
<!-- audience: public — portable stage reference, no merchant or template specifics -->

# Payment

**The shopper's question:** "How do I pay, and what exactly will I pay?"

**Settled when:** one method is chosen and filled, the installments (if any)
are chosen, and the final amount is visible next to the action that places the
order (on the action itself by default; see rule 8 of the spine for the store's
choice to keep it off).

**Carries forward:** method, installments, final total, and for methods paid
after the order (instant payment, bank slip, redirect) what the shopper still
has to do.

## What the stage must show

1. **The methods**, each with what makes it worth choosing (installments
   without interest, a discount, a wallet the shopper already uses), in an
   order that puts the store's most chosen method where it is seen first.
2. **The chosen method's content**, expanded in place: card fields, the
   installments, saved cards with only the security code, or for instant
   payment and bank slip, what happens after placing the order.
3. **The total, as it will be charged** with this method and these
   installments: interest as its own line, a method discount as its own line.
4. **The primary action**, with the method and, when settled, the amount
   ("Pay $189.90 with <method>") by default. *Exception:* a store may keep the
   amount off the button, a legitimate trade, as long as the total is visible
   next to it. If something blocks it, it says what.
5. **Reassurance where the doubt is**: beside the card fields, not in the
   footer.

## Rules specific to payment

- **Don't pre-select a method for a new shopper by default.** A pre-selected
  method is compared less and paid with more friction later; an empty choice
  with a clear prompt costs one tap. *Exceptions:* a single available method
  is selected and said; a returning shopper's last method comes selected,
  said as such; a store may pre-select a recommended method on purpose,
  accepting that fewer people compare (spine rule 7).
- **The total changes visibly with the choice.** Interest, a method discount
  or a fee appears as a line the moment the method or the installments change.
- **A declined payment is the most expensive error in the flow.** Keep every
  field filled except the ones the bank requires again, give the reason when
  the gateway gives one, and name the next-best method.
- **An unknown outcome is not a failure.** When the gateway times out, verify
  before telling the shopper anything, and never invite a second charge.
- **Placing the order cannot be pressed twice**, and the waiting screen says
  what is happening and not to close the page.
- **Methods paid after the order** (instant payment, bank slip, redirect)
  show, before the order, what the shopper will have to do after it.
- **Compare like with like.** A struck-through price in the summary compares
  the same base (items before and after discounts), never items against a
  total that includes shipping.

## States

| State | What the shopper must see | Must not |
| --- | --- | --- |
| Loading methods | The list area in place | An empty list |
| No method chosen | The prompt and the action disabled with that reason | A method chosen silently, outside the exceptions above |
| Card field invalid | The field, the reason, on blur | A generic toast only |
| Placing the order | Progress, "don't close this page" | A second press possible |
| Declined | The reason if known, fields kept, the next-best method | Clear the form, blame the shopper |
| Outcome unknown (timeout) | That it is being checked | Ask to pay again before knowing |
| Price or shipping changed at placement | What changed and the new total, before placing again | Place the order with a different total |
| Instant payment created | Code, QR (wide screens), time left, amount, way to switch method | Leave the shopper without the code |
| Instant payment expired | What to do now | Only "time is up" |
| Sign-in required to place | Why, and that the cart and payment are kept | Lose the payment data |

## Items

### Method order and the advantage on each tile

**What it is for:** the shopper sees first the method most people choose, and
why each method is worth it.

**Always true:**
- The advantage shown is calculated from the platform (installments, method
  discount), never typed.
- Pre-selection only in the cases spine rule 7 allows: the single available
  method, a returning shopper's last method (labelled), or a recommendation
  the store makes on purpose.

**Decided per store:**
- Order of methods (instant payment first, card first).
- Which advantage each tile states.
- Whether a returning shopper's last method comes selected.

**Default:** The store's most chosen method first, then the platform order; nothing pre-selected for a new shopper; a returning shopper's last method selected and labelled as such.

**Signals:** method mix of paid orders, share of installments on cards,
average ticket, device mix.

**How to measure:** time to choose a method, method changes per session,
payment-stage completion.

### Instant-payment total

**What it is for:** the shopper sees the lower price before choosing the
method.

**Always true:**
- The discount is calculated in one place and is the same wherever it shows.
- The value shown is the value charged.

**Decided per store:**
- Where it shows (summary, fixed bar, per item) and from which stage.
- Format (the amount with the method, or the percentage off).

**Default:** In the summary and the phone's fixed bar, from the cart, as the
amount with the method name (in Brazil, "R$ X no Pix").

**Signals:** whether the store gives a method discount, share of instant
payment in paid orders.

**How to measure:** share of instant payment among paid orders, payment-stage
completion.

### Next-best method after a decline

**What it is for:** a shopper whose card was declined finishes with another
method instead of leaving.

**Always true:**
- Offered with the reason, never instead of retrying when retrying can work.
- Fields kept.

**Decided per store:**
- Which method is the fallback; after how many declines it is offered.

**Default:** Instant payment, offered after the second decline, or at once when the reason is "no limit".

**Signals:** decline rate, purchase after decline.

**How to measure:** purchase rate in sessions with a decline.

### Trust where the doubt is

**What it is for:** the shopper trusts the page at the moment of entering card
data.

**Always true:**
- Concrete words ("Your data is encrypted") next to the card fields.
- Return and exchange terms reachable from the payment stage, in a modal.

**Decided per store:**
- Which seals and policies, and whether they sit by the card fields, by the
  action, or both (match the reassurance to the ticket size).

**Default:** "Your data is encrypted" beside the card fields; return policy as a link next to the action, opening in a modal.

**Signals:** average ticket, share of first-time buyers.

**How to measure:** payment-stage completion, card-field abandonment.
