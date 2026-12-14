//! `record_*` tools: ruler, checks, segments, gap, evidence, observations, coverage, shoppers.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use chrono::Utc;
use discovery_core::defs::ShopperProfile;
use discovery_core::model::*;
use discovery_core::{Phase, ToolCtx, ToolError, ToolOutput};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

use super::{SyncTool, check_refs, output, require, segment_warnings};
use crate::util::{fmt_num, fmt_pct};

// ------------------------------------------------------------------ record_kpi

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RecordKpiInput {
    /// Snake-case KPI key used everywhere else, e.g. `conversion_rate`, `checkout_completion`, `aov`,
    /// `step_completion:shipping`.
    pub key: String,
    /// Human label, e.g. "Paid conversion".
    pub label: String,
    /// What is counted on top, precisely, e.g. "paid orders (deduplicated by order group)".
    pub numerator: String,
    /// What is counted below, e.g. "unique users who viewed the cart".
    pub denominator: String,
    /// Counting unit of the denominator: `user`, `session`, `checkout_session`, `order`…
    pub unit: String,
    /// Window, e.g. "2026-10-28..2026-11-27 (30d)". Use one stable window for the whole run.
    pub window: String,
    /// Data source ids / tables used.
    #[serde(default)]
    pub sources: Vec<String>,
    /// Current value in the window (ratio 0..1 for rates).
    #[serde(default)]
    pub value: Option<f64>,
    /// What the source does NOT see, caveats.
    #[serde(default)]
    pub notes: String,
}

pub struct RecordKpi;

impl SyncTool for RecordKpi {
    type Input = RecordKpiInput;
    fn name(&self) -> &'static str {
        "record_kpi"
    }
    fn description(&self) -> String {
        "Define a KPI on the measurement ruler (numerator / denominator / unit / window). Call it before any \
         segment or gap analysis: every later number must use one of these definitions. Re-calling with the \
         same key replaces the definition."
            .into()
    }
    fn run(&self, ctx: &ToolCtx, i: RecordKpiInput) -> Result<ToolOutput, ToolError> {
        for (f, v) in [
            ("key", &i.key),
            ("numerator", &i.numerator),
            ("denominator", &i.denominator),
            ("unit", &i.unit),
            ("window", &i.window),
        ] {
            require(f, v)?;
        }
        let mut warnings = vec![];
        if let Some(v) = i.value
            && !v.is_finite()
        {
            return Err(ToolError::invalid("`value` must be a finite number"));
        }
        if i.sources.is_empty() {
            warnings.push(
                "no `sources` given: say which table / source produced the numbers".to_string(),
            );
        }
        let key = i.key.trim().to_string();
        ctx.run.blackboard.set_kpi(KpiDefinition {
            key: key.clone(),
            label: if i.label.trim().is_empty() {
                key.clone()
            } else {
                i.label
            },
            numerator: i.numerator,
            denominator: i.denominator,
            unit: i.unit,
            window: i.window,
            sources: i.sources,
            value: i.value,
            notes: i.notes,
        });
        Ok(output(
            format!("KPI `{key}` recorded on the ruler."),
            &warnings,
            format!("kpi {key}"),
        ))
    }
}

// ------------------------------------------------------------------ record_check

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RecordCheckInput {
    /// Short snake-case id, e.g. `purchase_fires_all_payments`, `cart_event_not_from_minicart`,
    /// `single_traffic_split_in_window`, `users_not_sessions`, `tags_load_before_interaction`.
    pub id: String,
    /// What was checked, in one sentence.
    pub label: String,
    /// `pass`, `warn`, `fail` (blocks verdicts on affected KPIs) or `skipped` (could not check; say why).
    pub status: CheckStatus,
    /// How it was checked and the number that decided it (with units).
    #[serde(default)]
    pub detail: String,
}

pub struct RecordCheck;

