# files

Analyse data you already have, without any API: extends [`commerce`](../commerce) and relies on
`--data DIR`.

```bash
discovery -t https://www.mystore.com -p files --data ./export --range 30d
```

`--data DIR` makes the harness look **directly inside DIR** for one file per canonical table
(`.csv`, `.json`, `.ndjson`/`.jsonl` or `.parquet`; parquet is preferred when several exist):

| File stem | Table |
|---|---|
| `sessions` | one row per session (`session_id`, `started_at`, `device`, `browser`, `visitor_type`, `channel`, `landing_path`, `converted`, `revenue`...) |
| `events` | behavioural events (`session_id`, `ts`, `name`, `step`, `path`, `value`, `props`...) |
| `conversions` | orders / signups (`conversion_id`, `session_id`, `ts`, `value`, `items`, `coupon`, `shipping_type`, `payment_method`...) |
| `conversion_items` | line items of conversions |
| `errors` | client / payment / server errors |
| `metrics`, `breakdowns` | aggregated timeseries and metric × dimension tables |
| `experiments`, `exposures` | A/B tests and who saw which arm |
| `feedback` | qualitative feedback |

Every table is optional; extra columns land in a JSON `props` column. If you only have
`events` (and `conversions`), sessions are derived from the events.

Each file becomes a source like

```json
{"type": "files", "id": "local:sessions", "table": "sessions", "path": "/abs/export/sessions.csv", "format": "csv"}
```

To map differently named columns, declare the source yourself in a profile that extends `files`:

```toml
[[data.sources]]
type = "files"
id = "orders"
table = "conversions"
path = "data/orders.csv"        # relative to the profile directory
format = "csv"
columns = { order_id = "conversion_id", total = "value", created = "ts" }   # source -> canonical
```

Personal data (emails, phones, names, addresses, documents) is dropped or masked when ingesting.
