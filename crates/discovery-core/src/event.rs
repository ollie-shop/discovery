//! Run events. Everything observable about a run flows through the [`EventBus`]:
//! the TUI renders it, the JSONL writer persists it (`events.jsonl`), and
//! `discovery replay` re-renders a finished run from that file.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::AsyncWriteExt;
use tokio::sync::broadcast;

use crate::model::Artifact;
use crate::report::{RunInfo, RunStatus};
use crate::run::{AgentId, Phase};
use crate::target::TargetContext;
use crate::usage::Usage;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AgentInfo {
    pub id: AgentId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<AgentId>,
    /// Role key, e.g. `recon`, `data_analyst`, `taster`, `strategist`, `judge`, `prototyper`.
    pub role: String,
    /// Display name, e.g. `Taster · promo hunter · mobile`.
    pub name: String,
    pub phase: Phase,
    /// The task given to the agent (first user message, truncated for display).
    pub task: String,
    pub model: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    Pending,
    Running,
    /// Waiting on the LLM.
    Thinking,
    /// Executing a tool.
    Acting,
    Done,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RunEvent {
    RunStarted {
        run: RunInfo,
        target: TargetContext,
    },
    PhaseStarted {
        phase: Phase,
    },
    PhaseFinished {
        phase: Phase,
        #[serde(default)]
        summary: String,
    },
    AgentSpawned {
        agent: AgentInfo,
    },
    AgentStatus {
        agent_id: AgentId,
        status: AgentStatus,
        #[serde(default)]
        detail: String,
    },
    /// A complete assistant text block (not streamed).
    AgentMessage {
        agent_id: AgentId,
        text: String,
    },
    /// Streaming text delta from the LLM (optional; providers may not stream).
    LlmDelta {
        agent_id: AgentId,
        text: String,
    },
    ToolCallStarted {
        agent_id: AgentId,
        call_id: String,
        tool: String,
        input: Value,
    },
    ToolCallFinished {
        agent_id: AgentId,
        call_id: String,
        tool: String,
        ok: bool,
        /// One-line human summary of the result.
        summary: String,
        duration_ms: u64,
    },
    ArtifactRecorded {
        artifact: Artifact,
    },
    Usage {
        agent_id: AgentId,
        usage: Usage,
    },
    Log {
        level: LogLevel,
        message: String,
    },
    RunFinished {
        status: RunStatus,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        report_path: Option<String>,
        #[serde(default)]
        usage: Usage,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EventEnvelope {
    pub seq: u64,
    pub ts: DateTime<Utc>,
    #[serde(flatten)]
    pub event: RunEvent,
}

/// Broadcast bus. Cloning is cheap. Slow subscribers may lag and miss events
/// (they receive `RecvError::Lagged`); the JSONL file is the source of truth.
#[derive(Clone)]
pub struct EventBus {
    tx: broadcast::Sender<EventEnvelope>,
    seq: Arc<AtomicU64>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new(4096)
    }
}

impl EventBus {
    pub fn new(capacity: usize) -> Self {
        let (tx, _rx) = broadcast::channel(capacity);
        EventBus {
            tx,
            seq: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn emit(&self, event: RunEvent) {
        let env = EventEnvelope {
            seq: self.seq.fetch_add(1, Ordering::SeqCst),
            ts: Utc::now(),
            event,
        };
        // No subscribers is fine.
        let _ = self.tx.send(env);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<EventEnvelope> {
        self.tx.subscribe()
    }

    pub fn log(&self, level: LogLevel, message: impl Into<String>) {
        self.emit(RunEvent::Log {
            level,
            message: message.into(),
        });
    }

    pub fn info(&self, message: impl Into<String>) {
        self.log(LogLevel::Info, message)
    }

    pub fn warn(&self, message: impl Into<String>) {
        self.log(LogLevel::Warn, message)
    }

    /// Spawn a task that appends every event to `path` as JSON lines until the bus closes
    /// or a `RunFinished` event has been written.
    pub fn spawn_jsonl_writer(&self, path: &Path) -> tokio::task::JoinHandle<std::io::Result<()>> {
        let mut rx = self.subscribe();
        let path = path.to_path_buf();
        tokio::spawn(async move {
            let mut file = tokio::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .await?;
            loop {
                match rx.recv().await {
                    Ok(env) => {
                        let finished = matches!(env.event, RunEvent::RunFinished { .. });
                        let mut line = serde_json::to_vec(&env).unwrap_or_default();
                        line.push(b'\n');
                        file.write_all(&line).await?;
                        if finished {
                            file.flush().await?;
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        let note = format!(
                            "{{\"type\":\"log\",\"level\":\"warn\",\"message\":\"jsonl writer lagged, {n} events dropped\"}}\n"
                        );
                        file.write_all(note.as_bytes()).await?;
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            file.flush().await?;
            Ok(())
        })
    }
}

/// Read an `events.jsonl` file (for `discovery replay`).
pub fn read_jsonl(path: &Path) -> std::io::Result<Vec<EventEnvelope>> {
    let text = std::fs::read_to_string(path)?;
    Ok(text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str::<EventEnvelope>(l).ok())
        .collect())
}