impl SyncTool for RecordCheck {
    type Input = RecordCheckInput;
    fn enum_fields(&self) -> &'static [&'static str] {
        &["status"]
    }
    fn name(&self) -> &'static str {
        "record_check"
    }
    fn description(&self) -> String {
        "Record a measurement / data-quality check on the ruler (e.g. an event that does not fire for some \
         payment methods, a cart event fired by a minicart, users vs sessions, mixed traffic splits in the \
         window, late-loading tags). A `fail` blocks verdicts: affected findings become `measurement` items."
            .into()
    }
    fn run(&self, ctx: &ToolCtx, i: RecordCheckInput) -> Result<ToolOutput, ToolError> {
        require("id", &i.id)?;
        require("label", &i.label)?;
        let mut warnings = vec![];
        if i.detail.trim().is_empty() {
            warnings.push(
                "no `detail`: say how it was checked and which number decided it".to_string(),
            );
        }
        let status = i.status;
        ctx.run.blackboard.set_check(MeasurementCheck {
            id: i.id.clone(),
            label: i.label,
            status,
            detail: i.detail,
        });
        let mut head = format!("Check `{}` recorded ({status:?}).", i.id);
        if status == CheckStatus::Fail {
            head.push_str(
                " Verdicts are now BLOCKED for affected KPIs: record the issue as a `measurement` hypothesis and \
                 do not conclude on numbers that depend on it.",
            );
        }
        Ok(output(
            head,
            &warnings,
            format!("check {} {status:?}", i.id),
        ))
    }
}

// ------------------------------------------------------------------ record_segment

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RecordSegmentInput {
    /// Namespaced id: `device:mobile`, `visitor:returning`, `browser:safari`, `step:payment`,
    /// `band:<300`, `persona:promo_hunter`, `flow:pickup`, `cluster:3`, or a path
    /// `device:mobile>visitor:returning`.
    pub id: String,
    /// `dimension`, `persona`, `flow`, `cluster` or a custom taxonomy name. Default: from the id prefix.
    #[serde(default)]
    pub taxonomy: Option<String>,
    pub label: String,
    #[serde(default)]
    pub description: String,
    /// Rule (SQL predicate over session features) or narrative definition.
    #[serde(default)]
    pub definition: Option<String>,
    /// Size in the ruler's unit (users, sessions…).
    #[serde(default)]
    pub count: Option<u64>,
    /// Share of the total in the window (0..1).
    #[serde(default)]
    pub share: Option<f64>,
    /// Key metrics, e.g. {"conversion_rate": 0.021, "aov": 182.0, "dropoff:shipping": 0.34}.
    #[serde(default)]
    pub metrics: BTreeMap<String, f64>,
    /// Relative difference vs the overall baseline, e.g. {"conversion_rate": -0.18} = 18% worse.
    #[serde(default)]
    pub deltas_vs_overall: BTreeMap<String, f64>,
    /// z-score of the main KPI vs the rest (navigate at |z| ≥ 1, confirm in a second window).
    #[serde(default)]
    pub z_score: Option<f64>,
    /// `rule` (evaluated on data), `cluster`, `heuristic` (no data), `profile`. Default: `rule` when
    /// `count` is given, else `heuristic`.
    #[serde(default)]
    pub source: Option<SegmentSource>,
    /// For persona-like segments: what would prove the definition wrong.
    #[serde(default)]
    pub falsifier: Option<String>,
    #[serde(default)]
    pub notes: String,
}

pub struct RecordSegment;

fn taxonomy_of(id: &str, explicit: Option<&str>) -> Taxonomy {
    let key = explicit
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_else(|| {
            let first = id.split('>').next().unwrap_or(id);
            first.split(':').next().unwrap_or("").to_ascii_lowercase()
        });
    match key.as_str() {
        "persona" => Taxonomy::Persona,
        "flow" => Taxonomy::Flow,
        "cluster" => Taxonomy::Cluster,
        "" | "dimension" => Taxonomy::Dimension,
        other if explicit.is_none() => {
            let _ = other;
            Taxonomy::Dimension
        }
        other => Taxonomy::Custom(other.to_string()),
    }
}

