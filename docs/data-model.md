# Data model

`discovery` lands every data source into one **canonical model** in DuckDB
(`<run>/data/workspace.duckdb`, crate `discovery-data`). Analysis code, segment rules,
funnels and agent SQL only ever see these tables — never a vendor schema.

* All tables are **optional**. They are always created (empty), so derived views always
  compile; `coverage()` reports which tables carry data and the resulting **data level**.
* Source columns that are not canonical go into the table's `props` JSON column (after PII
  scrubbing).
* Timestamps are `TIMESTAMP` in **UTC**. Epoch seconds, milliseconds, microseconds and
  nanoseconds (told apart by size), ISO-8601 strings with or without offsets and dates are
  converted at ingestion.
* Money is a plain `DOUBLE` in the target's currency (`conversions.currency` says which).
* Ids are opaque strings. Never put emails or names in id columns (emails are masked anyway).

## Data levels

| Level | Condition | What the analysis can do |
|---|---|---|
| `none` | no rows anywhere | browse + heuristics only |
| `aggregates` | only `metrics` / `breakdowns` (or `conversions` without sessions/events) | trends, breakdowns, sizing from aggregates |
| `behavioral` | `sessions` or `events` | funnels, segment tree, clusters, shopper profiles |
| `commerce` | behavioral + `conversions` | revenue, AOV, ticket bands, payment/coupon/shipping cuts |
| `full` | commerce + `experiments`/`exposures` or `feedback` | + experiment reads, qualitative signals |

## Canonical tables

### `sessions` — one row per browser session (default counting unit)

| column | type | notes |
|---|---|---|
| `session_id` | VARCHAR | unique per session |
| `visitor_id` | VARCHAR | stable pseudonymous visitor/person id |
| `started_at`, `ended_at` | TIMESTAMP | |
| `device` | VARCHAR | normalized to `mobile` \| `desktop` \| `tablet` \| `other` |
| `os`, `browser` | VARCHAR | e.g. `iOS`, `Safari` |
| `country`, `region` | VARCHAR | ISO codes preferred |
| `referrer` | VARCHAR | referring domain |
| `utm_source`, `utm_medium`, `utm_campaign`, `channel` | VARCHAR | `channel` = grouped source (`organic`, `paid_search`, `email`…) |
| `landing_path`, `exit_path` | VARCHAR | paths only (no query strings) |
| `visitor_type` | VARCHAR | `new` \| `returning` |
| `user_type` | VARCHAR | `guest` \| `identified` \| `logged_in` |
| `pageviews`, `events` | INTEGER | |
| `converted` | BOOLEAN | filled from `conversions` (or purchase events) when null |
| `revenue` | DOUBLE | filled from `conversions` when null |
| `props` | JSON | extra source columns |

If `sessions` is empty but `events` exist, `finalize()` **derives sessions** from events
(min/max ts, first/last path, pageview counts, `device`/`os`/`browser`/`country`/`utm_*`/
`visitor_type`/`user_type` read from event `props`). Events without `session_id` but with
`visitor_id` are sessionized with a 30-minute inactivity gap (`FeatureSpec.session_gap_minutes`).

### `events` — behavioral events

| column | type | notes |
|---|---|---|
| `event_id` | VARCHAR | |
| `session_id`, `visitor_id` | VARCHAR | |
| `ts` | TIMESTAMP | |
| `name` | VARCHAR | event name (`checkout_step_viewed`, `purchase`, `coupon_error`…) |
| `category` | VARCHAR | `pageview` \| `interaction` \| `form` \| `commerce` \| `error` \| `custom` (inferred from `name` when missing) |
| `step` | VARCHAR | funnel step key (`cart`, `identification`, `shipping`, `payment`, `confirmation`…) |
| `path`, `url` | VARCHAR | prefer `path`; emails are masked in `url` |
| `element` | VARCHAR | clicked element / selector |
| `value` | DOUBLE | event value (cart value on cart/commerce events, order value on purchase) |
| `props` | JSON | allowlisted properties: `cart_value`, `items_count`, `shipping_type`, `payment_method`, `code`… |

