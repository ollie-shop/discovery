# posthog

Extends [`commerce`](../commerce) with a PostHog source (events + sessions).

```bash
export POSTHOG_PROJECT_ID=12345
export POSTHOG_PERSONAL_API_KEY=phx_...      # a personal API key with read scope
# export POSTHOG_HOST=https://eu.posthog.com  # default: https://us.posthog.com
discovery -t https://www.mystore.com -p posthog --range 30d
```

- Events are filtered with `properties.$host = '<target host>'` (`{{ target.hosts[0] }}`): override
  `filter` in a child profile to scope by another property.
- Only properties in `property_allowlist` are fetched. Add the custom properties your tracking
  plan uses (`step`, `shipping_type`, `payment_method`, `cart_value`... are already listed).
- Credentials are `${VAR}` references, expanded only when the source is read.
- Child profiles can extend the allow-list by redeclaring the source with `id = "posthog"`
  (sources merge by `id`; the child replaces the whole entry).
