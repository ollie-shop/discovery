//! The segment-first playbook engine:
//! recon → data → taste → hypothesize → judge → prototype → draft → report.
//!
//! Phases are skipped when their capability is missing (no data tools → no `data`; no browser
//! factory → no `taste` / `draft`). The board is saved after each phase; the run ends early (with
//! a report) on cancellation, budget exhaustion or a fatal LLM error.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use discovery_core::brief::{KnowledgeProvider, NoKnowledge, ProfileBrief};
use discovery_core::defs::ShopperProfile;
use discovery_core::model::*;
use discovery_core::{
    DataCoverage, HARNESS_VERSION, Phase, PhaseStats, Report, RunEvent, RunInfo, RunStatus,
    ToolCtx, ToolRegistry, Toolset, ToolsetFactory, Usage,
};
use discovery_llm::Effort;
use futures::StreamExt;

use crate::agent::{run_agent, run_tool};
use crate::board::{BoardConfig, BoardToolkit, board_summary, hypothesis_line};
use crate::prompts::{PromptInputs, system_prompt};
use crate::report::{ReportInputs, build_report, pick_recommended, rank_hypotheses, write_report};
use crate::runtime::{AgentOutcome, AgentRuntime, AgentSpec, OutcomeStatus};
use crate::util::truncate;

#[derive(Debug, Clone)]
pub struct EngineConfig {
    pub phases: Vec<Phase>,
    pub goal: Option<String>,
    pub effort: Option<Effort>,
    /// Max turns per agent (some roles use less).
    pub max_turns: u32,
    /// Max agents running at the same time (tasters, prototypers, drafters).
    pub max_parallel: usize,
    /// Number of synthetic shoppers in the taste phase.
    pub tasters: usize,
    /// Number of accepted hypotheses that get a prototype / draft.
    pub top_k: usize,
    pub budget_usd: Option<f64>,
}

impl EngineConfig {
    pub fn default_phases() -> Vec<Phase> {
        vec![
            Phase::Recon,
            Phase::Data,
            Phase::Taste,
            Phase::Hypothesize,
            Phase::Judge,
            Phase::Prototype,
            Phase::Draft,
            Phase::Report,
        ]
    }
}

impl Default for EngineConfig {
    fn default() -> Self {
        EngineConfig {
            phases: Self::default_phases(),
            goal: None,
            effort: None,
            max_turns: 60,
            max_parallel: 3,
            tasters: 3,
            top_k: 3,
            budget_usd: None,
        }
    }
}

pub struct EngineDeps {
    pub runtime: AgentRuntime,
    pub profile: ProfileBrief,
    pub knowledge_provider: Arc<dyn KnowledgeProvider>,
    /// Knowledge tools (`knowledge_search`, `knowledge_read`).
    pub knowledge: ToolRegistry,
    /// Data tools (category `data`); `None` → the data phase is skipped.
    pub data: Option<ToolRegistry>,
    /// Tools contributed by the profile (MCP, commands…). Category `prototype` tools replace the
    /// builtin prototype writer.
    pub profile_tools: ToolRegistry,
    /// Per-agent browser sessions; `None` → taste / draft are skipped.
    pub browser: Option<Arc<dyn ToolsetFactory>>,
    pub coverage: DataCoverage,
}

impl EngineDeps {
    /// Deps with no knowledge, data, profile tools or browser.
    pub fn new(runtime: AgentRuntime) -> Self {
        EngineDeps {
            runtime,
            profile: ProfileBrief::default(),
            knowledge_provider: Arc::new(NoKnowledge),
            knowledge: ToolRegistry::new(),
            data: None,
            profile_tools: ToolRegistry::new(),
            browser: None,
            coverage: DataCoverage::default(),
        }
    }
}

/// Run the playbook and write `report.json` / `report.md` / `blackboard.json` into the run dir.
pub async fn run_engine(cfg: EngineConfig, deps: EngineDeps) -> anyhow::Result<Report> {
    let mut engine = Engine::new(cfg, deps);
    engine.run().await
}

// ------------------------------------------------------------------ internals

fn merge(regs: &[&ToolRegistry]) -> ToolRegistry {
    let mut out = ToolRegistry::new();
    for r in regs {
        out.merge(r);
    }
    out
}

fn keep(reg: &ToolRegistry, pred: impl Fn(&discovery_core::ToolSpec) -> bool) -> ToolRegistry {
    let mut out = ToolRegistry::new();
    for name in reg.names() {
        if let Some(t) = reg.get(&name)
            && pred(&t.spec())
        {
            out.register(t);
        }
    }
    out
}

fn is_draft_tool(s: &discovery_core::ToolSpec) -> bool {
    s.name.starts_with("draft_") || s.category == "draft"
}

