# Discovery report — localhost

Run `20261128-232128-localhost` · profile `files` · model `claude-code/claude-haiku-5-5` · status **completed** · data level **commerce** · 2026-11-28 23:21 UTC · 48 LLM calls · 3,058,630 tokens · $0.70

**Goal:** Find where mobile shoppers lose orders in checkout

## Summary

**Analyzed:** localhost commerce export, 8,000 sessions, 1,955 conversions, 1,313 errors, 2026-10-29..2026-11-27 (30 d). Browsing covered mobile (iPhone 15, Safari) up to the shipping step; no payment was attempted.

**Ruler:** conversion_rate = sessions with a paid order ÷ sessions reaching cart (session, 30 d). Verdicts were not blocked by a failed check. Five checks warned and two were skipped (traffic split, second-window replication).

**Gap:** 702 missing orders/month, mobile 20.1% vs desktop 33.5% conversion. Attribution: bug 239 orders/month (34%, estimate), mobile returning-visitor loss 246 orders/month (35%, ceiling), unexplained 164 orders/month (23%). The new-visitor Safari loss (53 orders/month) was rejected.

**Fix first (bug):** the Continue-to-payment TypeError on the mobile Safari shipping step. Observed first-hand: three clicks blocked, E-020 to E-022. Data: 520 mobile Safari sessions reached shipping; 39 converted (7.5%).

**★ Recommended: H-001**, segment device:mobile>browser:safari>bug:continue_btn. Size 60–120–239 orders/month (estimate). Cost unknown. Validate by shipping the fix, then confirming the error count falls and mobile Safari conversion rises from 7.5% over a fresh window on the same ruler.

**Highlight 2: H-002** (needs revision). Mobile returning visitors lose sessions between identification and shipping (non-bug). Size 62–123–246 orders/month (ceiling), cost M. The half-window replication check warned, so it is not yet headline-ready.

**Backlog:** H-003 rejected (single window). H-004 rejected (weekly reconciliation passed). Correction O-004: the pre-shipping Safari loss is withdrawn.

Observed numbers are kept separate from sizes, which are labeled estimate or ceiling.

## ★ Recommended

