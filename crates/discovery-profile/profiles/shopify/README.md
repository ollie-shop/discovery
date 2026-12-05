# shopify

Extends [`commerce`](../commerce).

- **Target resolution**: a bare handle (`acme`) resolves to `acme.myshopify.com`; any host gets
  `attributes.platform = shopify` and `/cart` as an extra entry point; `*.myshopify.com` hosts
  also set `ids.shop`.
- **Knowledge**: `shopify-checkout-structure` (profile-local, public-level): checkout steps,
  customization surfaces by rung of the implementation ladder, customer events mapped to the
  checkout funnel, and measurement traps.

```bash
discovery -t https://www.mystore.com -p shopify
discovery -t acme -p shopify --data ./export
```

Add data with `--data DIR`, `--source posthog` or `--source plausible`, or extend this profile
with your own `[[data.sources]]`.