impl SyncTool for RecordSegment {
    type Input = RecordSegmentInput;
    fn enum_fields(&self) -> &'static [&'static str] {
        &["source"]
    }
    fn name(&self) -> &'static str {
        "record_segment"
    }
    fn description(&self) -> String {
        "Record (or replace, by id) a segment with its size and key metrics. Segments are what every \
         observation and hypothesis targets: walk fixed levels first (device → visitor type → top-3 browsers → \
         funnel step), then free levels (payment, ticket band, coupon, shipping type, user type, product)."
            .into()
    }
    fn run(&self, ctx: &ToolCtx, i: RecordSegmentInput) -> Result<ToolOutput, ToolError> {
        require("id", &i.id)?;
        require("label", &i.label)?;
        if !i.id.contains(':') {
            return Err(ToolError::invalid(format!(
                "segment id `{}` must be namespaced like `device:mobile`, `persona:promo_hunter` or `flow:pickup`",
                i.id
            )));
        }
        if let Some(s) = i.share
            && !(0.0..=1.0).contains(&s)
        {
            return Err(ToolError::invalid(
                "`share` is a fraction between 0 and 1 (e.g. 0.42 for 42%)",
            ));
        }
        let mut warnings = vec![];
        if i.count.is_none() && i.share.is_none() {
            warnings.push("unsized segment: add `count` and `share` when data exists".to_string());
        }
        let source = i.source.unwrap_or(if i.count.is_some() {
            SegmentSource::Rule
        } else {
            SegmentSource::Heuristic
        });
        let size = i.count.map(|count| SegmentSize {
            count,
            share: i.share.unwrap_or(0.0),
        });
        let seg = Segment {
            id: i.id.trim().to_string(),
            taxonomy: taxonomy_of(&i.id, i.taxonomy.as_deref()),
            label: i.label,
            description: i.description,
            definition: i.definition,
            size,
            metrics: i.metrics,
            deltas_vs_overall: i.deltas_vs_overall,
            z_score: i.z_score,
            source,
            falsifier: i.falsifier,
            notes: i.notes,
        };
        let id = ctx.run.blackboard.upsert_segment(seg);
        Ok(output(
            format!("Segment `{id}` recorded."),
            &warnings,
            format!("segment {id}"),
        ))
    }
}

