//! # discovery-core
//!
//! Shared contracts for the `discovery` harness:
//!
//! * [`target`] — what is being analyzed (`--target`), resolved into a [`target::TargetContext`].
//! * [`model`] — the methodology vocabulary: segments, observations, evidence, hypotheses.
//! * [`report`] — the machine-readable output contract (`report.json`) consumed by downstream agents.
//! * [`event`] — the run event stream (drives the TUI, JSONL logs and replays).
//! * [`tool`] — the tool contract every capability (data, browser, knowledge, profile MCP tools) implements.
//! * [`blackboard`] — shared, typed run state that agents write findings into.
//! * [`run`] — run identity, phases, paths and the per-run context handed to tools.
//!
//! This crate has no knowledge of LLM providers, browsers or databases; those live in
//! sibling crates and depend on this one.

pub mod blackboard;
pub mod brief;
pub mod capability;
pub mod defs;
pub mod event;
pub mod model;
pub mod report;
pub mod run;
pub mod target;
pub mod tool;
pub mod usage;

pub use blackboard::Blackboard;
pub use brief::{KnowledgeProvider, NoKnowledge, ProfileBrief};
pub use capability::Capability;
pub use event::{EventBus, EventEnvelope, RunEvent};
pub use model::*;
pub use report::{DataCoverage, DataLevel, PhaseStats, Report, RunInfo, RunStatus, SCHEMA_VERSION};
pub use run::{AgentId, Phase, RunContext, RunId, RunPaths};
pub use target::{TargetContext, TargetKind};
pub use tool::{
    Tool, ToolContent, ToolCtx, ToolError, ToolOutput, ToolRegistry, ToolSpec, Toolset,
    ToolsetFactory, ToolsetSession,
};
pub use usage::Usage;

/// Harness version (crate version of discovery-core).
pub const HARNESS_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Release stability, shown next to the version wherever people read it: `--version`,
/// `doctor`, the TUI header, the headless start line and the `report.md` footer.
/// Set it to `""` to drop the label everywhere.
///
/// Version *fields* stay plain semver: `report.json`'s `run.harness_version` (whose shape is
/// versioned by [`SCHEMA_VERSION`]), the MCP server info and HTTP user agents.
pub const STABILITY: &str = "alpha";

/// `version` followed by the [`STABILITY`] label, e.g. `0.1.0 (alpha)`.
pub fn with_stability(version: &str) -> String {
    match STABILITY {
        "" => version.to_string(),
        stability => format!("{version} ({stability})"),
    }
}

/// [`HARNESS_VERSION`] as people read it: `0.1.0 (alpha)`.
pub fn display_version() -> &'static str {
    static DISPLAY: std::sync::LazyLock<String> =
        std::sync::LazyLock::new(|| with_stability(HARNESS_VERSION));
    &DISPLAY
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_version_carries_the_stability_label() {
        assert_eq!(STABILITY, "alpha");
        assert_eq!(display_version(), format!("{HARNESS_VERSION} (alpha)"));
        assert_eq!(with_stability("0.1.0"), "0.1.0 (alpha)");
    }
}
