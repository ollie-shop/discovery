# vtex-orders (example)

Extends [`vtex`](../../../crates/discovery-profile/profiles/vtex). Loads an orders export from
the VTEX All Orders admin as `conversions`: one row per order group, status mapped to `paid`,
`pending` or `cancelled`, and only the mapped columns kept (`unmapped = "drop"`,
`distinct_on = "conversion_id"`).

Copy this directory into a private profile, then:

```bash
VTEX_ORDERS_EXPORT=./orders.csv discovery -t https://www.mystore.com.br -p ./vtex-orders
```

`crates/discovery-cli/tests/vtex_profile.rs` loads this profile on a fictional export with the
same columns (`crates/discovery-cli/tests/fixtures/vtex-orders-export.csv`).
