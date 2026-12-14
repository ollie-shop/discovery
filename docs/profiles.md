# Profiles

A **profile** is the extension lever of `discovery`: a directory (TOML manifest + markdown
knowledge + taxonomies + optional MCP servers and commands) that plugs data sources, knowledge,
target resolution, prototyping, draft mode and experiments into the harness **without
recompiling**. The crate is `discovery-profile`; the contracts live in
[architecture.md §3.6](architecture.md).

- [Open and closed profiles](#open-and-closed-profiles)
- [Write your own profile in 10 minutes](#write-your-own-profile-in-10-minutes)
- [Layout and search order](#layout-and-search-order)
- [Manifest reference](#manifest-reference)
- [Extending other profiles](#extending-other-profiles)
- [Knowledge packs](#knowledge-packs)
- [Target resolution](#target-resolution)
- [Data sources](#data-sources)
- [Shipping proprietary data from a closed profile (MCP)](#shipping-proprietary-data-from-a-closed-profile-mcp)
- [Open profiles](#open-profiles)
- [CLI, validation and schema](#cli-validation-and-schema)

## Open and closed profiles

The harness, the methodology, the canonical data model and the generic knowledge are
Apache-2.0. **Data and proprietary knowledge live in profiles**, which can be open or closed
([ADR 0002](adr/0002-open-core-profiles.md)):

| | Open profile | Closed (private) profile |
|---|---|---|
| Lives in | `crates/discovery-profile/profiles/` in this repo, or any public repo | a private repo / your machine |
| Ships | taxonomies, public knowledge, host patterns | plus private knowledge (`audience: private`), an MCP server serving proprietary data, internal resolvers, benchmarks, draft/experiment bindings |
| Loaded by | embedded in the binary (works from an installed `discovery`) | `-p ./path`, `$DISCOVERY_PROFILE_PATH` or `~/.config/discovery/profiles` |
| Rules | nothing proprietary: no merchant names, store ids, private schemas, secrets | free; set `audience = "private"` |

Nothing proprietary is ever compiled into the binary. A closed profile usually `extends` an open
one (`commerce`, `vtex`...), adds its own knowledge and an MCP server for data nobody else has,
and inherits everything else. Community profiles (VTEX, Shopify, custom platforms) are
first-class: the same mechanism is used by the profiles in this repository.

## Write your own profile in 10 minutes

```bash
discovery profiles new acme --extends commerce      # writes ./profiles/acme
```

1. **Identity**: edit `profiles/acme/profile.toml`: description, `currency`, `locale`.
2. **Target**: map your identifiers to URLs and ids with a pattern resolver.

   ```toml
   [[target.resolvers]]
   type = "pattern"
   regex = '^(?P<account>[a-z0-9-]+)$'
   [target.resolvers.set]
   hosts = ["{{ captures.account }}.example.com"]
   urls = ["https://{{ captures.account }}.example.com"]
   "ids.account" = "{{ captures.account }}"
   ```
3. **Data**: point at exports or an API.

   ```toml
   [[data.sources]]
   type = "files"
   id = "orders"
   table = "conversions"
   path = "data/orders.csv"
   format = "csv"
   ```
   (or skip it and pass `--data DIR` or `--source posthog` when you run it: see
   [Data sources](#data-sources)).
4. **Segments**: add the personas that matter to you in `taxonomies/personas.toml` (a rule is a
   SQL predicate over the `session_features` view, and every persona needs a falsifier) and list
   the file under `[segmentation] personas = [...]`.
5. **Knowledge**: drop markdown into `profiles/acme/knowledge/` (see [Knowledge packs](#knowledge-packs)).
6. **Check**: `discovery profiles validate acme` checks the manifest, then
   `discovery profiles test acme -t acme.example.com` loads the data without a model, in seconds.
   On the demo dataset (`discovery profiles test commerce -t http://localhost:8765 --data
   examples/datasets/demo-shop`), abridged:

   ```
   ✓ source local:conversions (files): 909 rows [143 ms]
       conversions            909 rows  2026-10-01 04:45 → 2026-10-30 22:15
         mapped   conversion_id, session_id, visitor_id, ts, type, status, value, currency, …
         props    –
         dropped  –
   …
   ! funnel web: no session matched any step

   funnel `checkout` (sessions) — overall 23.9%
   step           | session | step conv | drop-off | lost | cumulative
   ---------------+---------+-----------+----------+------+-----------
   cart           |    3800 | –         | –        |    0 |     100.0%
   identification |    2514 |     66.2% |    33.8% | 1286 |      66.2%
   …
   segments
     persona:new_visitor                       2433 sessions (64.0%)
     persona:returning_customer                1235 sessions (32.5%)
   …
   ✓ 5 source(s), 5 table load(s), 31393 rows
   ```

   Per source it prints the rows per table, the mapped, `props` and dropped (PII) columns and the
   time range of what that source loaded; then the funnel step counts and segment sizes. It exits
   non-zero when a source fails or loads no rows, or a funnel or segment rule can't be evaluated.
   It takes `--data`, `--source` and `--range` like a run.
7. **Run**: `discovery -t acme.example.com -p acme`.

## Layout and search order

```text
profiles/acme/
  profile.toml            manifest (required)
  README.md               what it is for
  taxonomies/*.toml       dimensions, personas, flows, funnels, shoppers (any file names)
  knowledge/**.md         knowledge packs (default knowledge path)
  mcp/ , scripts/ ...     anything your MCP servers / command resolvers need
```

`discovery -p NAME_OR_PATH` looks, in order, at:

1. an explicit path (`./x`, `/abs/x`, `~/x`, or a directory containing `profile.toml`);
2. `./profiles/<name>`;
3. every entry of `$DISCOVERY_PROFILE_PATH` (colon-separated): `<entry>/<name>`;
4. `~/.config/discovery/profiles/<name>` (`$XDG_CONFIG_HOME` honoured);
5. the profiles embedded in the binary (`crates/discovery-profile/profiles/` at build time).

`extends` entries are resolved the same way, after the sibling directories of the extending
profile; `extends = ["../base"]` is relative to it. Embedded profiles and knowledge are read
from memory: nothing is written to disk.

## Manifest reference

`profile.toml` has these sections; every field is optional unless stated. Unknown keys do not
fail loading (older binaries keep working), `discovery profiles validate` reports them.
The JSON Schema is `discovery schema profile` (`profile_json_schema()`).

### `[profile]`

```toml
[profile]
name = "acme"                 # required; should equal the directory name
version = "0.1.0"
description = "ACME checkout"
extends = ["vtex"]            # names or relative paths, base first
industry = "commerce"         # any (default) | commerce | saas | ...: filters knowledge packs (any = only industry-agnostic ones)
currency = "BRL"              # ISO 4217
locale = "pt-BR"
audience = "private"          # public (default) | private
```

### `[knowledge]`

```toml
[knowledge]
paths = ["knowledge", "../shared-knowledge"]   # dirs or .md files, relative to the profile root
include_builtin = true                         # the harness' own packs (default true)
```
`paths` defaults to `["knowledge"]` when that directory exists. Absolute and `~/` paths work for
on-disk profiles.

### `[target]` and `[[target.resolvers]]`

See [Target resolution](#target-resolution) for the four resolver types
(`pattern`, `command`, `mcp`, `http`).

### `[mcp.servers.<name>]`

A stdio MCP server the CLI starts for the run; its tools reach agents as `<server>__<tool>`.

```toml
[mcp.servers.registry]
command = "node"                       # './x' is resolved against the profile root
args = ["mcp/server.js"]
env = { REGISTRY_TOKEN = "${REGISTRY_TOKEN}" }   # expanded when the server starts, never at load
cwd = "mcp"                            # default: the profile root
expose = ["registry__*"]               # globs over tool names (default ["*"])
roles = ["recon", "data_analyst"]      # who receives the tools (empty = every role)
timeout_secs = 60
```

### `[data]`

```toml
[data]
range = "30d"          # 30d, 12w, 6m, 1y or 2026-01-01..2026-02-01
[[data.sources]]       # raw tables parsed by the data crate; merged by `id`
type = "files"
id = "orders"
# ...see "Data sources"
```
Strings may use minijinja templates over `target` (`{{ target.ids.store_id }}`,
`{{ target.hosts[0] }}`) and `${VAR}` / `${VAR:-default}`; both are expanded by the consumer at
the moment of use. Relative `path`s of `files` sources resolve against the declaring profile.

### `[segmentation]`

Each value is a path to a TOML file, a list of paths, a list of inline tables, or a mix.

```toml
[segmentation]
dimensions = ["taxonomies/dimensions.toml"]
personas   = ["taxonomies/personas.toml"]
flows      = ["taxonomies/flows.toml"]
funnels    = ["taxonomies/funnels.toml"]
primary_funnel = "checkout"              # optional: the funnel the data tools use by default
shoppers   = ["taxonomies/shoppers.toml"]
features_sql = "sql/features.sql"        # optional: replaces the session_features view
```
A file holds `[[dimensions]]`, `[[personas]]`, `[[flows]]`, `[[funnels]]` or `[[shoppers]]`
tables (one file may serve several sections). Types are the `discovery-core` definitions:

```toml
[[dimensions]]            # DimensionDef
key = "ticket_band"       # unique key
label = "Ticket"
expr = "coalesce(ticket_band, 'unknown')"   # SQL over session_features
fixed = false             # fixed levels are always walked first, in `order`
order = 4
top_n = 3                 # keep the top N values, the rest become `other`

[[personas]]              # TaxonomyDef; `taxonomy` is implied by the section
id = "promo_hunter"
label = "Promo hunter"
description = "..."
rule = "has_coupon"       # SQL predicate over session_features; omit = heuristic only
signals = ["searches for a coupon field"]       # what the taster can role-play
falsifier = "Coupon sessions convert like the rest."   # required in practice: personas are candidate generators

[[funnels]]               # FunnelDef
id = "checkout"
label = "Checkout"
unit = "session"          # or "visitor"
[[funnels.steps]]
key = "payment"
label = "Payment"
events = ["checkout_step_viewed"]   # events.name (any of)
steps = ["payment"]                 # events.step (any of); with `events`, both must match
path_regex = "^/checkout"           # events.path
[[funnels.steps]]
key = "confirmation"
label = "Order placed"
from_conversions = true             # count from the conversions table

[[shoppers]]              # ShopperProfile
id = "new_mobile_hurried"
label = "new · mobile · hurried"
device = "mobile"                   # mobile | desktop | tablet
traits = ["first_timer", "hurried"]
segments = ["persona:new_visitor", "flow:single_item"]
mission = "Buy one item as a guest as fast as possible."
[shoppers.context]                  # never real PII
cart = "1 item"
```

`session_features` columns available to rules and expressions: session columns `device`,
`browser`, `os`, `country`, `channel`, `utm_*`, `landing_path`, `visitor_type`, `user_type`,
`pageviews`, `duration_s`, `converted`, `revenue`, `props` (JSON); and derived `cart_value`,
`items_count`, `has_coupon`, `shipping_type`, `payment_method`, `max_item_price`,
`max_step_index`, `reached_step`, `errors_count`, `event_names` (list), `ticket_band`. See
`data-model.md`. Rules are checked by a read-only SQL guard: no DDL/DML, no file access, one
expression.

### `[browser]`

```toml
[browser]
allow_transactions = false          # never complete a real transaction (default)
forbidden = ["place (your )?order", "\\bcvv\\b"]   # regexes the transaction guard refuses to click (see below)
forbidden_fields = ["\\bcpf\\b"]                  # regexes for fields it refuses to type into (see below)
block_hosts = ["google-analytics.com"]             # blocked while tasting
devices = ["mobile", "desktop", "tablet"]
url_params = { synthetic = "1" }    # appended to every navigated URL

[browser.headers]                   # sent only to the target's hosts
x-vercel-protection-bypass = "${VERCEL_AUTOMATION_BYPASS_SECRET}"
```

`forbidden` entries are regexes, matched case- and accent-insensitively (`c[oó]digo` and
`código` both match "Codigo"; accents inside `[...]` are not folded, so list the plain letter
too), against the text both with its punctuation and with punctuation runs turned into spaces,
so `\bpagar (r\$|agora)` matches "Pagar R$ 10". They add to the
built-in list and are checked against:

- what is clicked, or pressed with Enter or Space: the agent's description of the element, its
  visible text, aria-label and value, and its line in the page snapshot;
- the submit buttons of a form typed into with `submit`;
- the names of draft tools a page exposes.

They are not checked against the fields typed into (that is `forbidden_fields`) or against URLs.

`forbidden_fields` entries are regexes matched the same way, against the field the agent types
into: the agent's description of it, and the field's label, `name`, `id`, `placeholder`,
`autocomplete`, aria-label, title, `data-testid` and current value, or its line in the page
snapshot when the field can't be read. A match refuses the `browser_type` call, as the built-in
list of payment fields (card number, CVV, expiry, card holder) does. The text being typed is not
matched; a card number is refused anywhere. The list is empty unless a profile adds to it, and
`generic` adds nothing: Brazilian checkouts ask for a CPF before shipping, so blocking it by
default would stop those journeys. Choosing an option in a `<select>` is not checked.

Both lists are lifted by `allow_transactions`. A profile fails to load, so a run stops before
browsing and `discovery profiles validate` reports it, when an entry does not compile (the guard
would skip it) or matches empty text (it would block every click, or every field). A leading
`re:` is accepted and ignored.

`headers` reach only the target's hosts, never third parties. Write a secret as a whole-value
`${VAR}` (or `${VAR:-}`): the browser process reads it from the environment at request time, so it
never lands in the run directory. An unset variable drops the header.

### `[capabilities]`

Each of `prototype`, `draft`, `experiment`, `benchmarks` is bound with
`{ type = "builtin" | "mcp" | "command" | "webmcp" | "none", server?, tool?, command?, url_params?, hosts? }`:

```toml
[capabilities]
prototype  = { type = "builtin" }
draft      = { type = "webmcp", url_params = { draft = "1" } }   # tools exposed by the page itself
experiment = { type = "mcp", server = "ollie", tool = "create_experiment" }
benchmarks = { type = "mcp", server = "ollie", tool = "what_worked" }
```
`mcp` needs `server` (declared under `[mcp.servers]`) and `tool`; `command` needs a `command`
array; `none` disables an inherited binding. `brief().capabilities` lists what is available.

`webmcp` draft is for pages that ship their own draft mode. Its `url_params` are added only in
drafter sessions (recon and synthetic shoppers always see the real page). `hosts` limits it to the
hosts where the page's draft mode actually arms, for example preview deployments:

```toml
draft = { type = "webmcp", url_params = { draft = "on" }, hosts = ["*.vercel.app", "localhost"] }
```

On a target outside `hosts`, drafting falls back to the builtin CSS/JS injection.

### `[methodology]`

```toml
[methodology]
ladder = ["config", "theme", "component", "backend", "platform"]   # cheapest first
owners = ["platform", "merchant", "config"]                        # who can ship a change
journey_steps = ["cart", "identification", "shipping", "payment", "confirmation"]
highlight_cap = 3            # highlighted findings in summaries
taster_findings_cap = 5      # findings per synthetic shopper
```

### `[prompts]`

Extra instructions appended to agent prompts by role (`recon`, `data_analyst`, `taster`,
`strategist`, `judge`, `prototyper`, `drafter`, `reporter`); `all` applies to every role.
```toml
[prompts]
all = "Orders are in BRL; installments matter."
taster = "Never click the final confirmation button."
```
Prompts never contain secrets; profile `env` values are never rendered into them.

## Extending other profiles

`extends` is resolved depth-first, base first (cycles are an error; a profile reachable twice is
included once). Merge rules, base then child:

| Item | Rule |
|---|---|
| dimensions (by `key`), personas/flows (by `taxonomy:id`), funnels/shoppers (by `id`), data sources (by `id`), named resolvers (by `name`) | child replaces the same id **in place**, new ones are appended |
| `mcp.servers`, `prompts`, `browser.url_params`, `browser.headers` | merged key by key, child wins |
| scalars (`industry`, `currency`, `range`, `primary_funnel`, `allow_transactions`, caps...) | child wins when set |
| `browser.forbidden`, `browser.forbidden_fields`, `browser.block_hosts` | accumulate (a child can add, not remove) |
| `ladder`, `owners`, `journey_steps`, `devices` | a non-empty child list replaces the parent's |
| capabilities | per capability, child wins (`none` disables) |
| knowledge | builtin packs first, then every profile's paths in chain order; later packs override earlier ones **by name** |

Items from the base appear first, so `generic`'s `web` funnel would come before `commerce`'s
`checkout`. `primary_funnel` moves one funnel to the front, and the data tools use it when no
funnel is named: `commerce` sets `checkout`, `saas` sets `signup`. An id that isn't a funnel of
the profile is an error. **Secrets are never expanded while loading**: `${VAR}` stays raw in data
sources, MCP `env` and resolver headers until the moment of use.

## Knowledge packs

A pack is a markdown file with YAML frontmatter:

```markdown
---
name: checkout-friction                  # unique id; a later pack with the same name overrides
description: >-                          # what it covers AND when to read it (agents see only this in the index)
  Heuristics for friction in checkout forms. Read when tasting a checkout.
phases: [taste, hypothesize]             # recon|data|taste|hypothesize|judge|prototype|draft|test|report, or [all] (default)
roles: [taster, strategist]              # optional; default every role
industries: [commerce]                   # default [any]; filtered by the profile's `industry`
always: false                            # true = full text injected into system prompts of matching roles
audience: public                         # public | private (alias: internal)
priority: 10                             # higher first in indexes and ties (default 0)
tags: [checkout, forms]
---
# Body in markdown
```

- Files **without** frontmatter are packs too: id = path relative to the knowledge directory without `.md`,
  description = first heading. `README.md`-style files without frontmatter are ignored.
- A directory containing `SKILL.md` ([Agent Skills](https://agentskills.io) format) is **one** pack; its
  other files are readable references (`knowledge_read {id, file}`). Existing Claude Code skills can be dropped
  into a private profile's `knowledge/` unchanged. The open packs in this repository are plain files
  ([`knowledge/README.md`](../crates/discovery-profile/knowledge/README.md)).
- Agents get a compact index (`- id — description`, filtered by role/phase/industry, `always` packs excluded)
  and two read-only tools: `knowledge_search {query, limit}` (BM25-style over name, tags, description, body;
  for a skill, the body is `SKILL.md`, and its reference files aren't searched)
  and `knowledge_read {id, section?, file?}` (a section is a heading).
- `audience: private` packs must never ship in an open profile or in `crates/discovery-profile/knowledge/`; `validate` warns when
  a public profile carries one.

## Target resolution

`--target <input>` starts as `TargetContext::from_input` and the profile's resolvers run in order
(base profiles first). A resolver that fails is logged and skipped. Results are merged: lists are
extended without duplicates, maps merged key by key, non-empty scalars win.

**Template context** (minijinja, strict: an undefined variable fails the resolver): `input`,
`captures` (`captures[1]`, `captures.name`, pattern only) and `target` (the context so far:
`target.hosts[0]`, `target.ids.x`). Only minijinja's built-in filters are available.

```toml
# pattern: regex over the input (or `on = "host"` / `"url"`: the first host/url known so far)
[[target.resolvers]]
type = "pattern"
name = "uuid"                                   # optional; lets children override it
regex = '^(?P<id>[0-9a-f]{8}-[0-9a-f-]{27})$'
[target.resolvers.set]                          # dotted paths -> templates (strings, lists or tables)
"ids.store_id" = "{{ captures.id }}"
"attributes.platform" = "custom"
urls = ["https://shop.example.com/{{ captures.id }}"]
display_name = "store {{ captures.id }}"
# allowed roots: ids.<key>, attributes.<key>[.<sub>], urls, hosts, display_name, environment

# command: prints a TargetContext JSON patch on stdout (argv is templated; stdin gets {input, target};
# env DISCOVERY_TARGET_INPUT / DISCOVERY_TARGET; relative ./program resolves against the profile root)
[[target.resolvers]]
type = "command"
command = ["./scripts/resolve.sh", "{{ input }}"]
timeout_secs = 20

# mcp: calls a tool of a server declared under [mcp.servers]; the CLI supplies a ResolverBackend
[[target.resolvers]]
type = "mcp"
server = "registry"
tool = "lookup_store"
args = { query = "{{ input }}" }
pointer = "/store"                              # optional JSON pointer into the result

# http: GET/POST JSON; url, headers and body are templated, then ${ENV}-expanded at use time
[[target.resolvers]]
type = "http"
url = "https://registry.example.com/stores/{{ input }}"
headers = { Authorization = "Bearer ${REGISTRY_TOKEN}" }
pointer = "/data"
```

A patch is a JSON object with any of `display_name`, `urls`, `hosts`, `ids`, `attributes`,
`environment`. An MCP result may wrap it in `structuredContent` or a text block containing JSON.

## Data sources

`[[data.sources]]` entries are raw tables parsed by the data crate. Shapes:

```toml
# files: local exports (csv | json | ndjson | parquet); `columns` maps canonical column = "source
# column or SQL expression" (unmapped columns keep their name if canonical, else go to `props`)
{ type = "files", id = "orders", table = "conversions", path = "data/orders.csv", format = "csv",
  columns = { conversion_id = "order_id", value = "total_cents / 100.0" } }

# command: runs a program that writes rows (stdout, or the file at output_path)
{ type = "command", id = "bq", command = "bq", args = ["query", "--format=json", "..."], table = "events",
  format = "json", output_path = "out.json" }

# mcp: calls an MCP tool returning rows
{ type = "mcp", id = "lake", server = "ollie", tool = "query_orders", args = { store = "{{ target.ids.store_id }}" },
  table = "conversions" }

# http: GET/POST returning JSON; rows_pointer selects the array of rows
{ type = "http", id = "api", url = "https://api.example.com/orders", method = "GET",
  headers = { Authorization = "Bearer ${API_TOKEN}" }, rows_pointer = "/data/items", table = "conversions" }

# built-in connectors: every other key has a default (below)
{ type = "posthog", id = "posthog" }
{ type = "plausible", id = "plausible" }
```

**Built-in connectors.** Credentials default to environment variables, expanded only when the
source is read, and the site defaults to the target. Set a key to override its default; the
other keys are listed in [data-model.md](data-model.md).

- **`posthog`** reads events and sessions through the HogQL API.
  - `project_id` and `api_key` default to `${POSTHOG_PROJECT_ID}` and
    `${POSTHOG_PERSONAL_API_KEY}` (a personal API key with read access).
  - `host` defaults to `${POSTHOG_HOST:-https://us.posthog.com}`; EU projects set
    `POSTHOG_HOST=https://eu.posthog.com`.
  - `filter` defaults to the target's hosts (`properties.$host IN (...)`). Set a HogQL predicate
    to scope by another property, or `filter = ""` to read the whole project.
  - `property_allowlist` defaults to device, page, traffic source and common checkout properties
    (`step`, `shipping_type`, `payment_method`, `cart_value`...). Only listed properties leave
    PostHog; a list of your own replaces the default, so copy the ones you still need.
- **`plausible`** reads aggregates through the Stats API v2. `api_key` defaults to
  `${PLAUSIBLE_API_KEY}` and `site_id` to the target's first host. The data lands in `metrics`
  and `breakdowns`, so segment contributions are available per dimension, but personas and
  flows, which need sessions, can't be evaluated; the run reports its coverage level.

**`--source <connector>`** (repeat it, or separate with commas) adds a built-in connector with
its defaults to whatever profile the run uses: `-p vtex --source posthog`, `-p saas --source
posthog,plausible`. If the profile already declares a source of that type, the profile's wins.

`discovery profiles validate` warns about literal secrets (`api_key`, `token`, `password`...) in
sources, MCP `env` and headers: always use `${VAR}`.

**`--data DIR`** adds a `files` source per canonical table found directly in `DIR`
(`sessions`, `events`, `conversions`, `conversion_items`, `errors`, `metrics`, `breakdowns`,
`experiments`, `exposures`, `feedback`, each as `.parquet`, `.ndjson`/`.jsonl`, `.json` or `.csv`;
parquet preferred): `{"type":"files","id":"local:<table>","table":"<table>","path":"<abs>","format":"..."}`.

**Known limits.**
- `http` makes one request and doesn't paginate yet (#30), so APIs that page, such as WooCommerce,
  VTEX OMS or the Shopify Admin API, load only the first page.
- Numeric timestamps, and strings of digits, are read as epoch seconds, milliseconds,
  microseconds (GA4's `event_timestamp`) or nanoseconds, depending on their size: below 10^11,
  10^14, 10^17, or above. Other strings must parse as ISO 8601, with or without an offset.

## Shipping proprietary data from a closed profile (MCP)

The closed profile is just a directory with an MCP server next to its manifest. Nothing
proprietary enters the open-source binary or repository.

```text
my-private-profiles/acme/
  profile.toml          extends = ["vtex"], audience = "private"
  knowledge/            private packs (audience: private)
  mcp/server.js         your MCP server: wraps the order lake, registries, benchmarks
```

```toml
[profile]
name = "acme"
extends = ["vtex"]
audience = "private"

[mcp.servers.acme]
command = "node"
args = ["mcp/server.js"]
env = { ACME_API_TOKEN = "${ACME_API_TOKEN}" }
expose = ["acme__*"]
roles = ["recon", "data_analyst", "strategist"]

[[target.resolvers]]                  # store UUID / host -> ids and urls from your registry
type = "mcp"
server = "acme"
tool = "resolve_store"
args = { input = "{{ input }}" }

[[data.sources]]                      # paid orders from your lake as the conversions table
type = "mcp"
id = "orders"
server = "acme"
tool = "orders"
args = { store_id = "{{ target.ids.store_id }}" }
table = "conversions"

[capabilities]
benchmarks = { type = "mcp", server = "acme", tool = "what_worked" }
draft      = { type = "webmcp", url_params = { acme_draft = "1" } }
experiment = { type = "mcp", server = "acme", tool = "create_experiment" }
```

Run it with `DISCOVERY_PROFILE_PATH=~/my-private-profiles discovery -t <store> -p acme`. The
profile loads at runtime, secrets come from the environment, and the report contains aggregates
only. Keep such repositories private and mark every pack `audience: private`.

## Open profiles

A profile describes the experience; none of the open ones brings data. Add it with `--source`,
`--data DIR` or the profile's own `[[data.sources]]`
([ADR 0015](adr/0015-connectors-are-sources-not-profiles.md)).

| Profile | Extends | What it adds |
|---|---|---|
| `generic` | n/a | device / visitor type / browser (fixed), channel, landing path; `web` funnel; three shoppers; forbidden patterns and analytics block list; builtin prototype + draft |
| `commerce` | generic | ticket band, payment, shipping, coupon, user type; six personas and nine flow types with SQL rules and falsifiers; `checkout` (primary) and `ga4` funnels; ladder `config → theme → component → backend → platform`; commerce shoppers |
| `shopify` | commerce | handle/host target resolution, public checkout notes |
| `vtex` | commerce | account/host target resolution, public checkout notes |
| `saas` (experimental) | generic | primary `signup` funnel (signup → activation → subscription), trial / self-serve / sales-led / returning-admin personas |

Each lives in `crates/discovery-profile/profiles/<name>/` with its own README (to add one, run
`discovery profiles new <name>` from `crates/discovery-profile/`). A CI test parses and validates every one
and asserts that open profiles stay `audience: public`.

`saas` is experimental: the core packs still lean on commerce (sizing, measurement and
segmentation examples, the synthetic shopper protocol), and only one pack, `saas/onboarding-heuristics`, is written for software
products. Expect commerce vocabulary in its runs until the core packs are generalised.

A URL target runs as `commerce` unless you pick a profile. Every commerce run indexes two short
recognition packs, `platform/vtex` and `platform/shopify`, so recon can name the platform; the deep
platform packs stay in the `vtex` and `shopify` profiles. On plain `commerce`, the CLI also fetches
the target's first page once (a few seconds at most, silent on failure) and, when it carries two
platform signals, prints `platform: looks like VTEX (…): rerun with -p vtex …`.

## CLI, validation and schema

```bash
discovery profiles list                 # every visible profile, search order, shadowed ones marked
discovery profiles show vtex            # the merged result
discovery profiles validate acme        # by name, as `-p acme` finds it, or a path (./profiles/acme)
discovery profiles test acme -t acme.example.com [--data DIR] [--source posthog] [--range 30d]
discovery profiles new acme --extends commerce
discovery schema profile                # JSON Schema of profile.toml
```

`validate` reports (errors, warnings, infos): unparsable TOML, unknown keys, missing or invalid
segmentation files, duplicate ids, invalid regexes and templates, SQL fragments with unbalanced
quotes/parentheses, funnel steps that match nothing, shoppers referencing unknown segments, MCP
resolvers/capabilities/sources naming undeclared servers, bad `range`, `extends` cycles and
unresolvable parents, literal secrets, malformed knowledge frontmatter, and public profiles that
ship private packs or extend private ones.

`test` loads the data the way a run does, into an in-memory workspace, and stops before the
engine: no model, no browser. See step 6 of [Write your own profile](#write-your-own-profile-in-10-minutes).
Over MCP, `discovery_profile_validate` and `discovery_profile_test` return the same results as
JSON; a source that fails is `"ok": false` with `problems`, not a tool error.

Library entry points (`discovery-profile`): `Profile::load`, `Profile::brief`,
`Profile::with_data_dir`, `KnowledgeBase` (implements `discovery_core::KnowledgeProvider`),
`knowledge_tools`, `resolve_target` + `ResolverBackend`, `validate`, `scaffold_profile`,
`profile_json_schema`, `list_profiles`, `builtin_profiles`.
