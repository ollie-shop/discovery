//! # discovery-data
//!
//! The canonical data model of the `discovery` harness, on DuckDB.
//!
//! * [`DataWorkspace`] — open / ingest / finalize / coverage / read-only query.
//! * [`schema`] — canonical tables (`sessions`, `events`, `conversions`, …) and the derived
//!   `session_features` view. Documented in `docs/data-model.md`.
//! * [`sources`] — adapters (`files`, `posthog`, `plausible`, `command`, `mcp`, `http`) that
//!   land source data into canonical tables.
//! * [`segment`] — dimension tree, taxonomy rules and k-means clusters → `Segment`s.
//! * [`funnel`] — `FunnelDef` → per-step counts, conversion, drop-off, breakdowns.
//! * [`scan`] — event scan: events and error codes that go with stalling at a funnel step.
//! * [`stats`] — two-proportion z, Wilson CI, lift CI, sample size, BH, funnel log split.
//! * [`synth`] — deterministic synthetic commerce dataset with planted issues.
//! * [`pii`] — ingestion-time PII scrubber.
//! * [`data_tools`] — the `data_*` agent tools.

pub mod funnel;
pub mod guard;
pub mod pii;
pub mod scan;
pub mod schema;
pub mod segment;
pub mod sources;
pub mod stats;
pub mod synth;
pub mod template;
pub mod tools;
mod value;
mod workspace;

pub use funnel::{
    FunnelBreakdown, FunnelGroup, FunnelResult, FunnelStepResult, run_funnel, run_funnel_by,
};
pub use sources::{
    BUILTIN_CONNECTORS, DateRange, McpCaller, SourceContext, SourceOutcome, ingest_all,
};
pub use tools::{DataToolsConfig, data_tools};
pub use workspace::{DataWorkspace, FeatureSpec, FileFormat, IngestReport, QueryResult};
