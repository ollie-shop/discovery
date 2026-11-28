# 0006 — DuckDB workspace with a canonical, industry-agnostic data model

**Context.** Analysis must connect to any source (PostHog-like events, Plausible-like
aggregates, Grafana metrics, warehouse exports, CSV) and agents need SQL with guardrails.

**Decision.** Each run gets a DuckDB file with canonical tables (`sessions`, `events`,
`conversions`, `conversion_items`, `errors`, `metrics`, `breakdowns`, `experiments`,
`exposures`, `feedback`) plus derived `session_features`/`session_labels`. All tables are
optional; a `DataLevel` (none → aggregates → behavioral → commerce → full) tells agents what
analysis is possible. Source adapters (files, posthog, plausible, command, mcp, http) map into
it; an ingestion-time scrubber drops PII columns. Agents query read-only with row caps.

**Consequences.** Profiles only need to produce canonical rows; analysis code and prompts are
reused across industries. Large sources must be pre-aggregated or sampled by the adapter.
