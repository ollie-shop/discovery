---
name: commerce/checkout-ux-heuristics
description: Checkout design principles (hierarchy, states, forms and validation, identification and guest checkout, address and shipping, payment and installments and instant payments, coupons, trust copy, error recovery, mobile, performance), each with the mechanism by which it costs orders. Use as a lens for browsing and for naming the rule behind a finding.
phases: [taste, hypothesize, judge, prototype]
roles: [taster, strategist, judge, prototyper]
industries: [commerce]
always: false
audience: public
priority: 60
tags: [checkout, ux, heuristics, design, friction]
---
<!-- audience: public — portable judgement, no merchant or repo specifics -->

# Checkout UX heuristics

A lens, not a script. Most prompts here are minor; keep a finding only if you can name the mechanism by which it costs completed orders and you would still raise it if you could raise three things. Cite the rule by name ("Predictable consequence"), not "feels cluttered". Every rule states its exception in the same breath.

## Three principles, ranked (the higher one wins a conflict)

1. **Never surprise anyone about money or consequence.** Every surprise withdraws from the account the shopper is deciding to spend.
2. **Remove work, not information.** Cutting a field is a win; hiding the shipping price is not.
3. **The happy path is a minority of sessions.** Design every state and walk every branch (`commerce/checkout-scenarios`).

## Money and consequence

- **A control's appearance predicts its consequence.** Two controls that look alike must do alike. Cost: the shopper learns the difference at the order, the most expensive time. No exception.
- **A cost that exists is visible or explicitly deferred.** "Calculated at the next step" is honest; a total that already includes a charge the page says is unknown is not. Cost: unexpected cost at the end is the most consistently documented abandonment cause. Free-shipping thresholds show the remaining amount.
- **Irreversible actions never look like navigation.** Exception: one-click undo visible in the same place.
- **State the amount on the final button** ("Pay 189.90") when settled. Cost of doing so: it puts the number in front of someone one last time. Usually worth it.
- **Do not occlude the data a decision depends on.** If the decision is about price, the price stays on screen. The single most common reason to reject a modal.

## Hierarchy and layout

- **One dominant action per screen**, everything else visibly secondary. Two equal primaries mean neither is.
- **The current step opens the screen**; completed steps collapse to one line with the value and an edit action. Cost: editing is one click further. Exception: a review screen.
- **Persistent summary**: the shopper sees what they are paying for throughout. **Said once**: a fact shown twice drifts apart.
- **Weight follows role**, the same on every screen. Nothing that explains outweighs the value it explains. One level of card.
- **Container ladder**, cheapest first: in place, inline expansion, modal (heavy sub-decision only), new step. On phones a modal is often right; say it is a viewport constraint.
- A blocker (unavailable item, failed validation) lives in a persistent region, not behind a swipe or tab.

## States (every screen has more than the default)

- Interactive things: default, hover, focus (visible, `:focus-visible`), active, disabled (says why or is not disabled).
- Data-bearing things: loading, empty, error, partial. **A design with no loading state has an undesigned second or two in it, and that second is where people leave.** Arriving data does not change the frame; skeleton only what changes.
- Commit without a save owes a visible revert. An error contains a way forward. Never lose what someone typed (not on error, back-navigation or refresh): broken more often than anything else, and internal testers never notice.

## Forms and validation

- Label above the field; a placeholder is not a label. Fewer fields usually wins, at a cost of downstream data; mark whichever (required/optional) produces fewer marks.
- Validate on blur, not only on submit; fields dependent on another validate at the second blur. Messages say what to do ("11 digits required"), not "invalid".
- Right keyboard per field; autofill attributes set; text at least 16 px on phones (iOS zooms below that and leaves the page zoomed).
- Say why you need anything unusual (phone: "so the courier can call you"). Cost of not saying: it reads as marketing capture.
- Use the local term and format for IDs, postal codes and currency.

## Identification, login walls, guest checkout

- Forced account creation before purchase is a leading documented cause of abandonment; make it optional or deferred. Exception: a target whose business rule requires login (verify, never assume); then optimize the login itself (code sign-in, social, saved-device recognition).
- For recognized-but-not-logged-in shoppers, show that they were recognized and offer the shortest way to continue. This group is frequently the worst loser by step.
- Prefill for returning users must be obvious ("we found your details"), or the form looks mysteriously full.

## Address and shipping

- Postal-code-first with auto-fill reduces effort but adds a round trip: the lookup's latency and failure path matter as much as the pattern. A failed lookup needs a manual path, never a dead end.
- Surface undeliverable-to-this-postal-code **before** the full address is typed.
- Saved addresses chosen in one tap; near-identical saved addresses are a trap, disambiguate.
- Options scannable with carrier, window, price visible together; at most about four (comparison cost rises faster than the value of extra choice). Dates read faster than durations but expose weekend/holiday math; use dates only if the calculation is right.
- Pre-selecting the recommended option removes a decision (fewer compare, some pay for unneeded speed); pre-selecting the cheapest inverts both.
- Pickup, where offered, is legible as the free/fast option, with distance, hours and what to bring.
- Freight shown late, after the shopper has built a cart, is a documented cause of cart-to-checkout loss; either show an estimate early or explicitly defer it.

## Payment

- The locally dominant method first (instant bank transfer, wallet, card as the market dictates). Wallets and express options before the long form, not after it.
- Installments: per-installment price and interest clear; the choice affects approval and ticket.
- Instant/redirect payments: design the pending state (timer, copyable code, how to return, what happens on expiry). The shopper who pays in another app often never returns to the confirmation page.
- Trust signals at the point of card entry, not the footer; concrete over vague ("your data is encrypted").
- **Decline recovery is the most expensive moment in the flow**: the person already decided to buy. Give the real reason where the gateway provides one, keep every field filled, offer the next-best method by name.
- Anti-fraud and document requests: say why, request late, avoid surprise blocks (a post-submit rejection with no recovery loses a motivated buyer).

## Coupons and promo hunters

A prominent empty coupon box makes shoppers without a code feel they are overpaying and some leave to search for one. Collapsing it reduces that, at the cost of making legitimate holders hunt (support contacts). Which side costs more depends on how many codes are in circulation: measure openers and leavers before recommending. An invalid code must say why and let the shopper continue.

## Mobile ergonomics

Primary action reachable by thumb, minimum 44 x 44 px targets (expand the hit area if the visual is smaller), sticky action where the step is long, numeric keyboards for numbers, no horizontal overflow at 360 px, modals for decisions that would be inline on desktop, scroll position preserved when regions collapse.

## Performance

Under ~100 ms feels instant (no indicator); 100 ms-1 s show something on the affected element; over ~1 s say what is happening in words; over ~10 s give a way out and back. Spinner show-delay 150-300 ms and minimum visible 300-500 ms. Animate transitions, never data; respect reduced-motion. Slow third-party scripts (tags, widgets) late in the flow cost orders and corrupt measurement.

## Reporting a finding

Name: what (observed), why it costs orders (rule + mechanism), the change (buildable), what it costs (every change has a cost: data, comparison, length), and what would confirm it. At most three per critique; lead with one Recommended.
