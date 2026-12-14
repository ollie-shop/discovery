//! Ranking, `report.json` assembly and `report.md` rendering.
//!
//! Rank = status group (accepted > needs revision > candidate > rejected), then central size per
//! month descending (unsized last). Cost is shown next to impact and never divides it.

use std::cmp::Ordering;
use std::fmt::Write as _;
use std::path::Path;

use chrono::Utc;
use discovery_core::blackboard::BoardState;
use discovery_core::model::*;
use discovery_core::{
    DataCoverage, Report, RunInfo, SCHEMA_VERSION, TargetContext, with_stability,
};

use crate::util::{fmt_metric, fmt_num, fmt_pct};

pub const RANK_METHOD: &str = "central-size:v1";

fn status_group(s: HypothesisStatus) -> u8 {
    match s {
        HypothesisStatus::Accepted
        | HypothesisStatus::Picked
        | HypothesisStatus::Testing
        | HypothesisStatus::Won => 0,
        HypothesisStatus::NeedsRevision => 1,
        HypothesisStatus::Candidate => 2,
        HypothesisStatus::Rejected => 3,
        HypothesisStatus::Lost | HypothesisStatus::Dropped => 4,
    }
}

fn id_num(id: &str) -> u64 {
    id.rsplit('-')
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(u64::MAX)
}

/// Ordering used for ranking.
pub fn compare(a: &Hypothesis, b: &Hypothesis) -> Ordering {
    status_group(a.status)
        .cmp(&status_group(b.status))
        .then_with(|| b.sizing.is_some().cmp(&a.sizing.is_some()))
        .then_with(|| {
            b.central_size()
                .partial_cmp(&a.central_size())
                .unwrap_or(Ordering::Equal)
        })
        .then_with(|| id_num(&a.id).cmp(&id_num(&b.id)))
}

/// Sort best-first and set `priority` on every hypothesis.
pub fn rank_hypotheses(hs: &mut [Hypothesis]) {
    hs.sort_by(compare);
    for (i, h) in hs.iter_mut().enumerate() {
        let size = match &h.sizing {
            Some(s) => format!(
                "{} {}/month central ({})",
                fmt_num(s.per_month.central),
                s.unit,
                label(s.label)
            ),
            None => "unsized (ranks last in its group)".into(),
        };
        h.priority = Some(Priority {
            rank: (i + 1) as u32,
            method: RANK_METHOD.into(),
            rationale: format!(
                "{} · {size} · cost {}",
                status_str(h.status),
                cost(h.change.cost)
            ),
        });
    }
}

/// The one item to do first: the top accepted experience / strategy / lever (then loss), else the
/// top accepted item of any kind. `hs` must be ranked.
pub fn pick_recommended(hs: &[Hypothesis]) -> Option<String> {
    let accepted = || hs.iter().filter(|h| h.status == HypothesisStatus::Accepted);
    accepted()
        .find(|h| {
            matches!(
                h.kind,
                HypothesisKind::Experience | HypothesisKind::Strategy | HypothesisKind::Lever
            )
        })
        .or_else(|| accepted().find(|h| h.kind == HypothesisKind::Loss))
        .or_else(|| accepted().next())
        .map(|h| h.id.clone())
}

/// Everything besides the board needed to assemble the report.
pub struct ReportInputs {
    pub run: RunInfo,
    pub target: TargetContext,
    pub coverage: DataCoverage,
    /// Executive summary from the reporter agent (empty → generated).
    pub summary: Option<String>,
    pub next_steps: Vec<String>,
    pub highlight_cap: u32,
}

/// Assemble the report from a board snapshot (ranks hypotheses, picks the recommended item).
pub fn build_report(state: &BoardState, inp: ReportInputs) -> Report {
    let mut hypotheses = state.hypotheses.clone();
    rank_hypotheses(&mut hypotheses);
    let recommended = pick_recommended(&hypotheses);
    let summary = match inp.summary.filter(|s| !s.trim().is_empty()) {
        Some(s) => s,
        None => generated_summary(
            state,
            &hypotheses,
            recommended.as_deref(),
            &inp.coverage,
            inp.highlight_cap,
        ),
    };
    let next_steps = if inp.next_steps.is_empty() {
        generated_next_steps(&hypotheses, recommended.as_deref())
    } else {
        inp.next_steps
    };
    Report {
        schema_version: SCHEMA_VERSION.into(),
        run: inp.run,
        target: inp.target,
        data_coverage: inp.coverage,
        summary,
        recommended,
        measurement: state.ruler.clone(),
        gap: state.gap.clone(),
        segments: state.segments.clone(),
        observations: state.observations.clone(),
        hypotheses,
        coverage: state.coverage.clone(),
        evidence: state.evidence.clone(),
        next_steps,
    }
}

fn size_text(h: &Hypothesis) -> String {
    match &h.sizing {
        Some(s) => format!(
            "{}–{}–{} {}/month ({})",
            fmt_num(s.per_month.low),
            fmt_num(s.per_month.central),
            fmt_num(s.per_month.high),
            s.unit,
            label(s.label)
        ),
        None => "unsized".into(),
    }
}

