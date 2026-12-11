# saas

Extends [`generic`](../generic) for software products.

> **Experimental.** The core packs (sizing, measurement and segmentation examples, the synthetic
> shopper protocol) still lean on commerce, and `saas/onboarding-heuristics` is the only pack written for software
> products. Runs work, but expect commerce vocabulary until the core packs are generalised.

- **Funnel** `signup`: signup viewed → account created → activated → subscribed (the last step
  comes from the conversions table). Counted per visitor.
- **Personas**: `trial_user`, `self_serve`, `sales_led`, `returning_admin` (SQL rules over
  `session_features`: plan from the session `props`, landing paths).
- **Shoppers**: four synthetic users covering those personas.
- **Methodology**: owners `product / growth / platform`; journey `signup → activation → subscription`.

Event names (`signup_completed`, `activated`...) and the `plan` / `sales_assisted` properties are
conventions: override them in a child profile to match your tracking plan.
