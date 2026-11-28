# Fernhill Supply — demo shop

A small, fictional, static e-commerce site for exercising `discovery`'s experience taster
locally. Plain HTML/CSS/vanilla JS: no build step, no external requests (no fonts, CDNs or
analytics), no backend. The cart lives in `localStorage`; checkout state in `sessionStorage`.
"Place order" only shows a fake confirmation.

```bash
python3 -m http.server 8080 -d examples/demo-shop
# then: discovery -t http://localhost:8080 -p commerce --data /tmp/shop-data
```

Pages: `index.html` (home) → `products.html` → `product.html?id=<id>` → `cart.html` →
`checkout.html#identification` → `#shipping` → `#payment` → `#confirmation`.

Products (`assets/shop.js`): `aurora-runner` $129, `nimbus-headphones` $349, `linen-shirt` $59,
`orbit-watch` $899, `barista-pro` $1,690, `ridge-daypack` $89.

## Planted issues (test oracle)

The synthetic dataset (`discovery data synth`) plants the same issues with the same semantics.
A good run should surface each one for the right segment.

| # | Issue | Segment | Where | How to reproduce |
|---|-------|---------|-------|------------------|
| 1 | **Login wall for returning visitors.** A "Welcome back! Log in to continue" modal opens at identification. On small screens (≤ 640 px) it is a top sheet that covers the email field; "Continue as guest" is a small link at its bottom. On desktop it floats beside the form. | returning × mobile | `#identification` | Cookie `returning=1` (set by visiting any page with `?returning=1`; `?returning=0` clears it), mobile viewport. `browser_measure` on `#email` reports `covered_by: div#login-modal…`. |
| 2 | **Pickup hidden.** Shipping defaults to "Standard delivery"; "Pick up in store — Free" only appears after clicking the collapsed "Other options" link. | pickup intent (flow:pickup) | `#shipping` | Open shipping; pickup is absent from the snapshot until "Other options" is clicked. |
| 3 | **Coupon friction.** The coupon field is behind "Have a coupon?"; an invalid code shows "This coupon is not valid." **and clears the payment form** (card fields, method, installments). `WELCOME10` is the only valid code (10% off). | promo hunters (coupon users) | `#payment` | Fill the method/installments, open "Have a coupon?", apply `BADCODE`. |
| 4 | **Safari bug.** When the user agent contains `Safari` but not `Chrome` (iOS Safari, iPhone emulation, desktop Safari), "Continue to payment" throws `TypeError` (null date formatter) and nothing happens. | browser:safari (incl. iOS) | `#shipping` | Emulate an iPhone, or set a Safari UA; click "Continue to payment"; the URL stays on `#shipping` and the console shows the TypeError. |
| 5 | **Confusing antifraud banner.** Carts with subtotal > $1,500 see a "RISK REVIEW RP-7 …" banner with alarming, jargon-heavy copy at payment. | high-ticket carts (band > 1,500) | `#payment` | Add the Barista Pro ($1,690), go to payment. |

Not planted (should *not* be reported as bugs): the login form never succeeds (no accounts exist),
and the payment step does not validate card data (it is a demo).

## Safety

The browser transaction guard blocks "Place order" and typing into card number / CVV / expiry /
name-on-card fields unless `--allow-transactions` is passed. Even then, nothing leaves the page.
