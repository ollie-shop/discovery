---
name: commerce/checkout-scenarios
description: Scenario and branch matrix for checkout as generic flow types (no postal code, saved addresses, multi-package, pickup, mixed delivery, scheduled, express, pending instant payment, corporate buyer, unavailable items, high ticket, subscription, gift and more) with what breaks and what to test in each. Use for browsing coverage and segment candidates.
phases: [recon, taste, hypothesize]
roles: [recon, taster, strategist]
industries: [commerce]
always: false
audience: public
priority: 55
tags: [scenarios, flows, branches, coverage, testing]
---
<!-- audience: public — generic flow taxonomy, no merchant or repo specifics -->

# Checkout scenarios

**The checkout is not one flow.** Steps, flags and merchant overrides make it a configuration space. Say which point in it you are examining. Use this matrix twice: as a coverage checklist while browsing, and as the vocabulary for `flow:*` segments.

Before counting steps, ask: which target, which configuration, do steps change by user type (guest/returning), delivery type or cart content? "How many steps" usually has more than one answer.

## The matrix

| Flow type (segment id) | Why it breaks things | What to test |
|---|---|---|
| **No postal code** (`flow:no_postal`) | Items ungrouped, no quotes, no promise; half of the cart UI does not exist yet | Cart before any location: is shipping cost shown or explicitly deferred? Is the way to enter a code obvious? Unknown code ("I don't know my postal code") |
| **Postal code, no full address** (`flow:simulated_only`) | Guest who only simulated has quotes but no saved address; controls fall through to the wrong modal | Edit-address control behavior; what is kept between cart and address step |
| **Returning with saved addresses** (`flow:returning_saved`) | Prefill, address list, near-identical saved addresses | One-tap select; twin addresses disambiguated; stale address on a new cart |
| **Single package** (`flow:single_package`) | The common case, and the one every design is drawn for | Baseline; keep as the control for the others |
| **Multiple packages** (`flow:multi_package`) | Grouping, per-group controls and promises, aggregate totals that are sums | Per-group delivery choice; totals reconcile; one group late, one on time |
| **Mixed delivery + pickup** (`flow:mixed`) | A cart-level "method" no longer describes the cart | Any cart-wide method control; totals; confirmation copy for each part |
| **Pickup** (`flow:pickup`) | Store selection, distance, hours, availability per store | Store list ordering; unavailable at the nearest store; what to bring; switching back to delivery keeps data |
| **Scheduled delivery** (`flow:scheduled`) | Date/time slots, business hours, a pending scheduled state | Slot availability, cutoffs, holidays, reschedule path |
| **Express / wallet checkout** (`flow:express`) | A parallel path that skips steps and some events | Is the change reachable mid-express? Do totals, coupons and shipping survive? Measurement: skipped steps |
| **Pending instant payment** (`flow:pending_instant`) | An order exists but is unpaid; the cart is not a fresh cart | Timer, copy code, return path, expiry, second attempt, "I paid" confirmation |
| **Corporate / B2B buyer** (`flow:corporate`) | Different required fields, invoicing, tax id, credit terms | Required-field set, invoice data, approval or credit payment methods |
| **Unavailable items** (`flow:unavailable`) | Blocks checkout; two causes with different exits: out of stock vs undeliverable to this address | Message names which; one-click removal; keep the rest of the cart; can the address change fix it? |
| **Promo / bundle groups** (`flow:bundle`) | Items that move together; quantity and removal are not per item | Remove one item of a bundle; threshold effects; price consistency |
| **Coupon applied / invalid / stacked** (`flow:coupon`) | Totals, eligibility and error recovery | Invalid, expired, ineligible, below minimum; removal; combined with free shipping |
| **High ticket** (`flow:high_ticket`) | Anti-fraud, issuer limits, installments and approval dominate; losses concentrate after payment is submitted | Installment clarity; payment alternatives after decline; document requests; manual review messaging |
| **Low ticket / small cart** (`flow:low_ticket`) | Shipping fee is a large share of the order; threshold messaging matters | Free-shipping bar states below/above; fee visible early |
| **Single-SKU purchase** (`flow:single_sku`) | Shopper arrives with one intent; any detour costs | Product page to payment steps count |
| **Subscription / recurring** (`flow:subscription`) | Terms, frequency, first-charge clarity, cancellation promise | Terms visible at the decision; first and recurring price; how to cancel |
| **Gift** (`flow:gift`) | Separate recipient, message, gift wrap, hidden price | Recipient address vs billing; price hidden on receipt; per-item options |
| **Regulated / restricted items** (`flow:regulated`) | Prescription, age, cold chain, hazardous: extra documents or limits | Upload path; restrictions explained before checkout; shipping limits |
| **Cart recovery / return after leaving** (`flow:returning_cart`) | Stale prices, stock and shipping; login or session loss | Cart persistence across devices and days; prices updated visibly |
| **Slot overridden** (`flow:custom_slot`) | Merchant component replaces native UI | Behavior parity with native states and events |
| **Locale and device variants** | Local terms, formats, keyboards, in-app browsers and webviews | Postal and tax id formats; in-app browser payments; small screens |

## Usage

- **Browsing coverage:** each flow visited is a coverage entry (`area`, status, number). Flows not reachable (no test product, blocked by a guard) are `skipped` with the reason.
- **Segment candidates:** these are candidate generators; size each from the target's data (`core/segmentation`) before claiming a loss. A flow with 0.3% of traffic and a 30% loss is a different row than one with 25% of traffic and a 3% loss.
- **Every proposed change** must be walked through the matrix: reachable in each flow? broken in any? If the change is a cart-level control, run it against mixed and multi-package.
- **Two traps:** (1) the same state or modal is often owned by two components (cart page and cart sidebar), so grep or inspect for the state before saying there is one of anything; (2) design files carry dead frames, so confirm which are current.
- **Feature flags and configuration** that change the flow, not only the style, must be listed during recon (`current_state` evidence) because two flags often gate one feature and are not always set together.