Anchor funnel steps on **arrival** events (`checkout_step_viewed` / pageviews with `step`),
not on action events.

### `conversions` — orders, signups, leads, subscriptions

| column | type | notes |
|---|---|---|
| `conversion_id` | VARCHAR | the order group id when orders split |
| `session_id`, `visitor_id` | VARCHAR | link to the session that converted |
| `ts` | TIMESTAMP | |
| `type` | VARCHAR | `order` \| `signup` \| `lead` \| `subscription` |
| `status` | VARCHAR | normalized to `paid` \| `pending` \| `cancelled` (cancelled is excluded from features) |
| `value` | DOUBLE | total paid value |
| `currency` | VARCHAR | ISO 4217 |
| `items` | INTEGER | item count |
| `discount` | DOUBLE | |
| `coupon` | VARCHAR | coupon code(s) |
| `shipping_type` | VARCHAR | `delivery` \| `pickup` \| `mixed` |
| `shipping_value` | DOUBLE | |
| `payment_method` | VARCHAR | `credit_card`, `paypal`, `pix`, `bnpl`… |
| `props` | JSON | |

### `conversion_items` — line items

`conversion_id`, `sku`, `product_id`, `name` (product name — kept), `category`, `brand`,
`unit_price` DOUBLE, `quantity` INTEGER, `discount` DOUBLE, `props` JSON.

### `errors` — client, network, validation, payment, server errors

`error_id`, `session_id`, `ts`, `kind` (`js` \| `network` \| `validation` \| `payment` \|
`server`), `code` (stable class, e.g. `TypeError_continue_btn`, `card_declined`), `message`
(PII-masked), `step`, `path`, `props` JSON.

### `metrics` — aggregated timeseries (Grafana-like)

`ts` TIMESTAMP, `metric` VARCHAR, `value` DOUBLE, `granularity` (`hour`/`day`/`week`),
`dims` JSON (e.g. `{"device": "mobile"}`; `{}` for totals), `source`.

### `breakdowns` — metric × dimension aggregates (Plausible-like)

`period_start`, `period_end` TIMESTAMP, `metric`, `dimension` (e.g. `visit:device`),
`dimension_value`, `value` DOUBLE, `source`.

### `experiments` / `exposures`

`experiments(experiment_id, name, status, started_at, ended_at, traffic_pct DOUBLE, variants JSON, props JSON)`
and `exposures(experiment_id, variant, visitor_id, session_id, ts)`.

### `feedback` — qualitative signals

`feedback(feedback_id, ts, source, score DOUBLE, text, session_id, visitor_id, tags JSON)`;
`text` is PII-masked.

### Internal

* `session_labels(session_id, segment_id)` — segment membership written by taxonomy rules
  (`persona:…`, `flow:…`) and clusters (`cluster:N`). Use it in predicates:
  `session_id IN (SELECT session_id FROM session_labels WHERE segment_id = 'cluster:2')`.
* `_sources(table_name, source_id, rows, ingested_at)` — provenance used by coverage.

## `session_features` (derived view)

One row per session; the population of segment rules, the segment tree, clusters, funnel
filters and cohort comparisons. Built by `finalize()`:

| column | definition |
|---|---|
| session columns | `session_id … user_type` from `sessions` |
| `pageviews`, `events` | from sessions (events fall back to the event count) |
| `day`, `hour`, `dow` | from `started_at` |
| `duration_s` | `ended_at − started_at` in seconds |
| `cart_value` | conversion value, else max of event `props.cart_value` / `props.cart_total` / commerce `value` |
| `items_count` | conversion items, else max event `props.items_count` |
| `has_coupon` | coupon/discount on the conversion or any event whose name contains `coupon` |
| `shipping_type`, `payment_method` | conversion value, else the last event `props` value |
| `max_item_price` | max `conversion_items.unit_price`, else event `props.max_item_price` |
| `max_step_index` | highest 1-based index in the step order reached via `events.step` (0 = none) |
| `reached_step` | step key at `max_step_index` |
| `errors_count` | errors rows for the session (or `category='error'` events, whichever is larger) |
| `error_kinds` | comma-separated distinct `errors.kind` |
| `error_codes` | `VARCHAR[]` of distinct `errors.code` |
| `event_names` | `VARCHAR[]` of distinct event names (`list_contains(event_names, 'pickup_selected')`) |
| `converted`, `conversions`, `revenue` | from sessions/conversions |
| `ticket_band` | ordered band label on `cart_value`, e.g. `1:<50`, `2:50-120`, `5:>=1500`, `unknown` |

