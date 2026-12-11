//! Deterministic fixture run for tests, docs and demos: a believable discovery run
//! (recon → data → three parallel tasters → hypothesize → judge → prototype → report)
//! built programmatically from core types.
//!
//! * [`sample_script`] — `(delay_ms, event)` pairs; the demo example replays them live.
//! * [`sample_events`] — the same run as timestamped [`EventEnvelope`]s (fixed base time).
//! * [`sample_state`] / [`sample_report`] / [`hypothesis`] — convenience builders.

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, TimeZone, Utc};
use discovery_core::{
    Artifact, ChangeCategory, ChangeSpec, CheckStatus, Contribution, ContributionKind,
    CoverageEntry, CoverageStatus, DataCoverage, DataLevel, Direction, DraftResult, Effort,
    Evidence, EvidenceConfidence, EvidenceKind, GapAccount, Hypothesis, HypothesisKind,
    HypothesisStatement, HypothesisStatus, JudgeChecks, Judgement, KpiDefinition, KpiTarget,
    MeasurementCheck, MeasurementRuler, Observation, ObservationBasis, ObservationKind, Phase,
    Priority, PrototypeKind, PrototypeRef, Range3, Report, RunInfo, RunStatus, SCHEMA_VERSION,
    Segment, SegmentSize, SegmentSource, Severity, Sizing, SizingLabel, TargetContext, Taxonomy,
    Usage, ValidationDesign, ValidationPlan, Verdict,
    event::{AgentInfo, AgentStatus, EventEnvelope, LogLevel, RunEvent},
};
use serde_json::{Value, json};

use crate::state::RunState;

/// Fixed start of the fixture run.
pub fn base_time() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 28, 10, 0, 0)
        .single()
        .expect("valid date")
}

pub const REPORT_PATH: &str = ".discovery/runs/20261128-100000-www-store-com/report.json";

// --------------------------------------------------------------------------- builders

pub fn target() -> TargetContext {
    let mut t = TargetContext::from_input("https://www.store.com");
    t.attributes.insert("platform".into(), json!("vtex"));
    t.attributes.insert("currency".into(), json!("BRL"));
    t
}

pub fn run_info(status: RunStatus) -> RunInfo {
    RunInfo {
        id: "20261128-100000-www-store-com".into(),
        started_at: base_time(),
        finished_at: None,
        harness_version: "0.1.0".into(),
        profile: "commerce".into(),
        goal: Some("Raise mobile checkout conversion".into()),
        model: "anthropic/claude-opus-5-5".into(),
        phases: vec![
            Phase::Recon,
            Phase::Data,
            Phase::Taste,
            Phase::Hypothesize,
            Phase::Judge,
            Phase::Prototype,
            Phase::Draft,
            Phase::Report,
        ],
        status,
        usage: Usage::default(),
        phase_stats: vec![],
    }
}

fn sample_checks() -> JudgeChecks {
    JudgeChecks {
        evidence_backed: true,
        segment_specific: true,
        sized: true,
        falsifiable: true,
        replicated: true,
        not_already_present: true,
        no_unverified_rules: true,
        correctly_typed: true,
        measurement_sound: true,
        non_duplicate: true,
        extra: BTreeMap::new(),
    }
}

/// A complete, unjudged candidate hypothesis with a measured-ceiling sizing around `central`
/// orders per month. Handy for tests.
pub fn hypothesis(id: &str, title: &str, central: f64) -> Hypothesis {
    Hypothesis {
        id: id.into(),
        kind: HypothesisKind::Experience,
        title: title.into(),
        statement: HypothesisStatement {
            if_we: format!("we apply the change described by {id}"),
            then: "step completion rises for the targeted segment".into(),
            because: "see evidence".into(),
            for_whom: "mobile shoppers".into(),
        },
        falsifier: "no lift vs. the placebo segment after two weeks".into(),
        category: ChangeCategory::FrictionRemoval,
        segments: vec!["device:mobile".into()],
        segment_path: Some("mobile".into()),
        journey_step: Some("shipping".into()),
        change: ChangeSpec {
            summary: title.into(),
            details: String::new(),
            current_state: String::new(),
            surfaces: vec![],
            level: None,
            owner: None,
            implementation_hints: vec![],
            cost: Effort::M,
        },
        sizing: Some(Sizing {
            unit: "orders".into(),
            per_month: Range3 {
                low: central * 0.5,
                central,
                high: central * 1.5,
            },
            value_per_month: None,
            currency: None,
            pct_of_revenue: None,
            label: SizingLabel::Ceiling,
            transferred_from: None,
            reference: "best sibling segment".into(),
            arithmetic: format!("eligible × gap = {central} orders/month"),
            break_even_lift: None,
            eligible_per_month: None,
        }),
        validation: None,
        evidence: vec![],
        judgement: None,
        priority: None,
        prototype: None,
        draft: None,
        review: None,
        status: HypothesisStatus::Candidate,
        references: vec![],
        related: vec![],
        tags: vec![],
        created_by: "strategist".into(),
    }
}

fn evidence(
    id: &str,
    kind: EvidenceKind,
    summary: &str,
    source: &str,
    created_by: &str,
) -> Evidence {
    Evidence {
        id: id.into(),
        kind,
        summary: summary.into(),
        source: source.into(),
        confidence: EvidenceConfidence::VerifiedFirsthand,
        window: Some("2026-10-29..2026-11-27".into()),
        replicated_in: None,
        path: None,
        query: None,
        data: None,
        url: None,
        created_by: created_by.into(),
        created_at: base_time(),
    }
}

#[allow(clippy::too_many_arguments)]
fn observation(
    id: &str,
    kind: ObservationKind,
    title: &str,
    observed: &str,
    inferred: &str,
    segs: &[&str],
    step: &str,
    severity: Severity,
    ev: &[&str],
    by: &str,
) -> Observation {
    // The fixture run used a model that views screenshots (ADR 0021).
    let basis = (kind == ObservationKind::Experience).then_some(ObservationBasis::Visual);
    Observation {
        id: id.into(),
        kind,
        title: title.into(),
        observed: observed.into(),
        inferred: inferred.into(),
        segments: segs.iter().map(|s| s.to_string()).collect(),
        journey_step: Some(step.into()),
        severity,
        confidence: 0.8,
        evidence: ev.iter().map(|s| s.to_string()).collect(),
        metrics: BTreeMap::new(),
        basis,
        created_by: by.into(),
    }
}

