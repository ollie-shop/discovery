---
name: commerce/checkout-journey/identification
description: >-
  Identification stage of the checkout journey: one contact, validation timing, recognised shoppers, optional sign-in; states and items with defaults and signals. Read when tasting, judging or prototyping the e-mail or sign-in step.
phases: [taste, hypothesize, judge, prototype, draft]
roles: [taster, strategist, judge, prototyper, drafter]
industries: [commerce]
always: false
audience: public
priority: 65
tags: [checkout, journey, identification, email, sign-in, returning]
---
<!-- audience: public — portable stage reference, no merchant or template specifics -->

# Identification

**The shopper's question:** "Who is buying?"

**Settled when:** the store has one contact it can reach (usually e-mail), and
a returning shopper knows what the store already has of theirs.

**Carries forward:** contact; for a returning shopper, saved addresses,
documents and cards, possibly masked until they sign in.

## What the stage must show

1. One field, the e-mail, labelled above it, with the keyboard for e-mail.
2. One action that says what comes next ("Continue to shipping").
3. Express wallets, when offered, before the field, as an alternative that
   skips the stage, with what they do in words.
4. Sign-in as an option, never a requirement unless the store requires
   accounts; with why it helps ("use your saved addresses").

## Rules specific to identification

- **Ask for one thing.** Phone and documents belong where they are needed
  (address, invoice, prescription), with the reason next to the field.
- **Validate on blur after typing, not on an empty field.** A field that
  turns red before the shopper typed anything reads as an accusation.
- **Suggest, don't block, on likely typos** ("Did you mean gmail.com?").
- **A recognised shopper is told what happens.** Prefilled data is announced,
  masked data says why it is masked and how to see it (sign in), and nothing
  the shopper did not choose changes silently (address, delivery method).
- **Never trap the shopper in a modal** they cannot close.

## States

| State | What the shopper must see | Must not |
| --- | --- | --- |
| Empty | The field, focused, no error | An error before typing |
| Invalid e-mail | The reason after leaving the field | Block a valid but unusual address |
| Likely typo | A suggestion, one tap to accept | Change it silently |
| Returning shopper recognised | What was prefilled and what is masked | A modal with no way out |
| Account required by the store | Why, and that the cart is kept | Lose the cart |
| Submit failed | What happened, the e-mail kept | Clear the field |

## Items

### Optional sign-in with the store's brand

**What it is for:** a returning shopper uses saved data without an account
being forced on a new one.

**Always true:**
- Never block the purchase for lack of sign-in, unless the store requires
  accounts.
- After sign-in, say what changed (address, shipping, price).

**Decided per store:**
- Order of sign-in methods (one-time code by e-mail, password, social).
- Where sign-in is offered (cart, identification, only for recognised
  shoppers).
- Whether a recognised shopper can change shipping right there.

**Default:** One-time code by e-mail first; offered beside the e-mail field as optional; a recognised shopper can change shipping in place.

**Signals:** share of returning shoppers, share of orders from signed-in
accounts, failed sign-in attempts.

**How to measure:** identification to shipping progression; sign-in success
rate; progression of recognised shoppers.
