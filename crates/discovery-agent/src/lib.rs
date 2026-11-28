//! # discovery-agent
//!
//! The agent runtime and the segment-first playbook engine of the `discovery` harness.
//!
//! * [`run_agent`] — one agent: system + task → LLM → tool calls → … until `finish`
//!   (append-only conversation, retries, events, transcripts, budgets, image budget,
//!   oversized-output spill files).
//! * [`board_tools`] / [`BoardToolkit`] — typed tools that write findings to the
//!   [`discovery_core::Blackboard`].
//! * [`run_engine`] — the default playbook: recon → data → taste → hypothesize → judge →
//!   prototype → draft → report.
//! * [`prompts`] — markdown role prompts rendered with minijinja.
//! * [`report`] — ranking, `report.json` assembly and `report.md` rendering.
//! * [`demo`] — an offline, deterministic [`discovery_llm::LlmProvider`] that drives every
//!   role through real tool calls (`-m mock/demo`).
//!
//! This crate never depends on the data / browser / profile crates: tools are passed in as
//! [`discovery_core::ToolRegistry`]s and [`discovery_core::ToolsetFactory`]s.

pub mod agent;
pub mod board;
pub mod demo;
pub mod engine;
pub mod prompts;
pub mod prototype;
pub mod report;
pub mod runtime;
mod schema;
mod transcript;
mod util;

pub use agent::run_agent;
pub use board::{BoardConfig, BoardToolkit, board_tools, board_tools_with};
pub use demo::DemoProvider;
pub use engine::{EngineConfig, EngineDeps, run_engine};
pub use prototype::write_prototype_file_tool;
pub use runtime::{AgentOutcome, AgentRuntime, AgentSpec, OutcomeStatus, RetryPolicy, UsageMeter};