/// Generic shoppers used when neither the data phase nor the profile provides any.
pub fn default_shoppers() -> Vec<ShopperProfile> {
    let mk =
        |id: &str, label: &str, device: &str, traits: &[&str], segments: &[&str], mission: &str| {
            ShopperProfile {
                id: id.into(),
                label: label.into(),
                device: device.into(),
                traits: traits.iter().map(|s| s.to_string()).collect(),
                segments: segments.iter().map(|s| s.to_string()).collect(),
                mission: mission.into(),
                context: BTreeMap::new(),
                share: None,
            }
        };
    vec![
        mk(
            "mobile-hurried-first-timer",
            "Mobile · first visit · hurried",
            "mobile",
            &["hurried", "first_timer"],
            &["device:mobile", "visitor:new"],
            "Find a popular item, add it to the cart and get to the last step before payment as fast as possible.",
        ),
        mk(
            "desktop-detail-checker-returning",
            "Desktop · returning · detail checker",
            "desktop",
            &["detail_checker", "loyal"],
            &["device:desktop", "visitor:returning"],
            "Buy two different items; verify totals, fees and delivery dates at every step up to (not including) payment.",
        ),
        mk(
            "mobile-price-sensitive-distrustful",
            "Mobile · price sensitive · distrustful",
            "mobile",
            &["price_sensitive", "distrustful"],
            &["device:mobile", "persona:price_sensitive"],
            "Look for a discount or coupon, compare shipping options and look for trust signals before entering any data; stop before payment.",
        ),
    ]
}

struct Engine {
    cfg: EngineConfig,
    deps: EngineDeps,
    rt: AgentRuntime,
    board: BoardToolkit,
    started_at: DateTime<Utc>,
    executed: Vec<Phase>,
    phase_stats: Vec<PhaseStats>,
    partial: bool,
    budget_hit: bool,
    fatal: Option<String>,
    reporter: Option<AgentOutcome>,
    /// The event scan, computed once and shown to the data analyst, strategist and judge.
    scan: Option<String>,
}

impl Engine {
    fn new(cfg: EngineConfig, deps: EngineDeps) -> Self {
        let mut rt = deps.runtime.clone();
        if cfg.budget_usd.is_some() {
            rt.budget_usd = cfg.budget_usd;
        }
        let p = &deps.profile;
        let board = BoardToolkit::new(BoardConfig {
            taster_findings_cap: if p.taster_findings_cap == 0 {
                5
            } else {
                p.taster_findings_cap
            },
            highlight_cap: if p.highlight_cap == 0 {
                3
            } else {
                p.highlight_cap
            },
        });
        Engine {
            cfg,
            deps,
            rt,
            board,
            started_at: Utc::now(),
            executed: vec![],
            phase_stats: vec![],
            partial: false,
            budget_hit: false,
            fatal: None,
            reporter: None,
            scan: None,
        }
    }

    fn highlight_cap(&self) -> u32 {
        self.board.config.highlight_cap
    }

    fn run_info(&self, status: RunStatus) -> RunInfo {
        RunInfo {
            id: self.rt.run.run_id.clone(),
            started_at: self.started_at,
            finished_at: if status == RunStatus::Running {
                None
            } else {
                Some(Utc::now())
            },
            harness_version: HARNESS_VERSION.to_string(),
            profile: self.rt.run.profile.clone(),
            goal: self.cfg.goal.clone(),
            model: self.rt.display_model(),
            phases: self.executed.clone(),
            status,
            usage: self.rt.usage.total(),
            phase_stats: self.phase_stats.clone(),
        }
    }

    /// Records a finished phase; `before` is the run's usage when it started.
    fn record_phase(
        &mut self,
        phase: Phase,
        started_at: DateTime<Utc>,
        before: &Usage,
        skipped: bool,
    ) {
        let finished_at = Utc::now();
        self.phase_stats.push(PhaseStats {
            phase,
            started_at,
            finished_at,
            duration_ms: u64::try_from((finished_at - started_at).num_milliseconds()).unwrap_or(0),
            skipped,
            usage: self.rt.usage.total().since(before),
        });
    }

    fn stop_reason(&self) -> Option<RunStatus> {
        if self.rt.run.is_cancelled() {
            Some(RunStatus::Cancelled)
        } else if self.fatal.is_some() {
            Some(RunStatus::Failed)
        } else if self.budget_hit || self.rt.budget_exhausted() {
            Some(RunStatus::Partial)
        } else {
            None
        }
    }

