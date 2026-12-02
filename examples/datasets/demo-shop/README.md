# demo-shop — synthetic checkout dataset with planted issues

A deterministic, fully synthetic commerce dataset in the canonical data model
(see [`docs/data-model.md`](../../../docs/data-model.md)). It mirrors the demo shop in
`examples/` and doubles as a **test oracle**: a discovery run on it should find the five
planted issues below — and nothing it reports should contradict the numbers here.

* 3,800 checkout sessions over 30 days (2026-10-01 → 2026-10-30), seed 42, currency `USD`.
* Generated with `cargo run -p discovery-ai-data --example synth -- examples/datasets/demo-shop 3800`
  (`discovery_data::synth::generate(SynthSpec { sessions: 3800, days: 30, seed: 42, start_date: 2026-10-01 }, dir)`).
  The default (`SynthSpec::default()`) is 20,000 sessions.
* No real people, stores or brands: ids are sequential (`s000001`, `v000001`, `o000001`),
  products and brands are invented.

```bash
discovery -t http://localhost:8080 -p commerce --data examples/datasets/demo-shop
```

## Files

| file | table | rows |
|---|---|---|
| `sessions.csv` | `sessions` | 3,800 |
| `events.csv` | `events` | 24,537 |
| `conversions.csv` | `conversions` | 909 |
| `conversion_items.csv` | `conversion_items` | 1,533 |
| `errors.csv` | `errors` | 614 |

## Journey and events

Every session starts at the cart. Arrival at a step is `checkout_step_viewed` with
`step ∈ {cart, identification, shipping, payment, confirmation}` (anchor funnels on it).
GA4-style events are emitted too: `view_cart`, `begin_checkout`, `add_shipping_info`
(`props.shipping_type`), `add_payment_info` (`props.payment_method`), `purchase`
(`value` = order value). `view_cart.value` is the cart value; the cart arrival carries
`props.items_count` and `props.max_item_price`.

| step | other events |
|---|---|
| identification | `login_prompt_shown` (returning visitors), `login_modal_dismissed`, `email_submitted` |
| shipping | `shipping_options_expanded` ("Other options" link), `pickup_selected`, `continue_to_payment_clicked`, `js_error`, `form_error` |
| payment | `coupon_field_opened` ("Have a coupon?"), `coupon_applied`, `coupon_error`, `payment_form_cleared`, `antifraud_verification_shown` |

Traffic mix: ~65% mobile / 30% desktop / 5% tablet; ~35% returning; browsers follow the OS
(iOS → mostly Safari, Android → Chrome / Samsung Internet, Windows → Chrome / Edge,
macOS → Safari / Chrome). Background noise: postal-code validation errors (`ZIP_INVALID`,
~6% at shipping), shipping-quote timeouts (`ERR_TIMEOUT`), card declines (`card_declined`,
~5% of card payments).

## Planted issues (the oracle)

Numbers below are from this 3,800-session sample (overall conversion 23.9%, 64.8% mobile,
revenue 185,395 USD); `pass rate` = share of sessions that reached the step and went past it. With 20k sessions the rates are the same within noise.

| # | issue | where | data signature (this sample) |
|---|---|---|---|
| 1 | **Login wall** — returning visitors get a login modal that covers the email field on small screens | identification | returning **mobile** pass 42.0% (571 reached) vs returning **desktop** 85.8% (288) and tablet 94.9% (39); every returning session has `login_prompt_shown`; `login_modal_dismissed` only on mobile |
| 2 | **Hidden pickup** — shipping defaults to delivery, "Pick up in store" sits behind a collapsed "Other options" link | shipping | `shipping_options_expanded` in only 138 of 1,855 sessions reaching shipping; with `pickup_selected` pass 49.0% (51), expanded without picking 52.9% (87), vs 68.6% for the rest; pickup orders are a tiny share; pickup intent that never finds the link is an invisible loss (≈12% of sessions have pickup intent) |
| 3 | **Coupon** — field behind "Have a coupon?"; an invalid coupon (`coupon_error`, `errors.code = COUPON_INVALID`) clears the payment form (`payment_form_cleared`) | payment | `coupon_error` pass 32.1% (106) vs `coupon_applied` 75.8% (128) and no coupon 76.7% (1,014) |
| 4 | **Safari bug** — `errors.kind = 'js'`, `code = 'TypeError_continue_btn'` breaks "Continue to payment" | shipping | 60.1% of Safari sessions reaching shipping hit the error (333 sessions, Safari only); Safari shipping pass 39.9% (554) vs 78.9% (1,301) for other browsers |
| 5 | **High-ticket antifraud copy** — carts > 1500 see `antifraud_verification_shown` with poor copy | payment | cart > 1500 pass 40.0% (50 reached payment) vs 74.2% (1,198); small n — needs the 20k dataset or a second window to replicate |

Queries that reproduce the table: `crates/discovery-data/examples/synth.rs`. The integration
test `planted_issues_detectable_via_tools` asserts #1 and #4 through the data tools.

### What a good run concludes

1. **Bug** (`kind: bug`): Safari + `TypeError_continue_btn` at shipping — size it as
   `sessions_with_bug × (pass_without − pass_with)`; fix and monitor, no A/B test.
2. **Loss → experience hypothesis** for `device:mobile>visitor_type:returning` at
   identification (login modal covering the email field); reference = desktop returning.
3. **Flow `pickup`** at shipping: pickup is rarely found (`shipping_options_expanded` is
   rare) and pickup-intent sessions that never expand it drop; hypothesis: show pickup as a
   first-level option.
4. **Promo hunters** at payment: `coupon_error` clears the payment form; hypothesis: keep the
   form state and validate the coupon inline.
5. **High-value carts** (> 1500) at payment: antifraud verification copy; hypothesis: rewrite
   the copy / explain the check.

Things that are **not** planted (a run claiming them is wrong): country effects, channel
effects beyond their visitor-type mix, tablet-specific issues, AOV differences by device.
