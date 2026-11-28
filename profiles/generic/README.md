# generic

The base of every other profile (`extends = ["generic"]`). It carries no platform or industry
knowledge, only safe defaults:

- **Dimensions**: `device` (fixed 1), `visitor_type` (fixed 2), `browser` (fixed 3, top 3), `channel`, `landing_path`.
- **Funnel** `web`: visit → interaction → conversion.
- **Shoppers**: new · mobile · hurried; returning · desktop · detail checker; price sensitive · mobile · distrustful.
- **Browser**: never completes transactions; payment-field and "place order" patterns are
  forbidden; analytics hosts are blocked while tasting.
- **Capabilities**: prototype and draft use the harness builtins.
- **Methodology**: highlight cap 3, taster findings cap 5.

Use it directly for sites without a commerce flow, or extend it:

```toml
[profile]
name = "my-site"
extends = ["generic"]
```

See `docs/profiles.md`.