/// Code-generated summary (used when no reporter summary exists).
pub fn generated_summary(
    state: &BoardState,
    ranked: &[Hypothesis],
    recommended: Option<&str>,
    coverage: &DataCoverage,
    highlight_cap: u32,
) -> String {
    let mut s = String::new();
    let _ = writeln!(
        s,
        "Data level: {}.",
        snake(&format!("{:?}", coverage.level))
    );
    if let Some(k) = state.ruler.kpis.first() {
        let _ = writeln!(
            s,
            "Ruler: `{}` = {} ÷ {} (unit {}, window {}).",
            k.key, k.numerator, k.denominator, k.unit, k.window
        );
    }
    if state.ruler.verdicts_blocked {
        s.push_str("⚠ A measurement check failed: verdicts on affected KPIs are blocked.\n");
    }
    if let Some(g) = &state.gap {
        let explained: f64 = g
            .contributions
            .iter()
            .filter(|c| c.kind != ContributionKind::Unexplained)
            .map(|c| c.value)
            .sum();
        let _ = writeln!(
            s,
            "Gap: N = {} {} vs {}; {} explained ({}).",
            fmt_num(g.total),
            g.unit,
            g.reference,
            fmt_num(explained),
            if g.total > 0.0 {
                fmt_pct(explained / g.total)
            } else {
                "n/a".into()
            }
        );
    }
    let bugs: Vec<&Hypothesis> = ranked
        .iter()
        .filter(|h| h.kind == HypothesisKind::Bug && h.status == HypothesisStatus::Accepted)
        .collect();
    if let Some(b) = bugs.first() {
        let _ = writeln!(
            s,
            "Fix first: bug {} — {} ({}); a fix, not an experiment.",
            b.id,
            b.title,
            size_text(b)
        );
    }
    match recommended.and_then(|id| ranked.iter().find(|h| h.id == id)) {
        Some(h) => {
            let _ = writeln!(
                s,
                "★ Recommended: {} — {} for {} · {} · cost {}.",
                h.id,
                h.title,
                if h.segments.is_empty() {
                    "all".into()
                } else {
                    h.segments.join(", ")
                },
                size_text(h),
                cost(h.change.cost)
            );
        }
        None => s.push_str("No hypothesis was accepted by the judge; see the backlog.\n"),
    }
    let accepted = ranked
        .iter()
        .filter(|h| h.status == HypothesisStatus::Accepted)
        .count();
    let _ = writeln!(
        s,
        "{} hypotheses ({} accepted); top {} highlighted, the rest is backlog.",
        ranked.len(),
        accepted,
        highlight_cap.max(1)
    );
    s
}

fn generated_next_steps(ranked: &[Hypothesis], recommended: Option<&str>) -> Vec<String> {
    let mut out = vec![];
    for h in ranked
        .iter()
        .filter(|h| h.status == HypothesisStatus::Accepted && h.kind == HypothesisKind::Bug)
    {
        out.push(format!(
            "Fix {} ({}) and monitor affected sessions before/after the deploy.",
            h.id, h.title
        ));
    }
    for h in ranked
        .iter()
        .filter(|h| h.status == HypothesisStatus::Accepted && h.kind == HypothesisKind::Measurement)
    {
        out.push(format!(
            "Fix the measurement issue {} before reading experiments.",
            h.id
        ));
    }
    if let Some(h) = recommended.and_then(|id| ranked.iter().find(|h| h.id == id))
        && h.kind != HypothesisKind::Bug
    {
        let how = h
            .validation
            .as_ref()
            .map(|v| snake(&format!("{:?}", v.design)))
            .unwrap_or_else(|| "a validation plan".into());
        out.push(format!(
            "Validate {} ({}) with {how}; write the prediction and read date before launch.",
            h.id, h.title
        ));
    }
    let revise: Vec<&str> = ranked
        .iter()
        .filter(|h| h.status == HypothesisStatus::NeedsRevision)
        .map(|h| h.id.as_str())
        .collect();
    if !revise.is_empty() {
        out.push(format!(
            "Address the judge's critique for {} and re-run the judge.",
            revise.join(", ")
        ));
    }
    out
}

// ------------------------------------------------------------------ markdown

fn snake(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if c.is_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

fn label(l: SizingLabel) -> &'static str {
    match l {
        SizingLabel::Measured => "measured",
        SizingLabel::Estimate => "estimate",
        SizingLabel::Ceiling => "ceiling",
        SizingLabel::Transferred => "transferred",
    }
}

fn cost(e: Effort) -> &'static str {
    match e {
        Effort::S => "S",
        Effort::M => "M",
        Effort::L => "L",
        Effort::Unknown => "?",
    }
}

fn status_str(s: HypothesisStatus) -> String {
    snake(&format!("{s:?}"))
}

fn verdict_str(h: &Hypothesis) -> String {
    match &h.judgement {
        Some(j) => snake(&format!("{:?}", j.verdict)),
        None => "—".into(),
    }
}

/// Marks an experience observation whose screenshots the model could not view (ADR 0021): its
/// claims about layout and looks come from page text and measurements, not from the screen.
pub(crate) fn dom_only_mark(o: &Observation) -> &'static str {
    if o.kind == ObservationKind::Experience && o.basis == Some(ObservationBasis::Dom) {
        " (DOM only: layout not seen)"
    } else {
        ""
    }
}