// ------------------------------------------------------------------ record_gap

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ContributionInput {
    /// e.g. "bug: payment step error on Safari", "device:mobile × step:shipping", "no cause found".
    pub label: String,
    /// `bug`, `segment`, `step`, `measurement`, or `unexplained` (a valid residual — never force a culprit).
    pub kind: ContributionKind,
    #[serde(default)]
    pub segment: Option<String>,
    /// Missing conversions per month attributed to this node (same unit as the gap).
    pub value: f64,
    /// Share of the total (0..1). Computed from `value / total` when omitted.
    #[serde(default)]
    pub share: Option<f64>,
    #[serde(default)]
    pub evidence: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RecordGapInput {
    /// KPI key from the ruler.
    pub kpi: String,
    /// e.g. "orders/month".
    pub unit: String,
    /// What the gap is measured against, within the target's own funnel when possible: best sibling
    /// segment, previous period, desktop vs mobile, logged-in vs guest…
    pub reference: String,
    /// N: total missing conversions per month.
    pub total: f64,
    /// Decomposition, bugs first. Contributions should add up to N (add an `unexplained` residual).
    #[serde(default)]
    pub contributions: Vec<ContributionInput>,
    /// Explicit arithmetic with units, e.g. "(3.1% − 2.4%) × 58,000 sessions/month = 406 orders/month".
    pub arithmetic: String,
    #[serde(default)]
    pub notes: String,
}

pub struct RecordGap;

impl SyncTool for RecordGap {
    type Input = RecordGapInput;
    fn enum_fields(&self) -> &'static [&'static str] {
        &["contributions[].kind"]
    }
    fn name(&self) -> &'static str {
        "record_gap"
    }
    fn description(&self) -> String {
        "Record the gap account: the gap turned into N missing conversions per month vs a reference, \
         decomposed into contributions (bugs first, then segments / steps) until they add up to N. Replaces \
         the previous gap account."
            .into()
    }
    fn run(&self, ctx: &ToolCtx, i: RecordGapInput) -> Result<ToolOutput, ToolError> {
        require("kpi", &i.kpi)?;
        require("unit", &i.unit)?;
        require("reference", &i.reference)?;
        require("arithmetic", &i.arithmetic)?;
        if !i.total.is_finite() || i.total < 0.0 {
            return Err(ToolError::invalid(
                "`total` must be a non-negative number of conversions per month",
            ));
        }
        let state = ctx.run.blackboard.snapshot();
        let mut warnings = vec![];
        if !state.ruler.kpis.iter().any(|k| k.key == i.kpi) {
            warnings.push(format!(
                "KPI `{}` is not on the ruler; define it with record_kpi",
                i.kpi
            ));
        }
        let mut contributions = Vec::with_capacity(i.contributions.len());
        let mut sum = 0.0;
        for c in i.contributions {
            if !c.value.is_finite() || c.value < 0.0 {
                return Err(ToolError::invalid(format!(
                    "contribution `{}`: `value` must be ≥ 0",
                    c.label
                )));
            }
            check_refs(&state, &c.evidence, "evidence")?;
            sum += c.value;
            let share = c.share.unwrap_or(if i.total > 0.0 {
                c.value / i.total
            } else {
                0.0
            });
            contributions.push(Contribution {
                label: c.label,
                kind: c.kind,
                segment: c.segment,
                value: c.value,
                share,
                evidence: c.evidence,
            });
        }
        if i.total > 0.0 && sum > i.total * 1.10 {
            return Err(ToolError::invalid(format!(
                "contributions sum to {} > N = {} {}: they overlap (double counting). Use disjoint cuts or \
                 attribute along one path of the tree.",
                fmt_num(sum),
                fmt_num(i.total),
                i.unit
            )));
        }
        let residual = i.total - sum;
        if i.total > 0.0 && residual > i.total * 0.05 {
            warnings.push(format!(
                "{} {} ({}) of N are not attributed: keep walking the tree or add an `unexplained` contribution",
                fmt_num(residual),
                i.unit,
                fmt_pct(residual / i.total)
            ));
        }
        let total = i.total;
        let unit = i.unit.clone();
        ctx.run.blackboard.set_gap(GapAccount {
            kpi: i.kpi,
            unit: i.unit,
            reference: i.reference,
            total,
            contributions,
            arithmetic: i.arithmetic,
            notes: i.notes,
        });
        Ok(output(
            format!(
                "Gap recorded: N = {} {unit}; contributions add up to {}.",
                fmt_num(total),
                fmt_num(sum)
            ),
            &warnings,
            format!("gap N={} {unit}", fmt_num(total)),
        ))
    }
}

// ------------------------------------------------------------------ record_evidence

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RecordEvidenceInput {
    /// `sql_query`, `metric`, `screenshot`, `page_snapshot`, `console_log`, `network_log`, `replay`,
    /// `quote`, `url`, `benchmark`, `knowledge`, `note`.
    pub kind: EvidenceKind,
    /// One or two sentences: what this proves. Every number carries its unit.
    pub summary: String,
    /// Source / tool that produced it (`duckdb`, `browser`, a data source id…).
    #[serde(default)]
    pub source: String,
    /// `verified_firsthand` (own query / own browsing), `verified_secondary` (trusted secondary source),
    /// `inferred`, `unknown`.
    pub confidence: EvidenceConfidence,
    /// Data window, e.g. `2026-10-28..2026-11-27`.
    #[serde(default)]
    pub window: Option<String>,
    /// Second window where the number was re-checked (replication).
    #[serde(default)]
    pub replicated_in: Option<String>,
    /// File path relative to the run directory (screenshot, saved query result).
    #[serde(default)]
    pub path: Option<String>,
    /// SQL / API query that produced the data.
    #[serde(default)]
    pub query: Option<String>,
    /// Small data excerpt (aggregates only, never raw customer rows or personal data).
    #[serde(default)]
    pub data: Option<Value>,
    #[serde(default)]
    pub url: Option<String>,
}

pub struct RecordEvidence;

