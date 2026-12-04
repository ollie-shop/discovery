# plausible

Extends [`generic`](../generic) with a Plausible source.

```bash
export PLAUSIBLE_API_KEY=...
discovery -t https://www.mysite.com -p plausible --range 30d
```

`site_id` defaults to the first host of the target (`{{ target.hosts[0] }}`): set it explicitly in
a child profile if your Plausible site id differs from the host. Plausible exposes aggregates, so
the data lands in the `breakdowns` and `metrics` tables: segment contributions are available per
dimension, but session-level taxonomy rules (personas, flows) cannot be evaluated. The harness
reports the data coverage level accordingly.