    async fn run(&mut self) -> anyhow::Result<Report> {
        let paths = self.rt.run.paths.clone();
        paths.create_all()?;
        let events = self.rt.run.events.clone();
        let mut phases = self.cfg.phases.clone();
        phases.sort();
        phases.dedup();
        events.emit(RunEvent::RunStarted {
            run: RunInfo {
                phases: phases.clone(),
                ..self.run_info(RunStatus::Running)
            },
            target: self.rt.run.target.clone(),
        });

        for phase in phases.iter().copied().filter(|p| *p != Phase::Report) {
            if self.stop_reason().is_some() {
                break;
            }
            let (started_at, before) = (Utc::now(), self.rt.usage.total());
            events.emit(RunEvent::PhaseStarted { phase });
            let summary = match phase {
                Phase::Recon => self.recon().await,
                Phase::Data => self.data().await,
                Phase::Taste => self.taste().await,
                Phase::Hypothesize => self.hypothesize().await,
                Phase::Judge => self.judge().await,
                Phase::Prototype => self.prototype().await,
                Phase::Draft => self.draft().await,
                Phase::Test => "skipped: experiments are not supported yet".to_string(),
                Phase::Report => unreachable!(),
            };
            let skipped = summary.starts_with("skipped");
            if !skipped {
                self.executed.push(phase);
            }
            self.record_phase(phase, started_at, &before, skipped);
            self.save_board();
            events.emit(RunEvent::PhaseFinished { phase, summary });
        }

        // Ranking + recommended on the board (also visible to the reporter).
        self.apply_ranking();
        let wants_reporter =
            phases.contains(&Phase::Report) || phases.contains(&Phase::Hypothesize);
        if wants_reporter && self.stop_reason().is_none() {
            let (started_at, before) = (Utc::now(), self.rt.usage.total());
            events.emit(RunEvent::PhaseStarted {
                phase: Phase::Report,
            });
            let summary = self.reporter().await;
            self.executed.push(Phase::Report);
            self.record_phase(Phase::Report, started_at, &before, false);
            events.emit(RunEvent::PhaseFinished {
                phase: Phase::Report,
                summary,
            });
        }

        let status = match self.stop_reason() {
            Some(s) => s,
            None if self.partial => RunStatus::Partial,
            None => RunStatus::Completed,
        };
        self.save_board();
        let (summary, next_steps) = match &self.reporter {
            Some(o) if o.status == OutcomeStatus::Finished => {
                (Some(o.summary.clone()), o.open_items.clone())
            }
            _ => (None, vec![]),
        };
        let mut summary = summary;
        if let Some(err) = &self.fatal {
            summary = Some(format!(
                "Run failed: {err}\n\n{}",
                summary.unwrap_or_default()
            ));
        }
        let state = self.rt.run.blackboard.snapshot();
        let report = build_report(
            &state,
            ReportInputs {
                run: self.run_info(status),
                target: self.rt.run.target.clone(),
                coverage: self.deps.coverage.clone(),
                summary,
                next_steps,
                highlight_cap: self.highlight_cap(),
            },
        );
        write_report(&report, &paths, self.highlight_cap())?;
        events.emit(RunEvent::RunFinished {
            status,
            report_path: Some(paths.report_json().to_string_lossy().into_owned()),
            usage: self.rt.usage.total(),
        });
        Ok(report)
    }

    fn save_board(&self) {
        let path = self.rt.run.paths.blackboard();
        if let Err(e) = self.rt.run.blackboard.save(&path) {
            self.rt
                .run
                .events
                .warn(format!("could not save {}: {e}", path.display()));
        }
    }

    fn apply_ranking(&self) {
        let bb = &self.rt.run.blackboard;
        let mut hs = bb.snapshot().hypotheses;
        if hs.is_empty() {
            return;
        }
        rank_hypotheses(&mut hs);
        for h in &hs {
            let p = h.priority.clone();
            if bb
                .hypothesis(&h.id)
                .map(|x| x.priority != p)
                .unwrap_or(false)
            {
                bb.update_hypothesis(&h.id, move |x| x.priority = p);
            }
        }
        bb.set_recommended(pick_recommended(&hs));
    }

    fn ranked(&self) -> Vec<Hypothesis> {
        let mut hs = self.rt.run.blackboard.snapshot().hypotheses;
        rank_hypotheses(&mut hs);
        hs
    }

    // -------------------------------------------------------------- agent plumbing

    fn system(&self, role: &str, phase: Phase, tools: &ToolRegistry) -> String {
        let inp = PromptInputs {
            role,
            phase,
            profile: &self.deps.profile,
            knowledge: self.deps.knowledge_provider.as_ref(),
            target: &self.rt.run.target,
            goal: self.cfg.goal.as_deref(),
            coverage: &self.deps.coverage,
            tools,
        };
        system_prompt(&inp).unwrap_or_else(|e| {
            self.rt.run.events.warn(format!("prompt rendering failed for {role}: {e}"));
            format!("You are the {role} agent of the discovery harness. Use your tools and call `finish` when done.")
        })
    }