**Step order** (`FeatureSpec.step_order`): when empty, known commerce steps
(`cart, identification, shipping, payment, confirmation`) keep that order and other steps
follow by reach; otherwise steps are ordered by the number of sessions reaching them.

**Ticket bands** (`FeatureSpec.ticket_bands`): when `None`, edges are the p25/p50/p75/p90 of
`cart_value` rounded to two significant digits.

### Rule macros

Taxonomy rules (`TaxonomyDef.rule`) are SQL predicates over `session_features` and may use
`p50(col)`, `p90(col)`, `p95(col)` (any `pNN`), also written `{{ p90("col") }}`; they expand to
`(SELECT quantile_cont(col, 0.9) FROM session_features)`. Example:
`cart_value >= p90(cart_value) AND items_count = 1`.

## Ingestion

`DataWorkspace::ingest_file(table, path, format, columns, source_id)` with
`FileFormat::{Csv, Json, Ndjson, Parquet}` (`.csv.gz` works). `columns` maps
**`canonical = "source SQL expression"`**, evaluated by DuckDB over the source columns:

```toml
[data.sources.columns]
conversion_id = "order_group_id"
ts            = "created_at"
value         = "total_cents / 100.0"
visitor_id    = "md5(customer_key)"     # pseudonymize in the mapping
status        = "CASE WHEN is_paid THEN 'paid' ELSE 'pending' END"
```

Unmapped source columns whose (case-insensitive) name equals a canonical column are taken
as-is; a source `props`/`properties` column is merged into `props`; every other column goes
into `props` unless the PII scrubber drops it. Values are cast to canonical types
(`TRY_CAST`; booleans accept `true/false/1/0/yes/no`; numeric timestamps are epoch s or ms).
`ingest_rows(table, rows, source_id)` does the same for JSON objects. `finalize()` then
normalizes enums (`device`, `visitor_type`, `user_type`, `category`, `status`,
`shipping_type`), derives sessions and builds `session_features`.

### PII scrubber (ingestion time)

* **Dropped columns / JSON keys** whose name matches: `email`/`e_mail`, `cpf`, `cnpj`,
  `document`, `phone`/`telefone`/`celular`, `first_name`/`last_name`/`full_name`,
  `address`, `street`, `zip`/`zipcode`/`postal`/`postcode`/`cep`, `ip`, `ssn`, card numbers.
  The `name` rule (`name`, `customer_name`, `username`…) applies to `sessions`, `events`
  and `conversions` only, and never to `events.name` (event name) or
  `conversion_items.name` (product name); harmless `*_name` columns (`event_name`,
  `pathname`, `browser_name`…) are kept.
* **Masked values**: emails in every text column; emails, phone numbers and CPF/CNPJ
  patterns in free text (`message`, `text`, `props`, `dims`, `tags`, `url`, `element`).
* Mapping expressions may reference a PII column to pseudonymize it (`md5(email)`); the raw
  column never lands.

## Query guard

`DataWorkspace::query(sql, limit)` (and the `data_query` tool) accepts one read-only
statement: `SELECT`, `WITH`, `DESCRIBE`, `SHOW`, `SUMMARIZE`, `PRAGMA table_info`. It rejects
DDL/DML, multiple statements, and anything reading the filesystem (`read_csv(…)`,
`read_parquet(…)`, `glob(…)`, `FROM 'file.csv'`, `getenv(…)`). Results are row-capped
(`QueryResult { columns, rows, truncated, row_count }`, `to_text()` renders a compact table).
Agent-supplied predicates (segment filters, rules, cohorts) go through the same checks.

## Data sources

