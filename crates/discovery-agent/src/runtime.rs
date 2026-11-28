//! Agent specification, shared runtime and outcomes.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use discovery_core::{AgentId, Phase, RunContext, ToolRegistry, Usage};
use discovery_llm::{Effort, LlmProvider};
use serde::{Deserialize, Serialize};

/// What one agent is asked to do.
#[derive(Clone)]
pub struct AgentSpec {
    /// Role key (`recon`, `data_analyst`, `taster`, `strategist`, `judge`, `prototyper`,
    /// `drafter`, `reporter`, or anything custom).
    pub role: String,
    /// Display name, e.g. `Taster · promo hunter · mobile`.
    pub name: String,
    pub phase: Phase,
    pub system: String,
    /// First user message.
    pub task: String,
    pub tools: ToolRegistry,
    pub max_turns: u32,
    pub effort: Option<Effort>,
    pub parent: Option<AgentId>,
    /// Explicit agent id (filesystem safe). `None` → `<role>-<n>` assigned by the runtime.
    pub id: Option<AgentId>,
}

impl AgentSpec {
    pub fn new(
        role: impl Into<String>,
        name: impl Into<String>,
        phase: Phase,
        system: impl Into<String>,
        task: impl Into<String>,
        tools: ToolRegistry,
    ) -> Self {
        AgentSpec {
            role: role.into(),
            name: name.into(),
            phase,
            system: system.into(),
            task: task.into(),
            tools,
            max_turns: 40,
            effort: None,
            parent: None,
            id: None,
        }
    }

    pub fn with_max_turns(mut self, n: u32) -> Self {
        self.max_turns = n;
        self
    }

    pub fn with_effort(mut self, effort: Option<Effort>) -> Self {
        self.effort = effort;
        self
    }

    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }
}

/// LLM retry policy for retryable errors (rate limits, overload, transport).
#[derive(Debug, Clone, Copy)]
pub struct RetryPolicy {
    pub max_retries: u32,
    pub base_delay: Duration,
    pub max_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        RetryPolicy {
            max_retries: 4,
            base_delay: Duration::from_secs(2),
            max_delay: Duration::from_secs(60),
        }
    }
}

impl RetryPolicy {
    pub fn delay(&self, attempt: u32) -> Duration {
        let factor = 2u32.saturating_pow(attempt.min(16));
        self.base_delay.saturating_mul(factor).min(self.max_delay)
    }
}

#[derive(Default)]
struct MeterState {
    total: Usage,
    per_agent: BTreeMap<AgentId, Usage>,
    role_counters: BTreeMap<String, u32>,
}

/// Run-level usage accumulator shared by every agent (cheap to clone via `Arc`).
#[derive(Default)]
pub struct UsageMeter {
    state: Mutex<MeterState>,
}

impl UsageMeter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&self, agent: &str, usage: &Usage) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.total.add(usage);
        s.per_agent.entry(agent.to_string()).or_default().add(usage);
    }

    pub fn total(&self) -> Usage {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .total
            .clone()
    }

    pub fn per_agent(&self) -> BTreeMap<AgentId, Usage> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .per_agent
            .clone()
    }

    pub fn total_cost(&self) -> f64 {
        self.total().cost_usd.unwrap_or(0.0)
    }

    /// Next id for a role: `taster-1`, `taster-2`…
    pub(crate) fn next_agent_id(&self, role: &str) -> AgentId {
        let slug = crate::util::slug(role);
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let n = s.role_counters.entry(slug.clone()).or_insert(0);
        *n += 1;
        format!("{slug}-{n}")
    }
}

/// Everything agents share during a run.
#[derive(Clone)]
pub struct AgentRuntime {
    pub llm: Arc<dyn LlmProvider>,
    /// Model id. A leading `<provider id>/` is stripped before it is sent to the provider.
    pub model: String,
    pub run: RunContext,
    pub max_tokens: u32,
    /// Shared run-level usage accumulator.
    pub usage: Arc<UsageMeter>,
    /// Optional run budget in USD (enforced on providers that report `cost_usd`).
    pub budget_usd: Option<f64>,
    pub retry: RetryPolicy,
    /// Max images kept in one agent's history (history is append-only, so later tool results
    /// carry text only).
    pub max_images: usize,
    /// Tool outputs longer than this (chars) are truncated; the full text is spilled to
    /// `transcripts/<agent>/<call>.txt`.
    pub max_tool_output_chars: usize,
    /// Emit `LlmDelta` events for streamed text.
    pub stream_deltas: bool,
}

impl AgentRuntime {
    pub fn new(llm: Arc<dyn LlmProvider>, model: impl Into<String>, run: RunContext) -> Self {
        AgentRuntime {
            llm,
            model: model.into(),
            run,
            max_tokens: 16_000,
            usage: Arc::new(UsageMeter::new()),
            budget_usd: None,
            retry: RetryPolicy::default(),
            max_images: 6,
            max_tool_output_chars: 12_000,
            stream_deltas: true,
        }
    }

    pub fn with_budget(mut self, budget_usd: Option<f64>) -> Self {
        self.budget_usd = budget_usd;
        self
    }

    /// Model id as sent in `LlmRequest.model` (without provider prefix).
    pub fn request_model(&self) -> String {
        let prefix = format!("{}/", self.llm.id());
        self.model
            .strip_prefix(&prefix)
            .unwrap_or(&self.model)
            .to_string()
    }

    /// `provider/model` for display and the report.
    pub fn display_model(&self) -> String {
        let id = self.llm.id();
        if self.model.starts_with(&format!("{id}/")) {
            self.model.clone()
        } else {
            format!("{id}/{}", self.model)
        }
    }

    /// Fraction of the budget spent (0 when no budget / no cost info).
    pub fn budget_fraction(&self) -> f64 {
        match self.budget_usd {
            Some(b) if b > 0.0 => self.usage.total_cost() / b,
            _ => 0.0,
        }
    }

    pub fn budget_exhausted(&self) -> bool {
        self.budget_usd.is_some() && self.budget_fraction() >= 1.0
    }
}

/// How an agent ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeStatus {
    /// Called `finish`.
    Finished,
    /// Ended with plain text after a nudge (no `finish`).
    EndedWithoutFinish,
    MaxTurns,
    Budget,
    Cancelled,
    /// Provider refused (`StopReason::Refusal`).
    Refused,
    /// LLM error (after retries) or internal failure.
    Failed,
}

impl OutcomeStatus {
    pub fn is_success(&self) -> bool {
        matches!(
            self,
            OutcomeStatus::Finished | OutcomeStatus::EndedWithoutFinish | OutcomeStatus::MaxTurns
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentOutcome {
    pub agent_id: AgentId,
    pub role: String,
    pub name: String,
    pub status: OutcomeStatus,
    /// `finish.summary`, or the last assistant text.
    pub summary: String,
    /// `finish.open_items`.
    pub open_items: Vec<String>,
    pub turns: u32,
    pub usage: Usage,
    pub error: Option<String>,
    /// The error makes every further LLM call pointless (auth / configuration).
    pub fatal: bool,
}