    fn spec(
        &self,
        role: &str,
        name: String,
        phase: Phase,
        tools: ToolRegistry,
        task: String,
        max_turns: u32,
    ) -> AgentSpec {
        let system = self.system(role, phase, &tools);
        AgentSpec::new(role, name, phase, system, task, tools)
            .with_max_turns(max_turns.max(1))
            .with_effort(self.cfg.effort)
    }

    fn absorb(&mut self, o: &AgentOutcome) {
        match o.status {
            OutcomeStatus::Budget => self.budget_hit = true,
            OutcomeStatus::Failed | OutcomeStatus::Refused => {
                self.partial = true;
                if o.fatal && self.fatal.is_none() {
                    self.fatal = o.error.clone();
                }
            }
            _ => {}
        }
    }

    fn turns(&self, cap: u32) -> u32 {
        self.cfg.max_turns.min(cap).max(1)
    }

    fn general_profile_tools(&self) -> ToolRegistry {
        keep(&self.deps.profile_tools, |s| {
            s.category != "prototype" && !is_draft_tool(s)
        })
    }

    fn data_read(&self) -> ToolRegistry {
        self.deps
            .data
            .as_ref()
            .map(|d| keep(d, |s| s.read_only))
            .unwrap_or_default()
    }

    fn entry_url(&self) -> String {
        let t = &self.rt.run.target;
        t.urls.first().cloned().unwrap_or_else(|| t.input.clone())
    }

    fn notes_text(&self, max: usize) -> String {
        let state = self.rt.run.blackboard.snapshot();
        let notes: Vec<String> = state
            .notes
            .iter()
            .rev()
            .take(max)
            .rev()
            .map(|n| format!("- [{}] {}", n.agent, truncate(&n.text, 700)))
            .collect();
        if notes.is_empty() {
            "(none)".into()
        } else {
            notes.join("\n")
        }
    }

    fn board_text(&self, max_items: usize) -> String {
        board_summary(&self.rt.run.blackboard.snapshot(), max_items)
    }

    async fn open_toolset(&self, label: &str) -> Option<Toolset> {
        let factory = self.deps.browser.as_ref()?;
        match factory.create(&self.rt.run, label).await {
            Ok(ts) => Some(ts),
            Err(e) => {
                self.rt
                    .run
                    .events
                    .warn(format!("browser session `{label}` could not start: {e}"));
                None
            }
        }
    }

    // -------------------------------------------------------------- phases

    async fn recon(&mut self) -> String {
        let board = self.board.registry();
        let catalog = self
            .deps
            .data
            .as_ref()
            .map(|d| d.filtered(&[], &["data_catalog"]))
            .unwrap_or_default();
        let mut tools = merge(&[
            &self.deps.knowledge,
            &self.general_profile_tools(),
            &board,
            &catalog,
        ]);
        let toolset = self.open_toolset("recon").await;
        if let Some(ts) = &toolset {
            tools.merge(&keep(&ts.tools, |s| !is_draft_tool(s)));
        }
        let browse = if toolset.is_some() {
            format!(
                "You have a short browser session: walk the main path from {} (≤ 10 browser actions, never pay).",
                self.entry_url()
            )
        } else {
            "No browser is available in this run: work from the target description, data catalog and knowledge.".into()
        };
        let data = if self.deps.data.is_some() {
            "A data source is available (the data analyst will analyze it next); look at the catalog only."
        } else {
            "No data source is available: this run is heuristic + experience only. Define 3–5 synthetic shoppers with record_shopper."
        };
        let task = format!(
            "Phase: recon. Run the context check for {target} and write the plan.\n\n{browse}\n{data}\n\nGoal: {goal}\n\nBoard so far:\n{board}",
            target = self.rt.run.target.display_name,
            goal = self.cfg.goal.as_deref().unwrap_or(
                "find where the experience loses conversions, for whom, and what to change first"
            ),
            board = self.board_text(10),
        );
        let spec = self.spec(
            "recon",
            "Recon".into(),
            Phase::Recon,
            tools,
            task,
            self.turns(30),
        );
        let o = run_agent(spec, &self.rt).await;
        if let Some(ts) = toolset {
            ts.close().await;
        }
        self.absorb(&o);
        format!("{:?}: {}", o.status, truncate(&o.summary, 300))
    }

