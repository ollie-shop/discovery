---
name: commerce/checkout-copy
description: Checkout microcopy principles (name the thing, say what happens next, never blame the shopper, cut every extra word) with before/after examples for buttons, errors, fields, reassurance and loading labels, plus locale notes.
phases: [taste, hypothesize, prototype, draft]
roles: [taster, strategist, prototyper, drafter]
industries: [commerce]
always: false
audience: public
priority: 45
tags: [copy, microcopy, buttons, errors, trust]
---
<!-- audience: public — portable craft, no merchant specifics -->

# Checkout copy

Checkout copy has one job: **remove hesitation.** Nobody is here to read. Every word helps someone finish or is in the way. This is not the place for brand personality: a clever message at a declined payment is worse than a plain one. Save voice for the store, the emails and the empty cart, never for the moment money moves.

Requirements (label placement, error recovery, validation timing, verb matches destination) live in `commerce/checkout-ux-heuristics`. This pack is craft.

## Four rules

1. **Name the actual thing.** Not "Continue" but "Go to payment". Not "Error" but "Postal code not found". A label that could sit on any button in any product tells the shopper nothing.
2. **Say what happens next.** The anxiety is about what pressing this does. "Place order" and "Pay 189.90" both submit; only one names the amount.
3. **Never blame the person.** "You entered the wrong postal code" becomes "We couldn't find that postal code". The system failed to find it, and the code may be valid and missing from the database.
4. **Cut every word that is not load-bearing.** "Please enter your email address to continue" becomes "Email". The field is already labelled and required.

## Buttons

The verb matches the destination. A button saying "Finish" that leads to another step spends trust exactly where it is scarce.

| Situation | Write | Not |
|---|---|---|
| Moves to the next step | `Continue to delivery` | `Continue`, `Next` |
| Opens payment | `Go to payment` | `Proceed` |
| Actually charges | `Pay 189.90` | `Finish`, `Confirm` |
| Applies a code | `Apply` | `Submit`, `OK` |
| Secondary, non-destructive | `Back to cart` | `Cancel` |
| In progress | `Applying...`, `Removing...` | `Activating discount on all items...` |

A loading label fits in the space of the label it replaces: one verb, nothing else. Longer strings wrap and break the row mid-action. State the amount on the final button when settled; the trade-off (a small number may prompt a last reconsideration) is usually worth it, and a client who disagrees holds a legitimate position.

## Errors (two parts: what happened, then what to do; one sentence each; never lose input)

| Instead of | Write |
|---|---|
| `Payment processing error` | `Your bank declined the card. Try another card or choose instant transfer.` |
| `Invalid field` | `ID number needs 11 digits` |
| `Invalid postal code` | `We couldn't find that postal code. Check it or enter the address manually.` |
| `Request failed` | `We can't calculate shipping right now. Try again` |
| `Item unavailable` | `The blue kettle is out of stock. Remove it to continue.` |

A declined payment is the most expensive error in the flow: give a real reason where the gateway provides one, keep every field filled, and offer the next-best method by name. Phrase for someone mid-form, not someone being scolded at the end of one.

## Field labels and helper text

- Local terms and formats (the market's word for the postal code and tax ID), not translations of English patterns.
- Helper text only where the field genuinely surprises ("Apartment, block, reference" earns it; "Email" does not).
- When a field needs a reason, write the reason: "So the courier can contact you", not "We use this to contact you".
- Mark whichever (required/optional) leaves fewer marks.

## Reassurance

Place it where the doubt is, not in the footer. Beside card fields, not at the page bottom. Concrete over vague ("Your data is encrypted" beats a padlock alone). Delivery promises must be dates the system can keep; overstating what shipping can do is a support cost, not a conversion win. Return and exchange terms belong near the final action for considered purchases and are noise for a small basket: match reassurance to the size of the risk.

## Instant-payment and pending states

Say what the shopper must do, in order, and what happens if they do nothing: "Pay this code in your bank app within 30 minutes. We'll confirm here and by email. After that the code expires." Never leave a countdown without a recovery path.

## Reviewing existing copy

Read every string in the step aloud, in order, as one sequence. Most problems are not bad sentences but five fine sentences that repeat each other or shift register midway. Report only strings worth changing, **with the replacement written out**. A list of observations without rewrites is not useful.

## Locale notes

Keep one register throughout (formal or informal, never mixed between steps), use the imperative for actions, and use local vocabulary and number formats (thousands and decimal separators, currency symbol placement). For any market you do not know well, take terms from a locale pack (profiles can add `commerce/locale-<market>`) before writing. Never auto-translate patterns literally.