impl SyncTool for RecordEvidence {
    type Input = RecordEvidenceInput;
    fn enum_fields(&self) -> &'static [&'static str] {
        &["kind", "confidence"]
    }
    fn name(&self) -> &'static str {
        "record_evidence"
    }
    fn description(&self) -> String {
        "Record a piece of evidence (query result, metric, screenshot, page snapshot, log, quote) and get its \
         id (E-…). Cite evidence ids in observations, gap contributions and hypotheses."
            .into()
    }
    fn run(&self, ctx: &ToolCtx, i: RecordEvidenceInput) -> Result<ToolOutput, ToolError> {
        require("summary", &i.summary)?;
        if let Some(d) = &i.data
            && d.to_string().len() > 8000
        {
            return Err(ToolError::invalid(
                "`data` is too large (> 8000 chars): keep a small aggregate excerpt and put the rest in `query`/`path`",
            ));
        }
        let mut warnings = vec![];
        if matches!(i.kind, EvidenceKind::SqlQuery | EvidenceKind::Metric) && i.window.is_none() {
            warnings.push(
                "quantitative evidence without `window`: say which period the number covers"
                    .to_string(),
            );
        }
        let ev = Evidence {
            id: String::new(),
            kind: i.kind,
            summary: i.summary.clone(),
            source: i.source,
            confidence: i.confidence,
            window: i.window,
            replicated_in: i.replicated_in,
            path: i.path,
            query: i.query,
            data: i.data,
            url: i.url,
            created_by: ctx.agent_id.clone(),
            created_at: Utc::now(),
        };
        let id = ctx.run.blackboard.add_evidence(ev);
        Ok(output(
            format!("Recorded evidence {id}."),
            &warnings,
            format!("{id} · {}", crate::util::truncate(&i.summary, 80)),
        ))
    }
}

// ------------------------------------------------------------------ record_observation

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RecordObservationInput {
    /// `data`, `experience`, `benchmark`, `heuristic`, `technical`, `qualitative`, `measurement`.
    pub kind: ObservationKind,
    pub title: String,
    /// What was observed: facts, numbers with units, what the screen shows. No interpretation.
    pub observed: String,
    /// What you infer from it (kept separate on purpose).
    #[serde(default)]
    pub inferred: String,
    /// Segment ids this applies to (empty = everyone, discouraged).
    #[serde(default)]
    pub segments: Vec<String>,
    /// Journey step key, e.g. `cart`, `identification`, `shipping`, `payment`, `confirmation`.
    #[serde(default)]
    pub journey_step: Option<String>,
    /// `low` (annoys), `medium` (gets in the way), `high` (blocks some shoppers), `critical` (blocks most).
    pub severity: Severity,
    /// 0..1 — how sure you are that this is real (not how big it is).
    pub confidence: f64,
    /// Evidence ids (E-…) backing it. Experience findings need a screenshot.
    #[serde(default)]
    pub evidence: Vec<String>,
    #[serde(default)]
    pub metrics: BTreeMap<String, f64>,
}

pub struct RecordObservation {
    pub cap: u32,
    /// Whether the model can view the screenshots it takes; decides `basis` (ADR 0021).
    pub model_sees_images: bool,
}