    async fn data(&mut self) -> String {
        let Some(data) = self.deps.data.clone().filter(|d| !d.is_empty()) else {
            return "skipped: no data tools (heuristic + experience run)".into();
        };
        let scan = self
            .event_scan(Phase::Data)
            .await
            .unwrap_or_else(|| "not available (no data_event_scan tool)".into());
        let board = self.board.registry();
        let tools = merge(&[
            &data,
            &self.deps.knowledge,
            &self.general_profile_tools(),
            &board,
        ]);
        let task = format!(
            "Phase: data. Build the measurement ruler, run the checks, turn the gap into N missing conversions \
             per month (bugs first, then segment contributions), record sized segments, evidence, observations \
             and coverage, and sample 3–5 synthetic shoppers for the taste phase.\n\nData level: {:?}.\n\n\
             Event scan, computed before you started (see *Bugs first*):\n{scan}\n\n\
             Notes from recon:\n{notes}\n\nBoard so far:\n{board}",
            self.deps.coverage.level,
            notes = self.notes_text(12),
            board = self.board_text(15),
        );
        let spec = self.spec(
            "data_analyst",
            "Data analyst".into(),
            Phase::Data,
            tools,
            task,
            self.turns(u32::MAX),
        );
        let o = run_agent(spec, &self.rt).await;
        self.absorb(&o);
        format!("{:?}: {}", o.status, truncate(&o.summary, 300))
    }

    /// The `data_event_scan` result, run once per run (on first use, so a run that skips the data
    /// phase still gets it): every agent starts from the same list, whatever queries it would have
    /// thought of. `None` when there is no scan tool.
    async fn event_scan(&mut self, phase: Phase) -> Option<String> {
        if let Some(s) = &self.scan {
            return Some(s.clone());
        }
        let tool = self.deps.data.as_ref()?.get("data_event_scan")?;
        let ctx = ToolCtx {
            run: self.rt.run.clone(),
            agent_id: "engine".into(),
            phase,
        };
        // Through `run_tool`, so cancelling the run does not wait for the scan to finish.
        let text = match run_tool(tool, &ctx, serde_json::json!({})).await {
            Ok(out) => truncate(&out.text_content(), 12_000),
            Err(e) => format!("not available: {e}"),
        };
        self.scan = Some(text.clone());
        Some(text)
    }

    /// The scan as a task section for the strategist and the judge, empty without one.
    async fn scan_section(&mut self, phase: Phase) -> String {
        match self.event_scan(phase).await {
            Some(s) => format!(
                "\n\nEvent scan (computed from the data; a bug's size comes from its row):\n{s}"
            ),
            None => String::new(),
        }
    }

    fn shoppers(&self) -> Vec<ShopperProfile> {
        let recorded = self.board.shoppers();
        let list = if !recorded.is_empty() {
            recorded
        } else if !self.deps.profile.shoppers.is_empty() {
            self.deps.profile.shoppers.clone()
        } else {
            default_shoppers()
        };
        list.into_iter().take(self.cfg.tasters).collect()
    }

    async fn taste(&mut self) -> String {
        if self.deps.browser.is_none() {
            return "skipped: no browser".into();
        }
        if self.cfg.tasters == 0 {
            return "skipped: 0 tasters requested".into();
        }
        let shoppers = self.shoppers();
        // Heuristic segments for shoppers so their findings can target them.
        let bb = self.rt.run.blackboard.clone();
        let existing = bb.snapshot().segments;
        for seg in shoppers.iter().flat_map(|s| s.segments.iter()) {
            if seg.contains(':')
                && !existing.iter().any(|x| &x.id == seg)
                && bb.snapshot().segments.iter().all(|x| &x.id != seg)
            {
                bb.upsert_segment(Segment {
                    id: seg.clone(),
                    taxonomy: if seg.starts_with("persona:") {
                        Taxonomy::Persona
                    } else if seg.starts_with("flow:") {
                        Taxonomy::Flow
                    } else {
                        Taxonomy::Dimension
                    },
                    label: seg.split(':').nth(1).unwrap_or(seg).replace('_', " "),
                    description: "Represented by a synthetic shopper (not sized on data).".into(),
                    definition: None,
                    size: None,
                    metrics: BTreeMap::new(),
                    deltas_vs_overall: BTreeMap::new(),
                    z_score: None,
                    source: SegmentSource::Heuristic,
                    falsifier: None,
                    notes: String::new(),
                });
            }
        }
        let notes = self.notes_text(10);
        let n = shoppers.len();
        let this = &*self;
        let outcomes: Vec<Option<AgentOutcome>> =
            futures::stream::iter(shoppers.into_iter().enumerate())
                .map(|(i, s)| this.taster(i, s, notes.clone()))
                .buffer_unordered(self.cfg.max_parallel.max(1))
                .collect()
                .await;
        let (mut done, mut stopped, mut unfinished) = (0, 0, 0);
        for o in outcomes.iter().flatten() {
            self.absorb(o);
            match o.status {
                OutcomeStatus::Refused => stopped += 1,
                // Stopped talking mid-walk: not a completed visit, whatever it recorded.
                OutcomeStatus::EndedWithoutFinish => unfinished += 1,
                s if s.is_success() => done += 1,
                _ => {}
            }
        }
        let mut summary = format!("{done}/{n} synthetic shoppers completed");
        if stopped > 0 {
            summary.push_str(&format!(", {stopped} stopped by the provider"));
        }
        if unfinished > 0 {
            summary.push_str(&format!(", {unfinished} ended without finish"));
        }
        summary
    }