Profiles list sources under `data.sources` as JSON objects with a `type`. Common keys: `id`
(defaults to the type), `enabled` (default `true`). Strings are minijinja templates with
`target.*` (e.g. `{{ target.ids.store_id }}`, `{{ target.hosts[0] }}`), `range.start`,
`range.end` (inclusive dates), `range.start_ts`, `range.end_ts` (exclusive), `range.days`,
`settings.*`, `cache_dir`, and may reference `${ENV}` / `${ENV:-default}` (expanded at use
time; secrets are never rendered into prompts or logs). A failing source becomes a warning.

| type | required keys | optional keys |
|---|---|---|
| `files` | `dir` *or* `path`/`paths` (globs) | `table` (else file stem), `format` (else extension), `columns` |
| `posthog` | none | `project_id` (`${POSTHOG_PROJECT_ID}`), `api_key` (`${POSTHOG_PERSONAL_API_KEY}`), `host` (`${POSTHOG_HOST:-https://us.posthog.com}`), `filter` (HogQL predicate; default: the target's hosts, `""` for the whole project), `tables` (`["events","sessions"]`), `event_allowlist`, `property_allowlist` (default: device, page, traffic source and checkout properties, see [profiles.md](profiles.md#data-sources)), `max_rows` (100000), `page_size` (10000), `step_property`, `conversion_events` (`["purchase"]`), `revenue_property`, `timeout_secs` |
| `plausible` | none | `site_id` (the target's first host), `api_key` (`${PLAUSIBLE_API_KEY}`), `host` (`https://plausible.io`), `metrics`, `dimensions`, `timeseries` (true), `interval` (`time:day`), `filters`, `breakdown_limit`, `timeout_secs` |
| `command` | `command`, `table` | `args`, `env`, `cwd`, `format` (csv), `output_path` (else stdout), `columns`, `timeout_secs` (300) |
| `mcp` | `server`, `tool`, `table` | `args`, `rows_pointer`, `format`, `columns` |
| `http` | `url`, `table` | `method` (GET), `headers`, `body`, `rows_pointer`, `columns`, `timeout_secs` |

```json
[
  {"type": "files", "dir": "examples/datasets/demo-shop"},
  {"type": "posthog",
   "event_allowlist": ["checkout_step_viewed", "purchase", "coupon_error"],
   "property_allowlist": ["cart_total", "items_count", "payment_method", "shipping_type"],
   "step_property": "checkout_step", "revenue_property": "value"},
  {"type": "plausible"},
  {"type": "command", "id": "orders", "command": "bq",
   "args": ["query", "--format=csv", "--nouse_legacy_sql", "SELECT … WHERE day >= '{{ range.start }}'"],
   "table": "conversions", "columns": {"conversion_id": "order_id", "ts": "created_at"}},
  {"type": "mcp", "server": "warehouse", "tool": "query", "args": {"sql": "SELECT …"}, "table": "metrics"},
  {"type": "http", "url": "https://api.example.com/kpis?from={{ range.start }}",
   "headers": {"Authorization": "Bearer ${EXAMPLE_TOKEN}"}, "rows_pointer": "/data", "table": "metrics"}
]
```

* **PostHog**: events come from the HogQL `events` table with only allowlisted properties
  (stored in `events.props`; `$device_type`, `$browser`, `$os`, `$geoip_country_code` are
  always kept for session derivation). `distinct_id` is never selected (`person_id` is the
  visitor). Sessions are aggregated server-side by `$session_id`.
* **MCP** tools may return an array of rows, `{rows: […]}`, `{columns, rows|results}`,
  `{path, format}` (a file to ingest) or MCP text content holding such JSON.

## Data tools

| tool | when |
|---|---|
| `data_catalog` | first: what exists, level, columns, steps, bands |
| `data_query` | custom read-only SQL; `record_as_evidence` + `summary` records an `sql_query` Evidence |
| `data_funnel` | where units drop; per segment, by dimension, or log split vs a reference cohort |
| `data_event_scan` | what goes with stalling at a step: events and error codes per funnel step, BH-corrected (see *Event scan*) |
| `data_segment_tree` | who under-performs: fixed levels with z vs siblings + free levels |
| `data_segments` | size taxonomy rules (personas, flows) |
| `data_clusters` | data-driven groups (k-means++, deterministic) |
| `data_compare` | two cohorts: rates, Wilson CIs, lift CI, z, p, missing conversions/month |
| `data_sample_size` | units per arm and days for an MDE; detectable lift in 2/4/8 weeks |
| `data_timeseries` | stability, trends, dated breaks, replication windows |
| `data_shopper_profiles` | real-traffic shopper mixes → `ShopperProfile`s for tasters |

### Event scan

`data_event_scan` (`discovery_data::scan`) answers "which events or error codes go with shoppers
not passing a step", with no model in the loop. The engine runs it once per run, at the start of
the data phase (or on first use when that phase is skipped), and puts its text in the data
analyst's, strategist's and judge's tasks, so every run starts from the same list. A bug's size
comes from its row: low = lost conversions, high = its sessions that did not convert. A bug the scan
cannot see takes the same two bounds from a query at the same step.

- **Steps** come from the funnel: `funnel`, else the profile's primary funnel, else the detected
  `events.step` order. Conversion steps (`from_conversions`) are the outcome, not a step.
- **Cohort per step**: the sessions that reached it, each step on its own, so sessions that skip a
  step still count at the later ones. **Pass** = reached a later step, or converted.
- **Marks**: every event name (with `:<code>` when its props carry `error_code`, `code` or
  `status_code`) and every `errors` row (`error:<code>`, else `error:<kind>`). A mark takes its
  own `step` when that names exactly one funnel step, else the step of the session's last step hit
  before it (a `step` value shared by several funnel steps is placed this way).
  An event without `ts` still counts toward the step it hits; a mark with neither `ts` nor its own
  step cannot be placed, and the scan says how many it left out.
- **Test**: for each step × group × mark with at least `min_sessions` (default 30) sessions with and
  without it, a pooled two-proportion z test of pass with vs without, then Benjamini–Hochberg over all
  tested cells. `confirmed`: lower pass and q ≤ `fdr` (default 0.10). `candidate`: lower pass and
  an uncorrected p < 0.05, not confirmed; it needs a mechanism, a reproduction or a second window.
- **Size**: lost passes and lost conversions = with-mark sessions × (rate without − rate with), so the
  baseline is the same step; conversions are also shown per month, over the days a `filter` covers
  (its first to last session) or the whole window without one.
- **One mechanism, several names**: shown marks of one step and group merge into one row
  (`name (+N)`, every name listed under the table) when each shares ≥ 90% of the sessions with
  every other member, both ways. The strongest member (confirmed before candidate before untested,
  then the lowest z) carries the row's numbers and status.
- **Settled lines**: failure-like marks (names or codes with error, fail, exception, invalid, denied,
  declined, rejected, required, not_ready, unauthorized, expired, timeout, abort, blocked) tested with
  no significant loss, and those with a lower pass but too few sessions to test (z ≤ −1).
- `by` scans each group of a dimension apart; `filter` restricts the sessions. Each list shows
  `top` rows (default 20); `offset` reads the next ones. A scan with more than 50,000
  step × group × mark cells fails and asks for a `filter` or a coarser `by`, rather than test part
  of them.

## Statistics (`discovery_data::stats`)

Pooled two-proportion z test, Wilson CI, lift (ratio) CI on the log scale (Katz),
Welch z for means, required sample per arm for a relative MDE (`n = z²(p₁q₁+p₂q₂)/(p₁−p₂)²`,
`z = z_{1−α/2} + z_{power}`), MDE for a given n, days to significance, Benjamini–Hochberg
(rejections and adjusted p-values) and the **funnel log split**
`ln(conv_A/conv_B) = Σ ln(step_A/step_B)` which attributes a node's missing conversions to
steps by their share of the log gap.

## Synthetic data

`discovery data synth --out DIR` (`synth::generate`) writes a deterministic commerce dataset
with five planted issues; a 3,800-session sample (< 3 MB) lives in
[`examples/datasets/demo-shop/`](../examples/datasets/demo-shop/README.md).