**[H-001](#h-001) — Fix Continue-to-payment TypeError on mobile Safari shipping step** (bug, mobile > Safari > TypeError_continue_btn)

- **Size:** 60–120–239 orders/month (estimate) · **Cost:** ?
- **If we** fix the shipping-step handler that throws TypeError (checkout.js:78, reading 'format') so Continue to payment advances, and show an inline error whenever it fails, **then** the mobile Safari sessions that reach shipping and hit the error convert at the non-bug rate (53.4% of shipping reachers) instead of 7.5%, **because** E-004 and E-008 tie the error to mobile Safari only (520 sessions reached shipping, 39 converted); E-021 logs the TypeError and E-020/E-022 show it on all 3 Continue clicks; O-001, O-005 and O-006 show the step never advances and gives no visible feedback.
- **Validate:** ship_and_monitor on `conversion_rate` — Conversion of the bug segment rises from 7.5% toward 53.4% of shipping reachers (+120 to +239 orders/month at 25–100%); TypeError_continue_btn count on mobile Safari falls to 0.
- **Falsifier:** Falsified if, 14 days after the fix ships, TypeError_continue_btn still fires on mobile Safari, or sessions that reached shipping with the error still convert at 7.5% or less (vs the 53.4% counterfactual).

## Highlights (top 1)

1. ★ **H-001** Fix Continue-to-payment TypeError on mobile Safari shipping step — 60–120–239 orders/month (estimate) · cost ? — **bug: fix, not an experiment**

## Measurement ruler

| KPI | Numerator | Denominator | Unit | Window | Value | Sources |
|---|---|---|---|---|---|---|
| `conversion_rate` Paid conversion (sessions) | sessions with a confirmed paid order (conversions.status final paid, deduplicated by conversion_id) | sessions that reached the cart step (session_features reached_step includes cart) | session | 2026-10-29..2026-11-27 (30d) | — | sessions, conversions, session_features |
| `step_completion:shipping` Identification to shipping completion | sessions with max_step_index >= 3 (reached the shipping step) | sessions with max_step_index >= 2 (reached identification), same segment | session | 2026-10-29..2026-11-27 (30d) | — | session_features |
| `aov` Average order value | sum of paid order value (deduplicated by order group) | paid orders | order | 2026-10-29..2026-11-27 (30d) | — | conversions |

| Check | Status | Detail |
|---|---|---|
| `purchase_fires_all_payments` Purchase event captures every payment method (orders joined to a purchase event in the same session) | pass | 1,955 of 1,955 orders have a purchase event in the same session (100% capture) across credit_card 1,073, paypal 326, debit_card 202, bnpl 159, google_pay 140, apple_pay 55. Evidence E-005. |
| `cart_event_not_from_minicart` view_cart fires only on real cart views (empty-cart vs full-cart test) | warn | view_cart events 8,000 = sessions 8,000 (1 per session). Zero sessions have empty cart value or zero items, so the empty-cart test cannot separate minicart firing from cart-page firing. Evidence E-006. Conversion denominator (reached cart) is therefore unverified against minicart firing; cart-page path check still needed. |
| `users_not_sessions` Unit consistency: sessions vs visitors | warn | 8,000 sessions over 6,118 visitors = 1.308 sessions per visitor (raw counts, 30 d). Headline KPI is session-unit; user-unit conversion not yet computed. Returning-visitor cuts are sensitive to this (sessions are post-treatment if return behaviour differs). |
| `single_traffic_split_in_window` Allocation / experiment split constant in window | skipped | No allocation or experiment field in the canonical tables (sessions, events, conversions, errors). Cannot verify; treated as open item. |
| `window_edges_complete` Window edges: full days and whole weeks | warn | Window 2026-10-29..2026-11-27 = 30 full days. Weekly series first bucket (week of 2026-10-26) holds 688 mobile sessions vs ~1,200 for full weeks, so it is a partial week. Excluded from baseline; weekly means use the 4 full weeks. |
| `continue_click_vs_error` Continue-button click count vs JS error count (bug failure rate) | warn | continue_to_payment_clicked 709 = js_error 709 = TypeError_continue_btn sessions 709. Yet 2,666 sessions reached payment (add_payment_info). If every click errored, shipping→payment would be 0%. The error is therefore not a universal blocker: likely a retry or fallback path. Needs first-hand reproduction before sizing as a full stop. |
| `step_events_complete` Step tracking complete: converted sessions reach the confirmation step on every device x browser cell | pass | Converted sessions with max_step_index < 5: 0 of 1,955 (0.0%) across desktop/mobile x Safari/Chrome cells (E-011). Step-based funnel readings are not distorted by missing step events on these cells. |
| `returning_loss_replicates_halves` Mobile returning identification-to-shipping loss repeats in both halves of the window | warn | Reach shipping from identification: 36.1% first half (184 of 509) vs 34.1% second half (186 of 546). Consistent, but both halves sit inside one 30-day window, so this is not an independent-window replication. Unit caveat: 1.31 sessions per visitor. |
| `weekly_totals_reconcile` Weekly series reconciles with 30-day totals (mobile returning, identified and shipping reach) | pass | Weekly identified mobile returning sessions sum to 1,172 (151+272+252+277+220; call_100) = E-016 reach_identification 1,172 (bug included). Shipping reach 487 = 370 non-bug (E-018: 244+88+38 for Chrome/Safari/Samsung) + 117 bug Safari sessions (E-015/E-016). The earlier mismatch came from comparing weekly totals (which include bug sessions) with non-bug totals. |
| `second_window_replication` Key numbers replicate in an independent second window | skipped | Only one 30-day window exists in the data (2026-10-29..2026-11-27). Weekly and first/second-half splits are stability checks inside one window, not replication. Returning-mobile loss (35.1% identification-to-shipping, 1,055 sessions) and new-Safari lead (58.1% vs 81.5%, 425 sessions) are unreplicated; the new-Safari lead must not be sized as a bet until a second window exists. |

## Gap account

**N = 702 orders/month** on `conversion_rate` vs Desktop paid conversion within the same checkout funnel: 33.54% of 2,394 sessions (30 d = 1 month). Gap applied to 5,223 mobile sessions..

Arithmetic: Bug: 520 × 53.4% − 39 = 239. Returning: 1,055 × (76.1% − 35.1%) × 57.0% = 246. New Safari: 425 × (81.5% − 58.1%) × 53.4% = 53. Residual: 702 − 239 − 246 − 53 = 164.

| Contribution | Kind | Segment | Missing conversions | Share | Evidence |
|---|---|---|---|---|---|
| bug: TypeError_continue_btn on mobile Safari (520 sessions reached shipping, 39 converted) vs non-bug Safari conditional rate at shipping (179 of 335 = 53.4%) | bug | device:mobile>browser:safari>bug:continue_btn | 239 orders/month | 34.0% | E-004, E-008, E-010 |
| segment: mobile returning visitors, non-bug identification→shipping (35.1% vs mobile new 76.1%), converted at 57.0% after shipping | segment | device:mobile>visitor:returning | 246 orders/month | 35.0% | E-014, E-015, E-017 |
| segment: mobile new visitors on Safari, non-bug identification→shipping (58.1% vs Chrome 81.5%), converted at 53.4% after shipping | segment | device:mobile>visitor:new>browser:safari>no_bug | 53 orders/month | 7.6% | E-017 |
| no cause found: mobile cart→identification gap (65.3% vs desktop 69.8%, ~235 sessions/month), and the remainder of shipping→payment not explained by the bug | unexplained | — | 164 orders/month | 23.4% | E-010, E-014 |
| **Total attributed** | | | **702 orders/month** | 100.0% | |

Returning and new-Safari terms use within-mobile references (not desktop) and do not overlap with the bug term (bug sessions removed). The returning and new-Safari terms come from one 30-day window; the returning split repeats across halves (36.1% vs 34.1%) but is not an independent-window replication. The bug is not mobile-only: 118 desktop Safari and 71 tablet Safari sessions also carry the error and are not sized here.

## Segments

| Segment | Taxonomy | Size | Share | Key metrics | Δ vs overall | z | Source |
|---|---|---|---|---|---|---|---|
| `device:mobile` Mobile (all browsers) | dimension | 5,223 | 65.3% | aov 223, conversion_rate 20.1%, revenue_share 56.5% | conversion_rate -17.7% | -12.37 | rule |
| `device:desktop` Desktop (reference) | dimension | 2,394 | 29.9% | aov 203, conversion_rate 33.5%, revenue_share 39.3% | conversion_rate +37.3% | 12.38 | rule |
| `device:mobile>browser:safari` Mobile Safari | dimension | 1,979 | 24.7% | aov 206, conversion_rate 11.0%, reach_shipping_rate_non_bug 23.0% | conversion_rate -54.8% | -12.78 | rule |
| `device:mobile>browser:safari>bug:continue_btn` Mobile Safari with TypeError_continue_btn | dimension | 520 | 6.5% | conversion_rate 7.5%, converted_sessions 39 | conversion_rate -69.3% | — | rule |
| `device:mobile>browser:safari>no_bug` Mobile Safari without the continue-button error | dimension | 1,459 | 18.2% | conversion_rate 12.3%, reach_shipping_rate 23.0% | conversion_rate -49.7% | — | rule |
| `device:mobile>browser:chrome` Mobile Chrome | dimension | 2,800 | 35.0% | aov 228, conversion_rate 26.0%, reach_shipping_rate 44.3% | conversion_rate +6.4% | — | rule |
| `device:mobile>browser:samsung_internet` Mobile Samsung Internet | dimension | 444 | 5.6% | conversion_rate 23.6%, reach_shipping_rate 43.2% | conversion_rate -3.0% | — | rule |
| `device:mobile>visitor:returning` Mobile returning visitors | dimension | 1,827 | 22.8% | conversion_rate 12.0%, identification_to_shipping_nonbug 0.351, post_shipping_conv_nonbug 0.57, reach_identification 0.642 | conversion_rate -40.3% | -10.73 | rule |
| `device:mobile>visitor:new>browser:safari>no_bug` Mobile new visitors on Safari, no continue-button error | dimension | 425 | 5.3% | identification_to_shipping 0.581, post_shipping_conv 0.534 | identification_to_shipping -28.7% | — | rule |

## Hypotheses

| # | ID | Kind | Title | Segments | Size/month (low–central–high) | Label | Cost | Status | Verdict |
|---|---|---|---|---|---|---|---|---|---|
| 1 | ★ [H-001](#h-001) | bug | Fix Continue-to-payment TypeError on mobile Safari shipping step | device:mobile>browser:safari>bug:continue_btn | 60–120–239 orders | estimate | ? | accepted | accept |
| 2 | [H-002](#h-002) | loss | Mobile returning shoppers drop between identification and shipping (non-bug) | device:mobile>visitor:returning | 62–123–246 orders | ceiling | M | needs_revision | revise |
| 3 | [H-003](#h-003) | loss | Mobile Safari new visitors lose sessions before shipping (needs replication) | device:mobile>visitor:new>browser:safari>no_bug | 13–27–53 orders | ceiling | ? | rejected | reject |
| 4 | [H-004](#h-004) | measurement | Reconcile returning-mobile weekly totals with the 30-day count before the returning verdict | device:mobile>visitor:returning | unsized | — | S | rejected | reject |

### <a id="h-001"></a>★ H-001 — Fix Continue-to-payment TypeError on mobile Safari shipping step

*bug* · status **accepted** · category bug_fix · step shipping · segments mobile > Safari > TypeError_continue_btn · rank 1

> Bug: a deterministic failure — fix it and monitor; not an experiment.

- **Statement:** If we fix the shipping-step handler that throws TypeError (checkout.js:78, reading 'format') so Continue to payment advances, and show an inline error whenever it fails, then the mobile Safari sessions that reach shipping and hit the error convert at the non-bug rate (53.4% of shipping reachers) instead of 7.5%, because E-004 and E-008 tie the error to mobile Safari only (520 sessions reached shipping, 39 converted); E-021 logs the TypeError and E-020/E-022 show it on all 3 Continue clicks; O-001, O-005 and O-006 show the step never advances and gives no visible feedback. *For:* mobile Safari shoppers who reach the shipping step (iPhone 15 emulation)
- **Falsifier:** Falsified if, 14 days after the fix ships, TypeError_continue_btn still fires on mobile Safari, or sessions that reached shipping with the error still convert at 7.5% or less (vs the 53.4% counterfactual).
- **Size:** 60–120–239 orders/month (estimate) — reference: Non-bug mobile Safari shipping reachers: 53.4% paid conversion, same 30 d window
  - Arithmetic: 520 sessions reached shipping × (53.4% − 7.5%) = 239 orders/month full loss (520 × 53.4% = 278 expected − 39 converted). 25/50/100% → 60 / 120 / 239 orders/month. Value at mobile Safari AOV 206: 12,360 / 24,720 / 49,234 per month (currency not confirmed; $ shown on screen).
  - Value: 12,360–24,720–49,234 /month
  - Eligible: 520 orders/month
- **Change:** Fix the Continue-to-payment handler on the shipping step for mobile Safari and show a visible error when it fails. · cost **?** · level component · owner platform
  - Details: Measured: the step throws on every click with empty or test addresses (E-020, E-021, E-022). The page stays on #shipping with no message (O-006).
  - Today: Verified: Continue to payment throws TypeError on all 3 clicks (empty address, test address + Standard, test address + Express). No visible error, no advance. Chrome and Samsung Internet do not show the error (coverage: ruled_out).
  - Surfaces: checkout shipping step (#shipping), Continue to payment button
  - Hint: Inspect checkout.js line 78 for a read of 'format' on an undefined value (likely an address or shipping-cost formatter) and guard the null path.
  - Hint: Add an inline error state when the continue handler fails.
  - Hint: Verify the root cause in code before estimating cost; cost is unknown until then.
- **Validation:** ship_and_monitor · audience: device:mobile>browser:safari>bug:continue_btn
  - Primary: `conversion_rate` (increase), baseline 0.075
  - Prediction: Conversion of the bug segment rises from 7.5% toward 53.4% of shipping reachers (+120 to +239 orders/month at 25–100%); TypeError_continue_btn count on mobile Safari falls to 0.
  - Placebo segment: `device:mobile>browser:chrome`
  - Notes: Ship as a fix and monitor before/after. Guardrail: mobile Safari AOV (206) must not fall. Low-traffic design applies: no A/B test for a deterministic failure.
- **Evidence:**
  - [E-004](#e-004) Sessions with the TypeError_continue_btn JS error vs without, by device: count, converted sessions, conversion rate and average max step index, 30 d.
  - [E-008](#e-008) Mobile sessions by browser x TypeError_continue_btn flag (errors-table derived), 30 d: sessions, converted sessions, conversion rate, sessions reaching step index 3.
  - [E-020](#e-020) Mobile Safari checkout shipping step after Continue from identification: ZIP, City and Street fields empty (no saved address prefilled), Standard delivery $9.90 preselected, Total $129.00 with shipping shown as dash.
  - [E-021](#e-021) On mobile Safari (iPhone 15 emulation), clicking 'Continue to payment' on checkout shipping with empty address fields throws TypeError: Cannot read properties of null (reading 'format') at checkout.js:78 (eta), called from the button handler at checkout.js:84. The page stays on #shipping.
  - [E-022](#e-022) Mobile Safari (iPhone 15 emulation) checkout shipping step after fake ZIP 00000, City 'Test City', Street '1 Test Street' and a second Continue to payment click: page remains on #shipping, no validation message, console error count 2.
  - O-001 TypeError_continue_btn on shipping step, all mobile cases on Safari
  - O-005 Continue to payment throws TypeError on mobile Safari; step never advances
  - O-006 No visible feedback when Continue to payment fails
- **Judge (judge-1):** accept — Accepted as a bug. The deterministic TypeError on mobile Safari is confirmed first-hand on three clicks (E-021, E-022, O-005), it is absent on Chrome and Samsung Internet (coverage ruled_out), and the arithmetic recomputes: 520 × 53.4% = 278, minus 39 converted = 239 orders/month full loss, with 60/120/239 at 25/50/100%. The 7.5% rate is not yet repeated in a second window; only the weekly bug count (77 to 127 per week) is stable, so the conversion figure should be re-cut in a second window before the monitor baseline is set. The 53.4% counterfactual is an upper bound because bug-flagged sessions reach payment only in part and may be higher-intent (mobile bug sessions average max step 3.18 vs 2.5 for all mobile). Cost is unknown and currency is unconfirmed, both to be stated in the fix ticket.
  - Failed checks: replicated
  - Alternatives tried: Selection: all 520 bug sessions reach shipping by construction, and the reference (53.4%) is also measured on shipping reachers, so the comparison is like-for-like.; Higher-intent bug sessions: bug sessions are deeper in the funnel (avg max step 3.18), so the 53.4% counterfactual may overstate recovery; the 25% low bound covers part of this.; Click-vs-error check is warn: 3 clicks gave 3 errors in the taster session, but the full-data click count was not reconciled with the error count.; Partial blocker: sessions still reach payment in part (O-001), so the 7.5% is not a total stop; the sizing already uses 25–100% of the gap.

### <a id="h-002"></a>H-002 — Mobile returning shoppers drop between identification and shipping (non-bug)

*loss* · status **needs_revision** · category friction_removal · step identification · segments mobile > returning · rank 2

- **Statement:** If we show returning mobile shoppers a sign-in or saved-details path at identification, and prefill a saved address at shipping where an account has one, then identification→shipping completion for non-bug mobile returning sessions rises from 35.1% toward the 76.1% mobile-new reference (+10 to +20 pp), because E-015 and E-014: 1,055 identified non-bug returning sessions, 370 reach shipping (35.1%) vs 76.1% for mobile new; O-002 locates the loss before shipping, not after; O-007 and E-020: no saved address prefilled and no saved-details cue for the returning tester; E-016 logs login_prompt_shown exposure, but its display rule and effect are unverified. *For:* mobile returning visitors (1,827 sessions/30 d, 12.0% conversion), excluding the bug segment
- **Falsifier:** Falsified if the non-bug returning identification→shipping rate is ≥ 60% in an independent window (the loss is not real), or if the sign-in/saved-details change moves identification→shipping by less than +3 pp with a 95% CI that includes 0 after the planned sample.
- **Size:** 62–123–246 orders/month (ceiling) — reference: Mobile new visitors, non-bug identification→shipping 76.1% (E-015)
  - Arithmetic: (76.1% − 35.1%) × 1,055 identified returning non-bug sessions × 57% post-shipping conversion = 246 orders/month; 25/50/100% → 62 / 123 / 246. Value at mobile AOV 223: 13,829 / 27,429 / 54,858 per month (currency not confirmed).
  - Value: 13,829–27,429–54,858 /month
  - Eligible: 1,055 orders/month
- **Change:** Add a sign-in or saved-details path at the identification step for returning mobile shoppers, and prefill a saved address on shipping where one exists. · cost **M** · level component · owner platform
  - Details: Conditional: whether saved accounts and addresses exist for returning customers is not verified on the target. Test only once that is confirmed.
  - Today: Verified: identification is email-only with no visible login prompt for the tester (E-003, E-019); no saved address prefilled at shipping (E-020). login_prompt_shown is logged (E-016), but the display rule is unverified.
  - Surfaces: checkout identification step, checkout shipping step (ZIP, City, Street)
  - Hint: Confirm whether saved addresses and accounts exist for returning customers before building.
  - Hint: Log whether the login prompt shows for returning mobile sessions.
  - Hint: Keep guest checkout as the default path.
- **Validation:** ab_test · audience: device:mobile>visitor:returning (non-bug)
  - Primary: `step_completion:shipping` (increase), baseline 0.351
  - Prediction: +10 to +20 pp identification→shipping for mobile returning (35.1% → 45–55%); desktop placebo unchanged within ±1 pp.
  - Guardrails: `aov`
  - Placebo segment: `device:desktop`
  - Notes: Blocked until the returning-loss replication check and the weekly-vs-30-day reconciliation pass (see measurement item). Run data_sample_size on the cohort before launch: about 35 identified sessions/day, so duration is long. Guardrail: AOV must not fall.
- **Evidence:**
  - [E-014](#e-014) Device x visitor type checkout step reach and paid conversion, 30 d: mobile returning 1,827 sessions at 12.0% conversion vs mobile new 3,396 at 24.5%; desktop returning 807 at 34.3% vs desktop new 1,587 at 33.1%. The mobile returning gap is not the bug (bug-flag split for mobile returning was 117 sessions, 6.8%).
  - [E-015](#e-015) Mobile sessions by visitor type x half of window x TypeError_continue_btn flag, 30 d: sessions, reach identification (max_step_index>=2), reach shipping (>=3), converted, and sessions with login_prompt_shown, login_modal_dismissed, email_submitted. Tests whether the mobile returning loss sits between identification and shipping and replicates across halves.
  - [E-016](#e-016) Login prompt exposure and identification-to-shipping reach by device x visitor type, 30 d: sessions, sessions with login_prompt_shown, sessions reaching identification and shipping. Tests whether the prompt is returning-only and whether the mobile returning step loss is desktop-specific.
  - [E-019](#e-019) Mobile Safari (iPhone 15 emulation) checkout identification step: email-only field, Continue button, order summary showing $129.00 subtotal and shipping not yet calculated.
  - [E-020](#e-020) Mobile Safari checkout shipping step after Continue from identification: ZIP, City and Street fields empty (no saved address prefilled), Standard delivery $9.90 preselected, Total $129.00 with shipping shown as dash.
  - O-002 Mobile returning visitors lose sessions between identification and shipping, not after shipping
  - O-007 Returning shopper sees no saved details or sign-in cue at identification or shipping
- **Judge (judge-1):** revise — Revise. The sizing arithmetic recomputes ((76.1% − 35.1%) × 1,055 × 57% ≈ 246 orders/month), but three things block acceptance. First, a sign-in prompt already appears on every mobile returning identified session (1,172 of 1,172, E-016), and 144 of 509 non-bug first-half sessions dismissed it, so 'add a sign-in path' partly exists and the change must say what the current prompt does wrong. Second, saved accounts and saved addresses are not verified, so the prefill part rests on an unverified rule. Third, the reference is a different visitor type (mobile new), which is confounded by prompt exposure (0 mobile new sessions saw it); desktop returning, the same visitor type and the same prompt, reaches shipping at 86.3% (490 of 568), which is the better reference. Replication is only across two halves of one window (36.1% and 34.1%); an independent window is still needed. Revise: name the existing prompt as current_state, verify saved data exists, use the within-visitor-type reference, replicate in a second window, and taste the mobile returning identification path to locate the stop before choosing the change.
  - Failed checks: replicated, not_already_present, no_unverified_rules
  - Alternatives tried: Prompt-exposure confound: all mobile returning identified sessions see login_prompt_shown and no mobile new session does, so the visitor-type gap is confounded with the prompt; desktop returning has the same prompt and reaches shipping at 86.3%, which argues against the prompt alone but leaves the mobile-specific cause unlocated.; Reference choice: mobile new (76.1%) is a different visitor type; desktop returning (86.3%) within the same visitor type gives a larger gap and is the cleaner reference.; Post-treatment filter: excluding bug sessions removes 117 returning sessions that all reach shipping, which biases the non-bug rate down (including them, mobile returning reaches shipping at 487 of 1,172 = 41.5%, not 35.1%).; Halves replication: 36.1% and 34.1% in the same window is internal consistency, not independent replication (returning_loss_replicates_halves is warn, second_window_replication skipped).; Login modal behaviour: 365 of 509 first-half non-bug returning sessions did not dismiss the prompt; not explored, and it may be the real stop point.

### <a id="h-003"></a>H-003 — Mobile Safari new visitors lose sessions before shipping (needs replication)

*loss* · status **rejected** · category friction_removal · step identification · segments mobile > new > Safari > no continue error · rank 3

- **Statement:** If we replicate the Safari new-visitor identification→shipping rate in a second window, then taste the non-bug Safari new path to locate the step or field that stops sessions, before changing any page, then the gap vs Chrome (58.1% vs 81.5%) either reproduces at ≥ 15 pp, in which case a targeted fix recovers 25–50% of it, or disappears, because E-017 and E-012: Safari new non-bug identified sessions reach shipping at 58.1% vs Chrome 996 of 1,222 (81.5%) in one window; O-003 records it at confidence 0.6; mechanism not yet observed. *For:* mobile new visitors on Safari without the continue-button error (n=425 sessions/30 d)
- **Falsifier:** Falsified if, in a second 30-day window, Safari new non-bug identification→shipping is within 5 pp of Chrome (≥ 76.5%), or the difference is not significant at alpha 0.05.
- **Size:** 13–27–53 orders/month (ceiling) — reference: Chrome mobile new visitors, identification→shipping 81.5% (E-017)
  - Arithmetic: (81.5% − 58.1%) × 425 sessions × 53.4% post-shipping conversion ≈ 53 orders/month; 25/50/100% → 13 / 27 / 53. Approximate: 425 is the cohort count, not the identified count. Value at Safari AOV 206: 2,678 / 5,562 / 10,918 (currency not confirmed).
  - Value: 2,678–5,562–10,918 /month
  - Eligible: 425 orders/month
- **Change:** Replicate the gap, taste the non-bug Safari new path to locate the stopping step, then choose the change. · cost **?** · owner platform
  - Details: No product change until the stopping step is observed. Not run yet: the non-bug Safari new-visitor shopper.
  - Today: Unknown: not walked on the non-bug path. The taster walked only the returning-loyal and bug paths.
  - Surfaces: checkout identification step (Safari), checkout shipping step (Safari)
  - Hint: Taste the non-bug Safari new path (mobile-safari-new-continue-bug shopper was defined for the bug path; define a no-bug variant).
  - Hint: Re-run identification→shipping by browser in a second window.
- **Validation:** ab_test · audience: device:mobile>visitor:new>browser:safari>no_bug
  - Primary: `step_completion:shipping` (increase), baseline 0.581
  - Prediction: Not testable until replicated. If the 23 pp gap reproduces, a targeted fix gives +6 to +12 pp (25–50% of the gap).
  - Placebo segment: `device:mobile>browser:chrome`
  - Notes: Do not launch until the gap replicates in a second window and the stopping step is observed. Sample size to be computed with data_sample_size.
- **Evidence:**
  - [E-012](#e-012) Sessions reaching identification by device x browser (Safari, Chrome), 30 d: share reaching shipping (identification to shipping), sessions with login_prompt_shown, and sessions with a ZIP_INVALID error (errors table).
  - [E-017](#e-017) Mobile new visitors, no continue-button error, identification to shipping by browser, 30 d: Chrome 996 of 1,222 identified sessions reached shipping (81.5%); Safari 247 of 425 (58.1%). Safari new sessions reaching shipping converted 132 of 247 (53.4%). Same cut for returning: Chrome 244 of 607 (40.2%), Safari 88 of 343 (25.7%).
  - O-003 Mobile Safari new visitors lose sessions between identification and shipping (one window, lead only)
- **Judge (judge-1):** reject — Reject. The 23 pp gap (58.1% vs 81.5%) comes from excluding the 403 Safari new bug sessions, which reach shipping by construction. My first-hand query (visitor_type × browser × bug, mobile, 30 d) gives Safari new with bug included at 650 of 828 identified reaching shipping = 78.5%, against Chrome new at 81.5%: a gap of about 3 pp. The hypothesis's own falsifier is ≥76.5% (within 5 pp of Chrome), which this already meets, so the loss does not survive the correction. The remaining Safari-new signal belongs to the bug cell that H-001 already covers, and the 53 orders/month sizing rests on the biased rate.
  - Failed checks: sized, replicated, measurement_sound, non_duplicate
  - Alternatives tried: Post-treatment filter: excluding bug-flagged sessions (all reach shipping by construction) inflates the apparent gap; with them included it is about 3 pp.; Bug concentration: 403 of 828 Safari new identified sessions (49%) carry the continue-button error, so the cell is mostly H-001's bug cell.; Chrome comparator confound (device model, intent) not checked; single window only, second_window_replication skipped.

### <a id="h-004"></a>H-004 — Reconcile returning-mobile weekly totals with the 30-day count before the returning verdict

*measurement* · status **rejected** · category instrumentation · step identification · segments mobile > returning · rank 4

- **Statement:** If we rerun the returning mobile non-bug identified and shipping counts on one definition, both weekly and for the 30-day window, then the weekly rows match the 30-day count (1,055 identified, 370 reaching shipping, 35.1%), or the returning loss figure is revised, because E-015 gives 1,055 identified / 370 shipping (35.1%); E-018 and the weekly rows sum to 989–1,002 sessions with about 451–466 reaching shipping (45–47%); the weekly_totals_reconcile check is recorded as pass, but data_analyst notes say it does not reconcile; returning_loss_replicates_halves is warn. *For:* analysts and the returning-visitor loss verdict
- **Falsifier:** If weekly and 30-day counts reconcile within 1% and the shipping reach rate stays at 35% ± 2 pp, this item closes with no change to the returning hypothesis.
- **Size:** unsized — ranks last in its group.
- **Change:** Reconcile weekly and 30-day returning counts on one definition, and resolve the conflicting weekly_totals_reconcile pass. · cost **S** · owner platform
  - Details: Blocks verdicts on the returning-visitor loss. Also note the empty-cart test (warn), the session/visitor unit (warn), the missing allocation field (skipped) and the missing second window (skipped).
  - Today: Weekly and 30-day counts do not reconcile per data_analyst notes; the board check says pass. Unresolved.
  - Surfaces: analytics query layer (session_features, weekly buckets)
  - Hint: Use one step definition (max_step_index >= 2 for identification, >= 3 for shipping) across both queries.
  - Hint: Check the partial first weekly bucket (window starts 2026-10-29).
- **Validation:** not written.
- **Evidence:**
  - [E-015](#e-015) Mobile sessions by visitor type x half of window x TypeError_continue_btn flag, 30 d: sessions, reach identification (max_step_index>=2), reach shipping (>=3), converted, and sessions with login_prompt_shown, login_modal_dismissed, email_submitted. Tests whether the mobile returning loss sits between identification and shipping and replicates across halves.
  - [E-018](#e-018) Reconciliation: mobile non-bug sessions reaching identification, by visitor type x browser, 30 d, unsplit by week. Used to test whether weekly replication totals match the 30-day totals (E-015, E-017).
  - O-002 Mobile returning visitors lose sessions between identification and shipping, not after shipping
- **Judge (judge-1):** reject — Reject, on corrected grounds. My earlier reject cited the weekly_totals_reconcile 'pass' label without checking the numbers, which was not sufficient. The first-hand weekly query (E-023) shows mobile returning non-bug weeks summing to 1,055 identified and 370 reaching shipping (35.1%), exactly matching E-015. The weekly shipping rates run 32–38%, not the 45–47% this item cites, so the claimed mismatch does not exist. The item's own falsifier (weekly and 30-day counts within 1%, shipping reach 35% ± 2 pp) is met, so it closes with no change to the returning hypothesis. The residual point (half-window replication) belongs to H-002's validation plan.
  - Failed checks: sized, replicated, not_already_present, non_duplicate
  - Alternatives tried: Definition mismatch between weekly and 30-day queries: tested with one definition (max_step_index >= 2 and >= 3, bug sessions excluded in both); the sums match exactly.; Partial first week (week of 2026-10-26 includes days before the window): the weekly buckets sum to the full-window totals (1,055 and 370), so the partial bucket does not distort the count.; Earlier 45–47% figure traced to the cited weekly rows, which the first-hand query does not reproduce; it is not used anywhere.

## Observations

| ID | Kind | Title | Segments | Step | Severity | Confidence | Evidence |
|---|---|---|---|---|---|---|---|
| O-001 | technical | TypeError_continue_btn on shipping step, all mobile cases on Safari | device:mobile>browser:safari>bug:continue_btn | shipping | high | 0.85 | E-004, E-008 |
| O-002 | data | Mobile returning visitors lose sessions between identification and shipping, not after shipping | device:mobile>visitor:returning | identification | high | 0.70 | E-014, E-015, E-016 |
| O-003 | data | Mobile Safari new visitors lose sessions between identification and shipping (one window, lead only) | device:mobile>visitor:new>browser:safari>no_bug | identification | medium | 0.60 | E-017, E-012 |
| O-004 | measurement | Correction: the mobile Safari pre-shipping loss is withdrawn | device:mobile>browser:safari, device:mobile>browser:chrome | cart | low | 0.80 | E-010, E-011 |
| O-005 | technical | Continue to payment throws TypeError on mobile Safari; step never advances | device:mobile>browser:safari | shipping | critical | 0.90 | E-021, E-020, E-022 |
| O-006 | experience | No visible feedback when Continue to payment fails | device:mobile>browser:safari, visitor:returning | shipping | high | 0.80 | E-020, E-022 |
| O-007 | experience | Returning shopper sees no saved details or sign-in cue at identification or shipping | device:mobile>browser:safari, visitor:returning | identification | medium | 0.50 | E-019, E-020 |

- **O-001** TypeError_continue_btn on shipping step, all mobile cases on Safari — *Observed:* 709 sessions carry TypeError_continue_btn over 30 d (errors table): 520 mobile (all Safari), 118 desktop, 71 tablet. Mobile bug sessions convert 7.50% (39 of 520) vs 12.27% for mobile Safari without the error (E-008). Weekly bug count on mobile: 77, 123, 121, 127, 72 (mean 104). *Inferred:* Deterministic failure on the continue-to-payment button; sessions still reach payment in part, so it is a partial blocker, not a universal stop. Browser for desktop and tablet bug sessions is not yet checked.
- **O-002** Mobile returning visitors lose sessions between identification and shipping, not after shipping — *Observed:* Mobile returning, no continue-button error (E-015): 1,055 sessions reached identification and 370 reached shipping = 35.1% (36.1% first half, 34.1% second half). Mobile new visitors over the same step: 1,835 identified, 1,397 reached shipping = 76.1% (E-015). Conversion among sessions that reached shipping: returning 211 of 370 = 57.0%, new 800 of 1,397 = 57.3% (E-015). Every identified mobile returning session logged login_prompt_shown (1,172 of 1,172, E-016). Desktop returning reaches shipping at 86.3% (490 of 568) and also logged the prompt on all 568 identified sessions (E-016). *Inferred:* The mobile-returning loss sits before shipping, not after. The login prompt alone does not explain it, since desktop returning sees the same prompt and passes at 86.3%. The mechanism is not located. The login requirement is unverified: recon saw only an email-only guest identification step.
- **O-003** Mobile Safari new visitors lose sessions between identification and shipping (one window, lead only) — *Observed:* Mobile new visitors, no continue-button error (E-017): Chrome 996 of 1,222 identified sessions reached shipping (81.5%); Safari 247 of 425 (58.1%). Safari sessions reaching shipping converted 53.4% (132 of 247). *Inferred:* A Safari-specific step loss for new mobile visitors, separate from the continue-button error. Not replicated in a second window, so it stays a lead and is not yet sized as a bet.
- **O-004** Correction: the mobile Safari pre-shipping loss is withdrawn — *Observed:* Full mobile cohorts (E-010): Safari cart exit 691 of 1,979 = 34.9% vs Chrome 971 of 2,800 = 34.7%. Identification reach: Safari 65.1% vs Chrome 65.3%. Shipping reach: Safari 43.2% vs Chrome 44.3%. *Inferred:* The earlier reading came from excluding bug sessions, which all reached shipping by construction (post-treatment filter). The Safari gap sits at shipping and after: the continue-button error plus the new-visitor lead.
- **O-005** Continue to payment throws TypeError on mobile Safari; step never advances — *Observed:* On iPhone 15 emulation (Safari/WebKit), 'Continue to payment' on the shipping step throws 'TypeError: Cannot read properties of null (reading 'format')' at checkout.js:78 (eta), called from checkout.js:84. Three clicks, under three different inputs (empty address, test address with Standard delivery, test address with Express delivery), each add one console error (3 total). The page stays on #shipping every time. The button is visible, in viewport and not covered (tap_target_ok true, 311x48 px). *Inferred:* Deterministic failure in the shipping→payment handler on Safari mobile, independent of address and delivery option. Matches the bug already flagged by data_analyst (TypeError_continue_btn, mobile Safari). Blocks every shopper who reaches shipping on this device/browser, so it is a bug to fix, not an experiment. Not tested on real iOS Safari, only emulation.
- **O-006** No visible feedback when Continue to payment fails — *Observed:* After three failed 'Continue to payment' clicks on mobile Safari (iPhone 15 emulation), no validation message, error banner, or highlighted field appears. The only signal is the URL staying on #shipping and the console error count rising from 1 to 3. The page's accessibility snapshot shows no alert text. *Inferred:* A shopper who taps the button sees nothing happen and cannot tell whether the problem is their input or the site. For a hurried shopper, this is likely to end in abandonment, not a retry.
- **O-007** Returning shopper sees no saved details or sign-in cue at identification or shipping — *Observed:* Identification (email field only, 'We'll send your receipt and tracking updates here') advanced to shipping with a typed test email and no login prompt or saved-account message. On shipping, ZIP code, City and Street fields are empty, with '94107' shown only as a placeholder. No saved address is pre-filled. Standard delivery ($9.90, 5–8 business days) is preselected. Browser state was fresh (no prior login), so this does not confirm the store lacks saved data for returning customers. *Inferred:* For a returning loyal shopper whose mission is 'with saved details', the lack of any visible saved-details path adds re-entry effort at the shipping step. Whether saved data exists could not be verified without signing in, which this shopper did not do (no credentials on the board).

## Coverage

| Area | Status | Conclusion | Number | By |
|---|---|---|---|---|
| Home → product → cart → checkout identification (mobile, iPhone 15) | checked | Main path reached identification step; stopped before any payment. 5 browser actions used (set_device, 3 navigations, add-to-cart, checkout link) plus 1 screenshot and 1 click on checkout link. | 1 cart item, $129.00 subtotal | recon-1 |
| Shipping, payment, coupon, confirmation steps (mobile) | skipped | Not reached in recon: identification needs an email and the browser walk was capped at 10 actions. Needs follow-up in the taster phase with synthetic test email (no real data). | — | recon-1 |
| Data catalog (commerce, 2026-10-29..2026-11-27) | checked | 5 tables present: sessions 8,000 rows, events 52,043, conversions 1,955, conversion_items 3,341, errors 1,313. Session features include device, browser, visitor_type, payment_method, shipping_type, has_coupon, ticket_band (49\|99\|220\|550), reached_step, errors and error_codes. Enough to size a mobile checkout gap by step. | — | recon-1 |
| device × funnel step (checkout) | checked | Mobile trails desktop most at the shipping and payment steps (step conv 67.1% vs 86.8% and 63.1% vs 75.0%). | 5,223 mobile vs 2,394 desktop sessions (30 d) | data_analyst-1 |
| visitor:new x browser:Safari (non-bug) x identification-to-shipping | needs_follow_up | Safari new visitors reach shipping at 58.1% vs 81.5% Chrome; one window, not replicated; mechanism unknown. | 99 shippers/month (estimate) | data_analyst-1 |
| device:mobile x cart to identification | needs_follow_up | 65.3% vs desktop 69.8% reach identification; not decomposed by browser or visitor type. | 235 sessions/month, ~72 orders/month (estimate) | data_analyst-1 |
| TypeError_continue_btn on Chrome and Samsung Internet (mobile) | ruled_out | Error absent on all mobile Chrome and Samsung Internet sessions. | 0 sessions/30 d (E-008) | data_analyst-1 |
| cart (mobile Safari, Aurora Trail Runner x1) | no_issue | Add to cart worked; cart shows $129.00 subtotal and shipping 'Calculated at checkout'. Checkout link goes to identification. | 1 item, $129.00 | taster-1 |
| checkout identification (mobile Safari) | checked | Email-only step advances to shipping with a fake test email. No login prompt or saved-account cue seen. | 1 Continue click, advanced | taster-1 |
| checkout shipping → Continue to payment (mobile Safari) | checked | Blocked. Three clicks under empty address, test address + Standard, and test address + Express all throw the same TypeError and stay on #shipping. Payment step not reached. | 3 of 3 clicks failed, 3 console errors | taster-1 |
| checkout payment and confirmation (mobile Safari) | skipped | Not reached: the shipping→payment handler throws. Payment and confirmation remain untested for this shopper; no payment was attempted and no order was placed. | — | taster-1 |

## Evidence index

| ID | Kind | Summary | Source | Confidence | Window | Replicated in | Path / URL |
|---|---|---|---|---|---|---|---|
| <a id="e-001"></a>E-001 | screenshot | Mobile (iPhone 15) cart with one Aurora Trail Runner at $129.00; shipping shown as 'Calculated at checkout'. | browser | verified_firsthand | — | — | [evidence/shot-recon-1-20261128-232156467-001.png](evidence/shot-recon-1-20261128-232156467-001.png) |
| <a id="e-002"></a>E-002 | page_snapshot | Product page (mobile): Aurora Trail Runner $129.00, quantity selector, 'Add to cart' button, and text 'Ships in 1–2 business days · Free pickup in store'. Pickup is advertised on the product page. | browser | verified_firsthand | — | — | http://localhost:8765/product.html?id=aurora-runner |
| <a id="e-003"></a>E-003 | page_snapshot | Checkout identification step (mobile): single Email field with placeholder '<email>' and a Continue button, no visible login prompt or account wall; order summary 1 × Aurora Trail Runner $129.00, subtotal $129.00, shipping '—', total $129.00. Cart shows shipping 'Calculated at checkout'. | browser | verified_firsthand | — | — | http://localhost:8765/checkout.html#identification |
| <a id="e-004"></a>E-004 | sql_query | Sessions with the TypeError_continue_btn JS error vs without, by device: count, converted sessions, conversion rate and average max step index, 30 d. | duckdb | verified_firsthand | 2026-10-29..2026-11-27 | — | [evidence/data-7a168dd5.json](evidence/data-7a168dd5.json) |
| <a id="e-005"></a>E-005 | sql_query | Purchase event capture by payment method over 2026-10-29..2026-11-27: orders joined to a purchase event in the same session. | duckdb | verified_firsthand | 2026-10-29..2026-11-27 | — | [evidence/data-1bfeb679.json](evidence/data-1bfeb679.json) |
| <a id="e-006"></a>E-006 | sql_query | Empty-cart test: sessions with zero items or zero cart value vs sessions carrying a view_cart event, by device, 30 d. | duckdb | verified_firsthand | 2026-10-29..2026-11-27 | — | [evidence/data-642f8110.json](evidence/data-642f8110.json) |
| <a id="e-007"></a>E-007 | sql_query | Mobile sessions by visitor type × TypeError_continue_btn flag (errors-table derived), 30 d: sessions, converted sessions, conversion rate. | duckdb | verified_firsthand | 2026-10-29..2026-11-27 | — | [evidence/data-4e3f3dbf.json](evidence/data-4e3f3dbf.json) |
| <a id="e-008"></a>E-008 | sql_query | Mobile sessions by browser x TypeError_continue_btn flag (errors-table derived), 30 d: sessions, converted sessions, conversion rate, sessions reaching step index 3. | duckdb | verified_firsthand | 2026-10-29..2026-11-27 | — | [evidence/data-377360cc.json](evidence/data-377360cc.json) |
| <a id="e-009"></a>E-009 | metric | Mobile Safari vs mobile Chrome, paid conversion per session, 30 d: rates with Wilson CI, difference in points, z, and orders per window the Safari cohort misses at Chrome's rate. | duckdb | verified_firsthand | 2026-10-29..2026-11-27 | — | [evidence/data-db9862d8.json](evidence/data-db9862d8.json) |
| <a id="e-010"></a>E-010 | sql_query | Mobile Safari vs Chrome by TypeError_continue_btn flag: share of sessions reaching identification, shipping and payment (max_step_index >= 2/3/4), and conversion, 30 d. Replaces the unverified E-010 figures. | duckdb | verified_firsthand | 2026-10-29..2026-11-27 | — | [evidence/data-a0755aca.json](evidence/data-a0755aca.json) |
| <a id="e-011"></a>E-011 | sql_query | Step-tracking completeness: converted sessions whose max_step_index is below confirmation, by device x browser (Safari, Chrome), 30 d. A non-zero share on Safari would mean step events undercount there, so step reach would be a measurement artifact. | duckdb | verified_firsthand | 2026-10-29..2026-11-27 | — | [evidence/data-cd386a77.json](evidence/data-cd386a77.json) |
| <a id="e-012"></a>E-012 | sql_query | Sessions reaching identification by device x browser (Safari, Chrome), 30 d: share reaching shipping (identification to shipping), sessions with login_prompt_shown, and sessions with a ZIP_INVALID error (errors table). | duckdb | verified_firsthand | 2026-10-29..2026-11-27 | — | [evidence/data-0ad6b661.json](evidence/data-0ad6b661.json) |
| <a id="e-013"></a>E-013 | metric | Checkout funnel by device, 30 d, 8,000 sessions: cart to identification mobile 65.3% vs desktop 69.8%; identification to shipping 67.1% vs 86.8%; shipping to payment 63.1% vs 75.0%; payment to confirmation 72.7% vs 73.8%; overall paid conversion 20.1% (5,223 mobile sessions) vs 33.5% (2,394 desktop sessions). | data_funnel checkout by device | verified_firsthand | 2026-10-29..2026-11-27 | — | — |
| <a id="e-014"></a>E-014 | sql_query | Device x visitor type checkout step reach and paid conversion, 30 d: mobile returning 1,827 sessions at 12.0% conversion vs mobile new 3,396 at 24.5%; desktop returning 807 at 34.3% vs desktop new 1,587 at 33.1%. The mobile returning gap is not the bug (bug-flag split for mobile returning was 117 sessions, 6.8%). | duckdb | verified_firsthand | 2026-10-29..2026-11-27 | — | [evidence/data-11af0538.json](evidence/data-11af0538.json) |
| <a id="e-015"></a>E-015 | sql_query | Mobile sessions by visitor type x half of window x TypeError_continue_btn flag, 30 d: sessions, reach identification (max_step_index>=2), reach shipping (>=3), converted, and sessions with login_prompt_shown, login_modal_dismissed, email_submitted. Tests whether the mobile returning loss sits between identification and shipping and replicates across halves. | duckdb | verified_firsthand | 2026-10-29..2026-11-27 | — | [evidence/data-4d2ce178.json](evidence/data-4d2ce178.json) |
| <a id="e-016"></a>E-016 | sql_query | Login prompt exposure and identification-to-shipping reach by device x visitor type, 30 d: sessions, sessions with login_prompt_shown, sessions reaching identification and shipping. Tests whether the prompt is returning-only and whether the mobile returning step loss is desktop-specific. | duckdb | verified_firsthand | 2026-10-29..2026-11-27 | — | [evidence/data-2b7f117e.json](evidence/data-2b7f117e.json) |
| <a id="e-017"></a>E-017 | sql_query | Mobile new visitors, no continue-button error, identification to shipping by browser, 30 d: Chrome 996 of 1,222 identified sessions reached shipping (81.5%); Safari 247 of 425 (58.1%). Safari new sessions reaching shipping converted 132 of 247 (53.4%). Same cut for returning: Chrome 244 of 607 (40.2%), Safari 88 of 343 (25.7%). | duckdb session_features + errors (TypeError_continue_btn excluded) | verified_firsthand | 2026-10-29..2026-11-27 | — | — |
| <a id="e-018"></a>E-018 | sql_query | Reconciliation: mobile non-bug sessions reaching identification, by visitor type x browser, 30 d, unsplit by week. Used to test whether weekly replication totals match the 30-day totals (E-015, E-017). | duckdb | verified_firsthand | 2026-10-29..2026-11-27 | — | [evidence/data-0fbcf021.json](evidence/data-0fbcf021.json) |
| <a id="e-019"></a>E-019 | screenshot | Mobile Safari (iPhone 15 emulation) checkout identification step: email-only field, Continue button, order summary showing $129.00 subtotal and shipping not yet calculated. | browser | verified_firsthand | — | — | [evidence/shot-taster-1-20261128-234051990-001.png](evidence/shot-taster-1-20261128-234051990-001.png) |
| <a id="e-020"></a>E-020 | screenshot | Mobile Safari checkout shipping step after Continue from identification: ZIP, City and Street fields empty (no saved address prefilled), Standard delivery $9.90 preselected, Total $129.00 with shipping shown as dash. | browser | verified_firsthand | — | — | [evidence/shot-taster-1-20261128-234105403-002.png](evidence/shot-taster-1-20261128-234105403-002.png) |
| <a id="e-021"></a>E-021 | console_log | On mobile Safari (iPhone 15 emulation), clicking 'Continue to payment' on checkout shipping with empty address fields throws TypeError: Cannot read properties of null (reading 'format') at checkout.js:78 (eta), called from the button handler at checkout.js:84. The page stays on #shipping. | browser | verified_firsthand | 2026-11-28 session | — | — |
| <a id="e-022"></a>E-022 | screenshot | Mobile Safari (iPhone 15 emulation) checkout shipping step after fake ZIP 00000, City 'Test City', Street '1 Test Street' and a second Continue to payment click: page remains on #shipping, no validation message, console error count 2. | browser | verified_firsthand | — | — | [evidence/shot-taster-1-20261128-234130612-003.png](evidence/shot-taster-1-20261128-234130612-003.png) |
| <a id="e-023"></a>E-023 | sql_query | Mobile returning non-bug sessions by ISO week: identification and shipping reach counts and shipping reach rate, 30 d; tests whether weekly totals reconcile with the 30-day count (35.1%). | duckdb | verified_firsthand | 2026-10-29..2026-11-27 | — | [evidence/data-4e32bc68.json](evidence/data-4e32bc68.json) |

## Next steps

1. Engineering: fix the TypeError_continue_btn in the Safari shipping-to-payment handler (H-001), then ship and monitor the error count.
2. Engineering: add visible error feedback when Continue to payment fails (O-006).
3. Analytics: re-run the continue_click_vs_error check after the fix to confirm the bug failure rate.
4. Analytics: replicate the mobile returning identification-to-shipping loss in a second window and in both halves (H-002); resolve the returning_loss_replicates_halves warning.
5. Analytics: resolve the users_not_sessions, window_edges_complete and cart_event_not_from_minicart warnings before relying on absolute numbers.
6. Analytics: confirm traffic allocation is constant in the window (single_traffic_split_in_window was skipped).
7. QA: test payment and confirmation on mobile Safari after the fix; these steps were not reached in recon.
8. Analytics: decompose the 164 orders/month unexplained mobile cart-to-identification gap by browser and visitor type.
9. Product/config: verify whether returning shoppers see saved details or a sign-in cue (O-007) before proposing any change.

---
Generated by discovery 0.1.0 · report schema 0.1 · 2026-11-28 23:58 UTC