    async fn taster(
        &self,
        index: usize,
        shopper: ShopperProfile,
        notes: String,
    ) -> Option<AgentOutcome> {
        let label = format!("taster-{}", index + 1);
        let Some(toolset) = self.open_toolset(&label).await else {
            self.rt.run.blackboard.add_coverage(CoverageEntry {
                area: format!("taste: {}", shopper.label),
                status: CoverageStatus::Skipped,
                conclusion: "browser session could not start".into(),
                number: None,
                created_by: "engine".into(),
            });
            return None;
        };
        let board = self.board.registry();
        let tools = merge(&[
            &keep(&toolset.tools, |s| !is_draft_tool(s)),
            &self.deps.knowledge,
            &board,
        ]);
        let context = if shopper.context.is_empty() {
            "-".to_string()
        } else {
            shopper
                .context
                .iter()
                .map(|(k, v)| format!("{k}: {v}"))
                .collect::<Vec<_>>()
                .join("; ")
        };
        let task = format!(
            "Phase: taste. You are synthetic shopper `{id}`.\n\n- Label: {label}\n- Device: {device}\n- Traits: {traits}\n\
             - Segments (use these ids in findings): {segments}\n- Context: {context}\n- Mission: {mission}\n\
             - Entry URL: {url}\n- Findings cap: {cap}\n\nVerified context and plan from earlier phases:\n{notes}",
            id = shopper.id,
            label = shopper.label,
            device = shopper.device,
            traits = if shopper.traits.is_empty() {
                "-".into()
            } else {
                shopper.traits.join(", ")
            },
            segments = if shopper.segments.is_empty() {
                "-".into()
            } else {
                shopper.segments.join(", ")
            },
            mission = shopper.mission,
            url = self.entry_url(),
            cap = self.board.config.taster_findings_cap,
        );
        let name = format!("Taster · {} · {}", shopper.label, shopper.device);
        let spec = self.spec("taster", name, Phase::Taste, tools, task, self.turns(40));
        let o = run_agent(spec, &self.rt).await;
        toolset.close().await;
        // A shopper whose findings are missing, not absent: say so in the coverage ledger.
        let paths = &self.rt.run.paths;
        let transcript = paths.relative(
            &paths
                .transcripts_dir()
                .join(format!("{}.jsonl", o.agent_id)),
        );
        let skipped = match o.status {
            OutcomeStatus::Refused => Some(format!(
                "provider stopped this shopper after {} turn(s) (a refusal or safety stop); \
                 its last tool calls were not run. Transcript: {transcript}",
                o.turns
            )),
            OutcomeStatus::EndedWithoutFinish if !self.recorded_anything(&o.agent_id) => {
                Some(format!(
                    "this shopper ended without calling `finish` after {} turn(s) and recorded \
                     nothing. Transcript: {transcript}",
                    o.turns
                ))
            }
            _ => None,
        };
        if let Some(conclusion) = skipped {
            self.rt.run.blackboard.add_coverage(CoverageEntry {
                area: format!("taste: {}", shopper.label),
                status: CoverageStatus::Skipped,
                conclusion,
                number: None,
                created_by: "engine".into(),
            });
        }
        Some(o)
    }

    /// Did `agent_id` record an observation or a coverage entry on the board?
    fn recorded_anything(&self, agent_id: &str) -> bool {
        let state = self.rt.run.blackboard.snapshot();
        state.observations.iter().any(|o| o.created_by == agent_id)
            || state.coverage.iter().any(|c| c.created_by == agent_id)
    }