fn segment(
    id: &str,
    tax: Taxonomy,
    label: &str,
    count: u64,
    share: f64,
    z: Option<f64>,
) -> Segment {
    Segment {
        id: id.into(),
        taxonomy: tax,
        label: label.into(),
        description: String::new(),
        definition: None,
        size: Some(SegmentSize { count, share }),
        metrics: BTreeMap::from([("conversion_rate".to_string(), 0.021)]),
        deltas_vs_overall: BTreeMap::new(),
        z_score: z,
        source: SegmentSource::Rule,
        falsifier: None,
        notes: String::new(),
    }
}

fn contribution(
    label: &str,
    kind: ContributionKind,
    seg: Option<&str>,
    value: f64,
    share: f64,
) -> Contribution {
    Contribution {
        label: label.into(),
        kind,
        segment: seg.map(String::from),
        value,
        share,
        evidence: vec![],
    }
}

pub fn sample_ruler() -> MeasurementRuler {
    MeasurementRuler {
        kpis: vec![
            KpiDefinition {
                key: "conversion_rate".into(),
                label: "Conversion rate".into(),
                numerator: "paid orders (order_group_id, is_paid)".into(),
                denominator: "unique visitors of record".into(),
                unit: "user".into(),
                window: "2026-10-29..2026-11-27 (30d)".into(),
                sources: vec!["duckdb".into()],
                value: Some(0.0213),
                notes: String::new(),
            },
            KpiDefinition {
                key: "checkout_completion".into(),
                label: "Checkout completion".into(),
                numerator: "paid orders".into(),
                denominator: "checkout sessions".into(),
                unit: "checkout_session".into(),
                window: "2026-10-29..2026-11-27 (30d)".into(),
                sources: vec!["duckdb".into()],
                value: Some(0.412),
                notes: String::new(),
            },
        ],
        checks: vec![
            MeasurementCheck {
                id: "purchase_event".into(),
                label: "purchase event fires for redirect payments".into(),
                status: CheckStatus::Warn,
                detail: "3% of paid orders have no purchase event".into(),
            },
            MeasurementCheck {
                id: "mixed_splits".into(),
                label: "no mixed traffic splits in window".into(),
                status: CheckStatus::Pass,
                detail: String::new(),
            },
            MeasurementCheck {
                id: "view_cart".into(),
                label: "view_cart not fired by minicart".into(),
                status: CheckStatus::Pass,
                detail: String::new(),
            },
        ],
        verdicts_blocked: false,
        notes: String::new(),
    }
}

pub fn sample_gap() -> GapAccount {
    GapAccount {
        kpi: "conversion_rate".into(),
        unit: "orders/month".into(),
        reference: "desktop returning users".into(),
        total: 412.0,
        contributions: vec![
            contribution(
                "Postal-code lookup error (pickup, mobile Safari)",
                ContributionKind::Bug,
                Some("flow:pickup"),
                128.0,
                0.31,
            ),
            contribution(
                "Promo hunters on mobile",
                ContributionKind::Segment,
                Some("persona:promo_hunter"),
                99.0,
                0.24,
            ),
            contribution(
                "Returning mobile users at identification",
                ContributionKind::Segment,
                Some("visitor:returning"),
                62.0,
                0.15,
            ),
            contribution(
                "Payment step: redirect methods",
                ContributionKind::Step,
                None,
                45.0,
                0.11,
            ),
            contribution(
                "Purchase event misfires",
                ContributionKind::Measurement,
                None,
                16.0,
                0.04,
            ),
            contribution(
                "No cause found",
                ContributionKind::Unexplained,
                None,
                62.0,
                0.15,
            ),
        ],
        arithmetic: "128 + 99 + 62 + 45 + 16 + 62 = 412 orders/month".into(),
        notes: String::new(),
    }
}

struct HypSpec {
    id: &'static str,
    kind: HypothesisKind,
    title: &'static str,
    if_we: &'static str,
    then: &'static str,
    because: &'static str,
    for_whom: &'static str,
    falsifier: &'static str,
    category: ChangeCategory,
    segments: &'static [&'static str],
    path: &'static str,
    step: &'static str,
    cost: Effort,
    size: (f64, f64, f64),
    label: SizingLabel,
    arithmetic: &'static str,
    reference: &'static str,
    evidence: &'static [&'static str],
}

