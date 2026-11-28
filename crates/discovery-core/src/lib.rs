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
pub use report::{DataCoverage, DataLevel, Report, RunInfo, RunStatus, SCHEMA_VERSION};
pub use run::{AgentId, Phase, RunContext, RunId, RunPaths};
pub use target::{TargetContext, TargetKind};
pub use tool::{
    Tool, ToolContent, ToolCtx, ToolError, ToolOutput, ToolRegistry, ToolSpec, Toolset, ToolsetFactory,
    ToolsetSession,
};
pub use usage::Usage;

/// Harness version (crate version of discovery-core).
pub const HARNESS_VERSION: &str = env!("CARGO_PKG_VERSION");