    async fn hypothesize(&mut self) -> String {
        let board = self.board.registry();
        let tools = merge(&[
            &self.deps.knowledge,
            &self.general_profile_tools(),
            &self.data_read(),
            &board,
        ]);
        let state = self.rt.run.blackboard.snapshot();
        if state.observations.is_empty()
            && state.segments.is_empty()
            && state.gap.is_none()
            && state.notes.is_empty()
        {
            self.rt
                .run
                .events
                .warn("hypothesize: the board is empty; the strategist works from heuristics only");
        }
        let scan = self.scan_section(Phase::Hypothesize).await;
        let task = format!(
            "Phase: hypothesize. Turn the board into 3–7 typed, segment-targeted, sized, falsifiable hypotheses \
             (bugs and measurement issues typed as such). At most {cap} will be highlighted; the rest is backlog.\n\n\
             Notes (verified rules, what exists, plans):\n{notes}{scan}\n\nBoard:\n{board}",
            cap = self.highlight_cap(),
            notes = self.notes_text(20),
            board = self.board_text(40),
        );
        let spec = self.spec(
            "strategist",
            "Strategist".into(),
            Phase::Hypothesize,
            tools,
            task,
            self.turns(u32::MAX),
        );
        let o = run_agent(spec, &self.rt).await;
        self.absorb(&o);
        let n = self.rt.run.blackboard.snapshot().hypotheses.len();
        format!("{n} hypotheses on the board ({:?})", o.status)
    }

    async fn judge(&mut self) -> String {
        let state = self.rt.run.blackboard.snapshot();
        let pending: Vec<&Hypothesis> = state
            .hypotheses
            .iter()
            .filter(|h| {
                matches!(
                    h.status,
                    HypothesisStatus::Candidate | HypothesisStatus::NeedsRevision
                )
            })
            .collect();
        if pending.is_empty() {
            return "skipped: no candidate hypotheses".into();
        }
        let board = self.board.registry();
        let tools = merge(&[&board, &self.deps.knowledge, &self.data_read()]);
        let list: Vec<String> = pending
            .iter()
            .map(|h| format!("- {}", hypothesis_line(h)))
            .collect();
        let scan = self.scan_section(Phase::Judge).await;
        let task = format!(
            "Phase: judge. Give an independent verdict on each of these hypotheses (read each in full with \
             read_board ids first):\n{}\n\nRuler, gap and evidence:\n{}{scan}",
            list.join("\n"),
            self.board_text(25),
        );
        let spec = self.spec(
            "judge",
            "Judge".into(),
            Phase::Judge,
            tools,
            task,
            self.turns(u32::MAX),
        );
        let o = run_agent(spec, &self.rt).await;
        self.absorb(&o);
        self.apply_ranking();
        let state = self.rt.run.blackboard.snapshot();
        let count = |s: HypothesisStatus| state.hypotheses.iter().filter(|h| h.status == s).count();
        format!(
            "{} accepted · {} revise · {} rejected · {} unjudged",
            count(HypothesisStatus::Accepted),
            count(HypothesisStatus::NeedsRevision),
            count(HypothesisStatus::Rejected),
            count(HypothesisStatus::Candidate)
        )
    }

    fn top_accepted(&self) -> Vec<Hypothesis> {
        self.ranked()
            .into_iter()
            .filter(|h| {
                h.status == HypothesisStatus::Accepted
                    && !matches!(h.kind, HypothesisKind::Bug | HypothesisKind::Measurement)
            })
            .take(self.cfg.top_k)
            .collect()
    }

    fn hypothesis_brief(&self, h: &Hypothesis) -> String {
        let state = self.rt.run.blackboard.snapshot();
        let mut s = serde_json::to_string_pretty(h).unwrap_or_default();
        let ev: Vec<String> = h
            .evidence
            .iter()
            .filter_map(|id| {
                state
                    .evidence
                    .iter()
                    .find(|e| &e.id == id)
                    .map(|e| format!("- {id}: {}", e.summary))
                    .or_else(|| {
                        state.observations.iter().find(|o| &o.id == id).map(|o| {
                            format!("- {id}: {} — {}", o.title, truncate(&o.observed, 300))
                        })
                    })
            })
            .collect();
        if !ev.is_empty() {
            let _ = write!(s, "\n\nEvidence:\n{}", ev.join("\n"));
        }
        s
    }

    async fn prototype(&mut self) -> String {
        let targets = self.top_accepted();
        if targets.is_empty() {
            return "skipped: no accepted experience/strategy/lever/loss hypotheses".into();
        }
        let mut proto = keep(&self.deps.profile_tools, |s| s.category == "prototype");
        if proto.is_empty() {
            proto.register(crate::prototype::write_prototype_file_tool());
        }
        let board = self.board.registry();
        let tools = merge(&[&board, &self.deps.knowledge, &proto]);
        let ladder = if self.deps.profile.ladder.is_empty() {
            "config → theme → component → function → platform".to_string()
        } else {
            self.deps.profile.ladder.join(" → ")
        };
        let this = &*self;
        let n = targets.len();
        let outcomes: Vec<AgentOutcome> = futures::stream::iter(targets)
            .map(|h| {
                let task = format!(
                    "Phase: prototype. Build the prototype for {id}. Implementation ladder: {ladder}. Entry URL: {url}.\n\nHypothesis:\n{brief}\n\nVerified context:\n{notes}",
                    id = h.id,
                    url = this.entry_url(),
                    brief = this.hypothesis_brief(&h),
                    notes = this.notes_text(8),
                );
                let spec = this.spec("prototyper", format!("Prototyper · {}", h.id), Phase::Prototype, tools.clone(), task, this.turns(20));
                async move { run_agent(spec, &this.rt).await }
            })
            .buffer_unordered(self.cfg.max_parallel.max(1))
            .collect()
            .await;
        for o in &outcomes {
            self.absorb(o);
        }
        let with = self
            .rt
            .run
            .blackboard
            .snapshot()
            .hypotheses
            .iter()
            .filter(|h| h.prototype.is_some())
            .count();
        format!("{with} hypotheses with prototypes ({n} attempted)")
    }

