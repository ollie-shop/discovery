//! The pure reducer behind every view: [`RunState::apply`] folds [`EventEnvelope`]s into
//! a renderable snapshot of the run. No I/O, no clocks (time comes from event
//! timestamps), so live runs, replays and tests all drive the same code.

use std::collections::HashMap;
use std::time::Duration;

use chrono::{DateTime, Utc};
use discovery_core::{
    AgentId, Artifact, Evidence, GapAccount, Hypothesis, HypothesisStatus, MeasurementRuler,
    Observation, Phase, Report, RunInfo, RunStatus, Segment, TargetContext, Usage,
    event::{AgentInfo, AgentStatus, EventEnvelope, LogLevel, RunEvent},
    model::{CheckStatus, ContributionKind, CoverageEntry},
};
use serde_json::Value;

use crate::fmt::{clean_inline, tool_key_arg};

/// Per-agent activity log cap (oldest items are dropped).
pub const MAX_ACTIVITY_ITEMS: usize = 2000;
/// Run log cap.
pub const MAX_LOGS: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhaseStatus {
    Pending,
    Running,
    Done,
    /// The run ended without ever starting this phase.
    Skipped,
    Failed,
}

#[derive(Debug, Clone)]
pub struct PhaseState {
    pub phase: Phase,
    pub status: PhaseStatus,
    pub summary: String,
    pub started_ts: Option<DateTime<Utc>>,
    pub finished_ts: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolStatus {
    Running,
    Ok,
    Failed,
}

#[derive(Debug, Clone)]
pub struct ToolCall {
    pub call_id: String,
    pub tool: String,
    pub input: Value,
    /// Most informative argument, cleaned for one-line display.
    pub key_arg: String,
    pub status: ToolStatus,
    pub summary: String,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone)]
pub enum ActivityItem {
    /// Assistant text. `streaming` stays true while deltas are still arriving.
    Message {
        text: String,
        streaming: bool,
    },
    Tool(ToolCall),
    /// Status transitions and errors (agent failed, cancelled, done with a note).
    Note {
        level: LogLevel,
        text: String,
    },
}

#[derive(Debug, Clone)]
pub struct AgentState {
    pub info: AgentInfo,
    pub status: AgentStatus,
    pub detail: String,
    /// Tool calls started by this agent.
    pub tool_calls: u32,
    /// `tool key-arg` of the latest call.
    pub last_action: String,
    pub usage: Usage,
    pub spawned_ts: Option<DateTime<Utc>>,
    pub ended_ts: Option<DateTime<Utc>>,
    pub log: Vec<ActivityItem>,
}

impl AgentState {
    fn new(info: AgentInfo, ts: DateTime<Utc>) -> Self {
        AgentState {
            info,
            status: AgentStatus::Pending,
            detail: String::new(),
            tool_calls: 0,
            last_action: String::new(),
            usage: Usage::default(),
            spawned_ts: Some(ts),
            ended_ts: None,
            log: Vec::new(),
        }
    }

    pub fn is_active(&self) -> bool {
        matches!(
            self.status,
            AgentStatus::Running | AgentStatus::Thinking | AgentStatus::Acting
        )
    }

    pub fn is_terminal(&self) -> bool {
        matches!(
            self.status,
            AgentStatus::Done | AgentStatus::Failed | AgentStatus::Cancelled
        )
    }

    fn push(&mut self, item: ActivityItem) {
        self.log.push(item);
        if self.log.len() > MAX_ACTIVITY_ITEMS {
            let extra = self.log.len() - MAX_ACTIVITY_ITEMS;
            self.log.drain(..extra);
        }
    }

    fn close_stream(&mut self) {
        if let Some(ActivityItem::Message { streaming, .. }) = self.log.last_mut() {
            *streaming = false;
        }
    }

    fn delta(&mut self, text: &str) {
        if let Some(ActivityItem::Message {
            text: t,
            streaming: true,
        }) = self.log.last_mut()
        {
            t.push_str(text);
        } else {
            self.push(ActivityItem::Message {
                text: text.to_string(),
                streaming: true,
            });
        }
    }

    fn message(&mut self, text: &str) {
        if let Some(ActivityItem::Message { text: t, streaming }) = self.log.last_mut()
            && *streaming
        {
            // The complete block supersedes the streamed deltas.
            *t = text.to_string();
            *streaming = false;
            return;
        }
        self.push(ActivityItem::Message {
            text: text.to_string(),
            streaming: false,
        });
    }

    fn tool_started(&mut self, call_id: &str, tool: &str, input: &Value) {
        self.close_stream();
        let key_arg = tool_key_arg(input);
        self.tool_calls += 1;
        self.last_action = if key_arg.is_empty() {
            tool.to_string()
        } else {
            format!("{tool} {key_arg}")
        };
        self.push(ActivityItem::Tool(ToolCall {
            call_id: call_id.to_string(),
            tool: tool.to_string(),
            input: input.clone(),
            key_arg,
            status: ToolStatus::Running,
            summary: String::new(),
            duration_ms: None,
        }));
    }

    fn tool_finished(
        &mut self,
        call_id: &str,
        tool: &str,
        ok: bool,
        summary: &str,
        duration_ms: u64,
    ) {
        let status = if ok {
            ToolStatus::Ok
        } else {
            ToolStatus::Failed
        };
        let found = self.log.iter_mut().rev().find_map(|i| match i {
            ActivityItem::Tool(t) if t.call_id == call_id => Some(t),
            _ => None,
        });
        match found {
            Some(t) => {
                t.status = status;
                t.summary = summary.to_string();
                t.duration_ms = Some(duration_ms);
            }
            None => {
                // Started event was missed (lag / partial log): record the finished call anyway.
                self.close_stream();
                self.tool_calls += 1;
                self.last_action = tool.to_string();
                self.push(ActivityItem::Tool(ToolCall {
                    call_id: call_id.to_string(),
                    tool: tool.to_string(),
                    input: Value::Null,
                    key_arg: String::new(),
                    status,
                    summary: summary.to_string(),
                    duration_ms: Some(duration_ms),
                }));
            }
        }
    }