impl SyncTool for RecordObservation {
    type Input = RecordObservationInput;
    fn enum_fields(&self) -> &'static [&'static str] {
        &["kind", "severity"]
    }
    fn name(&self) -> &'static str {
        "record_observation"
    }
    fn description(&self) -> String {
        format!(
            "Record an observation (O-…): what was observed kept separate from what is inferred, the segments \
             and journey step it applies to, severity, confidence and evidence ids. Synthetic shoppers record at \
             most {} findings each, each with a screenshot.",
            if self.cap == 0 { 5 } else { self.cap }
        )
    }
    fn run(&self, ctx: &ToolCtx, i: RecordObservationInput) -> Result<ToolOutput, ToolError> {
        require("title", &i.title)?;
        require("observed", &i.observed)?;
        if !(0.0..=1.0).contains(&i.confidence) {
            return Err(ToolError::invalid("`confidence` is between 0 and 1"));
        }
        let state = ctx.run.blackboard.snapshot();
        check_refs(&state, &i.evidence, "evidence")?;
        let cited = |kinds: &[EvidenceKind]| {
            i.evidence.iter().any(|id| {
                state
                    .evidence
                    .iter()
                    .any(|e| &e.id == id && kinds.contains(&e.kind))
            })
        };
        let cites_screenshot = cited(&[EvidenceKind::Screenshot]);
        let cites_page = cited(&[EvidenceKind::Screenshot, EvidenceKind::PageSnapshot]);
        let mut warnings = segment_warnings(&state, &i.segments);
        if i.segments.is_empty() {
            warnings.push("no `segments`: observations should target segments".to_string());
        }
        if i.evidence.is_empty() {
            warnings.push("no `evidence`: cite at least one evidence id".to_string());
        }
        if ctx.phase == Phase::Taste {
            let cap = if self.cap == 0 { 5 } else { self.cap } as usize;
            let mine = state
                .observations
                .iter()
                .filter(|o| o.created_by == ctx.agent_id)
                .count();
            if mine >= cap {
                return Err(ToolError::Denied(format!(
                    "you already recorded {mine} findings (cap {cap}). Keep only the most important ones; \
                     mention minor issues in finish.open_items."
                )));
            }
            if i.kind == ObservationKind::Experience && !cites_screenshot {
                warnings.push(
                    "experience finding without a screenshot evidence id: take one (browser_screenshot) and cite it"
                        .to_string(),
                );
            }
        }
        let basis = observation_basis(
            &i.kind,
            cites_page,
            cites_screenshot,
            self.model_sees_images,
        );
        let obs = Observation {
            id: String::new(),
            kind: i.kind,
            title: i.title.clone(),
            observed: i.observed,
            inferred: i.inferred,
            segments: i.segments,
            journey_step: i.journey_step,
            severity: i.severity,
            confidence: i.confidence,
            evidence: i.evidence,
            metrics: i.metrics,
            basis,
            created_by: ctx.agent_id.clone(),
        };
        let id = ctx.run.blackboard.add_observation(obs);
        Ok(output(
            format!("Recorded observation {id}."),
            &warnings,
            format!("{id} · {}", crate::util::truncate(&i.title, 80)),
        ))
    }
}

/// What an observation rests on (ADR 0021). Only screen observations get one: every `experience`
/// observation, and a `technical` one that cites a screenshot or page snapshot (one sized from
/// error events doesn't). Among those, `visual` needs a model that can view images and a cited
/// screenshot; the rest are `dom`.
fn observation_basis(
    kind: &ObservationKind,
    cites_page: bool,
    cites_screenshot: bool,
    model_sees_images: bool,
) -> Option<ObservationBasis> {
    let from_screen = match kind {
        ObservationKind::Experience => true,
        ObservationKind::Technical => cites_page,
        _ => false,
    };
    from_screen.then_some(if model_sees_images && cites_screenshot {
        ObservationBasis::Visual
    } else {
        ObservationBasis::Dom
    })
}

// ------------------------------------------------------------------ record_coverage

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RecordCoverageInput {
    /// What was looked at, e.g. `device × step`, `flow:pickup`, `payment page (mobile)`, `coupon field`.
    pub area: String,
    /// `checked`, `no_issue`, `ruled_out`, `skipped` (say why), `needs_follow_up`.
    pub status: CoverageStatus,
    /// How it ended, in one sentence.
    #[serde(default)]
    pub conclusion: String,
    /// The number that decided it, with unit.
    #[serde(default)]
    pub number: Option<String>,
}

pub struct RecordCoverage;

