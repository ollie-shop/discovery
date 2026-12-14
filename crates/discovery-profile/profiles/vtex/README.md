# vtex

Extends [`commerce`](../commerce).

- **Target resolution**: a bare account (`acme`) resolves to `acme.myvtex.com`; VTEX-owned hosts
  (`myvtex.com`, `vtexcommercestable.com.br`, with an optional `workspace--` prefix) set
  `ids.vtex_account`; any host gets `attributes.platform = vtex` and the checkout cart as an
  extra entry point. Custom domains cannot be mapped to an account without a registry: pass the
  account yourself or write a resolver that calls one (see `docs/profiles.md`).
- **Knowledge** (profile-local, public-level):
  - `vtex-checkout-structure`: checkout steps and `orderForm`, customization surfaces by rung of
    the implementation ladder, measurement traps.
  - `vtex-stack-detection`: which storefront (FastStore, Store Framework, legacy CMS, headless)
    serves the store and whether the checkout is native Checkout v6 or a replacement, from
    response headers first.
  - `vtex-checkout-customizations`: reading `checkout6-custom.js` and `.css` section by section
    and turning them into business rules with owner, confidence and source.
  - `vtex-native-features`: what VTEX does without code, which behaviors are platform defaults,
    and which of VTEX's own agent skills (`github.com/vtex/skills`) cover implementation.
- **Prompts**: recon is told to read the detection and customization packs first; the strategist
  and the judge to read `vtex-native-features`. Commerce's `all` and `taster` prompts still apply.

```bash
discovery -t https://www.mystore.com -p vtex
discovery -t acme -p vtex --data ./export
```