    /// Settle in-flight tool calls when the agent reaches a terminal status.
    fn settle_tools(&mut self, status: AgentStatus) {
        for item in &mut self.log {
            if let ActivityItem::Tool(t) = item
                && t.status == ToolStatus::Running
            {
                if status == AgentStatus::Done {
                    t.status = ToolStatus::Ok;
                } else {
                    t.status = ToolStatus::Failed;
                    t.summary = "interrupted".into();
                }
            }
        }
        self.close_stream();
    }
}

#[derive(Debug, Clone)]
pub struct LogEntry {
    pub ts: DateTime<Utc>,
    pub level: LogLevel,
    pub message: String,
}

/// A row of the RUN pane: phases with their agents beneath.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunRow {
    Phase(usize),
    Agent { index: usize, depth: usize },
}

/// Gap contribution shares grouped by kind (for the mini bar).
#[derive(Debug, Clone, PartialEq)]
pub struct GapSlice {
    pub kind: ContributionKind,
    pub share: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RulerSummary {
    pub kpis: usize,
    pub pass: usize,
    pub warn: usize,
    pub fail: usize,
}

#[derive(Debug, Clone)]
pub struct RunState {
    pub run: Option<RunInfo>,
    pub target: Option<TargetContext>,
    pub phases: Vec<PhaseState>,
    pub agents: Vec<AgentState>,
    agent_index: HashMap<AgentId, usize>,
    pub ruler: MeasurementRuler,
    pub has_ruler: bool,
    pub gap: Option<GapAccount>,
    pub segments: Vec<Segment>,
    pub observations: Vec<Observation>,
    /// Always sorted best-first (see [`RunState::sort_hypotheses`]).
    pub hypotheses: Vec<Hypothesis>,
    pub coverage: Vec<CoverageEntry>,
    pub evidence: Vec<Evidence>,
    pub logs: Vec<LogEntry>,
    pub usage: Usage,
    /// Per-phase usage from the final report. Once set it replaces the event sums, which miss
    /// whatever a lagging view dropped.
    pub report_phase_usage: Vec<(Phase, Usage)>,
    pub status: RunStatus,
    pub finished: bool,
    pub report_path: Option<String>,
    /// Set from the final report (or by the host); otherwise derived, see [`Self::recommended_id`].
    pub recommended: Option<String>,
    /// Executive summary (from the final report).
    pub summary: String,
    pub next_steps: Vec<String>,
    pub started_ts: Option<DateTime<Utc>>,
    pub first_ts: Option<DateTime<Utc>>,
    pub last_ts: Option<DateTime<Utc>>,
    pub finished_ts: Option<DateTime<Utc>>,
    pub events_seen: u64,
}

impl Default for RunState {
    fn default() -> Self {
        RunState {
            run: None,
            target: None,
            phases: Vec::new(),
            agents: Vec::new(),
            agent_index: HashMap::new(),
            ruler: MeasurementRuler::default(),
            has_ruler: false,
            gap: None,
            segments: Vec::new(),
            observations: Vec::new(),
            hypotheses: Vec::new(),
            coverage: Vec::new(),
            evidence: Vec::new(),
            logs: Vec::new(),
            usage: Usage::default(),
            report_phase_usage: Vec::new(),
            status: RunStatus::Running,
            finished: false,
            report_path: None,
            recommended: None,
            summary: String::new(),
            next_steps: Vec::new(),
            started_ts: None,
            first_ts: None,
            last_ts: None,
            finished_ts: None,
            events_seen: 0,
        }
    }
}

fn upsert<T>(list: &mut Vec<T>, item: T, same: impl Fn(&T) -> bool) {
    match list.iter_mut().find(|x| same(x)) {
        Some(slot) => *slot = item,
        None => list.push(item),
    }
}

impl RunState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Build a state by folding a whole event list.
    pub fn from_events<'a>(events: impl IntoIterator<Item = &'a EventEnvelope>) -> Self {
        let mut s = RunState::new();
        for e in events {
            s.apply(e);
        }
        s
    }

    // ------------------------------------------------------------------ reducer

    pub fn apply(&mut self, env: &EventEnvelope) {
        self.events_seen += 1;
        if self.first_ts.is_none() {
            self.first_ts = Some(env.ts);
        }
        if self.last_ts.is_none_or(|t| env.ts > t) {
            self.last_ts = Some(env.ts);
        }
        match &env.event {
            RunEvent::RunStarted { run, target } => {
                self.started_ts = Some(env.ts);
                self.status = run.status;
                for p in &run.phases {
                    self.ensure_phase(*p);
                }
                self.run = Some(run.clone());
                self.target = Some(target.clone());
            }
            RunEvent::PhaseStarted { phase } => {
                let ts = env.ts;
                let p = self.ensure_phase(*phase);
                p.status = PhaseStatus::Running;
                p.started_ts = Some(ts);
            }
            RunEvent::PhaseFinished { phase, summary } => {
                let ts = env.ts;
                let p = self.ensure_phase(*phase);
                p.status = PhaseStatus::Done;
                p.summary = summary.clone();
                p.finished_ts = Some(ts);
            }
            RunEvent::AgentSpawned { agent } => {
                self.ensure_phase(agent.phase);
                match self.agent_index.get(&agent.id) {
                    Some(&i) => self.agents[i].info = agent.clone(),
                    None => {
                        self.agent_index.insert(agent.id.clone(), self.agents.len());
                        self.agents.push(AgentState::new(agent.clone(), env.ts));
                    }
                }
            }
            RunEvent::AgentStatus {
                agent_id,
                status,
                detail,
            } => {
                let ts = env.ts;
                let a = self.ensure_agent(agent_id, ts);
                a.status = *status;
                a.detail = detail.clone();
                match status {
                    AgentStatus::Done | AgentStatus::Failed | AgentStatus::Cancelled => {
                        a.ended_ts = Some(ts);
                        a.settle_tools(*status);
                        let level = match status {
                            AgentStatus::Failed => Some(LogLevel::Error),
                            AgentStatus::Cancelled => Some(LogLevel::Warn),
                            _ if !detail.trim().is_empty() => Some(LogLevel::Info),
                            _ => None,
                        };
                        if let Some(level) = level {
                            let word = match status {
                                AgentStatus::Failed => "failed",
                                AgentStatus::Cancelled => "cancelled",
                                _ => "done",
                            };
                            let text = if detail.trim().is_empty() {
                                word.to_string()
                            } else {
                                format!("{word}: {}", clean_inline(detail))
                            };
                            a.push(ActivityItem::Note { level, text });
                        }
                    }
                    _ => {}
                }
            }
            RunEvent::AgentMessage { agent_id, text } => {
                let ts = env.ts;
                self.ensure_agent(agent_id, ts).message(text);
            }
            RunEvent::LlmDelta { agent_id, text } => {
                let ts = env.ts;
                self.ensure_agent(agent_id, ts).delta(text);
            }
            RunEvent::ToolCallStarted {
                agent_id,
                call_id,
                tool,
                input,
            } => {
                let ts = env.ts;
                self.ensure_agent(agent_id, ts)
                    .tool_started(call_id, tool, input);
            }
            RunEvent::ToolCallFinished {
                agent_id,
                call_id,
                tool,
                ok,
                summary,
                duration_ms,
            } => {
                let ts = env.ts;
                self.ensure_agent(agent_id, ts).tool_finished(
                    call_id,
                    tool,
                    *ok,
                    summary,
                    *duration_ms,
                );
            }
            RunEvent::ArtifactRecorded { artifact } => self.apply_artifact(artifact),
            RunEvent::Usage { agent_id, usage } => {
                let ts = env.ts;
                self.usage.add(usage);
                self.ensure_agent(agent_id, ts).usage.add(usage);
            }
            RunEvent::Log { level, message } => {
                self.push_log(env.ts, *level, message.clone());
            }
            RunEvent::RunFinished {
                status,
                report_path,
                usage,
            } => {
                self.finished = true;
                self.status = *status;
                self.finished_ts = Some(env.ts);
                self.report_path = report_path.clone();
                if usage.llm_calls > 0 || usage.total_tokens() > 0 || usage.cost_usd.is_some() {
                    // Authoritative run total.
                    self.usage = usage.clone();
                }
                let end = *status;
                for p in &mut self.phases {
                    match p.status {
                        PhaseStatus::Pending => p.status = PhaseStatus::Skipped,
                        PhaseStatus::Running => {
                            p.status = match end {
                                RunStatus::Failed | RunStatus::Cancelled => PhaseStatus::Failed,
                                _ => PhaseStatus::Done,
                            }
                        }
                        _ => {}
                    }
                }
                for a in &mut self.agents {
                    if !a.is_terminal() {
                        let st = match end {
                            RunStatus::Cancelled => AgentStatus::Cancelled,
                            RunStatus::Failed => AgentStatus::Failed,
                            _ => AgentStatus::Done,
                        };
                        a.status = st;
                        a.ended_ts = Some(env.ts);
                        a.settle_tools(st);
                    }
                }
            }
        }
    }

    fn apply_artifact(&mut self, artifact: &Artifact) {
        match artifact {
            Artifact::Segment(s) => upsert(&mut self.segments, s.clone(), |x| x.id == s.id),
            Artifact::Evidence(e) => upsert(&mut self.evidence, e.clone(), |x| x.id == e.id),
            Artifact::Observation(o) => upsert(&mut self.observations, o.clone(), |x| x.id == o.id),
            Artifact::Hypothesis(h) => {
                upsert(&mut self.hypotheses, (**h).clone(), |x| x.id == h.id);
                self.sort_hypotheses();
            }
            Artifact::Coverage(c) => upsert(&mut self.coverage, c.clone(), |x| x.area == c.area),
            Artifact::Ruler(r) => {
                self.ruler = r.clone();
                self.has_ruler = true;
            }
            Artifact::Gap(g) => self.gap = Some(g.clone()),
        }
    }

    /// Merge the final `report.json` (ranked hypotheses, recommended id, summary).
    /// Called by the host after `RunFinished` when the file can be read.
    pub fn apply_report(&mut self, report: &Report) {
        for h in &report.hypotheses {
            upsert(&mut self.hypotheses, h.clone(), |x| x.id == h.id);
        }
        self.sort_hypotheses();
        if report.recommended.is_some() {
            self.recommended = report.recommended.clone();
        }
        if !report.summary.trim().is_empty() {
            self.summary = report.summary.clone();
        }
        if !report.next_steps.is_empty() {
            self.next_steps = report.next_steps.clone();
        }
        if !report.run.phase_stats.is_empty() {
            self.report_phase_usage = report
                .run
                .phase_stats
                .iter()
                .map(|p| (p.phase, p.usage.clone()))
                .collect();
        }
        if !report.measurement.kpis.is_empty() || !report.measurement.checks.is_empty() {
            self.ruler = report.measurement.clone();
            self.has_ruler = true;
        }
        if report.gap.is_some() {
            self.gap = report.gap.clone();
        }
    }

    pub fn push_log(&mut self, ts: DateTime<Utc>, level: LogLevel, message: String) {
        self.logs.push(LogEntry { ts, level, message });
        if self.logs.len() > MAX_LOGS {
            let extra = self.logs.len() - MAX_LOGS;
            self.logs.drain(..extra);
        }
    }

    /// Record that this view dropped events (broadcast lag).
    pub fn note_lag(&mut self, skipped: u64) {
        let ts = self.last_ts.unwrap_or_else(Utc::now);
        self.push_log(
            ts,
            LogLevel::Warn,
            format!("view lagged: {skipped} events skipped (see events.jsonl)"),
        );
    }

    fn current_phase(&self) -> Phase {
        self.phases
            .iter()
            .rev()
            .find(|p| p.status == PhaseStatus::Running)
            .or(self.phases.last())
            .map(|p| p.phase)
            .unwrap_or(Phase::Recon)
    }

    fn ensure_phase(&mut self, phase: Phase) -> &mut PhaseState {
        if let Some(i) = self.phases.iter().position(|p| p.phase == phase) {
            return &mut self.phases[i];
        }
        let state = PhaseState {
            phase,
            status: PhaseStatus::Pending,
            summary: String::new(),
            started_ts: None,
            finished_ts: None,
        };
        let at = self
            .phases
            .iter()
            .position(|p| p.phase > phase)
            .unwrap_or(self.phases.len());
        self.phases.insert(at, state);
        &mut self.phases[at]
    }

    fn ensure_agent(&mut self, id: &str, ts: DateTime<Utc>) -> &mut AgentState {
        if let Some(&i) = self.agent_index.get(id) {
            return &mut self.agents[i];
        }
        let phase = self.current_phase();
        self.ensure_phase(phase);
        let info = AgentInfo {
            id: id.to_string(),
            parent: None,
            role: "agent".into(),
            name: id.to_string(),
            phase,
            task: String::new(),
            model: String::new(),
        };
        self.agent_index.insert(id.to_string(), self.agents.len());
        self.agents.push(AgentState::new(info, ts));
        self.agents.last_mut().expect("just pushed")
    }

    // ------------------------------------------------------------------ queries

    pub fn agent(&self, id: &str) -> Option<&AgentState> {
        self.agent_index.get(id).map(|&i| &self.agents[i])
    }

    pub fn profile(&self) -> &str {
        self.run.as_ref().map(|r| r.profile.as_str()).unwrap_or("")
    }

    pub fn model(&self) -> &str {
        self.run.as_ref().map(|r| r.model.as_str()).unwrap_or("")
    }

    pub fn goal(&self) -> Option<&str> {
        self.run.as_ref().and_then(|r| r.goal.as_deref())
    }

    pub fn target_name(&self) -> &str {
        self.target
            .as_ref()
            .map(|t| t.display_name.as_str())
            .unwrap_or("")
    }

    pub fn start_ts(&self) -> Option<DateTime<Utc>> {
        self.started_ts.or(self.first_ts)
    }

    /// Elapsed run time. Finished runs use the finish timestamp; otherwise `now` (live
    /// clock) when given, else the latest event timestamp (replays, tests).
    pub fn elapsed(&self, now: Option<DateTime<Utc>>) -> Duration {
        let Some(start) = self.start_ts() else {
            return Duration::ZERO;
        };
        let end = if self.finished {
            self.finished_ts.or(self.last_ts)
        } else {
            match (now, self.last_ts) {
                (Some(n), Some(l)) => Some(n.max(l)),
                (Some(n), None) => Some(n),
                (None, l) => l,
            }
        };
        end.map(|e| (e - start).to_std().unwrap_or_default())
            .unwrap_or_default()
    }

    /// Phases with their agents beneath (children nested under parents of the same phase).
    pub fn run_rows(&self) -> Vec<RunRow> {
        let mut rows = Vec::new();
        for (pi, p) in self.phases.iter().enumerate() {
            rows.push(RunRow::Phase(pi));
            let in_phase: Vec<usize> = (0..self.agents.len())
                .filter(|&i| self.agents[i].info.phase == p.phase)
                .collect();
            let is_root = |i: usize| match &self.agents[i].info.parent {
                None => true,
                Some(par) => !in_phase.iter().any(|&j| &self.agents[j].info.id == par),
            };
            for &i in in_phase.iter().filter(|&&i| is_root(i)) {
                self.push_agent_tree(i, 0, &in_phase, &mut rows);
            }
        }
        rows
    }

    fn push_agent_tree(&self, i: usize, depth: usize, in_phase: &[usize], rows: &mut Vec<RunRow>) {
        rows.push(RunRow::Agent { index: i, depth });
        if depth > 6 {
            return;
        }
        let id = &self.agents[i].info.id;
        for &j in in_phase {
            if j != i && self.agents[j].info.parent.as_ref() == Some(id) {
                self.push_agent_tree(j, depth + 1, in_phase, rows);
            }
        }
    }

    /// Agent indexes in on-screen order (for ↑/↓ navigation).
    pub fn visible_agent_order(&self) -> Vec<usize> {
        self.run_rows()
            .into_iter()
            .filter_map(|r| match r {
                RunRow::Agent { index, .. } => Some(index),
                RunRow::Phase(_) => None,
            })
            .collect()
    }

    /// The agent auto-follow should show: the latest spawned agent that is still alive,
    /// else the last one.
    pub fn follow_target(&self) -> Option<usize> {
        self.agents
            .iter()
            .rposition(|a| !a.is_terminal())
            .or(self.agents.len().checked_sub(1))
    }

    pub fn total_tool_calls(&self) -> u32 {
        self.agents.iter().map(|a| a.tool_calls).sum()
    }

    pub fn active_agents(&self) -> usize {
        self.agents.iter().filter(|a| a.is_active()).count()
    }

    pub fn is_working(&self) -> bool {
        !self.finished
            && (self.agents.iter().any(|a| a.is_active())
                || self.phases.iter().any(|p| p.status == PhaseStatus::Running))
    }

    pub fn ruler_summary(&self) -> RulerSummary {
        let mut s = RulerSummary {
            kpis: self.ruler.kpis.len(),
            ..Default::default()
        };
        for c in &self.ruler.checks {
            match c.status {
                CheckStatus::Pass => s.pass += 1,
                CheckStatus::Warn => s.warn += 1,
                CheckStatus::Fail => s.fail += 1,
                CheckStatus::Skipped => {}
            }
        }
        s
    }

    /// Gap contribution shares grouped by kind, largest first.
    pub fn gap_breakdown(&self) -> Vec<GapSlice> {
        let Some(g) = &self.gap else { return vec![] };
        let mut slices: Vec<GapSlice> = Vec::new();
        for c in &g.contributions {
            match slices.iter_mut().find(|s| s.kind == c.kind) {
                Some(s) => s.share += c.share,
                None => slices.push(GapSlice {
                    kind: c.kind,
                    share: c.share,
                }),
            }
        }
        slices.sort_by(|a, b| {
            b.share
                .partial_cmp(&a.share)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        slices
    }

    /// LLM usage of `phase`: the final report's figures once read, else the sum of its agents.
    pub fn phase_usage(&self, phase: Phase) -> Usage {
        if let Some((_, u)) = self.report_phase_usage.iter().find(|(p, _)| *p == phase) {
            return u.clone();
        }
        let mut u = Usage::default();
        for a in self.agents.iter().filter(|a| a.info.phase == phase) {
            u.add(&a.usage);
        }
        u
    }

    pub fn warn_count(&self) -> usize {
        self.logs
            .iter()
            .filter(|l| l.level == LogLevel::Warn)
            .count()
    }

    pub fn error_count(&self) -> usize {
        self.logs
            .iter()
            .filter(|l| l.level == LogLevel::Error)
            .count()
    }

    pub fn hypothesis(&self, id: &str) -> Option<&Hypothesis> {
        self.hypotheses.iter().find(|h| h.id == id)
    }

    /// The one hypothesis to do first: the explicit recommendation when known (final
    /// report), else the best-ranked hypothesis the judge has not rejected or sent back
    /// for revision. Unjudged candidates are never starred.
    pub fn recommended_id(&self) -> Option<&str> {
        if let Some(r) = &self.recommended
            && self.hypotheses.iter().any(|h| &h.id == r)
        {
            return Some(r.as_str());
        }
        self.hypotheses
            .iter()
            .find(|h| {
                matches!(
                    h.status,
                    HypothesisStatus::Accepted
                        | HypothesisStatus::Picked
                        | HypothesisStatus::Testing
                        | HypothesisStatus::Won
                )
            })
            .map(|h| h.id.as_str())
    }

    /// Sort best-first: rejected last, then needs-revision, then by priority rank when
    /// present, then by central size per month (bigger first). Stable for ties.
    pub fn sort_hypotheses(&mut self) {
        use std::cmp::Ordering;
        fn class(h: &Hypothesis) -> u8 {
            match h.status {
                HypothesisStatus::Rejected | HypothesisStatus::Dropped | HypothesisStatus::Lost => {
                    2
                }
                HypothesisStatus::NeedsRevision => 1,
                _ => 0,
            }
        }
        self.hypotheses.sort_by(|a, b| {
            class(a)
                .cmp(&class(b))
                .then_with(|| match (&a.priority, &b.priority) {
                    (Some(x), Some(y)) => x.rank.cmp(&y.rank),
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => Ordering::Equal,
                })
                .then_with(|| {
                    b.central_size()
                        .partial_cmp(&a.central_size())
                        .unwrap_or(Ordering::Equal)
                })
        });
    }

    /// Hypotheses that are bugs/measurement items are "findings" too, but the judge's
    /// non-rejected ones are what the summary leads with.
    pub fn top_hypotheses(&self, n: usize) -> Vec<&Hypothesis> {
        self.hypotheses
            .iter()
            .filter(|h| {
                !matches!(
                    h.status,
                    HypothesisStatus::Rejected | HypothesisStatus::Dropped
                )
            })
            .take(n)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;
    use discovery_core::{Verdict, model::Priority};

    fn env(seq: u64, secs: i64, event: RunEvent) -> EventEnvelope {
        EventEnvelope {
            seq,
            ts: chrono::DateTime::parse_from_rfc3339("2026-11-28T10:00:00Z")
                .unwrap()
                .with_timezone(&Utc)
                + chrono::Duration::seconds(secs),
            event,
        }
    }

    fn spawn(id: &str, phase: Phase, parent: Option<&str>) -> RunEvent {
        RunEvent::AgentSpawned {
            agent: AgentInfo {
                id: id.into(),
                parent: parent.map(String::from),
                role: "taster".into(),
                name: format!("Taster · {id}"),
                phase,
                task: "do the thing".into(),
                model: "m".into(),
            },
        }
    }

    #[test]
    fn run_started_sets_info_and_phases() {
        let events = fixtures::sample_events();
        let mut s = RunState::new();
        s.apply(&events[0]);
        assert_eq!(s.target_name(), "www.store.com");
        assert_eq!(s.profile(), "commerce");
        assert!(s.model().contains("claude"));
        assert!(s.phases.len() >= 6);
        assert!(s.phases.iter().all(|p| p.status == PhaseStatus::Pending));
        assert_eq!(s.elapsed(None), Duration::ZERO);
    }

    #[test]
    fn phases_and_agents_transition() {
        let mut s = RunState::new();
        s.apply(&env(
            0,
            0,
            RunEvent::PhaseStarted {
                phase: Phase::Taste,
            },
        ));
        assert_eq!(s.phases[0].status, PhaseStatus::Running);
        s.apply(&env(1, 1, spawn("t1", Phase::Taste, None)));
        s.apply(&env(2, 1, spawn("t2", Phase::Taste, None)));
        s.apply(&env(
            3,
            2,
            RunEvent::AgentStatus {
                agent_id: "t1".into(),
                status: AgentStatus::Acting,
                detail: "".into(),
            },
        ));
        assert!(s.agent("t1").unwrap().is_active());
        assert_eq!(s.active_agents(), 1);
        s.apply(&env(
            4,
            3,
            RunEvent::AgentStatus {
                agent_id: "t1".into(),
                status: AgentStatus::Done,
                detail: "5 findings".into(),
            },
        ));
        let a = s.agent("t1").unwrap();
        assert_eq!(a.status, AgentStatus::Done);
        assert!(
            matches!(a.log.last(), Some(ActivityItem::Note { level: LogLevel::Info, text }) if text == "done: 5 findings")
        );
        s.apply(&env(
            5,
            4,
            RunEvent::PhaseFinished {
                phase: Phase::Taste,
                summary: "2 shoppers".into(),
            },
        ));
        assert_eq!(s.phases[0].status, PhaseStatus::Done);
        assert_eq!(s.phases[0].summary, "2 shoppers");
        // follow target prefers the live one
        assert_eq!(s.follow_target(), Some(1));
        assert_eq!(s.elapsed(None), Duration::from_secs(4));
    }

    #[test]
    fn phases_keep_canonical_order() {
        let mut s = RunState::new();
        s.apply(&env(
            0,
            0,
            RunEvent::PhaseStarted {
                phase: Phase::Judge,
            },
        ));
        s.apply(&env(1, 0, RunEvent::PhaseStarted { phase: Phase::Data }));
        s.apply(&env(
            2,
            0,
            RunEvent::PhaseStarted {
                phase: Phase::Recon,
            },
        ));
        let order: Vec<_> = s.phases.iter().map(|p| p.phase).collect();
        assert_eq!(order, vec![Phase::Recon, Phase::Data, Phase::Judge]);
    }

    #[test]
    fn tool_cards_track_start_finish_and_failure() {
        let mut s = RunState::new();
        s.apply(&env(0, 0, spawn("a", Phase::Recon, None)));
        s.apply(&env(
            1,
            1,
            RunEvent::ToolCallStarted {
                agent_id: "a".into(),
                call_id: "c1".into(),
                tool: "browser_navigate".into(),
                input: serde_json::json!({"url": "https://x.com/cart"}),
            },
        ));
        let a = s.agent("a").unwrap();
        assert_eq!(a.tool_calls, 1);
        assert_eq!(a.last_action, "browser_navigate https://x.com/cart");
        assert!(
            matches!(&a.log[0], ActivityItem::Tool(t) if t.status == ToolStatus::Running && t.key_arg == "https://x.com/cart")
        );
        s.apply(&env(
            2,
            2,
            RunEvent::ToolCallFinished {
                agent_id: "a".into(),
                call_id: "c1".into(),
                tool: "browser_navigate".into(),
                ok: true,
                summary: "200 OK".into(),
                duration_ms: 1200,
            },
        ));
        s.apply(&env(
            3,
            3,
            RunEvent::ToolCallStarted {
                agent_id: "a".into(),
                call_id: "c2".into(),
                tool: "sql".into(),
                input: serde_json::json!({"query": "select 1"}),
            },
        ));
        s.apply(&env(
            4,
            3,
            RunEvent::ToolCallFinished {
                agent_id: "a".into(),
                call_id: "c2".into(),
                tool: "sql".into(),
                ok: false,
                summary: "syntax error".into(),
                duration_ms: 20,
            },
        ));
        let a = s.agent("a").unwrap();
        assert_eq!(a.tool_calls, 2);
        match (&a.log[0], &a.log[1]) {
            (ActivityItem::Tool(t1), ActivityItem::Tool(t2)) => {
                assert_eq!((t1.status, t1.duration_ms), (ToolStatus::Ok, Some(1200)));
                assert_eq!(
                    (t2.status, t2.summary.as_str()),
                    (ToolStatus::Failed, "syntax error")
                );
            }
            other => panic!("unexpected log {other:?}"),
        }
    }

    #[test]
    fn finished_without_started_is_recorded() {
        let mut s = RunState::new();
        s.apply(&env(
            0,
            0,
            RunEvent::ToolCallFinished {
                agent_id: "ghost".into(),
                call_id: "zz".into(),
                tool: "t".into(),
                ok: true,
                summary: "s".into(),
                duration_ms: 5,
            },
        ));
        // unknown agent becomes a placeholder rather than being dropped
        let a = s.agent("ghost").unwrap();
        assert_eq!(a.tool_calls, 1);
        assert!(matches!(&a.log[0], ActivityItem::Tool(t) if t.status == ToolStatus::Ok));
        assert_eq!(s.phases.len(), 1);
    }

    #[test]
    fn deltas_coalesce_and_message_supersedes() {
        let mut s = RunState::new();
        s.apply(&env(0, 0, spawn("a", Phase::Recon, None)));
        for (i, d) in ["The cou", "pon field ", "is hidden."].iter().enumerate() {
            s.apply(&env(
                1 + i as u64,
                1,
                RunEvent::LlmDelta {
                    agent_id: "a".into(),
                    text: (*d).into(),
                },
            ));
        }
        let a = s.agent("a").unwrap();
        assert_eq!(a.log.len(), 1);
        assert!(
            matches!(&a.log[0], ActivityItem::Message { text, streaming: true } if text == "The coupon field is hidden.")
        );
        // a tool call closes the stream
        s.apply(&env(
            5,
            2,
            RunEvent::ToolCallStarted {
                agent_id: "a".into(),
                call_id: "c".into(),
                tool: "t".into(),
                input: Value::Null,
            },
        ));
        assert!(matches!(
            &s.agent("a").unwrap().log[0],
            ActivityItem::Message {
                streaming: false,
                ..
            }
        ));
        // delta + final message dedupe
        s.apply(&env(
            6,
            3,
            RunEvent::LlmDelta {
                agent_id: "a".into(),
                text: "partial".into(),
            },
        ));
        s.apply(&env(
            7,
            3,
            RunEvent::AgentMessage {
                agent_id: "a".into(),
                text: "partial, complete.".into(),
            },
        ));
        let a = s.agent("a").unwrap();
        assert_eq!(a.log.len(), 3);
        assert!(
            matches!(&a.log[2], ActivityItem::Message { text, streaming: false } if text == "partial, complete.")
        );
        // a complete message with no stream just appends
        s.apply(&env(
            8,
            4,
            RunEvent::AgentMessage {
                agent_id: "a".into(),
                text: "next".into(),
            },
        ));
        assert_eq!(s.agent("a").unwrap().log.len(), 4);
    }

    #[test]
    fn failed_agent_settles_running_tools_and_notes_error() {
        let mut s = RunState::new();
        s.apply(&env(0, 0, spawn("a", Phase::Taste, None)));
        s.apply(&env(
            1,
            1,
            RunEvent::ToolCallStarted {
                agent_id: "a".into(),
                call_id: "c".into(),
                tool: "browser_click".into(),
                input: Value::Null,
            },
        ));
        s.apply(&env(
            2,
            2,
            RunEvent::AgentStatus {
                agent_id: "a".into(),
                status: AgentStatus::Failed,
                detail: "browser crashed".into(),
            },
        ));
        let a = s.agent("a").unwrap();
        assert!(
            matches!(&a.log[0], ActivityItem::Tool(t) if t.status == ToolStatus::Failed && t.summary == "interrupted")
        );
        assert!(
            matches!(&a.log[1], ActivityItem::Note { level: LogLevel::Error, text } if text == "failed: browser crashed")
        );
    }

    #[test]
    fn usage_accumulates_and_run_finished_overrides() {
        let mut s = RunState::new();
        let u = |i, o, c| Usage {
            llm_calls: 1,
            input_tokens: i,
            output_tokens: o,
            cost_usd: Some(c),
            ..Default::default()
        };
        s.apply(&env(0, 0, spawn("a", Phase::Recon, None)));
        s.apply(&env(
            1,
            1,
            RunEvent::Usage {
                agent_id: "a".into(),
                usage: u(1000, 200, 0.10),
            },
        ));
        s.apply(&env(
            2,
            2,
            RunEvent::Usage {
                agent_id: "a".into(),
                usage: u(500, 100, 0.05),
            },
        ));
        assert_eq!(s.usage.input_tokens, 1500);
        assert_eq!(s.usage.llm_calls, 2);
        assert!((s.usage.cost_usd.unwrap() - 0.15).abs() < 1e-9);
        assert_eq!(s.agent("a").unwrap().usage.output_tokens, 300);
        s.apply(&env(
            3,
            3,
            RunEvent::RunFinished {
                status: RunStatus::Completed,
                report_path: Some("/tmp/r/report.json".into()),
                usage: u(9000, 1000, 0.90),
            },
        ));
        assert_eq!(s.usage.input_tokens, 9000);
        assert!(s.finished);
        assert_eq!(s.report_path.as_deref(), Some("/tmp/r/report.json"));
        // empty usage on finish keeps accumulated totals
        let mut s2 = RunState::new();
        s2.apply(&env(
            0,
            0,
            RunEvent::Usage {
                agent_id: "a".into(),
                usage: u(10, 5, 0.01),
            },
        ));
        s2.apply(&env(
            1,
            1,
            RunEvent::RunFinished {
                status: RunStatus::Partial,
                report_path: None,
                usage: Usage::default(),
            },
        ));
        assert_eq!(s2.usage.input_tokens, 10);
    }

    #[test]
    fn run_finished_settles_phases_and_agents() {
        let mut s = RunState::new();
        s.apply(&env(
            0,
            0,
            RunEvent::PhaseStarted {
                phase: Phase::Recon,
            },
        ));
        s.apply(&env(1, 0, RunEvent::PhaseStarted { phase: Phase::Data }));
        s.apply(&env(
            2,
            0,
            RunEvent::PhaseFinished {
                phase: Phase::Recon,
                summary: String::new(),
            },
        ));
        s.apply(&env(3, 0, spawn("a", Phase::Data, None)));
        s.apply(&env(
            4,
            0,
            RunEvent::AgentStatus {
                agent_id: "a".into(),
                status: AgentStatus::Acting,
                detail: String::new(),
            },
        ));
        s.ensure_phase(Phase::Judge);
        s.apply(&env(
            5,
            9,
            RunEvent::RunFinished {
                status: RunStatus::Cancelled,
                report_path: None,
                usage: Usage::default(),
            },
        ));
        assert_eq!(s.phases[0].status, PhaseStatus::Done);
        assert_eq!(s.phases[1].status, PhaseStatus::Failed);
        assert_eq!(s.phases[2].status, PhaseStatus::Skipped);
        assert_eq!(s.agent("a").unwrap().status, AgentStatus::Cancelled);
        assert_eq!(s.status, RunStatus::Cancelled);
        assert_eq!(
            s.elapsed(Some(Utc::now())),
            Duration::from_secs(9),
            "finished runs ignore the live clock"
        );
    }

    #[test]
    fn logs_are_capped_and_counted() {
        let mut s = RunState::new();
        for i in 0..(MAX_LOGS + 50) {
            let level = if i % 10 == 0 {
                LogLevel::Warn
            } else {
                LogLevel::Info
            };
            s.apply(&env(
                i as u64,
                0,
                RunEvent::Log {
                    level,
                    message: format!("m{i}"),
                },
            ));
        }
        s.apply(&env(
            9999,
            0,
            RunEvent::Log {
                level: LogLevel::Error,
                message: "boom".into(),
            },
        ));
        assert_eq!(s.logs.len(), MAX_LOGS);
        assert_eq!(s.logs.last().unwrap().message, "boom");
        assert_eq!(s.error_count(), 1);
        assert!(s.warn_count() > 90);
        s.note_lag(7);
        assert!(s.logs.last().unwrap().message.contains("7 events"));
    }

    #[test]
    fn activity_log_is_capped() {
        let mut s = RunState::new();
        s.apply(&env(0, 0, spawn("a", Phase::Recon, None)));
        for i in 0..(MAX_ACTIVITY_ITEMS + 10) {
            s.apply(&env(
                1,
                0,
                RunEvent::AgentMessage {
                    agent_id: "a".into(),
                    text: format!("m{i}"),
                },
            ));
        }
        let a = s.agent("a").unwrap();
        assert_eq!(a.log.len(), MAX_ACTIVITY_ITEMS);
        assert!(
            matches!(a.log.last(), Some(ActivityItem::Message { text, .. }) if text == &format!("m{}", MAX_ACTIVITY_ITEMS + 9))
        );
    }

    #[test]
    fn run_rows_group_agents_by_phase_with_nesting() {
        let mut s = RunState::new();
        s.apply(&env(0, 0, spawn("root", Phase::Data, None)));
        s.apply(&env(1, 0, spawn("child", Phase::Data, Some("root"))));
        s.apply(&env(2, 0, spawn("t1", Phase::Taste, None)));
        s.apply(&env(3, 0, spawn("orphan", Phase::Taste, Some("root")))); // parent in another phase -> root of its group
        let rows = s.run_rows();
        assert_eq!(
            rows,
            vec![
                RunRow::Phase(0),
                RunRow::Agent { index: 0, depth: 0 },
                RunRow::Agent { index: 1, depth: 1 },
                RunRow::Phase(1),
                RunRow::Agent { index: 2, depth: 0 },
                RunRow::Agent { index: 3, depth: 0 },
            ]
        );
        assert_eq!(s.visible_agent_order(), vec![0, 1, 2, 3]);
    }

    #[test]
    fn artifacts_upsert_by_id_and_count() {
        let events = fixtures::sample_events();
        let s = RunState::from_events(&events);
        let n_h = s.hypotheses.len();
        assert!(n_h >= 4);
        // re-applying the same artifacts must not duplicate anything
        let s2 = {
            let mut s2 = s.clone();
            for e in &events {
                if matches!(e.event, RunEvent::ArtifactRecorded { .. }) {
                    s2.apply(e);
                }
            }
            s2
        };
        assert_eq!(s2.hypotheses.len(), n_h);
        assert_eq!(s2.segments.len(), s.segments.len());
        assert_eq!(s2.observations.len(), s.observations.len());
        assert_eq!(s2.evidence.len(), s.evidence.len());
        assert_eq!(s2.coverage.len(), s.coverage.len());
        assert!(s.has_ruler && s.gap.is_some());
        assert_eq!(s.ruler_summary().kpis, 2);
        assert_eq!(s.ruler_summary().warn, 1);
    }

    #[test]
    fn hypotheses_sorted_by_rank_then_size_with_rejected_last() {
        let mut s = RunState::new();
        let mk = |id: &str, central: f64, status, rank: Option<u32>| {
            let mut h = fixtures::hypothesis(id, "t", central);
            h.status = status;
            h.priority = rank.map(|r| Priority {
                rank: r,
                method: "central_size".into(),
                rationale: String::new(),
            });
            h
        };
        for h in [
            mk("H-1", 50.0, HypothesisStatus::Candidate, None),
            mk("H-2", 500.0, HypothesisStatus::Rejected, None),
            mk("H-3", 10.0, HypothesisStatus::Accepted, Some(2)),
            mk("H-4", 20.0, HypothesisStatus::Accepted, Some(1)),
            mk("H-5", 300.0, HypothesisStatus::NeedsRevision, None),
            mk("H-6", 80.0, HypothesisStatus::Candidate, None),
        ] {
            s.apply(&env(
                0,
                0,
                RunEvent::ArtifactRecorded {
                    artifact: Artifact::Hypothesis(Box::new(h)),
                },
            ));
        }
        let ids: Vec<_> = s.hypotheses.iter().map(|h| h.id.as_str()).collect();
        assert_eq!(ids, vec!["H-4", "H-3", "H-6", "H-1", "H-5", "H-2"]);
        assert_eq!(s.recommended_id(), Some("H-4"));
        assert_eq!(
            s.top_hypotheses(10).len(),
            5,
            "rejected are not top hypotheses"
        );
        // upsert re-sorts: judge accepts H-6 with rank 1
        let mut h6 = s.hypothesis("H-6").unwrap().clone();
        h6.status = HypothesisStatus::Accepted;
        h6.priority = Some(Priority {
            rank: 0,
            method: "x".into(),
            rationale: String::new(),
        });
        s.apply(&env(
            1,
            0,
            RunEvent::ArtifactRecorded {
                artifact: Artifact::Hypothesis(Box::new(h6)),
            },
        ));
        assert_eq!(s.hypotheses[0].id, "H-6");
        assert_eq!(s.hypotheses.len(), 6);
    }

    #[test]
    fn unjudged_candidates_are_not_recommended() {
        let mut s = RunState::new();
        s.apply(&env(
            0,
            0,
            RunEvent::ArtifactRecorded {
                artifact: Artifact::Hypothesis(Box::new(fixtures::hypothesis("H-1", "t", 5.0))),
            },
        ));
        assert_eq!(s.recommended_id(), None);
        s.recommended = Some("H-1".into());
        assert_eq!(s.recommended_id(), Some("H-1"));
        s.recommended = Some("H-nope".into());
        assert_eq!(s.recommended_id(), None);
    }

    #[test]
    fn gap_breakdown_groups_by_kind() {
        let s = RunState::from_events(&fixtures::sample_events());
        let slices = s.gap_breakdown();
        assert!(slices.len() >= 3);
        let total: f64 = slices.iter().map(|x| x.share).sum();
        assert!(
            (total - 1.0).abs() < 0.011,
            "shares add up to the gap, got {total}"
        );
        assert!(slices.windows(2).all(|w| w[0].share >= w[1].share));
    }

    #[test]
    fn full_fixture_reaches_finished_state() {
        let events = fixtures::sample_events();
        let s = RunState::from_events(&events);
        assert!(s.finished);
        assert_eq!(s.status, RunStatus::Completed);
        assert!(s.report_path.is_some());
        assert_eq!(s.events_seen as usize, events.len());
        assert!(s.agents.len() >= 7);
        assert!(s.agents.iter().all(|a| a.is_terminal()));
        assert!(s.total_tool_calls() > 15);
        assert!(s.usage.cost_usd.unwrap() > 0.0);
        assert!(s.elapsed(None) > Duration::from_secs(60));
        assert!(s.recommended_id().is_some());
        assert!(
            s.phases
                .iter()
                .all(|p| matches!(p.status, PhaseStatus::Done | PhaseStatus::Skipped))
        );
        let top = &s.hypotheses[0];
        assert!(matches!(
            top.judgement.as_ref().map(|j| j.verdict),
            Some(Verdict::Accept)
        ));
        assert!(s.warn_count() >= 1);
    }

    #[test]
    fn apply_report_merges_final_ranking() {
        let mut s = RunState::new();
        s.apply(&env(
            0,
            0,
            RunEvent::ArtifactRecorded {
                artifact: Artifact::Hypothesis(Box::new(fixtures::hypothesis("H-1", "t", 5.0))),
            },
        ));
        let mut report = fixtures::sample_report();
        report.recommended = Some("H-9".into());
        let mut h9 = fixtures::hypothesis("H-9", "from report", 700.0);
        h9.status = HypothesisStatus::Accepted;
        report.hypotheses = vec![h9];
        report.summary = "Fix the shipping bug first.".into();
        s.apply_report(&report);
        assert_eq!(s.hypotheses.len(), 2);
        assert_eq!(s.hypotheses[0].id, "H-9");
        assert_eq!(s.recommended_id(), Some("H-9"));
        assert_eq!(s.summary, "Fix the shipping bug first.");
    }

    #[test]
    fn phase_usage_comes_from_the_report_once_it_is_read() {
        let mut s = RunState::new();
        s.apply(&env(0, 0, spawn("a", Phase::Data, None)));
        let usage = |calls, cost| Usage {
            llm_calls: calls,
            cost_usd: Some(cost),
            ..Default::default()
        };
        // A lagging view saw only one of the agent's usage events.
        s.apply(&env(
            1,
            1,
            RunEvent::Usage {
                agent_id: "a".into(),
                usage: usage(1, 0.10),
            },
        ));
        assert_eq!(s.phase_usage(Phase::Data).llm_calls, 1);
        let at = "2026-12-01T00:00:00Z".parse().unwrap();
        let mut report = fixtures::sample_report();
        report.run.phase_stats = vec![discovery_core::PhaseStats {
            phase: Phase::Data,
            started_at: at,
            finished_at: at,
            duration_ms: 60_000,
            skipped: false,
            usage: usage(3, 0.30),
        }];
        s.apply_report(&report);
        assert_eq!(s.phase_usage(Phase::Data), usage(3, 0.30));
    }
}
