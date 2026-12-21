---
name: core/reading-a-page
description: How a browsing agent reads a page so that a finding is true - which tool answers which question (accessibility snapshot, screenshot, element measure, console, network), comparing states before and after an input, recognizing dead ends, covered and duplicated controls and silent switches, separating its own artifacts from the page's behaviour, and what to capture. Read before browsing any target and before judging an experience finding; extends core/synthetic-shoppers.
phases: [recon, taste, judge, draft]
roles: [recon, taster, judge, drafter]
industries: [any]
always: false
audience: public
priority: 76
tags: [browsing, page, snapshot, screenshot, states, dead-end, overlay, evidence]
---
<!-- audience: public — portable method, no merchant, store or data-source specifics -->

# Reading a page

`core/synthetic-shoppers` says who the robot is and what it must never do. This pack says how
to turn what a page shows into a finding that survives review. Reasoning, not a measured rate:
many wrong experience findings come from answering a question with the wrong tool.

## Which tool answers which question

| Question | Tool | It cannot tell you |
|---|---|---|
| Does the element exist, what is it called, is it disabled, checked, expanded | accessibility snapshot | whether a person can see or reach it |
| Is it visible, where, above the fold, how the screen reads | screenshot, element measure (box, viewport, covered-by) | its accessible name or state |
| Did a tap or a submit do anything | snapshot before and after, the network log | why |
| Did something fail silently | console and network logs | whether the shopper noticed |

"The shopper does not see X" is a layout claim: it needs a screenshot or a measure, never the
snapshot alone. "The page has no X" is an existence claim: it needs the snapshot, after
checking that the snapshot was not truncated, that you scrolled, and that the content was not
still loading. If your model cannot view images, say so and prove a layout claim with an element
measure instead of the screenshot.

## Compare states, not screens

Reasoning from real runs, not a measured rate: costly defects often live in the difference
between two states of the same screen. Around every input that changes what the page shows or
offers (address or postal code, shipping choice, coupon, quantity, payment method) record the
same four things before and after. For an input that changes nothing until submit, "before" is
the state before you type it and "after" the state after submit.

1. the lines of the order summary and the total;
2. which primary action is enabled;
3. messages that appeared or vanished;
4. what the page chose for the shopper.

A total, a discount line or a promise ("free shipping from X") that changes after an input the
shopper would not connect to price is a finding even when each state looks fine alone. Record
both values and the input between them. Do not call it a bug yet: a regional price or a
seller change can produce it legitimately; write that as the alternative to rule out.

## Patterns to name when you see them

- **Dead end.** A primary action disabled or missing, with no reason shown and no other way
  forward; an error with no next step; a sheet or modal that can only be closed. State what
  the shopper could still do.
- **Covered control.** A tap that times out or lands on something else. Measure what covers
  the element (an overlay left mounted, a sticky bar, a consent or promotion dialog) and name
  it. It is a layout defect, not "the button does not work".
- **Duplicated control.** Several elements with the same label can be intentional, such as
  separate mobile and desktop controls with the unused copy hidden. Report a defect only when
  both copies are exposed to shoppers or assistive technology, or a shopper's interaction reaches
  the wrong copy. Say how many are exposed and which one responds.
- **Silent switch.** The page changes a choice on its own (delivery to pickup, one option to
  another, a default method) without saying why. Record the message it showed, if any.
- **Stale promise.** A banner or progress bar that keeps promising what the current state has
  made impossible.
- **Ask before value.** Personal data requested before the shopper has seen what it costs or
  what they get.

## Your artifacts are not the page's behaviour

- Requests your own harness blocks (analytics, tag managers) appear as console errors. Cite the
  failures the shopper's browser would also have, not the raw error count; a count is usable
  only after the requests the harness blocked are taken out.
- An invalid test value produces a real-looking failure. A postal code that does not exist
  returns "no options": verify test values against a public source or the page's own lookup
  (it resolved the address) before reporting.
- Emulation is not a device: a control "outside the viewport" in a carousel, a tap that
  needs a real gesture, an autofill that never fires. Demote these unless a second path
  confirms them.
- A product out of stock, a campaign that ended during the run, or a region the store does not
  serve explain many "blocks". Say which you ruled out.
- A state you did not reach because a safety rule stopped you (no e-mail typed, no payment
  data) is `skipped` in coverage with the reason, not `no issue`.

## One finding, four parts

1. **Observed**: what the page did, in its own words where possible, with the evidence id of
   the tool result that shows it. Quote text exactly; give numbers with units.
2. **Inferred**: what a shopper in your persona would likely conclude or feel, marked as
   inference.
3. **Alternative**: the innocent explanation you could not exclude (a business rule, a
   configuration, your own artifact).
4. **Reach hint**: what data would show how many shoppers meet this state (an event, a step,
   a region). You size nothing from browsing.

One postal code or one product is one observation, not a rate. "0 of 2 addresses had delivery"
says where to look; it does not say how often it happens.

## What to capture

For each finding: a screenshot of the state, the snapshot or measure that names the element, the
input that led there, and the same pair for the state before. For a suspected failure: the
request and its status. For a claim about position: the element's box and the viewport.
Record only evidence you obtained from a tool call in this session. A fact from a source the run
loaded (its data, a profile document) is cited as that source, not as something you saw.