fn hyp_specs() -> Vec<HypSpec> {
    vec![
        HypSpec {
            id: "H-001",
            kind: HypothesisKind::Bug,
            title: "Postal-code lookup throws on pickup (mobile Safari)",
            if_we: "we fix the CEP lookup call that throws on mobile Safari when pickup is selected",
            then: "pickup sessions reach payment at the desktop rate",
            because: "E-004 shows 31% of pickup sessions on iOS error out at shipping; E-005 shows the same error in the console",
            for_whom: "pickup shoppers on iOS Safari",
            falsifier: "pickup shipping→payment completion on iOS stays below desktop after the fix",
            category: ChangeCategory::BugFix,
            segments: &["flow:pickup", "device:mobile"],
            path: "mobile > pickup > iOS Safari",
            step: "shipping",
            cost: Effort::S,
            size: (90.0, 128.0, 150.0),
            label: SizingLabel::Measured,
            arithmetic: "affected sessions 1,840/mo × (paid rate unaffected 0.31 − affected 0.24) = 128 orders/mo",
            reference: "same flow, unaffected browsers",
            evidence: &["E-004", "E-005", "O-002"],
        },
        HypSpec {
            id: "H-002",
            kind: HypothesisKind::Experience,
            title: "Open the coupon field by default for promo hunters on mobile",
            if_we: "we show the coupon field expanded (not behind a link) on the mobile cart for promo-driven sessions",
            then: "promo hunters stop leaving to search for codes and complete the cart",
            because: "O-003: the coupon field is collapsed behind a link; E-003 shows promo-hunter sessions leaving to a coupon site",
            for_whom: "promo hunters on mobile",
            falsifier: "cart→identification completion for promo hunters does not move; coupon-field interaction below 10%",
            category: ChangeCategory::FormOptimization,
            segments: &["persona:promo_hunter", "device:mobile"],
            path: "mobile > promo hunter > cart",
            step: "cart",
            cost: Effort::S,
            size: (140.0, 260.0, 410.0),
            label: SizingLabel::Ceiling,
            arithmetic: "promo-hunter mobile carts 5,200/mo × completion gap 0.05 = 260 orders/mo (ceiling)",
            reference: "promo hunters on desktop",
            evidence: &["E-003", "O-003"],
        },
        HypSpec {
            id: "H-003",
            kind: HypothesisKind::Loss,
            title: "Show shipping cost before identification for returning mobile users",
            if_we: "we surface the shipping estimate on the cart before asking returning mobile users to identify",
            then: "identification→shipping completion rises for returning mobile users",
            because: "O-004: returning mobile users abandon at identification when the total is unknown (E-006, E-007); desktop sees the estimate earlier",
            for_whom: "returning visitors on mobile",
            falsifier: "identification completion for returning mobile users does not move vs. the holdout in 14 days",
            category: ChangeCategory::UiChange,
            segments: &["visitor:returning", "device:mobile"],
            path: "mobile > returning > cart",
            step: "identification",
            cost: Effort::M,
            size: (410.0, 880.0, 1200.0),
            label: SizingLabel::Estimate,
            arithmetic: "returning mobile checkout sessions 9,600/mo × (desktop completion 0.46 − mobile 0.37) = 864 ≈ 880 orders/mo",
            reference: "returning desktop users",
            evidence: &["E-006", "E-007", "O-004"],
        },
        HypSpec {
            id: "H-004",
            kind: HypothesisKind::Strategy,
            title: "Express pay button on the cart for returning users",
            if_we: "we add the wallet express-pay button above the cart summary",
            then: "returning users skip identification and shipping entry",
            because: "transferred from a comparable store where express pay lifted completion; not yet observed here",
            for_whom: "returning visitors with a saved wallet",
            falsifier: "wallet usage below 4% of returning sessions after two weeks",
            category: ChangeCategory::NewFeature,
            segments: &["visitor:returning"],
            path: "returning > cart",
            step: "cart",
            cost: Effort::L,
            size: (80.0, 150.0, 300.0),
            label: SizingLabel::Transferred,
            arithmetic: "returning sessions 14,000/mo × wallet share 0.04 × lift 0.27 = 150 orders/mo",
            reference: "transferred from store B",
            evidence: &["E-008"],
        },
        HypSpec {
            id: "H-005",
            kind: HypothesisKind::Lever,
            title: "Lower the free-shipping threshold to R$ 199",
            if_we: "we lower the free-shipping threshold from R$ 249 to R$ 199",
            then: "carts between 199 and 249 convert more often",
            because: "ticket band R$ 199–249 shows the steepest drop at shipping",
            for_whom: "carts between R$ 199 and R$ 249",
            falsifier: "lift below the break-even of 6.4%",
            category: ChangeCategory::PricingPromo,
            segments: &["band:199-249"],
            path: "band R$199–249",
            step: "shipping",
            cost: Effort::S,
            size: (30.0, 120.0, 400.0),
            label: SizingLabel::Ceiling,
            arithmetic: "eligible carts 2,100/mo × threshold gap 0.057 = 120 orders/mo (ceiling)",
            reference: "carts above the threshold",
            evidence: &["E-009"],
        },
        HypSpec {
            id: "H-006",
            kind: HypothesisKind::Measurement,
            title: "Purchase event does not fire on redirect payments",
            if_we: "we fire purchase from the order-confirmation page instead of the payment callback",
            then: "reported conversion matches paid orders",
            because: "E-010: 3% of paid orders have no purchase event, all via redirect payments",
            for_whom: "redirect-payment shoppers",
            falsifier: "event/order reconciliation stays below 100% after the fix",
            category: ChangeCategory::Instrumentation,
            segments: &["payment:redirect"],
            path: "payment > redirect",
            step: "confirmation",
            cost: Effort::S,
            size: (12.0, 16.0, 20.0),
            label: SizingLabel::Measured,
            arithmetic: "paid orders without event 16/mo",
            reference: "paid orders in the order table",
            evidence: &["E-010"],
        },
    ]
}

fn build_hypothesis(spec: &HypSpec) -> Hypothesis {
    let mut h = hypothesis(spec.id, spec.title, spec.size.1);
    h.kind = spec.kind;
    h.statement = HypothesisStatement {
        if_we: spec.if_we.into(),
        then: spec.then.into(),
        because: spec.because.into(),
        for_whom: spec.for_whom.into(),
    };
    h.falsifier = spec.falsifier.into();
    h.category = spec.category.clone();
    h.segments = spec.segments.iter().map(|s| s.to_string()).collect();
    h.segment_path = Some(spec.path.into());
    h.journey_step = Some(spec.step.into());
    h.change = ChangeSpec {
        summary: spec.title.into(),
        details: "Applies to the targeted segment only; keep the current flow for everyone else."
            .into(),
        current_state: "Checked on the live target: the change does not exist today.".into(),
        surfaces: vec![format!("{} step", spec.step)],
        level: Some(
            if spec.cost == Effort::S {
                "config"
            } else {
                "component"
            }
            .into(),
        ),
        owner: Some("platform".into()),
        implementation_hints: vec!["Gate by segment so the control keeps today's behavior.".into()],
        cost: spec.cost,
    };
    h.sizing = Some(Sizing {
        unit: "orders".into(),
        per_month: Range3 {
            low: spec.size.0,
            central: spec.size.1,
            high: spec.size.2,
        },
        value_per_month: Some(Range3 {
            low: spec.size.0 * 310.0,
            central: spec.size.1 * 310.0,
            high: spec.size.2 * 310.0,
        }),
        currency: Some("BRL".into()),
        pct_of_revenue: Some(spec.size.1 / 4120.0 * 0.1),
        label: spec.label,
        transferred_from: (spec.label == SizingLabel::Transferred)
            .then(|| "store B (apparel)".to_string()),
        reference: spec.reference.into(),
        arithmetic: spec.arithmetic.into(),
        break_even_lift: (spec.kind == HypothesisKind::Lever).then_some(0.064),
        eligible_per_month: None,
    });
    h.validation = Some(ValidationPlan {
        design: match spec.kind {
            HypothesisKind::Bug | HypothesisKind::Measurement => ValidationDesign::ShipAndMonitor,
            _ => ValidationDesign::AbTest,
        },
        primary: KpiTarget {
            metric: format!("step_completion:{}", spec.step),
            direction: Direction::Increase,
            baseline: Some(0.37),
            segment: spec.segments.first().map(|s| s.to_string()),
        },
        guardrails: vec![
            KpiTarget {
                metric: "aov".into(),
                direction: Direction::Increase,
                baseline: Some(310.0),
                segment: None,
            },
            KpiTarget {
                metric: "payment_approval".into(),
                direction: Direction::Increase,
                baseline: Some(0.91),
                segment: None,
            },
        ],
        prediction: "+3–6 pp step completion for the targeted segment".into(),
        placebo_segment: Some("device:desktop".into()),
        audience: spec.for_whom.into(),
        min_detectable_effect: Some(0.03),
        sample_size_per_arm: Some(8400),
        est_duration_days: Some(14.0),
        notes: String::new(),
    });
    h.evidence = spec.evidence.iter().map(|s| s.to_string()).collect();
    h
}

