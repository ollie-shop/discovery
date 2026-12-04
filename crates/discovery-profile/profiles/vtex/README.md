# vtex

Extends [`commerce`](../commerce).

- **Target resolution**: a bare account (`acme`) resolves to `acme.myvtex.com`; VTEX-owned hosts
  (`myvtex.com`, `vtexcommercestable.com.br`, with an optional `workspace--` prefix) set
  `ids.vtex_account`; any host gets `attributes.platform = vtex` and the checkout cart as an
  extra entry point. Custom domains cannot be mapped to an account without a registry: pass the
  account yourself or write a resolver that calls one (see `docs/profiles.md`).
- **Knowledge**: `vtex-checkout-structure` (profile-local, public-level): checkout steps and
  `orderForm`, customization surfaces by rung of the implementation ladder, measurement traps.

```bash
discovery -t https://www.mystore.com -p vtex
discovery -t acme -p vtex --data ./export
```