    async fn draft(&mut self) -> String {
        if self.deps.browser.is_none() {
            return "skipped: no browser".into();
        }
        let targets: Vec<Hypothesis> = self
            .top_accepted()
            .into_iter()
            .filter(|h| h.prototype.is_some())
            .collect();
        if targets.is_empty() {
            return "skipped: no prototypes to draft".into();
        }
        let this = &*self;
        let n = targets.len();
        let outcomes: Vec<Option<AgentOutcome>> = futures::stream::iter(targets)
            .map(|h| this.drafter(h))
            .buffer_unordered(self.cfg.max_parallel.max(1))
            .collect()
            .await;
        let mut ran = 0;
        for o in outcomes.iter().flatten() {
            self.absorb(o);
            ran += 1;
        }
        if ran == 0 {
            return "skipped: the browser toolset has no draft tools".into();
        }
        let applied = self
            .rt
            .run
            .blackboard
            .snapshot()
            .hypotheses
            .iter()
            .filter(|h| h.draft.as_ref().map(|d| d.applied).unwrap_or(false))
            .count();
        format!("{applied} drafts applied ({ran}/{n} drafters ran)")
    }

    async fn drafter(&self, h: Hypothesis) -> Option<AgentOutcome> {
        let toolset = self.open_toolset(&format!("draft-{}", h.id)).await?;
        if !toolset.tools.specs().iter().any(is_draft_tool) {
            toolset.close().await;
            return None;
        }
        let board = self.board.registry();
        let tools = merge(&[&toolset.tools, &board]);
        let mut files = String::new();
        if let Some(p) = &h.prototype {
            for f in &p.files {
                let path = self.rt.run.paths.root.join(f);
                if let Ok(content) = std::fs::read_to_string(&path) {
                    let _ = write!(files, "\n--- {f} ---\n{}\n", truncate(&content, 6000));
                }
            }
        }
        let task = format!(
            "Phase: draft. Apply the prototype of {id} in the browser and capture before/after screenshots.\n\
             Entry URL: {url}\n\nHypothesis:\n{brief}\n\nPrototype files:{files}",
            id = h.id,
            url = self.entry_url(),
            brief = self.hypothesis_brief(&h),
            files = if files.is_empty() {
                " (none readable)".into()
            } else {
                files
            },
        );
        let spec = self.spec(
            "drafter",
            format!("Drafter · {}", h.id),
            Phase::Draft,
            tools,
            task,
            self.turns(20),
        );
        let o = run_agent(spec, &self.rt).await;
        toolset.close().await;
        Some(o)
    }

    async fn reporter(&mut self) -> String {
        let ranked = self.ranked();
        let recommended = pick_recommended(&ranked);
        let board = self.board.registry();
        let tools = keep(&board, |s| {
            s.read_only || s.name == "add_note" || s.name == "finish"
        });
        let lines: Vec<String> = ranked
            .iter()
            .map(|h| {
                format!(
                    "{}. {}",
                    h.priority.as_ref().map(|p| p.rank).unwrap_or(0),
                    hypothesis_line(h)
                )
            })
            .collect();
        let task = format!(
            "Phase: report. Write the executive summary.\n\nRecommended (computed by the harness): {rec}\n\
             Highlight at most {cap} items.\n\nRanking:\n{ranking}\n\nBoard:\n{board}",
            rec = recommended
                .as_deref()
                .unwrap_or("none (no accepted hypothesis)"),
            cap = self.highlight_cap(),
            ranking = if lines.is_empty() {
                "(no hypotheses)".into()
            } else {
                lines.join("\n")
            },
            board = self.board_text(20),
        );
        let spec = self.spec(
            "reporter",
            "Reporter".into(),
            Phase::Report,
            tools,
            task,
            self.turns(8),
        );
        let o = run_agent(spec, &self.rt).await;
        self.absorb(&o);
        let s = format!("{:?}", o.status);
        self.reporter = Some(o);
        s
    }
}