/// The six hypotheses as the strategist records them (unjudged).
pub fn sample_candidates() -> Vec<Hypothesis> {
    hyp_specs().iter().map(build_hypothesis).collect()
}

/// The same hypotheses after the judge phase: verdicts, checks, critiques and ranks.
pub fn sample_judged() -> Vec<Hypothesis> {
    let mut out = Vec::new();
    for mut h in sample_candidates() {
        let (verdict, status, rank, critique) = match h.id.as_str() {
            "H-003" => (
                Verdict::Accept,
                HypothesisStatus::Accepted,
                Some(1),
                "Number repeats in the prior window; mechanism confirmed on 2 of 3 shoppers. Desktop estimate placement is a fair reference.",
            ),
            "H-002" => (
                Verdict::Accept,
                HypothesisStatus::Accepted,
                Some(2),
                "Ceiling sizing is honest about being an upper bound; interaction rate with the field is unmeasured.",
            ),
            "H-001" => (
                Verdict::Accept,
                HypothesisStatus::Accepted,
                Some(3),
                "Deterministic failure reproduced in the console; ship and monitor.",
            ),
            "H-006" => (
                Verdict::Accept,
                HypothesisStatus::Accepted,
                Some(4),
                "Instrumentation issue; fix before trusting any verdict on redirect payments.",
            ),
            "H-004" => (
                Verdict::Revise,
                HypothesisStatus::NeedsRevision,
                None,
                "Transferred effect not observed on this target; confirm wallet adoption before sizing.",
            ),
            _ => (
                Verdict::Reject,
                HypothesisStatus::Rejected,
                None,
                "Ceiling only; break-even lift 6.4% exceeds what the band gap supports.",
            ),
        };
        let mut checks = sample_checks();
        if verdict != Verdict::Accept {
            checks.replicated = false;
            checks.no_unverified_rules = false;
        }
        h.judgement = Some(Judgement {
            verdict,
            critique: critique.into(),
            checks,
            alternative_explanations: vec![
                "Seasonal traffic mix (Black Friday week) could explain part of the gap.".into(),
            ],
            judge: "judge".into(),
        });
        h.status = status;
        h.priority = rank.map(|r| Priority {
            rank: r,
            method: "central size per month".into(),
            rationale: "cost shown alongside, never dividing".into(),
        });
        out.push(h);
    }
    out
}

pub fn sample_report() -> Report {
    let mut hyps = sample_judged();
    if let Some(h) = hyps.iter_mut().find(|h| h.id == "H-003") {
        h.prototype = Some(PrototypeRef {
            kind: PrototypeKind::Css,
            files: vec![
                "prototypes/H-003/shipping-estimate.css".into(),
                "prototypes/H-003/recipe.md".into(),
            ],
            recipe: "Inject the estimate row into the cart summary for returning mobile sessions."
                .into(),
            provider: "builtin-web".into(),
        });
    }
    Report {
        schema_version: SCHEMA_VERSION.into(),
        run: run_info(RunStatus::Completed),
        target: target(),
        data_coverage: DataCoverage { level: DataLevel::Commerce, ..Default::default() },
        summary: "The biggest recoverable loss is returning mobile users abandoning at identification because the total is unknown. A pickup bug explains 31% of the gap and should be fixed first regardless of testing.".into(),
        recommended: Some("H-003".into()),
        measurement: sample_ruler(),
        gap: Some(sample_gap()),
        segments: vec![],
        observations: vec![],
        hypotheses: hyps,
        coverage: vec![],
        evidence: vec![],
        next_steps: vec!["Ship the CEP bug fix and monitor iOS pickup sessions.".into(), "Start the H-003 A/B test on returning mobile.".into()],
    }
}

// --------------------------------------------------------------------------- script

type Out = Vec<(u64, RunEvent)>;

/// A per-agent cursor on the shared absolute timeline (milliseconds from run start).
struct Track<'a> {
    t: u64,
    agent: &'static str,
    n: u32,
    out: &'a mut Out,
}