impl SyncTool for RecordCoverage {
    type Input = RecordCoverageInput;
    fn enum_fields(&self) -> &'static [&'static str] {
        &["status"]
    }
    fn name(&self) -> &'static str {
        "record_coverage"
    }
    fn description(&self) -> String {
        "Add a coverage ledger entry: what was looked at and how it ended, so 'not found' is distinguishable \
         from 'not checked'. Record ruled-out cuts too, with the number that ruled them out."
            .into()
    }
    fn run(&self, ctx: &ToolCtx, i: RecordCoverageInput) -> Result<ToolOutput, ToolError> {
        require("area", &i.area)?;
        let mut warnings = vec![];
        if i.conclusion.trim().is_empty() {
            warnings.push("no `conclusion`".to_string());
        }
        let area = i.area.clone();
        ctx.run.blackboard.add_coverage(CoverageEntry {
            area: i.area,
            status: i.status,
            conclusion: i.conclusion,
            number: i.number,
            created_by: ctx.agent_id.clone(),
        });
        Ok(output(
            format!("Coverage recorded for `{area}`."),
            &warnings,
            format!("coverage {area}"),
        ))
    }
}

// ------------------------------------------------------------------ record_shopper

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RecordShopperInput {
    /// Short id, e.g. `mobile-small-cart-hurried`. Generated when omitted.
    #[serde(default)]
    pub id: Option<String>,
    /// Display label, e.g. "Mobile · small cart · wants instant payment · hurried".
    pub label: String,
    /// `mobile`, `desktop` or `tablet`.
    pub device: String,
    /// Behavioral traits: `hurried`, `detail_checker`, `distrustful`, `price_sensitive`, `first_timer`, `loyal`.
    #[serde(default)]
    pub traits: Vec<String>,
    /// Segment ids this shopper represents.
    #[serde(default)]
    pub segments: Vec<String>,
    /// What the shopper tries to accomplish, e.g. "buy 2 items and pick up in store".
    pub mission: String,
    /// Context sampled from real distributions: cart band, payment preference, coupon, first purchase,
    /// region. Never real personal data.
    #[serde(default)]
    pub context: BTreeMap<String, String>,
    /// Share of traffic this shopper represents (0..1), when sampled from data.
    #[serde(default)]
    pub share: Option<f64>,
}

pub struct RecordShopper {
    pub shoppers: Arc<Mutex<Vec<ShopperProfile>>>,
}

const KNOWN_TRAITS: [&str; 6] = [
    "hurried",
    "detail_checker",
    "distrustful",
    "price_sensitive",
    "first_timer",
    "loyal",
];

fn looks_like_pii(s: &str) -> bool {
    let digits_run = s
        .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == ' '))
        .map(|chunk| chunk.chars().filter(|c| c.is_ascii_digit()).count())
        .max()
        .unwrap_or(0);
    let email_like = s.contains('@') && s.contains('.');
    (email_like && !only_reserved_emails(s)) || digits_run >= 9
}

/// Every `@` in `s` belongs to an address on a domain reserved for examples and tests
/// (RFC 2606, RFC 6761): `example.com`, `example.org`, `example.net` or a `.test`, `.example`,
/// `.invalid` or `.localhost` name. Operators put such addresses in goals for test checkouts.
/// Doubtful tokens count as personal: words split only where an address can't continue, so
/// `buyer@testé.fr` keeps its whole domain instead of passing as `buyer@test`.
fn only_reserved_emails(s: &str) -> bool {
    let mut any = false;
    for token in s.split(|c: char| c.is_whitespace() || ",;()<>[]{}\"'`".contains(c)) {
        let Some((_, domain)) = token.rsplit_once('@') else {
            continue;
        };
        any = true;
        // `ana@shop.com.br+qa@example.com` hides a real address before the reserved one.
        if token.matches('@').count() > 1 {
            return false;
        }
        let domain = domain
            .trim_end_matches(['.', ':', '!', '?'])
            .to_ascii_lowercase();
        if !domain
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
        {
            return false;
        }
        let reserved = ["example.com", "example.org", "example.net"]
            .iter()
            .any(|d| domain == *d || domain.ends_with(&format!(".{d}")))
            || ["test", "example", "invalid", "localhost"]
                .iter()
                .any(|tld| domain == *tld || domain.ends_with(&format!(".{tld}")));
        if !reserved {
            return false;
        }
    }
    any
}