fn basis_str(o: &Observation) -> String {
    o.basis
        .map(|b| snake(&format!("{b:?}")))
        .unwrap_or_default()
}

/// Escape a value for a markdown table cell.
fn cell(s: &str) -> String {
    let s = s
        .replace('|', "\\|")
        .replace("\r\n", " ")
        .replace('\n', " ");
    if s.trim().is_empty() { "—".into() } else { s }
}

fn anchor(id: &str) -> String {
    id.to_ascii_lowercase()
}

/// Render `report.md`.
pub fn render_markdown(r: &Report, highlight_cap: u32) -> String {
    let mut s = String::new();
    let cap = highlight_cap.max(1) as usize;
    let _ = writeln!(s, "# Discovery report — {}\n", r.target.display_name);
    let tokens = r.run.usage.total_tokens();
    let cost_usd = r
        .run
        .usage
        .cost_usd
        .map(|c| format!(" · ${c:.2}"))
        .unwrap_or_default();
    let _ = writeln!(
        s,
        "Run `{}` · profile `{}` · model `{}` · status **{}** · data level **{}** · {} · {} LLM calls · {} tokens{}\n",
        r.run.id,
        r.run.profile,
        r.run.model,
        snake(&format!("{:?}", r.run.status)),
        snake(&format!("{:?}", r.data_coverage.level)),
        r.run.started_at.format("%Y-%m-%d %H:%M UTC"),
        r.run.usage.llm_calls,
        fmt_num(tokens as f64),
        cost_usd
    );
    if let Some(g) = &r.run.goal {
        let _ = writeln!(s, "**Goal:** {g}\n");
    }

    s.push_str("## Summary\n\n");
    let _ = writeln!(s, "{}\n", r.summary.trim());

    let by_id = |id: &str| r.hypotheses.iter().find(|h| h.id == id);
    if let Some(h) = r.recommended.as_deref().and_then(by_id) {
        s.push_str("## ★ Recommended\n\n");
        let _ = writeln!(
            s,
            "**[{}](#{}) — {}** ({}, {})\n",
            h.id,
            anchor(&h.id),
            h.title,
            snake(&format!("{:?}", h.kind)),
            segs(h)
        );
        let _ = writeln!(
            s,
            "- **Size:** {} · **Cost:** {}",
            size_text(h),
            cost(h.change.cost)
        );
        let _ = writeln!(
            s,
            "- **If we** {}, **then** {}, **because** {}.",
            h.statement.if_we, h.statement.then, h.statement.because
        );
        if let Some(v) = &h.validation {
            let _ = writeln!(
                s,
                "- **Validate:** {} on `{}` — {}",
                snake(&format!("{:?}", v.design)),
                v.primary.metric,
                v.prediction
            );
        }
        let _ = writeln!(s, "- **Falsifier:** {}\n", h.falsifier);
    }

    let highlights: Vec<&Hypothesis> = r
        .hypotheses
        .iter()
        .filter(|h| h.status == HypothesisStatus::Accepted)
        .take(cap)
        .collect();
    if !highlights.is_empty() {
        let _ = writeln!(s, "## Highlights (top {})\n", highlights.len());
        for (i, h) in highlights.iter().enumerate() {
            let star = if Some(h.id.as_str()) == r.recommended.as_deref() {
                "★ "
            } else {
                ""
            };
            let bug = if h.kind == HypothesisKind::Bug {
                " — **bug: fix, not an experiment**"
            } else {
                ""
            };
            let _ = writeln!(
                s,
                "{}. {star}**{}** {} — {} · cost {}{bug}",
                i + 1,
                h.id,
                h.title,
                size_text(h),
                cost(h.change.cost)
            );
        }
        s.push('\n');
    }

    // Ruler
    s.push_str("## Measurement ruler\n\n");
    if r.measurement.kpis.is_empty() {
        s.push_str("No KPI defined (no data source, or the data phase did not run).\n\n");
    } else {
        s.push_str("| KPI | Numerator | Denominator | Unit | Window | Value | Sources |\n|---|---|---|---|---|---|---|\n");
        for k in &r.measurement.kpis {
            let _ = writeln!(
                s,
                "| `{}` {} | {} | {} | {} | {} | {} | {} |",
                k.key,
                cell(&k.label),
                cell(&k.numerator),
                cell(&k.denominator),
                cell(&k.unit),
                cell(&k.window),
                k.value
                    .map(|v| fmt_metric(&format!("{} {}", k.key, k.label), v))
                    .unwrap_or_else(|| "—".into()),
                cell(&k.sources.join(", "))
            );
        }
        s.push('\n');
    }
    if !r.measurement.checks.is_empty() {
        s.push_str("| Check | Status | Detail |\n|---|---|---|\n");
        for c in &r.measurement.checks {
            let _ = writeln!(
                s,
                "| `{}` {} | {} | {} |",
                c.id,
                cell(&c.label),
                snake(&format!("{:?}", c.status)),
                cell(&c.detail)
            );
        }
        s.push('\n');
    }
    if r.measurement.verdicts_blocked {
        s.push_str("> ⚠ **Verdicts blocked:** a measurement check failed; findings that depend on it are `measurement` items.\n\n");
    }

    // Gap
    s.push_str("## Gap account\n\n");
    match &r.gap {
        None => s.push_str("Not computed.\n\n"),
        Some(g) => {
            let _ = writeln!(
                s,
                "**N = {} {}** on `{}` vs {}.\n",
                fmt_num(g.total),
                g.unit,
                g.kpi,
                g.reference
            );
            let _ = writeln!(s, "Arithmetic: {}\n", g.arithmetic);
            if !g.contributions.is_empty() {
                s.push_str("| Contribution | Kind | Segment | Missing conversions | Share | Evidence |\n|---|---|---|---|---|---|\n");
                for c in &g.contributions {
                    let _ = writeln!(
                        s,
                        "| {} | {} | {} | {} {} | {} | {} |",
                        cell(&c.label),
                        snake(&format!("{:?}", c.kind)),
                        cell(c.segment.as_deref().unwrap_or("")),
                        fmt_num(c.value),
                        g.unit,
                        fmt_pct(c.share),
                        cell(&c.evidence.join(", "))
                    );
                }
                let sum: f64 = g.contributions.iter().map(|c| c.value).sum();
                let _ = writeln!(
                    s,
                    "| **Total attributed** | | | **{} {}** | {} | |\n",
                    fmt_num(sum),
                    g.unit,
                    if g.total > 0.0 {
                        fmt_pct(sum / g.total)
                    } else {
                        "—".into()
                    }
                );
            }
            if !g.notes.is_empty() {
                let _ = writeln!(s, "{}\n", g.notes);
            }
        }
    }

    // Segments
    s.push_str("## Segments\n\n");
    if r.segments.is_empty() {
        s.push_str("None recorded.\n\n");
    } else {
        s.push_str("| Segment | Taxonomy | Size | Share | Key metrics | Δ vs overall | z | Source |\n|---|---|---|---|---|---|---|---|\n");
        for g in &r.segments {
            let metrics: Vec<String> = g
                .metrics
                .iter()
                .take(4)
                .map(|(k, v)| format!("{k} {}", fmt_metric(k, *v)))
                .collect();
            let deltas: Vec<String> = g
                .deltas_vs_overall
                .iter()
                .take(3)
                .map(|(k, v)| format!("{k} {:+.1}%", v * 100.0))
                .collect();
            let taxonomy = match &g.taxonomy {
                Taxonomy::Custom(c) => c.clone(),
                t => snake(&format!("{t:?}")),
            };
            let _ = writeln!(
                s,
                "| `{}` {} | {} | {} | {} | {} | {} | {} | {} |",
                g.id,
                cell(&g.label),
                taxonomy,
                g.size
                    .as_ref()
                    .map(|z| fmt_num(z.count as f64))
                    .unwrap_or_else(|| "—".into()),
                g.size
                    .as_ref()
                    .map(|z| fmt_pct(z.share))
                    .unwrap_or_else(|| "—".into()),
                cell(&metrics.join(", ")),
                cell(&deltas.join(", ")),
                g.z_score
                    .map(|z| format!("{z:.2}"))
                    .unwrap_or_else(|| "—".into()),
                snake(&format!("{:?}", g.source))
            );
        }
        s.push('\n');
    }

    // Hypotheses table
    s.push_str("## Hypotheses\n\n");
    if r.hypotheses.is_empty() {
        s.push_str("None proposed.\n\n");
    } else {
        s.push_str("| # | ID | Kind | Title | Segments | Size/month (low–central–high) | Label | Cost | Status | Verdict |\n|---|---|---|---|---|---|---|---|---|---|\n");
        for h in &r.hypotheses {
            let rank = h
                .priority
                .as_ref()
                .map(|p| p.rank.to_string())
                .unwrap_or_default();
            let star = if Some(h.id.as_str()) == r.recommended.as_deref() {
                "★ "
            } else {
                ""
            };
            let (size, lab) = match &h.sizing {
                Some(z) => (
                    format!(
                        "{}–{}–{} {}",
                        fmt_num(z.per_month.low),
                        fmt_num(z.per_month.central),
                        fmt_num(z.per_month.high),
                        z.unit
                    ),
                    label(z.label).to_string(),
                ),
                None => ("unsized".into(), "—".into()),
            };
            let _ = writeln!(
                s,
                "| {rank} | {star}[{}](#{}) | {} | {} | {} | {} | {} | {} | {} | {} |",
                h.id,
                anchor(&h.id),
                snake(&format!("{:?}", h.kind)),
                cell(&h.title),
                cell(&h.segments.join(", ")),
                size,
                lab,
                cost(h.change.cost),
                status_str(h.status),
                verdict_str(h)
            );
        }
        s.push('\n');
        for h in &r.hypotheses {
            hypothesis_detail(&mut s, h, r);
        }
    }

    observations_section(&mut s, &r.observations);

    // Coverage
    s.push_str("## Coverage\n\n");
    if r.coverage.is_empty() {
        s.push_str("No coverage entries.\n\n");
    } else {
        s.push_str("| Area | Status | Conclusion | Number | By |\n|---|---|---|---|---|\n");
        for c in &r.coverage {
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {} |",
                cell(&c.area),
                snake(&format!("{:?}", c.status)),
                cell(&c.conclusion),
                cell(c.number.as_deref().unwrap_or("")),
                cell(&c.created_by)
            );
        }
        s.push('\n');
    }

    // Evidence
    s.push_str("## Evidence index\n\n");
    if r.evidence.is_empty() {
        s.push_str("No evidence recorded.\n\n");
    } else {
        s.push_str("| ID | Kind | Summary | Source | Confidence | Window | Replicated in | Path / URL |\n|---|---|---|---|---|---|---|---|\n");
        for e in &r.evidence {
            let loc = match (&e.path, &e.url) {
                (Some(p), _) => format!("[{p}]({p})"),
                (None, Some(u)) => u.clone(),
                _ => String::new(),
            };
            let _ = writeln!(
                s,
                "| <a id=\"{}\"></a>{} | {} | {} | {} | {} | {} | {} | {} |",
                anchor(&e.id),
                e.id,
                snake(&format!("{:?}", e.kind)),
                cell(&e.summary),
                cell(&e.source),
                snake(&format!("{:?}", e.confidence)),
                cell(e.window.as_deref().unwrap_or("")),
                cell(e.replicated_in.as_deref().unwrap_or("")),
                cell(&loc)
            );
        }
        s.push('\n');
    }

    if !r.next_steps.is_empty() {
        s.push_str("## Next steps\n\n");
        for (i, n) in r.next_steps.iter().enumerate() {
            let _ = writeln!(s, "{}. {}", i + 1, n);
        }
        s.push('\n');
    }
    phase_table(&mut s, &r.run);
    let _ = writeln!(
        s,
        "---\nGenerated by discovery {} · report schema {} · {}",
        with_stability(&r.run.harness_version),
        r.schema_version,
        Utc::now().format("%Y-%m-%d %H:%M UTC")
    );
    s
}

