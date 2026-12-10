//! The methodology vocabulary ("segment-first, sized, falsifiable").
//!
//! A discovery run produces, in order:
//!
//! 1. A **measurement ruler** — numerator / denominator / unit / window for every KPI,
//!    plus data-quality checks. No ruler, no verdict.
//! 2. **Segments** — who is in the experience: fixed dimensions (device, new×returning,
//!    browser, funnel step), free dimensions (payment, ticket band, coupon, shipping type…),
//!    taxonomy labels (personas, flow types) and data-driven clusters.
//! 3. A **gap account** — the gap turned into *N missing conversions*, decomposed into
//!    contributions (bugs first, then segments) until they add up to N. "No cause" is a
//!    valid residual.
//! 4. **Evidence** — raw proof with source, window and replication window.
//! 5. **Observations** — what was *observed* kept separate from what is *inferred*.
//! 6. **Hypotheses** (opportunities) — segment-targeted, sized (low/central/high with an
//!    explicit label and arithmetic), falsifiable, with a validation plan, an independent
//!    judge verdict and optional prototype/draft. Bugs are not hypotheses: they are typed
//!    `bug` and go straight to a fix.
//!
//! Ids are short and human friendly (`E-001`, `O-001`, `H-001`) and are assigned by the
//! [`crate::Blackboard`]. Segment ids are namespaced (`device:mobile`, `persona:promo_hunter`,
//! `flow:pickup`, `cluster:3`); segment paths join levels with ` > `.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

// ---------------------------------------------------------------- measurement ruler

/// A KPI definition. "Write the ruler and use it until the end."
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct KpiDefinition {
    /// e.g. `conversion_rate`, `checkout_completion`, `aov`.
    pub key: String,
    pub label: String,
    /// e.g. "paid orders (order_group_id, is_paid)".
    pub numerator: String,
    /// e.g. "unique visitors of record".
    pub denominator: String,
    /// Counting unit of the denominator: `user`, `session`, `checkout_session`, `order`…
    pub unit: String,
    /// e.g. "2026-10-28..2026-11-27 (30d)".
    pub window: String,
    /// Data source ids used.
    #[serde(default)]
    pub sources: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Pass,
    Warn,
    Fail,
    Skipped,
}

/// A data-quality / measurement gate (e.g. "purchase event fires for redirect payments",
/// "no mixed traffic splits in window", "view_cart not fired by minicart").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MeasurementCheck {
    pub id: String,
    pub label: String,
    pub status: CheckStatus,
    #[serde(default)]
    pub detail: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MeasurementRuler {
    #[serde(default)]
    pub kpis: Vec<KpiDefinition>,
    #[serde(default)]
    pub checks: Vec<MeasurementCheck>,
    /// True when a failed check makes verdicts unreliable (findings become `measurement` items).
    #[serde(default)]
    pub verdicts_blocked: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
}

// ---------------------------------------------------------------- segments

