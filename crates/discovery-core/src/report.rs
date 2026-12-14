//! The output contract: `report.json`.
//!
//! This is what a downstream implementation agent (or a human) consumes. It is versioned
//! by [`SCHEMA_VERSION`]; the JSON Schema is generated with `discovery schema report`.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::model::{
    CoverageEntry, Evidence, GapAccount, Hypothesis, MeasurementRuler, Observation, Segment,
};
use crate::run::Phase;
use crate::target::TargetContext;
use crate::usage::Usage;

/// `0.2` added `run.phase_stats` (ADR 0017). `0.3` added `observations[].basis` (ADR 0021).
pub const SCHEMA_VERSION: &str = "0.3";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Running,
    Completed,
    /// Finished with partial results (budget exhausted, a phase failed...).
    Partial,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RunInfo {
    pub id: String,
    pub started_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<DateTime<Utc>>,
    pub harness_version: String,
    pub profile: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    /// `provider/model`, e.g. `anthropic/claude-opus-5-5`.
    pub model: String,
    pub phases: Vec<Phase>,
    pub status: RunStatus,
    #[serde(default)]
    pub usage: Usage,
    /// Wall time and LLM usage of each phase that started, in run order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub phase_stats: Vec<PhaseStats>,
}

/// One phase's share of the run. Phases run one at a time, so the entries add up to the
/// run's `usage`; their durations leave out the setup before the first phase.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PhaseStats {
    pub phase: Phase,
    pub started_at: DateTime<Utc>,
    pub finished_at: DateTime<Utc>,
    pub duration_ms: u64,
    /// The phase had nothing to do, e.g. no accepted hypothesis to prototype.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub skipped: bool,
    #[serde(default)]
    pub usage: Usage,
}

/// How much data the run had access to. Analysis depth adapts to it.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum DataLevel {
    /// No data source: browse + heuristics only.
    None,
    /// Aggregated metrics/breakdowns only (Plausible-like, Grafana metrics).
    Aggregates,
    /// Session + event level behavior (PostHog-like).
    Behavioral,
    /// Behavioral + conversions/orders/line items.
    Commerce,
    /// All of the above + experiments/exposures and/or qualitative feedback.
    Full,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TableCoverage {
    pub rows: u64,
    #[serde(default)]
    pub columns: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_ts: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_ts: Option<DateTime<Utc>>,
    /// Data source ids that fed this table.
    #[serde(default)]
    pub sources: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DataCoverage {
    pub level: DataLevel,
    #[serde(default)]
    pub tables: BTreeMap<String, TableCoverage>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

impl Default for DataCoverage {
    fn default() -> Self {
        DataCoverage {
            level: DataLevel::None,
            tables: BTreeMap::new(),
            warnings: vec![],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Report {
    pub schema_version: String,
    pub run: RunInfo,
    pub target: TargetContext,
    #[serde(default)]
    pub data_coverage: DataCoverage,
    /// Executive summary (markdown).
    #[serde(default)]
    pub summary: String,
    /// The one hypothesis id to do first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended: Option<String>,
    /// KPI definitions + measurement checks. No ruler, no verdict.
    #[serde(default)]
    pub measurement: MeasurementRuler,
    /// The gap as N missing conversions, decomposed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap: Option<GapAccount>,
    #[serde(default)]
    pub segments: Vec<Segment>,
    #[serde(default)]
    pub observations: Vec<Observation>,
    /// Ranked best-first: accepted, then revise, then rejected; within each by central
    /// size per month. Bugs and measurement items are included with their kind.
    #[serde(default)]
    pub hypotheses: Vec<Hypothesis>,
    /// What was checked and how it ended.
    #[serde(default)]
    pub coverage: Vec<CoverageEntry>,
    #[serde(default)]
    pub evidence: Vec<Evidence>,
    #[serde(default)]
    pub next_steps: Vec<String>,
}

impl Report {
    /// JSON Schema for the report (draft 2020-12).
    pub fn json_schema() -> serde_json::Value {
        serde_json::to_value(schemars::schema_for!(Report)).expect("schema serializes")
    }
}