/// The observations table and list. Experience observations made without viewing their
/// screenshots carry [`dom_only_mark`].
fn observations_section(s: &mut String, observations: &[Observation]) {
    s.push_str("## Observations\n\n");
    if observations.is_empty() {
        s.push_str("None recorded.\n\n");
    } else {
        s.push_str("| ID | Kind | Title | Segments | Step | Severity | Confidence | Basis | Evidence |\n|---|---|---|---|---|---|---|---|---|\n");
        for o in observations {
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {} | {} | {:.2} | {} | {} |",
                o.id,
                snake(&format!("{:?}", o.kind)),
                cell(&o.title),
                cell(&o.segments.join(", ")),
                cell(o.journey_step.as_deref().unwrap_or("")),
                snake(&format!("{:?}", o.severity)),
                o.confidence,
                cell(&basis_str(o)),
                cell(&o.evidence.join(", "))
            );
        }
        s.push('\n');
        for o in observations {
            let _ = writeln!(
                s,
                "- **{}** {}{} — *Observed:* {}{}",
                o.id,
                o.title,
                dom_only_mark(o),
                o.observed.trim(),
                if o.inferred.trim().is_empty() {
                    String::new()
                } else {
                    format!(" *Inferred:* {}", o.inferred.trim())
                }
            );
        }
        s.push('\n');
    }
}

