---
name: commerce/checkout-journey
description: >-
  The checkout journey as knowledge an agent can build or investigate from: the stages (cart, identification, shipping, payment, confirmation), what each must settle, what carries between them, rules across stages, and per-stage references with states and items (always true, default, decided per store, signals, how to measure). Read before prototyping or judging a checkout change, before building a checkout from scratch, or to place a finding on a stage and item.
phases: [taste, hypothesize, judge, prototype, draft]
roles: [taster, strategist, judge, prototyper, drafter]
industries: [commerce]
always: false
audience: public
priority: 70
tags: [checkout, journey, cart, shipping, payment, confirmation, states, design]
---
<!-- audience: public — portable journey, no merchant or template specifics. A private profile can extend it with how its own template implements each stage -->

# Checkout journey

A checkout is a sequence of decisions the shopper makes about money, delivery
and identity. Each stage exists to settle one of them. A stage is done when
its decision is settled and visible; it is badly designed when the shopper has
to settle something that belongs to another stage, or learns something late
that an earlier stage could have told them.

This file is the spine. Each stage has a reference with what it must do, its
states, and the improvements that hang on it. General design rules are not
repeated here: hierarchy, states and copy live in `commerce/checkout-ux-heuristics`,
`commerce/checkout-scenarios` and `commerce/checkout-copy`, and this skill cites them by name.

## The stages

| Stage | The shopper's question | Settled when | Carries forward | Reference |
| --- | --- | --- | --- | --- |
| Cart | "Is this what I want, and roughly what will it cost?" | Items, quantities and coupon are final, and the shopper has seen every cost that is already knowable | Items, coupon, postal code if given, chosen shipping if given | `references/cart.md` |
| Identification | "Who is buying?" | One contact the store can reach (email, sometimes phone or tax id) | Contact; for a returning shopper, saved addresses and cards | `references/identification.md` |
| Shipping | "Where and when does it arrive, and for how much?" | One delivery method per package, with price and date shown | Address, method, delivery window, shipping cost in the total | `references/shipping.md` |
| Payment | "How do I pay, and what exactly will I pay?" | One method chosen and filled, the final amount on the action | Method, installments, final total | `references/payment.md` |
| Confirmation | "Did it work, and what happens now?" | Order number visible, next step per package stated | — | `references/confirmation.md` |

The order is a convention, not a law. Stores merge stages (identification
inside shipping), skip one (no shipping for digital goods) or ask for a piece
of information early (postal code in the cart). Each of those is fine if two
rules hold: nothing is asked twice, and nothing is asked before the shopper can
see why it is needed.

## Rules that hold across stages

1. **Money never surprises.** Every cost that is already knowable is shown at
   the earliest stage that can know it, and the total means the same thing on
   every stage. A cost that is not yet knowable is named as deferred
   ("calculated at shipping"), never silently left out. See
   `commerce/checkout-ux-heuristics` › Money and consequence. *Exception:* none.
2. **What is given once is kept.** A postal code typed in the cart pre-fills
   shipping; a contact typed in identification pre-fills payment where the
   gateway asks again. Going back never clears a field. *Exception:* card
   security codes and anything the payment provider requires to be typed
   again; say so where it is asked.
3. **Completed stages collapse to one line.** The value and an edit action,
   so the current stage opens the screen. Editing is one action away.
   *Exception:* a review screen, or a phone layout where the store chose
   expanded summaries; costs vertical space.
4. **One primary action per stage**, and its label says what happens next.
   *Exception:* express wallets sit beside it as a clearly secondary,
   named alternative.
5. **The summary is persistent.** Items and total stay reachable on every
   stage; on phones, a fixed bar with the total and the primary action.
   *Exception:* none on any viewport width; check the widths between phone
   and desktop layouts too.
6. **Every stage has its unhappy paths designed.** Empty, loading, error,
   partial and blocked states are listed in each stage reference, not left to
   the builder. See `commerce/checkout-scenarios`.
