//! Capabilities are the extension points a profile can fulfill.
//!
//! The harness ships default (open source) implementations for some of them; a profile
//! can override any capability by binding it to a builtin adapter, a command, an HTTP API
//! or an MCP server tool (see `discovery-profile`).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// Turn `--target` input into a [`crate::TargetContext`].
    TargetResolve,
    /// Provide data in the canonical data model (sessions, events, conversions...).
    Data,
    /// Markdown knowledge packs (methodology, heuristics, design principles).
    Knowledge,
    /// Drive a browser / app to experience the target.
    Browser,
    /// Prior results, cross-store benchmarks, "what worked" catalogs.
    Benchmarks,
    /// Turn a hypothesis into a recipe / code / component.
    Prototype,
    /// Apply a prototype at runtime without a deploy and preview it.
    Draft,
    /// Launch and read A/B tests.
    Experiment,
}

impl Capability {
    pub const ALL: [Capability; 8] = [
        Capability::TargetResolve,
        Capability::Data,
        Capability::Knowledge,
        Capability::Browser,
        Capability::Benchmarks,
        Capability::Prototype,
        Capability::Draft,
        Capability::Experiment,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            Capability::TargetResolve => "target_resolve",
            Capability::Data => "data",
            Capability::Knowledge => "knowledge",
            Capability::Browser => "browser",
            Capability::Benchmarks => "benchmarks",
            Capability::Prototype => "prototype",
            Capability::Draft => "draft",
            Capability::Experiment => "experiment",
        }
    }
}