/// `850ms`, `4.6s`, `15m10s`, as in the TUI.
fn fmt_ms(ms: u64) -> String {
    match ms {
        0..1_000 => format!("{ms}ms"),
        1_000..60_000 => format!("{:.1}s", ms as f64 / 1000.0),
        _ => format!("{}m{:02}s", ms / 60_000, (ms % 60_000) / 1000),
    }
}

fn phase_table(s: &mut String, run: &RunInfo) {
    if run.phase_stats.is_empty() {
        return;
    }
    let usd = |c: Option<f64>| c.map(|c| format!("${c:.2}")).unwrap_or_else(|| "—".into());
    s.push_str("## Time and cost by phase\n\n");
    s.push_str("| Phase | Time | LLM calls | Output tokens | Total tokens | Cost |\n|---|---|---|---|---|---|\n");
    for p in &run.phase_stats {
        let time = if p.skipped {
            "skipped".to_string()
        } else {
            fmt_ms(p.duration_ms)
        };
        let _ = writeln!(
            s,
            "| {} | {time} | {} | {} | {} | {} |",
            p.phase.as_str(),
            p.usage.llm_calls,
            fmt_num(p.usage.output_tokens as f64),
            fmt_num(p.usage.total_tokens() as f64),
            usd(p.usage.cost_usd)
        );
    }
    let wall = run
        .finished_at
        .and_then(|f| u64::try_from((f - run.started_at).num_milliseconds()).ok())
        .map(fmt_ms)
        .unwrap_or_default();
    let _ = writeln!(
        s,
        "| **Run** | **{wall}** | **{}** | **{}** | **{}** | **{}** |\n",
        run.usage.llm_calls,
        fmt_num(run.usage.output_tokens as f64),
        fmt_num(run.usage.total_tokens() as f64),
        usd(run.usage.cost_usd)
    );
}