/// Which taxonomy a segment belongs to.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Taxonomy {
    /// A cut along a data dimension (device, visitor type, browser, ticket band, payment…).
    Dimension,
    /// Who the user is: new visitor, returning customer, promo hunter… (convention / rule).
    Persona,
    /// What the user is trying to do: pickup-only, high-value cart, single-SKU purchase…
    Flow,
    /// Data-driven cluster with no predefined label.
    Cluster,
    Custom(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SegmentSource {
    /// Rule / dimension evaluated over data.
    Rule,
    /// Unsupervised clustering over session features.
    Cluster,
    /// No data: defined by heuristics / profile conventions (used by the taster for role-play).
    Heuristic,
    /// Provided by the profile (e.g. a precomputed segment from the platform).
    Profile,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SegmentSize {
    /// Count in the ruler's unit (users, sessions…).
    pub count: u64,
    /// Share of the total in range (0..1).
    pub share: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Segment {
    /// Namespaced id, e.g. `device:mobile`, `persona:promo_hunter`, `flow:pickup`, `cluster:3`,
    /// or a path id `device:mobile>visitor:returning`.
    pub id: String,
    pub taxonomy: Taxonomy,
    pub label: String,
    #[serde(default)]
    pub description: String,
    /// Rule (SQL predicate over session features) or narrative definition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<SegmentSize>,
    /// Key metrics, e.g. `conversion_rate`, `aov`, `dropoff:shipping`.
    #[serde(default)]
    pub metrics: BTreeMap<String, f64>,
    /// Relative difference vs. the overall baseline (e.g. -0.18 = 18% worse).
    #[serde(default)]
    pub deltas_vs_overall: BTreeMap<String, f64>,
    /// z-score of the main KPI vs. the rest (navigate at |z| ≥ 1, confirm on holdout).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub z_score: Option<f64>,
    pub source: SegmentSource,
    /// For persona-like segments: what would prove the segment definition wrong.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub falsifier: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
}

// ---------------------------------------------------------------- gap accounting

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ContributionKind {
    Bug,
    Segment,
    Step,
    Measurement,
    /// "Sem causa" — a valid result. Never force a culprit.
    Unexplained,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Contribution {
    pub label: String,
    pub kind: ContributionKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segment: Option<String>,
    /// Missing conversions per month attributed to this node.
    pub value: f64,
    /// Share of the total gap (0..1).
    pub share: f64,
    #[serde(default)]
    pub evidence: Vec<String>,
}

/// The gap turned into N missing conversions and decomposed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GapAccount {
    /// KPI key from the ruler.
    pub kpi: String,
    /// e.g. "orders/month".
    pub unit: String,
    /// What the gap is measured against (best sibling segment, previous period, control arm,
    /// benchmark…). Prefer references *within* the target's own funnel.
    pub reference: String,
    /// N: total missing conversions per month.
    pub total: f64,
    #[serde(default)]
    pub contributions: Vec<Contribution>,
    #[serde(default)]
    pub arithmetic: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
}

// ---------------------------------------------------------------- coverage ledger

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CoverageStatus {
    Checked,
    NoIssue,
    RuledOut,
    Skipped,
    NeedsFollowUp,
}

/// What was looked at and how it ended — so "not found" is distinguishable from "not checked".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CoverageEntry {
    /// e.g. `device × step`, `flow:pickup`, `payment page (mobile)`, `coupon field`.
    pub area: String,
    pub status: CoverageStatus,
    #[serde(default)]
    pub conclusion: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<String>,
    #[serde(default)]
    pub created_by: String,
}

// ---------------------------------------------------------------- evidence

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    SqlQuery,
    Metric,
    Screenshot,
    PageSnapshot,
    ConsoleLog,
    NetworkLog,
    Replay,
    Quote,
    Url,
    Benchmark,
    Knowledge,
    Note,
}

/// How the claim was verified (closed set).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceConfidence {
    /// Seen directly by the harness (own query, own browsing).
    VerifiedFirsthand,
    /// From a trusted secondary source (profile benchmark, platform report).
    VerifiedSecondary,
    Inferred,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Evidence {
    /// `E-001`...
    pub id: String,
    pub kind: EvidenceKind,
    /// One or two sentences: what this proves. Every number carries its unit.
    pub summary: String,
    /// Data source id / tool that produced it (`duckdb`, `posthog`, `browser`…).
    #[serde(default)]
    pub source: String,
    pub confidence: EvidenceConfidence,
    /// Time window of the data, e.g. `2026-10-28..2026-11-27`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<String>,
    /// Second window where the number was re-checked ("prove the number repeats").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replicated_in: Option<String>,
    /// File path relative to the run directory (screenshots, snapshots, query results).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// SQL or API query that produced the data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    /// Small data excerpt (keep it small; large results go to `path`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default)]
    pub created_by: String,
    pub created_at: DateTime<Utc>,
}

// ---------------------------------------------------------------- observations

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ObservationKind {
    /// From quantitative analysis (funnels, segments, trends, anomalies).
    Data,
    /// From the experience taster (synthetic shopper browsing as a profile).
    Experience,
    /// From cross-store / historical results supplied by a profile.
    Benchmark,
    /// From expert heuristics in knowledge packs.
    Heuristic,
    /// Errors, performance, broken flows.
    Technical,
    /// From verbatims, surveys, reviews, support.
    Qualitative,
    /// Instrumentation problems that make numbers unreliable.
    Measurement,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Low,
    Medium,
    High,
    Critical,
}

/// What an experience or technical observation rests on (ADR 0019). Set by the harness, not
/// the model: it knows whether the model could view the screenshots the observation cites.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ObservationBasis {
    /// Page text, structure and measurements (snapshot, measure, console, network). The model
    /// did not view a screenshot, so a claim about layout or looks was not seen.
    Dom,
    /// The model could view a screenshot it cites.
    Visual,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Observation {
    /// `O-001`...
    pub id: String,
    pub kind: ObservationKind,
    pub title: String,
    /// What was observed (facts, numbers with units, what the screen shows).
    pub observed: String,
    /// What we infer from it (kept separate on purpose).
    #[serde(default)]
    pub inferred: String,
    /// Segment ids this observation applies to. Empty means "everyone" (discouraged).
    #[serde(default)]
    pub segments: Vec<String>,
    /// Journey step key, e.g. `cart`, `identification`, `shipping`, `payment`, `confirmation`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub journey_step: Option<String>,
    pub severity: Severity,
    /// 0..1 — how sure we are this is real (not how big it is).
    pub confidence: f64,
    /// Evidence ids.
    #[serde(default)]
    pub evidence: Vec<String>,
    #[serde(default)]
    pub metrics: BTreeMap<String, f64>,
    /// `dom` or `visual` for observations of a screen (every `experience` one, and `technical`
    /// ones that cite a screenshot or page snapshot); absent for the others and in reports
    /// written before schema 0.3.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub basis: Option<ObservationBasis>,
    #[serde(default)]
    pub created_by: String,
}

// ---------------------------------------------------------------- hypotheses

/// What kind of backlog item this is. Bugs and measurement issues are *not* experiments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HypothesisKind {
    /// Deterministic failure: fix it, size the loss, monitor. No A/B needed.
    Bug,
    /// Instrumentation problem blocking verdicts.
    Measurement,
    /// A located loss in a segment/step vs. a reference.
    Loss,
    /// UX / experience change expected to recover part of a loss.
    Experience,
    /// A change that worked elsewhere (transferred).
    Strategy,
    /// Business lever (shipping price, promo, payment terms…), with break-even.
    Lever,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChangeCategory {
    FrictionRemoval,
    UiChange,
    Copy,
    Trust,
    Performance,
    BugFix,
    NewFeature,
    Personalization,
    PricingPromo,
    Navigation,
    FormOptimization,
    Instrumentation,
    Other,
}

/// "If {if_we}, then {then}, because {because}." plus who it is for and how it is measured.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HypothesisStatement {
    /// The change, e.g. "we move the login prompt below the email field on mobile".
    pub if_we: String,
    /// Expected effect, e.g. "identification→shipping completion rises for returning mobile users".
    pub then: String,
    /// Mechanism, grounded in evidence ids.
    pub because: String,
    /// Target audience in words (mirrors `segments`).
    pub for_whom: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Effort {
    /// Config / copy / CSS. Hours.
    S,
    /// Component change / new component. Days.
    M,
    /// New feature / integration / platform work. Weeks.
    L,
    /// Unknown — cause not yet located in code.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChangeSpec {
    pub summary: String,
    #[serde(default)]
    pub details: String,
    /// What exists today on that surface (checked, not assumed).
    #[serde(default)]
    pub current_state: String,
    /// Pages / components / steps touched.
    #[serde(default)]
    pub surfaces: Vec<String>,
    /// Profile-defined implementation ladder level, e.g. `config`, `theme`, `component`,
    /// `function`, `platform`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    /// Who must act, e.g. `platform`, `merchant`, `config`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// Hints for the implementing agent (selectors, components, APIs, constraints).
    #[serde(default)]
    pub implementation_hints: Vec<String>,
    /// Cost sits next to impact and never divides it.
    pub cost: Effort,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Range3 {
    pub low: f64,
    pub central: f64,
    pub high: f64,
}

/// How a size was obtained (closed set).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SizingLabel {
    /// Directly measured (e.g. sessions with bug × paid-rate difference).
    Measured,
    /// Counterfactual from a control arm / natural experiment.
    Estimate,
    /// Upper bound (best sibling, threshold comparisons). The default.
    Ceiling,
    /// Effect borrowed from another store/context (`transferred_from`).
    Transferred,
}

/// "A hypothesis only closes with a size."
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Sizing {
    /// Outcome unit, e.g. `orders`, `signups`.
    pub unit: String,
    /// Incremental conversions per month (low / central / high).
    pub per_month: Range3,
    /// Incremental value per month (revenue/GMV) when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_per_month: Option<Range3>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    /// Share of monthly revenue (0..1) at the central estimate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pct_of_revenue: Option<f64>,
    pub label: SizingLabel,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transferred_from: Option<String>,
    /// The comparison reference (prefer within the target's own funnel).
    pub reference: String,
    /// Explicit arithmetic, with units.
    pub arithmetic: String,
    /// For levers: lift a test must beat (never a verdict).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub break_even_lift: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eligible_per_month: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Increase,
    Decrease,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct KpiTarget {
    /// KPI key from the ruler, e.g. `conversion_rate`, `step_completion:shipping`, `aov`.
    pub metric: String,
    pub direction: Direction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline: Option<f64>,
    /// Segment the KPI is measured on (defaults to the hypothesis segments).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segment: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ValidationDesign {
    AbTest,
    Multivariate,
    Holdout,
    StagedRollout,
    /// Low traffic or bug: ship as a fix and monitor the affected users before/after.
    ShipAndMonitor,
    PaintedDoor,
}

/// How we will know. Written *before* the data is cut.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ValidationPlan {
    pub design: ValidationDesign,
    pub primary: KpiTarget,
    /// Metrics that must not get worse (AOV, payment approval, refund rate, page speed…).
    #[serde(default)]
    pub guardrails: Vec<KpiTarget>,
    /// The prediction in numbers, e.g. "+3–6% step completion for mobile returning".
    pub prediction: String,
    /// A segment that should *not* move (placebo).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placebo_segment: Option<String>,
    /// Audience filter in words or as a segment id / rule.
    pub audience: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_detectable_effect: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_size_per_arm: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub est_duration_days: Option<f64>,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Accept,
    Revise,
    Reject,
}

/// Independent critic checks. The judge sees the data and the conclusion, never the
/// generator's reasoning.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct JudgeChecks {
    pub evidence_backed: bool,
    pub segment_specific: bool,
    pub sized: bool,
    pub falsifiable: bool,
    /// The key number repeats in a second window.
    pub replicated: bool,
    /// Checked that the change does not already exist on the target.
    pub not_already_present: bool,
    /// Does not rely on an unproven business rule of the target.
    pub no_unverified_rules: bool,
    /// Bug vs. hypothesis typed correctly.
    pub correctly_typed: bool,
    pub measurement_sound: bool,
    pub non_duplicate: bool,
    /// Profile-specific extra checks.
    #[serde(default)]
    pub extra: BTreeMap<String, bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Judgement {
    pub verdict: Verdict,
    pub critique: String,
    pub checks: JudgeChecks,
    /// The measurement artifact or alternative explanation the judge tried.
    #[serde(default)]
    pub alternative_explanations: Vec<String>,
    #[serde(default)]
    pub judge: String,
}

/// Human review marks (labelled data to calibrate the harness).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReviewMark {
    /// "Testaria" — would test it.
    WouldTest,
    /// "Já sabíamos" — already known / already exists.
    AlreadyKnown,
    /// "Pequena" — too small to matter.
    TooSmall,
    /// "Errada" — wrong.
    Wrong,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HumanReview {
    pub mark: ReviewMark,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub reviewer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PrototypeKind {
    /// CSS override.
    Css,
    /// JS snippet injected at runtime.
    Js,
    /// Static HTML sketch of the changed screen.
    HtmlSketch,
    /// Platform component (e.g. an Ollie slot component).
    Component,
    /// Code patch / diff against a repo.
    Patch,
    /// Draft manifest consumable by a platform draft mode.
    DraftManifest,
    /// Written spec for a designer/dev.
    Spec,
    /// Step-by-step recipe for an implementing agent.
    Recipe,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PrototypeRef {
    pub kind: PrototypeKind,
    /// Paths relative to the run directory.
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub recipe: String,
    /// Which capability implementation produced it (`builtin-web`, `ollie`...).
    #[serde(default)]
    pub provider: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DraftResult {
    pub applied: bool,
    /// e.g. `browser-inject`, `webmcp`, `platform-draft`.
    pub method: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_url: Option<String>,
    /// Evidence ids (screenshots) before / after.
    #[serde(default)]
    pub before: Vec<String>,
    #[serde(default)]
    pub after: Vec<String>,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HypothesisStatus {
    /// Proposed, not yet judged.
    Candidate,
    /// Judge accepted.
    Accepted,
    NeedsRevision,
    Rejected,
    /// Lifecycle after the run (set by humans / the test module).
    Picked,
    Testing,
    Won,
    Lost,
    Dropped,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Priority {
    /// 1 = first. Ordered by central size per month (cost shown alongside, never dividing).
    pub rank: u32,
    pub method: String,
    #[serde(default)]
    pub rationale: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Hypothesis {
    /// `H-001`...
    pub id: String,
    pub kind: HypothesisKind,
    pub title: String,
    pub statement: HypothesisStatement,
    /// What result would prove this wrong ("o que derrubaria").
    pub falsifier: String,
    pub category: ChangeCategory,
    /// Targeted segment ids. The methodology requires at least one.
    #[serde(default)]
    pub segments: Vec<String>,
    /// Human readable segment path, e.g. `mobile > returning > band:<300`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segment_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub journey_step: Option<String>,
    pub change: ChangeSpec,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sizing: Option<Sizing>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub validation: Option<ValidationPlan>,
    /// Observation ids and/or evidence ids supporting the hypothesis.
    #[serde(default)]
    pub evidence: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judgement: Option<Judgement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prototype: Option<PrototypeRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<DraftResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<HumanReview>,
    pub status: HypothesisStatus,
    /// Knowledge pack ids that informed it.
    #[serde(default)]
    pub references: Vec<String>,
    /// Related PRs / issues / tickets.
    #[serde(default)]
    pub related: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub created_by: String,
}

impl Hypothesis {
    /// Central size per month, 0 when unsized.
    pub fn central_size(&self) -> f64 {
        self.sizing
            .as_ref()
            .map(|s| s.per_month.central)
            .unwrap_or(0.0)
    }
}

/// Any typed thing an agent can record on the blackboard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum Artifact {
    Segment(Segment),
    Evidence(Evidence),
    Observation(Observation),
    Hypothesis(Box<Hypothesis>),
    Coverage(CoverageEntry),
    Ruler(MeasurementRuler),
    Gap(GapAccount),
}

impl Artifact {
    pub fn id(&self) -> &str {
        match self {
            Artifact::Segment(s) => &s.id,
            Artifact::Evidence(e) => &e.id,
            Artifact::Observation(o) => &o.id,
            Artifact::Hypothesis(h) => &h.id,
            Artifact::Coverage(c) => &c.area,
            Artifact::Ruler(_) => "ruler",
            Artifact::Gap(_) => "gap",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn observation_basis_is_optional_and_snake_case() {
        let mut v = json!({"id": "O-001", "kind": "experience", "title": "t", "observed": "o",
                           "severity": "low", "confidence": 0.5});
        let o: Observation = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(o.basis, None, "reports before 0.3 have no basis");
        assert!(serde_json::to_value(&o).unwrap().get("basis").is_none());

        v["basis"] = json!("dom");
        let o: Observation = serde_json::from_value(v).unwrap();
        assert_eq!(o.basis, Some(ObservationBasis::Dom));
        assert_eq!(serde_json::to_value(&o).unwrap()["basis"], "dom");
        assert_eq!(
            serde_json::to_value(ObservationBasis::Visual).unwrap(),
            "visual"
        );
    }

    #[test]
    fn a_report_written_before_basis_still_reads() {
        // Read at run time, not with `include_str!`: the file is outside the published crate.
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/reports/demo-shop-haiku/report.json"
        );
        let old = std::fs::read_to_string(path).unwrap();
        let r: crate::Report = serde_json::from_str(&old).unwrap();
        assert_eq!(r.schema_version, "0.1");
        assert!(!r.observations.is_empty());
        assert!(r.observations.iter().all(|o| o.basis.is_none()));
    }
}
