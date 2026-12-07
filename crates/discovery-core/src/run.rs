//! Run identity, phases, filesystem layout and the per-run context shared with tools.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::Utc;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::blackboard::Blackboard;
use crate::event::EventBus;
use crate::target::TargetContext;

pub type RunId = String;
pub type AgentId = String;

/// Pipeline phases of the default "segment-first" playbook. Modules map onto phases:
/// `data` → Data, `taste` → Taste, `hypothesize` → Hypothesize + Judge,
/// `prototype` → Prototype, `draft` → Draft, `test` → Test.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Understand the target and the data available; plan the run.
    Recon,
    /// Segment (personas × flows × clusters) and diagnose with data.
    Data,
    /// Experience the target as prioritized personas/flows.
    Taste,
    /// Turn observations into segment-targeted hypotheses.
    Hypothesize,
    /// Adversarial review, scoring and ranking.
    Judge,
    /// Produce recipes / code for top hypotheses.
    Prototype,
    /// Apply prototypes at runtime and capture before/after.
    Draft,
    /// Plan / launch / read experiments (future).
    Test,
    /// Write report.json + report.md.
    Report,
}

impl Phase {
    pub fn as_str(&self) -> &'static str {
        match self {
            Phase::Recon => "recon",
            Phase::Data => "data",
            Phase::Taste => "taste",
            Phase::Hypothesize => "hypothesize",
            Phase::Judge => "judge",
            Phase::Prototype => "prototype",
            Phase::Draft => "draft",
            Phase::Test => "test",
            Phase::Report => "report",
        }
    }

    pub fn parse(s: &str) -> Option<Phase> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "recon" => Phase::Recon,
            "data" => Phase::Data,
            "taste" | "taster" | "experience" => Phase::Taste,
            "hypothesize" | "hypotheses" | "synthesize" => Phase::Hypothesize,
            "judge" => Phase::Judge,
            "prototype" | "prototyping" => Phase::Prototype,
            "draft" => Phase::Draft,
            "test" | "experiment" => Phase::Test,
            "report" => Phase::Report,
            _ => return None,
        })
    }
}

/// Filesystem layout of a run directory:
///
/// ```text
/// .discovery/runs/<run-id>/
///   events.jsonl        every RunEvent, replayable
///   report.json         the output contract
///   report.md           human readable report
///   blackboard.json     latest snapshot of segments/observations/hypotheses/evidence
///   data/workspace.duckdb
///   evidence/           screenshots, snapshots, query results
///   prototypes/         generated code / recipes per hypothesis
///   transcripts/        per-agent LLM transcripts (jsonl)
/// ```
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunPaths {
    pub root: PathBuf,
}

impl RunPaths {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        RunPaths { root: root.into() }
    }
    pub fn events(&self) -> PathBuf {
        self.root.join("events.jsonl")
    }
    pub fn report_json(&self) -> PathBuf {
        self.root.join("report.json")
    }
    pub fn report_md(&self) -> PathBuf {
        self.root.join("report.md")
    }
    pub fn blackboard(&self) -> PathBuf {
        self.root.join("blackboard.json")
    }
    pub fn data_dir(&self) -> PathBuf {
        self.root.join("data")
    }
    pub fn evidence_dir(&self) -> PathBuf {
        self.root.join("evidence")
    }
    pub fn prototypes_dir(&self) -> PathBuf {
        self.root.join("prototypes")
    }
    pub fn transcripts_dir(&self) -> PathBuf {
        self.root.join("transcripts")
    }

    pub fn create_all(&self) -> std::io::Result<()> {
        for d in [
            self.root.clone(),
            self.data_dir(),
            self.evidence_dir(),
            self.prototypes_dir(),
            self.transcripts_dir(),
        ] {
            std::fs::create_dir_all(d)?;
        }
        Ok(())
    }

    /// Path relative to the run root (for storing in evidence records), with `/` separators on
    /// every OS so `report.json` and the notes the model reads look the same everywhere. A path
    /// outside the run root is returned as is.
    pub fn relative(&self, p: &Path) -> String {
        match p.strip_prefix(&self.root) {
            Ok(rel) => rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/"),
            Err(_) => p.to_string_lossy().into_owned(),
        }
    }
}

/// Generate a sortable run id: `20261128-104512-<slug>`.
pub fn new_run_id(target_display: &str) -> RunId {
    let slug: String = target_display
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let slug: String = slug.chars().take(40).collect();
    format!(
        "{}-{}",
        Utc::now().format("%Y%m%d-%H%M%S"),
        if slug.is_empty() { "run".into() } else { slug }
    )
}

/// Everything a tool may need about the current run. Cheap to clone (Arc inside).
#[derive(Clone)]
pub struct RunContext {
    pub run_id: RunId,
    pub paths: RunPaths,
    pub target: TargetContext,
    pub profile: String,
    pub events: EventBus,
    pub blackboard: Arc<Blackboard>,
    pub cancel: CancellationToken,
    /// Free-form run settings (goal, flags, budgets) visible to tools.
    pub settings: Arc<Value>,
}

impl RunContext {
    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_use_forward_slashes() {
        let root = std::env::temp_dir().join("run-1");
        let paths = RunPaths::new(&root);
        let file = paths.transcripts_dir().join("tester-1").join("call-1.txt");
        assert_eq!(paths.relative(&file), "transcripts/tester-1/call-1.txt");
        let outside = std::env::temp_dir().join("elsewhere.txt");
        assert_eq!(paths.relative(&outside), outside.to_string_lossy());
    }
}