fn segs(h: &Hypothesis) -> String {
    match (&h.segment_path, h.segments.is_empty()) {
        (Some(p), _) => p.clone(),
        (None, false) => h.segments.join(", "),
        (None, true) => "all".into(),
    }
}

fn evidence_ref(id: &str, r: &Report) -> String {
    if let Some(e) = r.evidence.iter().find(|e| e.id == id) {
        format!("[{id}](#{}) {}", anchor(id), e.summary)
    } else if let Some(o) = r.observations.iter().find(|o| o.id == id) {
        format!("{id} {}", o.title)
    } else {
        id.to_string()
    }
}

fn hypothesis_detail(s: &mut String, h: &Hypothesis, r: &Report) {
    let star = if Some(h.id.as_str()) == r.recommended.as_deref() {
        "★ "
    } else {
        ""
    };
    let _ = writeln!(
        s,
        "### <a id=\"{}\"></a>{star}{} — {}\n",
        anchor(&h.id),
        h.id,
        h.title
    );
    let _ = writeln!(
        s,
        "*{}* · status **{}** · category {} · step {} · segments {}{}\n",
        snake(&format!("{:?}", h.kind)),
        status_str(h.status),
        snake(&format!("{:?}", h.category)),
        h.journey_step.as_deref().unwrap_or("—"),
        segs(h),
        h.priority
            .as_ref()
            .map(|p| format!(" · rank {}", p.rank))
            .unwrap_or_default()
    );
    if h.kind == HypothesisKind::Bug {
        s.push_str("> Bug: a deterministic failure — fix it and monitor; not an experiment.\n\n");
    }
    let _ = writeln!(
        s,
        "- **Statement:** If we {}, then {}, because {}. *For:* {}",
        h.statement.if_we, h.statement.then, h.statement.because, h.statement.for_whom
    );
    let _ = writeln!(s, "- **Falsifier:** {}", h.falsifier);
    match &h.sizing {
        Some(z) => {
            let _ = writeln!(
                s,
                "- **Size:** {} — reference: {}",
                size_text(h),
                z.reference
            );
            let _ = writeln!(s, "  - Arithmetic: {}", z.arithmetic);
            if let Some(v) = &z.value_per_month {
                let cur = z.currency.clone().unwrap_or_default();
                let _ = writeln!(
                    s,
                    "  - Value: {}–{}–{} {cur}/month",
                    fmt_num(v.low),
                    fmt_num(v.central),
                    fmt_num(v.high)
                );
            }
            if let Some(p) = z.pct_of_revenue {
                let _ = writeln!(s, "  - {} of monthly revenue (central)", fmt_pct(p));
            }
            if let Some(b) = z.break_even_lift {
                let _ = writeln!(
                    s,
                    "  - Break-even lift: {} (the lift a test must beat, not a verdict)",
                    fmt_pct(b)
                );
            }
            if let Some(e) = z.eligible_per_month {
                let _ = writeln!(s, "  - Eligible: {} {}/month", fmt_num(e), z.unit);
            }
            if let Some(t) = &z.transferred_from {
                let _ = writeln!(s, "  - Transferred from: {t}");
            }
        }
        None => s.push_str("- **Size:** unsized — ranks last in its group.\n"),
    }
    let c = &h.change;
    let _ = writeln!(
        s,
        "- **Change:** {} · cost **{}**{}{}",
        c.summary,
        cost(c.cost),
        c.level
            .as_ref()
            .map(|l| format!(" · level {l}"))
            .unwrap_or_default(),
        c.owner
            .as_ref()
            .map(|o| format!(" · owner {o}"))
            .unwrap_or_default()
    );
    if !c.details.is_empty() {
        let _ = writeln!(s, "  - Details: {}", c.details);
    }
    if !c.current_state.is_empty() {
        let _ = writeln!(s, "  - Today: {}", c.current_state);
    }
    if !c.surfaces.is_empty() {
        let _ = writeln!(s, "  - Surfaces: {}", c.surfaces.join(", "));
    }
    for hint in &c.implementation_hints {
        let _ = writeln!(s, "  - Hint: {hint}");
    }
    match &h.validation {
        Some(v) => {
            let _ = writeln!(
                s,
                "- **Validation:** {} · audience: {}",
                snake(&format!("{:?}", v.design)),
                v.audience
            );
            let _ = writeln!(
                s,
                "  - Primary: `{}` ({}){}",
                v.primary.metric,
                snake(&format!("{:?}", v.primary.direction)),
                v.primary
                    .baseline
                    .map(|b| format!(", baseline {}", fmt_num(b)))
                    .unwrap_or_default()
            );
            let _ = writeln!(s, "  - Prediction: {}", v.prediction);
            if !v.guardrails.is_empty() {
                let g: Vec<String> = v
                    .guardrails
                    .iter()
                    .map(|g| format!("`{}`", g.metric))
                    .collect();
                let _ = writeln!(s, "  - Guardrails: {}", g.join(", "));
            }
            if let Some(p) = &v.placebo_segment {
                let _ = writeln!(s, "  - Placebo segment: `{p}`");
            }
            let mut sizing = vec![];
            if let Some(m) = v.min_detectable_effect {
                sizing.push(format!("MDE {}", fmt_pct(m)));
            }
            if let Some(n) = v.sample_size_per_arm {
                sizing.push(format!("{} per arm", fmt_num(n as f64)));
            }
            if let Some(d) = v.est_duration_days {
                sizing.push(format!("~{} days", fmt_num(d)));
            }
            if !sizing.is_empty() {
                let _ = writeln!(s, "  - Sample: {}", sizing.join(" · "));
            }
            if !v.notes.is_empty() {
                let _ = writeln!(s, "  - Notes: {}", v.notes);
            }
        }
        None => s.push_str("- **Validation:** not written.\n"),
    }
    if !h.evidence.is_empty() {
        s.push_str("- **Evidence:**\n");
        for e in &h.evidence {
            let _ = writeln!(s, "  - {}", evidence_ref(e, r));
        }
    }
    if let Some(j) = &h.judgement {
        let failed: Vec<&str> = [
            ("evidence_backed", j.checks.evidence_backed),
            ("segment_specific", j.checks.segment_specific),
            ("sized", j.checks.sized),
            ("falsifiable", j.checks.falsifiable),
            ("replicated", j.checks.replicated),
            ("not_already_present", j.checks.not_already_present),
            ("no_unverified_rules", j.checks.no_unverified_rules),
            ("correctly_typed", j.checks.correctly_typed),
            ("measurement_sound", j.checks.measurement_sound),
            ("non_duplicate", j.checks.non_duplicate),
        ]
        .into_iter()
        .filter(|(_, ok)| !ok)
        .map(|(n, _)| n)
        .collect();
        let _ = writeln!(
            s,
            "- **Judge ({}):** {} — {}",
            if j.judge.is_empty() {
                "judge"
            } else {
                &j.judge
            },
            snake(&format!("{:?}", j.verdict)),
            j.critique
        );
        if !failed.is_empty() {
            let _ = writeln!(s, "  - Failed checks: {}", failed.join(", "));
        }
        if !j.alternative_explanations.is_empty() {
            let _ = writeln!(
                s,
                "  - Alternatives tried: {}",
                j.alternative_explanations.join("; ")
            );
        }
    }
    if let Some(p) = &h.prototype {
        let files: Vec<String> = p.files.iter().map(|f| format!("[{f}]({f})")).collect();
        let _ = writeln!(
            s,
            "- **Prototype ({}, {}):** {}",
            snake(&format!("{:?}", p.kind)),
            p.provider,
            if files.is_empty() {
                "—".into()
            } else {
                files.join(", ")
            }
        );
    }
    if let Some(d) = &h.draft {
        let _ = writeln!(
            s,
            "- **Draft:** {} via {} · before {} · after {}{}",
            if d.applied { "applied" } else { "not applied" },
            d.method,
            if d.before.is_empty() {
                "—".into()
            } else {
                d.before.join(", ")
            },
            if d.after.is_empty() {
                "—".into()
            } else {
                d.after.join(", ")
            },
            if d.notes.is_empty() {
                String::new()
            } else {
                format!(" — {}", d.notes)
            }
        );
    }
    s.push('\n');
}

