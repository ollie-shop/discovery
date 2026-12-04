# commerce

Extends [`generic`](../generic). For storefronts, carts and checkouts.

- **Dimensions** (free): `ticket_band`, `payment_method`, `shipping_type`, `has_coupon`, `user_type`.
- **Personas** (candidate generators, each with a falsifier): `new_visitor`, `returning_customer`,
  `promo_hunter`, `high_value_buyer`, `mobile_quick_buyer`, `researcher`.
- **Flows**: `pickup`, `delivery`, `mixed_shipping`, `single_item`, `multi_item`,
  `high_value_cart`, `high_value_item`, `subscription`, `scheduled_delivery`.
  Rules are SQL over the `session_features` view; event names for `subscription` and
  `scheduled_delivery` are conventions: override them if your tracking plan differs.
- **Funnels**: `checkout` (cart → identification → shipping → payment → confirmation, from
  `checkout_step_viewed` events + conversions) and `ga4` (`view_cart` → `begin_checkout` →
  `add_shipping_info` → `add_payment_info` → `purchase`).
- **Methodology**: ladder `config → theme → component → backend → platform`; owners
  `platform / merchant / config`.
- **Shoppers**: six commerce shoppers linked to personas and flows.

Build your own on top:

```toml
[profile]
name = "my-store"
extends = ["commerce"]
currency = "USD"
```