7. **Never make a consequential choice the shopper did not make.** Typing a
   postal code does not move the cart to pickup or pick a store; a payment
   method is not pre-selected for a new shopper. *Exceptions:* a single
   available option is applied and said ("Only option: …"); a returning
   shopper's last choice comes selected and labelled; a store may pre-select a
   recommended option on purpose, accepting the cost that fewer people compare
   and some overpay (every recommendation states its cost).
8. **The action says where it goes.** "Continue to address" when the next
   screen is the address; the amount on the button that charges, once
   settled. *Exception:* a store may keep the amount off the final button; it
   is a legitimate trade (one last look at the number), not an error.
9. **Restrictions surface before effort.** Anything that will block the order
   (prescription, delivery area, business-only, minimum order) is said at the
   earliest stage that can know it. *Exception:* a restriction that depends on
   data not yet given (postal code, document) is announced as possible on the
   item ("may need a prescription") and confirmed when the data arrives.
10. **Every stage is measurable.** Each stage reference says how to read its
    progression and which states must send an event; a state with no event
    cannot be improved on purpose. *Exception:* none; a missing event is a
    gap to list, not a reason to skip the measure.
11. **Real content, not mock content.** Every stage holds the longest
    realistic values: a four-line address complement, a 90-character product
    name, a 40-item cart, several packages and sellers. *Exception:* none.

## References

| Stage | Reference |
| --- | --- |
| Cart | `references/cart.md` |
| Identification | `references/identification.md` |
| Shipping | `references/shipping.md` |
| Payment | `references/payment.md` |
| Confirmation | `references/confirmation.md` |

Read one with `knowledge_read {id: "commerce/checkout-journey", file: "references/cart.md"}`.

## How an item is written

Each improvement or rule that belongs to a stage is written in the same shape,
inside that stage's reference, so a builder and a judge read it the same way:

- **What it is for**: the shopper problem it removes, in one sentence.
- **Always true**: rules no store may change (how a value is calculated, which
  states exist, what it must never contradict).
- **Decided per store**: the options that exist and which one fits, with the
  signals to look at (ticket size, catalogue, delivery mix, traffic).
- **Default**: the option a builder uses when no signal says otherwise.
- **Signals**: the data that decides between the options, and where to read it.
- **How to measure**: the number that says whether it worked, in the
  stage's terms (progression to the next stage, order value, error rates).

A private profile can extend each item with how its own template implements it, where the item lives (template, configuration, generated per store), the events that measure it and the evidence behind it.

## Before building or changing anything

Answer four scope questions in one line and state them: what exists, whether the change touches the surface or the rule
underneath, who pays for a mistake (a shared template = every store), who builds it
next. Then:

- **Choose containers by cost**, cheapest first: in place, inline expansion,
  modal, new stage (`commerce/checkout-ux-heuristics` › Hierarchy and layout). On phones a modal is often
  right for what is inline on desktop; say it is a viewport constraint.
- **Use the item's Default** unless a signal says otherwise, and say which
  signal moved it.
- **A change to a shared template checks who overrides the slot** before changing it
  (every recommendation states its cost).
- **The same per-store component built three times is a knowledge gap.** If
  stores keep needing it, its rules belong in this skill as an item (always
  true, default, signals), so every store gets it generated the same way. It
  becomes a template gap only when the item needs something the platform data
  or the template does not provide (a calculation, a validation, a flow
  gate). Cost of this choice: each store carries its own generated component,
  so maintenance is per store and comparisons across stores rest on the shared
  rules and the decision log, not on identical code.

## When creating a checkout from scratch

Run the research sequence first (data, shopper persona, component and style
inventory) and write it into the store's `checkout-context.md`; the persona
cannot be skipped. Then build the five stages from their references in order
and walk every state before calling it done. Do not add a stage-level feature
without the item for it: if no item covers it, say so rather than inventing a
pattern.

## When investigating a checkout

Place each finding on a stage and an item before judging it. A finding that
fits no item is either a new item (write it in the shape above) or a bug.
A finding that contradicts an "always true" rule is a correction, not a
hypothesis.