/// Write `report.json` and `report.md` into the run directory.
pub fn write_report(
    report: &Report,
    paths: &discovery_core::RunPaths,
    highlight_cap: u32,
) -> anyhow::Result<()> {
    std::fs::create_dir_all(&paths.root)?;
    let json = serde_json::to_vec_pretty(report)?;
    write_atomic(&paths.report_json(), &json)?;
    write_atomic(
        &paths.report_md(),
        render_markdown(report, highlight_cap).as_bytes(),
    )?;
    Ok(())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn hyp(
        id: &str,
        kind: HypothesisKind,
        status: HypothesisStatus,
        central: Option<f64>,
    ) -> Hypothesis {
        Hypothesis {
            id: id.into(),
            kind,
            title: format!("title {id}"),
            statement: HypothesisStatement {
                if_we: "a".into(),
                then: "b".into(),
                because: "c".into(),
                for_whom: "d".into(),
            },
            falsifier: "f".into(),
            category: ChangeCategory::UiChange,
            segments: vec!["device:mobile".into()],
            segment_path: None,
            journey_step: None,
            change: ChangeSpec {
                summary: "s".into(),
                details: String::new(),
                current_state: String::new(),
                surfaces: vec![],
                level: None,
                owner: None,
                implementation_hints: vec![],
                cost: Effort::M,
            },
            sizing: central.map(|c| Sizing {
                unit: "orders".into(),
                per_month: Range3 {
                    low: c / 2.0,
                    central: c,
                    high: c * 2.0,
                },
                value_per_month: None,
                currency: None,
                pct_of_revenue: None,
                label: SizingLabel::Ceiling,
                transferred_from: None,
                reference: "r".into(),
                arithmetic: "a".into(),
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
            status,
            references: vec![],
            related: vec![],
            tags: vec![],
            created_by: String::new(),
        }
    }

    #[test]
    fn ranks_by_status_then_size_unsized_last() {
        use HypothesisKind::*;
        use HypothesisStatus::*;
        let mut hs = vec![
            hyp("H-001", Experience, Candidate, Some(900.0)),
            hyp("H-002", Experience, Accepted, Some(100.0)),
            hyp("H-003", Bug, Accepted, Some(300.0)),
            hyp("H-004", Experience, Accepted, None),
            hyp("H-005", Lever, Rejected, Some(5000.0)),
            hyp("H-006", Experience, NeedsRevision, Some(50.0)),
        ];
        rank_hypotheses(&mut hs);
        let order: Vec<&str> = hs.iter().map(|h| h.id.as_str()).collect();
        assert_eq!(
            order,
            vec!["H-003", "H-002", "H-004", "H-006", "H-001", "H-005"]
        );
        assert_eq!(hs[0].priority.as_ref().unwrap().rank, 1);
        assert_eq!(hs[0].priority.as_ref().unwrap().method, RANK_METHOD);
        // The top item is a bug: recommended prefers experience/strategy/lever.
        assert_eq!(pick_recommended(&hs).as_deref(), Some("H-002"));
    }

    #[test]
    fn recommended_falls_back_to_any_accepted() {
        let mut hs = vec![hyp(
            "H-001",
            HypothesisKind::Bug,
            HypothesisStatus::Accepted,
            Some(10.0),
        )];
        rank_hypotheses(&mut hs);
        assert_eq!(pick_recommended(&hs).as_deref(), Some("H-001"));
        let none = vec![hyp(
            "H-001",
            HypothesisKind::Experience,
            HypothesisStatus::Candidate,
            Some(10.0),
        )];
        assert_eq!(pick_recommended(&none), None);
    }

    #[test]
    fn table_cells_are_escaped() {
        assert_eq!(cell("a|b\nc"), "a\\|b c");
        assert_eq!(cell(" "), "—");
    }

    #[test]
    fn phase_table_lists_each_phase_and_the_run_total() {
        use discovery_core::{Phase, PhaseStats, RunStatus, Usage};
        let t0 = chrono::DateTime::parse_from_rfc3339("2026-12-07T18:44:12Z")
            .unwrap()
            .with_timezone(&Utc);
        let usage = |calls, out, cost| Usage {
            llm_calls: calls,
            output_tokens: out,
            cost_usd: cost,
            ..Usage::default()
        };
        let stat = |phase, secs: i64, skipped, u| PhaseStats {
            phase,
            started_at: t0,
            finished_at: t0 + chrono::Duration::seconds(secs),
            duration_ms: secs as u64 * 1000,
            skipped,
            usage: u,
        };
        let mut run = RunInfo {
            id: "r".into(),
            started_at: t0,
            finished_at: Some(t0 + chrono::Duration::seconds(1930)),
            harness_version: "0".into(),
            profile: "commerce".into(),
            goal: None,
            model: "mock/demo".into(),
            phases: vec![],
            status: RunStatus::Completed,
            usage: usage(18, 222_130, Some(0.45)),
            phase_stats: vec![],
        };
        let mut s = String::new();
        phase_table(&mut s, &run);
        assert!(s.is_empty(), "reports without phase stats get no table");

        run.phase_stats = vec![
            stat(Phase::Data, 910, false, usage(17, 218_078, Some(0.439))),
            stat(Phase::Prototype, 0, true, Usage::default()),
            stat(Phase::Report, 19, false, usage(1, 4_052, None)),
        ];
        phase_table(&mut s, &run);
        assert!(
            s.contains("| data | 15m10s | 17 | 218,078 | 218,078 | $0.44 |"),
            "{s}"
        );
        assert!(s.contains("| prototype | skipped | 0 |"), "{s}");
        assert!(
            s.contains("| report | 19.0s | 1 | 4,052 | 4,052 | — |"),
            "{s}"
        );
        assert!(s.contains("| **Run** | **32m10s** | **18** |"), "{s}");
    }

    #[test]
    fn experience_observations_not_seen_are_marked_dom_only() {
        let o = |id: &str, kind, basis| Observation {
            id: id.into(),
            kind,
            title: format!("title {id}"),
            observed: "observed".into(),
            inferred: String::new(),
            segments: vec![],
            journey_step: None,
            severity: Severity::Medium,
            confidence: 0.5,
            evidence: vec![],
            metrics: Default::default(),
            basis,
            created_by: "taster-1".into(),
        };
        let mut s = String::new();
        observations_section(
            &mut s,
            &[
                o(
                    "O-001",
                    ObservationKind::Experience,
                    Some(ObservationBasis::Dom),
                ),
                o(
                    "O-002",
                    ObservationKind::Experience,
                    Some(ObservationBasis::Visual),
                ),
                o(
                    "O-003",
                    ObservationKind::Technical,
                    Some(ObservationBasis::Dom),
                ),
                o("O-004", ObservationKind::Data, None),
            ],
        );
        assert!(s.contains("| Confidence | Basis | Evidence |"), "{s}");
        assert!(s.contains("| 0.50 | dom |"), "{s}");
        assert!(s.contains("| 0.50 | — |"), "data has no basis: {s}");
        assert!(
            s.contains("**O-001** title O-001 (DOM only: layout not seen) —"),
            "{s}"
        );
        for id in ["O-002", "O-003", "O-004"] {
            assert!(s.contains(&format!("**{id}** title {id} —")), "{id}: {s}");
        }
    }
}