impl<'a> Track<'a> {
    fn new(out: &'a mut Out, agent: &'static str, t: u64) -> Self {
        Track {
            t,
            agent,
            n: 0,
            out,
        }
    }
    fn wait(&mut self, ms: u64) -> &mut Self {
        self.t += ms;
        self
    }
    fn emit(&mut self, e: RunEvent) -> &mut Self {
        self.out.push((self.t, e));
        self
    }
    fn status(&mut self, s: AgentStatus, detail: &str) -> &mut Self {
        let e = RunEvent::AgentStatus {
            agent_id: self.agent.into(),
            status: s,
            detail: detail.into(),
        };
        self.emit(e)
    }
    fn say(&mut self, text: &str) -> &mut Self {
        self.status(AgentStatus::Thinking, "");
        self.wait(4500);
        let e = RunEvent::AgentMessage {
            agent_id: self.agent.into(),
            text: text.into(),
        };
        self.emit(e)
    }
    /// Stream `text` as deltas of ~12 chars, then nothing else (the delta log is the message).
    fn stream(&mut self, text: &str) -> &mut Self {
        self.status(AgentStatus::Thinking, "");
        let chars: Vec<char> = text.chars().collect();
        for chunk in chars.chunks(12) {
            self.wait(120);
            let e = RunEvent::LlmDelta {
                agent_id: self.agent.into(),
                text: chunk.iter().collect(),
            };
            self.emit(e);
        }
        self
    }
    fn tool(
        &mut self,
        tool: &str,
        input: Value,
        dur_ms: u64,
        ok: bool,
        summary: &str,
    ) -> &mut Self {
        self.n += 1;
        let call_id = format!("{}-{}", self.agent, self.n);
        self.wait(3000);
        self.status(AgentStatus::Acting, tool);
        let e = RunEvent::ToolCallStarted {
            agent_id: self.agent.into(),
            call_id: call_id.clone(),
            tool: tool.into(),
            input,
        };
        self.emit(e);
        self.wait(dur_ms);
        let e = RunEvent::ToolCallFinished {
            agent_id: self.agent.into(),
            call_id,
            tool: tool.into(),
            ok,
            summary: summary.into(),
            duration_ms: dur_ms,
        };
        self.emit(e)
    }
    fn artifact(&mut self, a: Artifact) -> &mut Self {
        self.emit(RunEvent::ArtifactRecorded { artifact: a })
    }
    fn usage(&mut self, input: u64, output: u64, cost: f64) -> &mut Self {
        let e = RunEvent::Usage {
            agent_id: self.agent.into(),
            usage: Usage {
                llm_calls: 1,
                input_tokens: input,
                output_tokens: output,
                cost_usd: Some(cost),
                ..Default::default()
            },
        };
        self.emit(e)
    }
    fn log(&mut self, level: LogLevel, msg: &str) -> &mut Self {
        self.emit(RunEvent::Log {
            level,
            message: msg.into(),
        })
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn(
    out: &mut Out,
    t: u64,
    id: &str,
    parent: Option<&str>,
    role: &str,
    name: &str,
    phase: Phase,
    task: &str,
) {
    out.push((
        t,
        RunEvent::AgentSpawned {
            agent: AgentInfo {
                id: id.into(),
                parent: parent.map(String::from),
                role: role.into(),
                name: name.into(),
                phase,
                task: task.into(),
                model: "anthropic/claude-opus-5-5".into(),
            },
        },
    ));
}

fn phase_start(out: &mut Out, t: u64, p: Phase) {
    out.push((t, RunEvent::PhaseStarted { phase: p }));
}

fn phase_end(out: &mut Out, t: u64, p: Phase, summary: &str) {
    out.push((
        t,
        RunEvent::PhaseFinished {
            phase: p,
            summary: summary.into(),
        },
    ));
}

/// The whole demo run as `(delay_ms_since_previous_event, event)`. Total simulated time is
/// about four minutes.
pub fn sample_script() -> Vec<(u64, RunEvent)> {
    let mut abs: Out = Vec::new();
    let tgt = target();
    abs.push((
        0,
        RunEvent::RunStarted {
            run: run_info(RunStatus::Running),
            target: tgt,
        },
    ));
    abs.push((
        200,
        RunEvent::Log {
            level: LogLevel::Info,
            message: "profile commerce loaded · 3 data sources · browser ready".into(),
        },
    ));

    // ---- recon
    phase_start(&mut abs, 500, Phase::Recon);
    spawn(
        &mut abs,
        600,
        "recon",
        None,
        "recon",
        "Recon",
        Phase::Recon,
        "Map what exists on the target and what the data covers; plan the run.",
    );
    {
        let mut t = Track::new(&mut abs, "recon", 700);
        t.say("Starting with what already exists on the target and what the data covers.");
        t.tool(
            "knowledge_search",
            json!({"query": "checkout design heuristics"}),
            640,
            true,
            "4 packs matched",
        );
        t.tool(
            "data_catalog",
            json!({}),
            380,
            true,
            "3 tables · commerce level · 30d",
        );
        t.tool(
            "browser_navigate",
            json!({"url": "https://www.store.com"}),
            1850,
            true,
            "200 OK · Store",
        );
        t.tool("browser_snapshot", json!({}), 520, true, "212 elements");
        t.say("Pickup and promo flows exist; the coupon field sits behind a collapsed link. Plan: data first, then three shoppers.");
        t.usage(18_400, 1_200, 0.11);
        t.status(AgentStatus::Done, "plan ready");
        let end = t.t;
        phase_end(&mut abs, end + 100, Phase::Recon, "plan ready");
    }

    // ---- data
    let d0 = 9_400;
    phase_start(&mut abs, d0, Phase::Data);
    spawn(
        &mut abs,
        d0 + 100,
        "data_analyst",
        None,
        "data_analyst",
        "Data analyst",
        Phase::Data,
        "Write the ruler, cut segments, account for the gap as N missing conversions.",
    );
    let data_end;
    {
        let mut t = Track::new(&mut abs, "data_analyst", d0 + 200);
        t.stream("Fixing the ruler first: conversion = paid orders over unique visitors of record, 30 days.");
        t.tool("data_query", json!({"sql": "SELECT device, count(*) sessions, sum(is_paid) paid FROM sessions GROUP BY 1"}), 910, true, "3 rows");
        t.artifact(Artifact::Ruler(sample_ruler()));
        t.log(LogLevel::Warn, "purchase event missing for 3% of paid orders (redirect payments); verdicts on that path need care");
        t.tool(
            "data_query",
            json!({"sql": "SELECT checkout_step, count(*) FROM events GROUP BY 1"}),
            140,
            false,
            "column checkout_step not found",
        );
        t.tool(
            "data_query",
            json!({"sql": "SELECT step, count(*) FROM events GROUP BY 1"}),
            780,
            true,
            "7 rows",
        );
        t.tool(
            "data_segments",
            json!({"dimension": "device × visitor"}),
            1_420,
            true,
            "9 segments · 3 with |z| ≥ 1",
        );
        for s in [
            segment(
                "device:mobile",
                Taxonomy::Dimension,
                "Mobile",
                61_200,
                0.64,
                Some(-1.8),
            ),
            segment(
                "device:desktop",
                Taxonomy::Dimension,
                "Desktop",
                34_400,
                0.36,
                Some(1.6),
            ),
            segment(
                "visitor:new",
                Taxonomy::Dimension,
                "New visitors",
                58_100,
                0.61,
                None,
            ),
            segment(
                "visitor:returning",
                Taxonomy::Dimension,
                "Returning visitors",
                37_500,
                0.39,
                Some(-1.2),
            ),
            segment(
                "persona:promo_hunter",
                Taxonomy::Persona,
                "Promo hunter",
                11_900,
                0.12,
                Some(-1.5),
            ),
            segment(
                "persona:pickup_shopper",
                Taxonomy::Persona,
                "Pickup shopper",
                6_300,
                0.07,
                Some(-2.1),
            ),
            segment(
                "flow:pickup",
                Taxonomy::Flow,
                "Pickup flow",
                6_900,
                0.07,
                Some(-2.0),
            ),
            segment(
                "flow:high_value_cart",
                Taxonomy::Flow,
                "High-value cart",
                3_400,
                0.04,
                None,
            ),
            segment(
                "cluster:3",
                Taxonomy::Cluster,
                "Cluster 3 · long browse, late cart",
                8_800,
                0.09,
                Some(-1.1),
            ),
        ] {
            t.wait(60);
            t.artifact(Artifact::Segment(s));
        }
        t.artifact(Artifact::Evidence(evidence(
            "E-001",
            EvidenceKind::SqlQuery,
            "Mobile converts 18% worse than desktop (0.019 vs 0.023 paid/visitor)",
            "duckdb",
            "data_analyst",
        )));
        t.artifact(Artifact::Evidence(evidence(
            "E-002",
            EvidenceKind::Metric,
            "Gap vs desktop returning = 412 orders/month",
            "duckdb",
            "data_analyst",
        )));
        t.tool(
            "data_gap_account",
            json!({"kpi": "conversion_rate", "reference": "desktop returning"}),
            2_100,
            true,
            "N = 412 orders/mo · 6 contributions",
        );
        t.artifact(Artifact::Gap(sample_gap()));
        t.artifact(Artifact::Evidence(evidence(
            "E-004",
            EvidenceKind::SqlQuery,
            "31% of pickup sessions on iOS Safari error at shipping",
            "duckdb",
            "data_analyst",
        )));
        t.artifact(Artifact::Evidence(evidence(
            "E-006",
            EvidenceKind::SqlQuery,
            "Returning mobile completes identification 9 pp below desktop",
            "duckdb",
            "data_analyst",
        )));
        t.artifact(Artifact::Observation(observation(
            "O-001",
            ObservationKind::Data,
            "Mobile underperforms desktop at every step",
            "Mobile 0.019 vs desktop 0.023 paid/visitor (30d)",
            "Gap concentrates after cart",
            &["device:mobile"],
            "cart",
            Severity::Medium,
            &["E-001"],
            "data_analyst",
        )));
        t.artifact(Artifact::Observation(observation(
            "O-002",
            ObservationKind::Technical,
            "Pickup lookup errors on iOS Safari",
            "31% of pickup sessions on iOS end with a console error at shipping",
            "A deterministic bug, not a persuasion problem",
            &["flow:pickup", "device:mobile"],
            "shipping",
            Severity::Critical,
            &["E-004"],
            "data_analyst",
        )));
        t.artifact(Artifact::Observation(observation(
            "O-004",
            ObservationKind::Data,
            "Returning mobile drops at identification",
            "Completion 0.37 vs 0.46 on desktop; total unknown at this point",
            "Unknown total may drive the exit",
            &["visitor:returning", "device:mobile"],
            "identification",
            Severity::High,
            &["E-006"],
            "data_analyst",
        )));
        t.artifact(Artifact::Observation(observation(
            "O-005",
            ObservationKind::Measurement,
            "Purchase event misses redirect payments",
            "16 paid orders/mo without purchase event",
            "Reported conversion understates by ~3%",
            &["payment:redirect"],
            "confirmation",
            Severity::Medium,
            &["E-010"],
            "data_analyst",
        )));
        t.artifact(Artifact::Evidence(evidence(
            "E-010",
            EvidenceKind::SqlQuery,
            "3% of paid orders have no purchase event, all via redirect payments",
            "duckdb",
            "data_analyst",
        )));
        for (area, status, concl) in [
            (
                "device × step",
                CoverageStatus::Checked,
                "Mobile loses most at identification and shipping",
            ),
            (
                "payment step",
                CoverageStatus::NoIssue,
                "Approval rate in line across methods",
            ),
            (
                "browser × step",
                CoverageStatus::Checked,
                "iOS Safari outlier at shipping",
            ),
        ] {
            t.artifact(Artifact::Coverage(CoverageEntry {
                area: area.into(),
                status,
                conclusion: concl.into(),
                number: None,
                created_by: "data_analyst".into(),
            }));
        }
        t.say("Bug first: the pickup lookup explains 128 of the 412 missing orders. Segments account for most of the rest.");
        t.usage(96_200, 7_800, 0.74);
        t.status(AgentStatus::Done, "gap accounted: 85% explained");
        data_end = t.t;
    }
    phase_end(
        &mut abs,
        data_end + 100,
        Phase::Data,
        "N = 412 orders/mo · 85% explained",
    );

    // ---- taste (three shoppers in parallel)
    let s0 = data_end + 700;
    phase_start(&mut abs, s0, Phase::Taste);
    spawn(
        &mut abs,
        s0 + 100,
        "taster-1",
        None,
        "taster",
        "Taster · promo hunter · mobile",
        Phase::Taste,
        "Shop as a promo hunter on a phone: find a code, apply it, reach payment.",
    );
    spawn(
        &mut abs,
        s0 + 150,
        "taster-2",
        None,
        "taster",
        "Taster · returning · desktop",
        Phase::Taste,
        "Shop as a returning customer on desktop; note what slows a repeat purchase.",
    );
    spawn(
        &mut abs,
        s0 + 200,
        "taster-3",
        None,
        "taster",
        "Taster · pickup shopper · mobile",
        Phase::Taste,
        "Choose store pickup on a phone and try to finish checkout.",
    );
    {
        let mut t = Track::new(&mut abs, "taster-1", s0 + 300);
        t.say("Looking for a promo code the way a deal hunter would.");
        t.tool(
            "browser_navigate",
            json!({"url": "https://www.store.com/cart"}),
            1_300,
            true,
            "200 OK · Cart (2 items)",
        );
        t.tool("browser_snapshot", json!({}), 480, true, "148 elements");
        t.say("The coupon field is collapsed behind a small link under the summary; easy to miss on a phone.");
        t.tool(
            "browser_click",
            json!({"element": "link 'Have a coupon?'", "ref": "e41"}),
            620,
            true,
            "field expanded",
        );
        t.tool(
            "browser_screenshot",
            json!({"name": "E-014"}),
            540,
            true,
            "saved E-014",
        );
        t.artifact(Artifact::Evidence(evidence(
            "E-003",
            EvidenceKind::Screenshot,
            "Coupon field hidden behind 'Have a coupon?' link on mobile cart",
            "browser",
            "taster-1",
        )));
        t.tool(
            "record_observation",
            json!({"id": "O-003", "title": "Coupon field hidden on mobile"}),
            90,
            true,
            "O-003",
        );
        t.artifact(Artifact::Observation(observation(
            "O-003",
            ObservationKind::Experience,
            "Coupon field hidden on mobile cart",
            "Field collapsed behind a text link; promo hunters leave to a coupon site",
            "Visible field would keep them in the flow",
            &["persona:promo_hunter", "device:mobile"],
            "cart",
            Severity::High,
            &["E-003"],
            "taster-1",
        )));
        t.usage(61_000, 4_200, 0.46);
        t.status(AgentStatus::Done, "2 findings");
    }
    let t1_end;
    {
        let mut t = Track::new(&mut abs, "taster-2", s0 + 450);
        t.say("Returning customer, logged out: how fast can I repurchase?");
        t.tool(
            "browser_navigate",
            json!({"url": "https://www.store.com/checkout"}),
            1_700,
            true,
            "200 OK · Checkout",
        );
        t.tool("browser_snapshot", json!({}), 400, true, "176 elements");
        t.tool(
            "browser_click",
            json!({"element": "button 'Continue'", "ref": "e12"}),
            780,
            true,
            "identification step",
        );
        t.tool(
            "browser_screenshot",
            json!({"name": "E-007"}),
            500,
            true,
            "saved E-007",
        );
        t.artifact(Artifact::Evidence(evidence(
            "E-007",
            EvidenceKind::Screenshot,
            "Identification step shows no total or shipping estimate",
            "browser",
            "taster-2",
        )));
        t.say("On desktop the order summary shows the estimate from the cart; here the total is missing until shipping.");
        t.usage(52_300, 3_900, 0.39);
        t.status(AgentStatus::Done, "1 finding");
        t1_end = t.t;
    }
    let taste_end;
    {
        let mut t = Track::new(&mut abs, "taster-3", s0 + 600);
        t.say("Picking pickup in store and typing a postal code.");
        t.tool(
            "browser_navigate",
            json!({"url": "https://www.store.com/checkout#shipping"}),
            1_500,
            true,
            "200 OK · Shipping",
        );
        t.tool(
            "browser_type",
            json!({"element": "textbox 'CEP'", "text": "01310-100"}),
            410,
            true,
            "typed",
        );
        t.tool(
            "browser_click",
            json!({"element": "button 'Calculate'", "ref": "e27"}),
            2_400,
            false,
            "TypeError: Cannot read properties of undefined (reading 'slots')",
        );
        t.log(LogLevel::Error, "taster-3: pickup lookup threw in the page (TypeError) — recorded as a technical observation");
        t.tool("browser_console", json!({}), 300, true, "1 error");
        t.artifact(Artifact::Evidence(evidence(
            "E-005",
            EvidenceKind::ConsoleLog,
            "TypeError at /checkout#shipping when calculating pickup slots (iOS Safari UA)",
            "browser",
            "taster-3",
        )));
        t.tool(
            "browser_navigate",
            json!({"url": "https://www.store.com/checkout#payment"}),
            3_000,
            false,
            "navigation timeout after 3000ms",
        );
        t.status(
            AgentStatus::Failed,
            "browser session crashed after repeated timeouts",
        );
        taste_end = t.t.max(t1_end);
    }
    phase_end(
        &mut abs,
        taste_end + 100,
        Phase::Taste,
        "3 shoppers · 4 observations · 1 failed",
    );

    // ---- hypothesize
    let h0 = taste_end + 600;
    phase_start(&mut abs, h0, Phase::Hypothesize);
    spawn(
        &mut abs,
        h0 + 100,
        "strategist",
        None,
        "strategist",
        "Strategist",
        Phase::Hypothesize,
        "Turn the board into sized, falsifiable, segment-targeted hypotheses.",
    );
    let h_end;
    {
        let mut t = Track::new(&mut abs, "strategist", h0 + 200);
        t.stream("Starting with the bug that explains the largest share of the gap, then the segment losses, then levers.");
        t.tool(
            "board_read",
            json!({"sections": ["gap", "observations", "segments"]}),
            220,
            true,
            "6 contributions · 4 observations",
        );
        for h in sample_candidates() {
            let id = h.id.clone();
            t.tool(
                "record_hypothesis",
                json!({"id": id, "title": h.title}),
                160,
                true,
                &format!("recorded {}", h.id),
            );
            t.artifact(Artifact::Hypothesis(Box::new(h)));
        }
        t.artifact(Artifact::Evidence(evidence(
            "E-008",
            EvidenceKind::Benchmark,
            "Express pay lifted completion 8–11% for returning users at store B",
            "profile",
            "strategist",
        )));
        t.artifact(Artifact::Evidence(evidence(
            "E-009",
            EvidenceKind::SqlQuery,
            "Ticket band R$199–249 drops 14 pp at shipping vs the next band",
            "duckdb",
            "strategist",
        )));
        t.usage(88_000, 9_100, 0.82);
        t.status(AgentStatus::Done, "6 hypotheses");
        h_end = t.t;
    }
    phase_end(&mut abs, h_end + 100, Phase::Hypothesize, "6 hypotheses");

    // ---- judge
    let j0 = h_end + 500;
    phase_start(&mut abs, j0, Phase::Judge);
    spawn(
        &mut abs,
        j0 + 100,
        "judge",
        None,
        "judge",
        "Judge",
        Phase::Judge,
        "Challenge each hypothesis from the board alone: evidence, size, falsifier, duplicates.",
    );
    let j_end;
    {
        let mut t = Track::new(&mut abs, "judge", j0 + 200);
        t.say("Reviewing from the board only, not the strategist's reasoning.");
        for h in sample_judged() {
            t.tool(
                "judge_hypothesis",
                json!({"id": h.id}),
                1_800,
                true,
                &format!(
                    "{} · {}",
                    h.id,
                    match h.judgement.as_ref().map(|j| j.verdict) {
                        Some(Verdict::Accept) => "accept",
                        Some(Verdict::Revise) => "revise",
                        _ => "reject",
                    }
                ),
            );
            t.artifact(Artifact::Hypothesis(Box::new(h)));
        }
        t.log(
            LogLevel::Warn,
            "H-005 rejected: break-even lift exceeds the supported band gap",
        );
        t.usage(71_000, 6_200, 0.64);
        t.status(AgentStatus::Done, "4 accepted · 1 revise · 1 rejected");
        j_end = t.t;
    }
    phase_end(
        &mut abs,
        j_end + 100,
        Phase::Judge,
        "4 accepted · 1 revise · 1 rejected",
    );

    // ---- prototype
    let p0 = j_end + 500;
    phase_start(&mut abs, p0, Phase::Prototype);
    spawn(
        &mut abs,
        p0 + 100,
        "prototyper",
        None,
        "prototyper",
        "Prototyper · H-003",
        Phase::Prototype,
        "Sketch the shipping-estimate row for the cart summary.",
    );
    let p_end;
    {
        let mut t = Track::new(&mut abs, "prototyper", p0 + 200);
        t.stream(
            "Adding an estimate row under the subtotal, shown only to returning mobile sessions.",
        );
        t.tool(
            "write_prototype",
            json!({"hypothesis_id": "H-003", "kind": "css"}),
            1_900,
            true,
            "2 files",
        );
        let mut h = sample_report()
            .hypotheses
            .into_iter()
            .find(|h| h.id == "H-003")
            .expect("H-003");
        h.draft = Some(DraftResult {
            applied: false,
            method: "browser-inject".into(),
            preview_url: None,
            before: vec![],
            after: vec![],
            notes: "draft phase skipped".into(),
        });
        t.artifact(Artifact::Hypothesis(Box::new(h)));
        t.usage(34_000, 5_500, 0.38);
        t.status(AgentStatus::Done, "prototype ready");
        p_end = t.t;
    }
    phase_end(&mut abs, p_end + 100, Phase::Prototype, "1 prototype");

    // ---- report
    let r0 = p_end + 500;
    phase_start(&mut abs, r0, Phase::Report);
    spawn(
        &mut abs,
        r0 + 100,
        "reporter",
        None,
        "reporter",
        "Reporter",
        Phase::Report,
        "Write the executive summary and report files.",
    );
    let r_end;
    {
        let mut t = Track::new(&mut abs, "reporter", r0 + 200);
        t.tool(
            "write_report",
            json!({"path": REPORT_PATH}),
            1_200,
            true,
            "report.json + report.md",
        );
        t.usage(22_000, 2_800, 0.19);
        t.status(AgentStatus::Done, "");
        r_end = t.t;
    }
    phase_end(&mut abs, r_end + 100, Phase::Report, "written");

    let total = Usage {
        llm_calls: 41,
        input_tokens: 442_900,
        output_tokens: 40_700,
        cache_read_tokens: 188_000,
        cache_write_tokens: 24_000,
        cost_usd: Some(3.73),
    };
    abs.push((
        r_end + 400,
        RunEvent::RunFinished {
            status: RunStatus::Completed,
            report_path: Some(REPORT_PATH.into()),
            usage: total,
        },
    ));

    // merge tracks into one stable timeline, then convert to delays
    abs.sort_by_key(|(t, _)| *t);
    let mut prev = 0;
    abs.into_iter()
        .map(|(t, e)| {
            let d = t - prev;
            prev = t;
            (d, e)
        })
        .collect()
}

/// The fixture run as timestamped envelopes (base time 2026-11-28T10:00:00Z, `seq` from 0).
pub fn sample_events() -> Vec<EventEnvelope> {
    let mut ts = base_time();
    sample_script()
        .into_iter()
        .enumerate()
        .map(|(i, (delay, event))| {
            ts += Duration::milliseconds(delay as i64);
            EventEnvelope {
                seq: i as u64,
                ts,
                event,
            }
        })
        .collect()
}

/// Fold the first `n` fixture events into a [`RunState`].
pub fn sample_state_at(n: usize) -> RunState {
    let events = sample_events();
    RunState::from_events(events.iter().take(n))
}

/// The state at the end of the fixture run.
pub fn sample_state() -> RunState {
    sample_state_at(usize::MAX)
}

/// Number of fixture events up to the moment all three tasters are at work (a good frame
/// to snapshot a "live" run).
pub fn mid_run_len() -> usize {
    let events = sample_events();
    events
        .iter()
        .position(|e| matches!(&e.event, RunEvent::ToolCallStarted { agent_id, tool, .. } if agent_id == "taster-3" && tool == "browser_type"))
        .map(|i| i + 1)
        .unwrap_or(events.len() / 2)
}
