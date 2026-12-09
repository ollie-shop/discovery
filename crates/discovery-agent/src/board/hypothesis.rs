//! Hypothesis tools: `propose_hypothesis`, `update_hypothesis`, `judge_hypothesis`.

use discovery_core::blackboard::BoardState;
use discovery_core::model::*;
use discovery_core::{ToolCtx, ToolError, ToolOutput};
use schemars::JsonSchema;
use serde::Deserialize;

use super::{SyncTool, check_refs, output, require, segment_warnings};
use crate::util::fmt_num;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ProposeHypothesisInput {
    /// `bug` (deterministic failure: fix + monitor, not an experiment), `measurement` (instrumentation
    /// blocking verdicts), `loss` (a located loss vs a reference), `experience` (UX change), `strategy`
    /// (worked elsewhere, transferred), `lever` (business lever, with break-even lift).
    pub kind: HypothesisKind,
    /// Short, specific title (≤ 12 words).
    pub title: String,
    /// "If we {if_we}, then {then}, because {because}" + for whom. `because` cites evidence ids.
    pub statement: HypothesisStatement,
    /// The result that would prove this wrong, in numbers.
    pub falsifier: String,
    pub category: ChangeCategory,
    /// Targeted segment ids (required unless kind is `bug` or `measurement`).
    #[serde(default)]
    pub segments: Vec<String>,
    /// Human-readable path, e.g. `mobile > returning > band:<300`.
    #[serde(default)]
    pub segment_path: Option<String>,
    #[serde(default)]
    pub journey_step: Option<String>,
    /// The change, what exists today (checked, not assumed), owner, level and cost (S/M/L/unknown).
    pub change: ChangeSpec,
    /// Size in conversions/month: low/central/high = 25/50/100% of the located gap closed, with label
    /// (`measured` | `estimate` | `ceiling` (default) | `transferred`), reference and explicit arithmetic.
    /// Unsized hypotheses are allowed but rank last.
    #[serde(default)]
    pub sizing: Option<Sizing>,
    /// Validation plan written before cutting data: prediction in numbers, primary KPI from the ruler,
    /// guardrails, placebo segment, sample size / duration. `ship_and_monitor` for bugs / low traffic.
    #[serde(default)]
    pub validation: Option<ValidationPlan>,
    /// Evidence and observation ids (E-…, O-…) supporting it. Must exist on the board.
    #[serde(default)]
    pub evidence: Vec<String>,
    /// Knowledge pack ids that informed it.
    #[serde(default)]
    pub references: Vec<String>,
    /// Related PRs / issues / tickets.
    #[serde(default)]
    pub related: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

pub struct ProposeHypothesis;

/// Validate a hypothesis against the board. Hard rule violations → `Err`; soft ones → warnings.
pub fn validate_hypothesis(h: &Hypothesis, state: &BoardState) -> Result<Vec<String>, ToolError> {
    require("title", &h.title)?;
    require("falsifier", &h.falsifier)?;
    require("statement.if_we", &h.statement.if_we)?;
    require("statement.then", &h.statement.then)?;
    require("statement.because", &h.statement.because)?;
    require("change.summary", &h.change.summary)?;
    let needs_segments = !matches!(h.kind, HypothesisKind::Bug | HypothesisKind::Measurement);
    if needs_segments && h.segments.is_empty() {
        return Err(ToolError::invalid(format!(
            "a `{:?}` hypothesis needs at least one segment id in `segments` (segment-first: who is it for?). \
             Only `bug` and `measurement` items may omit segments.",
            h.kind
        )
        .to_lowercase()));
    }
    check_refs(state, &h.evidence, "evidence")?;
    let mut warnings = segment_warnings(state, &h.segments);
    match &h.sizing {
        Some(s) => {
            let r = s.per_month;
            if ![r.low, r.central, r.high].iter().all(|x| x.is_finite() && *x >= 0.0) {
                return Err(ToolError::invalid("sizing.per_month values must be finite and ≥ 0"));
            }
            if !(r.low <= r.central && r.central <= r.high) {
                return Err(ToolError::invalid(format!(
                    "sizing.per_month must satisfy low ≤ central ≤ high (got {} / {} / {})",
                    fmt_num(r.low),
                    fmt_num(r.central),
                    fmt_num(r.high)
                )));
            }
            if let Some(v) = s.value_per_month
                && !(v.low <= v.central && v.central <= v.high)
            {
                return Err(ToolError::invalid("sizing.value_per_month must satisfy low ≤ central ≤ high"));
            }
            require("sizing.unit", &s.unit)?;
            require("sizing.reference", &s.reference)?;
            require("sizing.arithmetic", &s.arithmetic)?;
            if s.label == SizingLabel::Transferred && s.transferred_from.as_deref().unwrap_or("").trim().is_empty() {
                return Err(ToolError::invalid("sizing.label `transferred` requires `transferred_from`"));
            }
            if h.kind == HypothesisKind::Lever && s.break_even_lift.is_none() {
                warnings.push(
                    "lever without `sizing.break_even_lift` (c ÷ (m − c)): the lift a test must beat".to_string(),
                );
            }
        }
        // A measurement item adds no orders: it names the line it gates in `validation` instead.
        None if h.kind == HypothesisKind::Measurement => {}
        None => warnings.push(
            "unsized: unsized hypotheses rank last and cannot be accepted; add `sizing` with update_hypothesis"
                .to_string(),
        ),
    }
    match &h.validation {
        Some(v) => {
            require("validation.prediction", &v.prediction)?;
            if h.kind == HypothesisKind::Bug && v.design != ValidationDesign::ShipAndMonitor {
                warnings.push(
                    "bugs are fixed, not A/B tested: use validation.design `ship_and_monitor`"
                        .to_string(),
                );
            }
            if needs_segments
                && v.placebo_segment.is_none()
                && v.design != ValidationDesign::ShipAndMonitor
            {
                warnings.push(
                    "no `validation.placebo_segment`: name a segment that should NOT move"
                        .to_string(),
                );
            }
            if !state.ruler.kpis.is_empty()
                && !state
                    .ruler
                    .kpis
                    .iter()
                    .any(|k| v.primary.metric.starts_with(&k.key))
            {
                warnings.push(format!(
                    "primary KPI `{}` is not on the ruler ({}); use a ruler KPI",
                    v.primary.metric,
                    state
                        .ruler
                        .kpis
                        .iter()
                        .map(|k| k.key.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
        }
        None if h.kind == HypothesisKind::Measurement => warnings.push(
            "no `validation`: a measurement item names the threshold its check settles and the line it gates, with its size"
                .to_string(),
        ),
        None => warnings.push("no `validation` plan: write it before cutting data".to_string()),
    }
    if h.evidence.is_empty() {
        warnings
            .push("no `evidence`: cite the observations / evidence ids it rests on".to_string());
    }
    if h.change.current_state.trim().is_empty() {
        warnings.push(
            "`change.current_state` is empty: check what already exists on the target".to_string(),
        );
    }
    if state.ruler.verdicts_blocked && needs_segments {
        warnings.push(
            "the ruler has a failed check: this item cannot be accepted until the measurement issue is resolved"
                .to_string(),
        );
    }
    if let Some(dup) = state
        .hypotheses
        .iter()
        .find(|o| o.id != h.id && o.title.trim().eq_ignore_ascii_case(h.title.trim()))
    {
        warnings.push(format!(
            "same title as {}: update it instead of duplicating",
            dup.id
        ));
    }
    Ok(warnings)
}

impl SyncTool for ProposeHypothesis {
    type Input = ProposeHypothesisInput;
    fn enum_fields(&self) -> &'static [&'static str] {
        &[
            "kind",
            "category",
            "status",
            "change.cost",
            "sizing.label",
            "validation.design",
            "validation.primary.direction",
            "validation.guardrails[].direction",
        ]
    }
    fn name(&self) -> &'static str {
        "propose_hypothesis"
    }
    fn description(&self) -> String {
        "Propose a typed, segment-targeted, sized, falsifiable hypothesis (H-…). Bugs and measurement issues \
         are typed `bug` / `measurement` (they go to a fix, not an experiment). Sizes are conversions/month \
         with label, reference and arithmetic; cost sits next to impact and never divides it."
            .into()
    }
    fn run(&self, ctx: &ToolCtx, i: ProposeHypothesisInput) -> Result<ToolOutput, ToolError> {
        let h = Hypothesis {
            id: String::new(),
            kind: i.kind,
            title: i.title.trim().to_string(),
            statement: i.statement,
            falsifier: i.falsifier,
            category: i.category,
            segments: i.segments,
            segment_path: i.segment_path,
            journey_step: i.journey_step,
            change: i.change,
            sizing: i.sizing,
            validation: i.validation,
            evidence: i.evidence,
            judgement: None,
            priority: None,
            prototype: None,
            draft: None,
            review: None,
            status: HypothesisStatus::Candidate,
            references: i.references,
            related: i.related,
            tags: i.tags,
            created_by: ctx.agent_id.clone(),
        };
        let state = ctx.run.blackboard.snapshot();
        let warnings = validate_hypothesis(&h, &state)?;
        let title = h.title.clone();
        let id = ctx.run.blackboard.add_hypothesis(h);
        Ok(output(
            format!("Recorded hypothesis {id} (candidate)."),
            &warnings,
            format!("{id} · {}", crate::util::truncate(&title, 80)),
        ))
    }
}

// ------------------------------------------------------------------ update_hypothesis

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpdateHypothesisInput {
    /// Hypothesis id, e.g. `H-002`.
    pub id: String,
    #[serde(default)]
    pub kind: Option<HypothesisKind>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub statement: Option<HypothesisStatement>,
    #[serde(default)]
    pub falsifier: Option<String>,
    #[serde(default)]
    pub category: Option<ChangeCategory>,
    /// Replaces the segment list.
    #[serde(default)]
    pub segments: Option<Vec<String>>,
    #[serde(default)]
    pub segment_path: Option<String>,
    #[serde(default)]
    pub journey_step: Option<String>,
    #[serde(default)]
    pub change: Option<ChangeSpec>,
    #[serde(default)]
    pub sizing: Option<Sizing>,
    #[serde(default)]
    pub validation: Option<ValidationPlan>,
    /// Evidence / observation ids to add.
    #[serde(default)]
    pub add_evidence: Vec<String>,
    /// Only `candidate` (ready to be judged again) or `dropped`. Verdicts are set by judge_hypothesis.
    #[serde(default)]
    pub status: Option<HypothesisStatus>,
    /// Prototype produced for it (prototyper).
    #[serde(default)]
    pub prototype: Option<PrototypeRef>,
    /// Draft applied in the browser with before/after screenshot evidence ids (drafter).
    #[serde(default)]
    pub draft: Option<DraftResult>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    pub related: Option<Vec<String>>,
    #[serde(default)]
    pub references: Option<Vec<String>>,
}

pub struct UpdateHypothesis;

impl SyncTool for UpdateHypothesis {
    type Input = UpdateHypothesisInput;
    fn enum_fields(&self) -> &'static [&'static str] {
        &[
            "kind",
            "category",
            "status",
            "change.cost",
            "sizing.label",
            "validation.design",
            "validation.primary.direction",
            "validation.guardrails[].direction",
            "prototype.kind",
        ]
    }
    fn name(&self) -> &'static str {
        "update_hypothesis"
    }
    fn description(&self) -> String {
        "Patch an existing hypothesis: sizing, validation, change, segments, statement, evidence (added), \
         prototype or draft results, or status (`candidate` after a revision, `dropped`). Only the fields you \
         pass change; the result is re-validated."
            .into()
    }
    fn run(&self, ctx: &ToolCtx, i: UpdateHypothesisInput) -> Result<ToolOutput, ToolError> {
        let state = ctx.run.blackboard.snapshot();
        let Some(current) = state.hypotheses.iter().find(|h| h.id == i.id).cloned() else {
            return Err(ToolError::invalid(format!(
                "unknown hypothesis `{}`; existing: {}",
                i.id,
                state
                    .hypotheses
                    .iter()
                    .map(|h| h.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
        };
        if let Some(s) = i.status
            && !matches!(s, HypothesisStatus::Candidate | HypothesisStatus::Dropped)
        {
            return Err(ToolError::invalid(
                "status can only be set to `candidate` or `dropped` here; verdicts are set with judge_hypothesis",
            ));
        }
        let mut h = current.clone();
        let content_changed = i.kind.is_some()
            || i.statement.is_some()
            || i.sizing.is_some()
            || i.change.is_some()
            || i.segments.is_some()
            || i.validation.is_some()
            || i.falsifier.is_some();
        if let Some(v) = i.kind {
            h.kind = v;
        }
        if let Some(v) = i.title {
            h.title = v;
        }
        if let Some(v) = i.statement {
            h.statement = v;
        }
        if let Some(v) = i.falsifier {
            h.falsifier = v;
        }
        if let Some(v) = i.category {
            h.category = v;
        }
        if let Some(v) = i.segments {
            h.segments = v;
        }
        if let Some(v) = i.segment_path {
            h.segment_path = Some(v);
        }
        if let Some(v) = i.journey_step {
            h.journey_step = Some(v);
        }
        if let Some(v) = i.change {
            h.change = v;
        }
        if let Some(v) = i.sizing {
            h.sizing = Some(v);
        }
        if let Some(v) = i.validation {
            h.validation = Some(v);
        }
        for e in i.add_evidence {
            if !h.evidence.contains(&e) {
                h.evidence.push(e);
            }
        }
        if let Some(v) = i.prototype {
            h.prototype = Some(v);
        }
        if let Some(v) = i.draft {
            h.draft = Some(v);
        }
        if let Some(v) = i.tags {
            h.tags = v;
        }
        if let Some(v) = i.related {
            h.related = v;
        }
        if let Some(v) = i.references {
            h.references = v;
        }
        if let Some(s) = i.status {
            h.status = s;
        } else if content_changed && h.status == HypothesisStatus::NeedsRevision {
            h.status = HypothesisStatus::Candidate;
        }
        let warnings = validate_hypothesis(&h, &state)?;
        let status = h.status;
        ctx.run.blackboard.update_hypothesis(&i.id, move |x| *x = h);
        Ok(output(
            format!("Updated {} (status {:?}).", i.id, status),
            &warnings,
            format!("updated {}", i.id),
        ))
    }
}

// ------------------------------------------------------------------ judge_hypothesis

#[derive(Debug, Deserialize, JsonSchema)]
pub struct JudgeHypothesisInput {
    /// Hypothesis id, e.g. `H-001`.
    pub id: String,
    /// `accept`, `revise` (fixable: say exactly what to fix) or `reject`.
    pub verdict: Verdict,
    /// Fill every check honestly. `accept` requires evidence_backed, falsifiable, correctly_typed,
    /// no_unverified_rules, not_already_present, measurement_sound, sized unless measurement, and
    /// segment_specific unless bug / measurement.
    pub checks: JudgeChecks,
    /// Why, in 2–5 sentences: what holds, what does not, what would change the verdict.
    pub critique: String,
    /// The measurement artifacts / alternative explanations you tried first (at least one).
    pub alternative_explanations: Vec<String>,
}

pub struct JudgeHypothesis;

impl SyncTool for JudgeHypothesis {
    type Input = JudgeHypothesisInput;
    fn enum_fields(&self) -> &'static [&'static str] {
        &["verdict"]
    }
    fn name(&self) -> &'static str {
        "judge_hypothesis"
    }
    fn description(&self) -> String {
        "Give an independent verdict on a hypothesis: fill every check, try measurement artifacts and \
         alternative explanations first, then accept / revise / reject with a critique. Sets status \
         accepted / needs_revision / rejected."
            .into()
    }
    fn run(&self, ctx: &ToolCtx, i: JudgeHypothesisInput) -> Result<ToolOutput, ToolError> {
        require("critique", &i.critique)?;
        if i.alternative_explanations
            .iter()
            .all(|a| a.trim().is_empty())
        {
            return Err(ToolError::invalid(
                "list at least one alternative explanation / measurement artifact you tried in \
                 `alternative_explanations` (e.g. 'event not firing for redirect payments', 'mix shift')",
            ));
        }
        let state = ctx.run.blackboard.snapshot();
        let Some(h) = state.hypotheses.iter().find(|h| h.id == i.id) else {
            return Err(ToolError::invalid(format!(
                "unknown hypothesis `{}`; existing: {}",
                i.id,
                state
                    .hypotheses
                    .iter()
                    .map(|h| h.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
        };
        let exempt = matches!(h.kind, HypothesisKind::Bug | HypothesisKind::Measurement);
        if i.verdict == Verdict::Accept {
            if h.sizing.is_none() && h.kind != HypothesisKind::Measurement {
                return Err(ToolError::invalid(format!(
                    "{} is unsized: unsized items cannot be accepted. Use `revise` and say how to size it.",
                    h.id
                )));
            }
            let c = &i.checks;
            let mut failed: Vec<&str> = vec![];
            for (name, ok) in [
                ("evidence_backed", c.evidence_backed),
                ("falsifiable", c.falsifiable),
                ("correctly_typed", c.correctly_typed),
                ("no_unverified_rules", c.no_unverified_rules),
                ("not_already_present", c.not_already_present),
                ("measurement_sound", c.measurement_sound),
            ] {
                if !ok {
                    failed.push(name);
                }
            }
            if !c.sized && h.kind != HypothesisKind::Measurement {
                failed.push("sized");
            }
            if !c.segment_specific && !exempt {
                failed.push("segment_specific");
            }
            if !failed.is_empty() {
                return Err(ToolError::invalid(format!(
                    "inconsistent verdict: `accept` but these checks are false: {}. Use `revise` or `reject`.",
                    failed.join(", ")
                )));
            }
            if state.ruler.verdicts_blocked && !exempt {
                return Err(ToolError::invalid(
                    "the measurement ruler has a failed check (verdicts blocked): only `bug` / `measurement` items \
                     can be accepted. Use `revise` and point at the measurement fix.",
                ));
            }
        }
        let status = match i.verdict {
            Verdict::Accept => HypothesisStatus::Accepted,
            Verdict::Revise => HypothesisStatus::NeedsRevision,
            Verdict::Reject => HypothesisStatus::Rejected,
        };
        let judgement = Judgement {
            verdict: i.verdict,
            critique: i.critique,
            checks: i.checks,
            alternative_explanations: i.alternative_explanations,
            judge: ctx.agent_id.clone(),
        };
        ctx.run.blackboard.update_hypothesis(&i.id, move |x| {
            x.judgement = Some(judgement);
            x.status = status;
        });
        Ok(output(
            format!("{}: {:?} → status {:?}.", i.id, i.verdict, status),
            &[],
            format!("{} {:?}", i.id, i.verdict),
        ))
    }
}