impl SyncTool for RecordShopper {
    type Input = RecordShopperInput;
    fn name(&self) -> &'static str {
        "record_shopper"
    }
    fn description(&self) -> String {
        "Define a synthetic shopper for the taste phase: device, behavioral trait(s), mission and context \
         sampled from real distributions when data exists (device, cart band, payment, coupon, first purchase). \
         Record the most representative / most valuable profiles first."
            .into()
    }
    fn run(&self, ctx: &ToolCtx, i: RecordShopperInput) -> Result<ToolOutput, ToolError> {
        require("label", &i.label)?;
        require("mission", &i.mission)?;
        let device = i.device.trim().to_ascii_lowercase();
        if !["mobile", "desktop", "tablet"].contains(&device.as_str()) {
            return Err(ToolError::invalid(
                "`device` must be `mobile`, `desktop` or `tablet`",
            ));
        }
        if let Some(s) = i.share
            && !(0.0..=1.0).contains(&s)
        {
            return Err(ToolError::invalid("`share` is a fraction between 0 and 1"));
        }
        if i.context
            .iter()
            .any(|(k, v)| looks_like_pii(k) || looks_like_pii(v))
            || looks_like_pii(&i.mission)
        {
            return Err(ToolError::Denied(
                "the shopper looks like it contains personal data (an email or a long number). Use bands and \
                 categories only, never real personal data."
                    .into(),
            ));
        }
        let mut warnings = vec![];
        for t in &i.traits {
            if !KNOWN_TRAITS.contains(&t.as_str()) {
                warnings.push(format!(
                    "unknown trait `{t}` (known: {})",
                    KNOWN_TRAITS.join(", ")
                ));
            }
        }
        let mut list = self.shoppers.lock().unwrap_or_else(|e| e.into_inner());
        let id =
            i.id.map(|s| crate::util::slug(&s))
                .unwrap_or_else(|| format!("shopper-{}", list.len() + 1));
        let profile = ShopperProfile {
            id: id.clone(),
            label: i.label.clone(),
            device: device.clone(),
            traits: i.traits,
            segments: i.segments,
            mission: i.mission.clone(),
            context: i.context,
            share: i.share,
        };
        if let Some(existing) = list.iter_mut().find(|s| s.id == id) {
            *existing = profile;
        } else {
            list.push(profile);
        }
        let n = list.len();
        drop(list);
        ctx.run.blackboard.add_note(
            &ctx.agent_id,
            format!("[shopper] {id}: {} ({device}) — {}", i.label, i.mission),
        );
        Ok(output(
            format!("Shopper `{id}` recorded ({n} so far)."),
            &warnings,
            format!("shopper {id}"),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pii_detection() {
        assert!(looks_like_pii("ana@shop.com.br"));
        assert!(looks_like_pii("write to ana @ shop.com.br"));
        assert!(looks_like_pii("123.456.789-00"));
        // Addresses on reserved example and test domains (RFC 2606, RFC 6761) are not personal.
        assert!(!looks_like_pii("checkout as qa+1@example.com"));
        assert!(!looks_like_pii(
            "use buyer@shop.example.org or x@checkout.test."
        ));
        assert!(looks_like_pii("qa@example.com, then ana@shop.com.br"));
        assert!(looks_like_pii("ana@example.com.br"));
        assert!(looks_like_pii("ana@shop.com.br+qa@example.com"));
        assert!(looks_like_pii("ana@@example.com"));
        assert!(looks_like_pii("buyer@testé.fr"));
        assert!(looks_like_pii("buyer@test/x.fr"));
        assert!(!looks_like_pii("pay as (qa@example.com): done!"));
        assert!(!looks_like_pii("buyers <a@example.net>; b@shop.test?"));
        assert!(!looks_like_pii("cart band 100-200"));
        assert!(!looks_like_pii("pix"));
    }

    #[test]
    fn taxonomy_from_prefix() {
        assert_eq!(taxonomy_of("persona:promo", None), Taxonomy::Persona);
        assert_eq!(
            taxonomy_of("device:mobile>visitor:new", None),
            Taxonomy::Dimension
        );
        assert_eq!(
            taxonomy_of("x:y", Some("journey")),
            Taxonomy::Custom("journey".into())
        );
    }
}
