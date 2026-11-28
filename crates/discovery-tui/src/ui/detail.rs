//! Hypothesis detail: every field a downstream agent or a human needs to judge it.

use discovery_core::{
    Direction, Hypothesis, JudgeChecks, KpiTarget, Range3, ValidationDesign, Verdict,
};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use super::panes::{flow, verdict_style};
use crate::fmt::{
    category_str, effort_str, fmt_num, fmt_pct, fmt_range, kind_str, label_str, verdict_str, wrap,
};
use crate::state::RunState;
use crate::theme;

const LABEL_W: usize = 11;

fn heading(title: &str) -> Vec<Line<'static>> {
    vec![
        Line::default(),
        Line::from(Span::styled(title.to_string(), theme::accent_bold())),
    ]
}

/// `label  text…` with a hanging indent.
fn field(label: &str, text: &str, w: usize, style: Style) -> Vec<Line<'static>> {
    let inner = w.saturating_sub(LABEL_W).max(10);
    let wrapped = wrap(text, inner);
    if wrapped.is_empty() {
        return vec![];
    }
    wrapped
        .into_iter()
        .enumerate()
        .map(|(i, l)| {
            let lead = if i == 0 {
                format!("{label:<LABEL_W$}")
            } else {
                " ".repeat(LABEL_W)
            };
            Line::from(vec![
                Span::styled(lead, theme::dim()),
                Span::styled(l, style),
            ])
        })
        .collect()
}

fn field_spans(label: &str, spans: Vec<Span<'static>>) -> Line<'static> {
    let mut v = vec![Span::styled(format!("{label:<LABEL_W$}"), theme::dim())];
    v.extend(spans);
    Line::from(v)
}

fn design_str(d: ValidationDesign) -> &'static str {
    match d {
        ValidationDesign::AbTest => "A/B test",
        ValidationDesign::Multivariate => "multivariate",
        ValidationDesign::Holdout => "holdout",
        ValidationDesign::StagedRollout => "staged rollout",
        ValidationDesign::ShipAndMonitor => "ship and monitor",
        ValidationDesign::PaintedDoor => "painted door",
    }
}

fn kpi_target_str(k: &KpiTarget) -> String {
    let arrow = match k.direction {
        Direction::Increase => "↑",
        Direction::Decrease => "↓",
    };
    let mut s = format!("{} {arrow}", k.metric);
    if let Some(b) = k.baseline {
        s.push_str(&format!(" (baseline {})", fmt_num(b)));
    }
    if let Some(seg) = &k.segment {
        s.push_str(&format!(" on {seg}"));
    }
    s
}

fn money(r: &Range3, cur: &str) -> String {
    format!("{} {cur}/mo", fmt_range(r))
}

fn checks_list(c: &JudgeChecks) -> Vec<(&'static str, bool)> {
    vec![
        ("evidence-backed", c.evidence_backed),
        ("segment-specific", c.segment_specific),
        ("sized", c.sized),
        ("falsifiable", c.falsifiable),
        ("replicated", c.replicated),
        ("not already present", c.not_already_present),
        ("no unverified rules", c.no_unverified_rules),
        ("correctly typed", c.correctly_typed),
        ("measurement sound", c.measurement_sound),
        ("non-duplicate", c.non_duplicate),
    ]
}

/// Full detail of one hypothesis as styled lines, wrapped to `w` cells.
pub fn detail_lines(st: &RunState, h: &Hypothesis, w: usize) -> Vec<Line<'static>> {
    let mut out: Vec<Line<'static>> = Vec::new();
    let recommended = st.recommended_id() == Some(h.id.as_str());

    // header, flowed so it wraps on narrow widths
    let mut pieces: Vec<Vec<Span<'static>>> = Vec::new();
    let mut id_piece: Vec<Span<'static>> = Vec::new();
    if recommended {
        id_piece.push(Span::styled("★ ", theme::accent_bold()));
    }
    id_piece.push(Span::styled(h.id.clone(), theme::accent_bold()));
    pieces.push(id_piece);
    pieces.push(vec![Span::styled(
        format!("{} · {}", kind_str(h.kind), category_str(&h.category)),
        theme::dim(),
    )]);
    pieces.push(vec![Span::styled(
        verdict_str(h),
        verdict_style(h).add_modifier(Modifier::BOLD),
    )]);
    if let Some(p) = &h.priority {
        pieces.push(vec![Span::styled(
            format!("rank #{}", p.rank),
            theme::soft(),
        )]);
    }
    if recommended {
        pieces.push(vec![Span::styled("recommended first", theme::accent())]);
    }
    out.extend(flow(pieces, w, 0));
    for l in wrap(&h.title, w) {
        out.push(Line::from(Span::styled(l, theme::bold())));
    }

    // statement
    out.extend(heading("STATEMENT"));
    out.extend(field("IF", &h.statement.if_we, w, theme::text()));
    out.extend(field("THEN", &h.statement.then, w, theme::text()));
    out.extend(field("BECAUSE", &h.statement.because, w, theme::text()));
    out.extend(field("FOR", &h.statement.for_whom, w, theme::text()));
    out.extend(field("FALSIFIER", &h.falsifier, w, theme::amber()));

    // targeting
    out.extend(heading("TARGET"));
    if !h.segments.is_empty() {
        out.extend(field("segments", &h.segments.join(", "), w, theme::text()));
    }
    if let Some(p) = &h.segment_path {
        out.extend(field("path", p, w, theme::soft()));
    }
    if let Some(s) = &h.journey_step {
        out.extend(field("step", s, w, theme::soft()));
    }

    // sizing
    out.extend(heading("SIZING"));
    match &h.sizing {
        None => out.push(Line::from(Span::styled(
            "unsized: no size, no rank",
            theme::amber(),
        ))),
        Some(s) => {
            out.extend(flow(
                vec![
                    vec![
                        Span::styled(fmt_range(&s.per_month), theme::accent_bold()),
                        Span::styled(format!(" {}/month", s.unit), theme::text()),
                    ],
                    vec![Span::styled("low–central–high", theme::dim())],
                ],
                w,
                0,
            ));
            out.push(field_spans(
                "label",
                vec![
                    Span::styled(label_str(s.label), theme::accent()),
                    Span::styled(
                        format!("   cost {}", effort_str(h.change.cost)),
                        theme::soft(),
                    ),
                ],
            ));
            if let Some(v) = &s.value_per_month {
                let cur = s.currency.as_deref().unwrap_or("");
                let mut t = money(v, cur);
                if let Some(p) = s.pct_of_revenue {
                    t.push_str(&format!(" · {} of revenue", fmt_pct(p)));
                }
                out.extend(field("value", &t, w, theme::soft()));
            }
            out.extend(field("reference", &s.reference, w, theme::soft()));
            if let Some(t) = &s.transferred_from {
                out.extend(field("from", t, w, theme::soft()));
            }
            out.extend(field("arithmetic", &s.arithmetic, w, theme::text()));
            if let Some(b) = s.break_even_lift {
                out.extend(field(
                    "break-even",
                    &format!("a test must beat a {} lift", fmt_pct(b)),
                    w,
                    theme::soft(),
                ));
            }
            if let Some(e) = s.eligible_per_month {
                out.extend(field(
                    "eligible",
                    &format!("{} per month", fmt_num(e)),
                    w,
                    theme::soft(),
                ));
            }
        }
    }

    // change
    out.extend(heading("CHANGE"));
    out.extend(field("summary", &h.change.summary, w, theme::text()));
    if !h.change.details.trim().is_empty() {
        out.extend(field("details", &h.change.details, w, theme::soft()));
    }
    if !h.change.current_state.trim().is_empty() {
        out.extend(field("today", &h.change.current_state, w, theme::soft()));
    }
    if !h.change.surfaces.is_empty() {
        out.extend(field(
            "surfaces",
            &h.change.surfaces.join(", "),
            w,
            theme::soft(),
        ));
    }
    let mut who = vec![format!("cost {}", effort_str(h.change.cost))];
    if let Some(l) = &h.change.level {
        who.push(format!("level {l}"));
    }
    if let Some(o) = &h.change.owner {
        who.push(format!("owner {o}"));
    }
    out.extend(field("effort", &who.join(" · "), w, theme::soft()));
    for (i, hint) in h.change.implementation_hints.iter().enumerate() {
        out.extend(field(
            if i == 0 { "hints" } else { "" },
            &format!("• {hint}"),
            w,
            theme::soft(),
        ));
    }

    // validation
    out.extend(heading("VALIDATION PLAN"));
    match &h.validation {
        None => out.push(Line::from(Span::styled("none recorded", theme::dim()))),
        Some(v) => {
            out.extend(field("design", design_str(v.design), w, theme::text()));
            out.extend(field(
                "primary",
                &kpi_target_str(&v.primary),
                w,
                theme::text(),
            ));
            if !v.guardrails.is_empty() {
                let g: Vec<String> = v.guardrails.iter().map(kpi_target_str).collect();
                out.extend(field("guardrails", &g.join("; "), w, theme::soft()));
            }
            out.extend(field("prediction", &v.prediction, w, theme::text()));
            if let Some(p) = &v.placebo_segment {
                out.extend(field("placebo", p, w, theme::soft()));
            }
            out.extend(field("audience", &v.audience, w, theme::soft()));
            let mut stats = Vec::new();
            if let Some(m) = v.min_detectable_effect {
                stats.push(format!("MDE {}", fmt_pct(m)));
            }
            if let Some(n) = v.sample_size_per_arm {
                stats.push(format!("{} per arm", fmt_num(n as f64)));
            }
            if let Some(d) = v.est_duration_days {
                stats.push(format!("~{} days", fmt_num(d)));
            }
            if !stats.is_empty() {
                out.extend(field("power", &stats.join(" · "), w, theme::soft()));
            }
            if !v.notes.trim().is_empty() {
                out.extend(field("notes", &v.notes, w, theme::soft()));
            }
        }
    }

    // evidence
    out.extend(heading("EVIDENCE"));
    if h.evidence.is_empty() {
        out.push(Line::from(Span::styled("none linked", theme::amber())));
    }
    for id in &h.evidence {
        let desc = st
            .evidence
            .iter()
            .find(|e| &e.id == id)
            .map(|e| e.summary.clone())
            .or_else(|| {
                st.observations
                    .iter()
                    .find(|o| &o.id == id)
                    .map(|o| o.title.clone())
            })
            .unwrap_or_default();
        let mut lines = field(id, &desc, w, theme::soft());
        if lines.is_empty() {
            lines.push(Line::from(Span::styled(id.clone(), theme::dim())));
        }
        out.extend(lines);
    }

    // judge
    out.extend(heading("JUDGE"));
    match &h.judgement {
        None => out.push(Line::from(Span::styled("not judged yet", theme::dim()))),
        Some(j) => {
            let v = match j.verdict {
                Verdict::Accept => "accept",
                Verdict::Revise => "revise",
                Verdict::Reject => "reject",
            };
            out.push(field_spans(
                "verdict",
                vec![
                    Span::styled(v, verdict_style(h).add_modifier(Modifier::BOLD)),
                    Span::styled(format!("   by {}", j.judge), theme::dim()),
                ],
            ));
            out.extend(field("critique", &j.critique, w, theme::text()));
            // checks flowed into rows
            let mut items: Vec<(String, bool)> = checks_list(&j.checks)
                .into_iter()
                .map(|(n, ok)| (n.to_string(), ok))
                .collect();
            items.extend(j.checks.extra.iter().map(|(k, v)| (k.clone(), *v)));
            let pieces: Vec<Vec<Span<'static>>> = items
                .into_iter()
                .map(|(name, ok)| {
                    let (icon, style) = if ok {
                        ("✔ ", theme::accent())
                    } else {
                        ("✗ ", theme::red())
                    };
                    vec![
                        Span::styled(icon, style),
                        Span::styled(name, if ok { theme::soft() } else { theme::red() }),
                    ]
                })
                .collect();
            let mut rows = flow(pieces, w, LABEL_W);
            if let Some(first) = rows.first_mut() {
                first.spans[0] = Span::styled(format!("{:<LABEL_W$}", "checks"), theme::dim());
            }
            out.extend(rows);
            for (i, alt) in j.alternative_explanations.iter().enumerate() {
                out.extend(field(
                    if i == 0 { "alternatives" } else { "" },
                    &format!("• {alt}"),
                    w,
                    theme::soft(),
                ));
            }
        }
    }

    // prototype / draft / review
    if let Some(p) = &h.prototype {
        out.extend(heading("PROTOTYPE"));
        out.extend(field(
            "kind",
            &format!("{:?}", p.kind).to_lowercase(),
            w,
            theme::text(),
        ));
        if !p.provider.is_empty() {
            out.extend(field("provider", &p.provider, w, theme::soft()));
        }
        for (i, f) in p.files.iter().enumerate() {
            out.extend(field(
                if i == 0 { "files" } else { "" },
                f,
                w,
                theme::accent(),
            ));
        }
        if !p.recipe.trim().is_empty() {
            out.extend(field("recipe", &p.recipe, w, theme::soft()));
        }
    }
    if let Some(d) = &h.draft {
        out.extend(heading("DRAFT"));
        let state = if d.applied { "applied" } else { "not applied" };
        out.extend(field(
            "status",
            &format!("{state} via {}", d.method),
            w,
            theme::text(),
        ));
        if let Some(u) = &d.preview_url {
            out.extend(field("preview", u, w, theme::accent()));
        }
        if !d.before.is_empty() {
            out.extend(field("before", &d.before.join(", "), w, theme::soft()));
        }
        if !d.after.is_empty() {
            out.extend(field("after", &d.after.join(", "), w, theme::soft()));
        }
        if !d.notes.trim().is_empty() {
            out.extend(field("notes", &d.notes, w, theme::soft()));
        }
    }
    if let Some(r) = &h.review {
        out.extend(heading("HUMAN REVIEW"));
        out.extend(field(
            "mark",
            &format!("{:?}", r.mark).to_lowercase(),
            w,
            theme::text(),
        ));
        if !r.note.trim().is_empty() {
            out.extend(field("note", &r.note, w, theme::soft()));
        }
    }
    if !h.references.is_empty() {
        out.extend(heading("REFERENCES"));
        out.extend(field(
            "knowledge",
            &h.references.join(", "),
            w,
            theme::soft(),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;
    use crate::fmt::width;

    fn text(lines: &[Line]) -> String {
        lines
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn detail_has_every_section_for_the_top_hypothesis() {
        let st = fixtures::sample_state();
        let h = st.hypothesis("H-003").unwrap();
        let t = text(&detail_lines(&st, h, 100));
        for needle in [
            "★ H-003",
            "rank #1",
            "recommended first",
            "STATEMENT",
            "IF         we surface the shipping estimate",
            "BECAUSE",
            "FALSIFIER",
            "SIZING",
            "410–880–1.2k orders/month",
            "estimate",
            "arithmetic returning mobile checkout sessions 9,600/mo",
            "CHANGE",
            "VALIDATION PLAN",
            "A/B test",
            "step_completion:identification ↑",
            "placebo    device:desktop",
            "EVIDENCE",
            "E-006      Returning mobile completes identification",
            "JUDGE",
            "critique",
            "✔ evidence-backed",
            "alternatives",
            "PROTOTYPE",
            "prototypes/H-003/shipping-estimate.css",
            "DRAFT",
        ] {
            assert!(t.contains(needle), "missing {needle:?} in:\n{t}");
        }
    }

    #[test]
    fn rejected_and_unjudged_render_sanely() {
        let st = fixtures::sample_state();
        let rej = st.hypothesis("H-005").unwrap();
        let t = text(&detail_lines(&st, rej, 80));
        assert!(t.contains("reject"));
        assert!(t.contains("✗ replicated"));
        assert!(t.contains("break-even"));
        let mut bare = fixtures::hypothesis("H-9", "bare", 5.0);
        bare.sizing = None;
        let t = text(&detail_lines(&st, &bare, 60));
        assert!(t.contains("unsized: no size, no rank"));
        assert!(t.contains("not judged yet"));
        assert!(t.contains("none recorded"));
        assert!(t.contains("none linked"));
    }

    #[test]
    fn narrow_widths_wrap_without_overflow() {
        let st = fixtures::sample_state();
        let h = st.hypothesis("H-003").unwrap();
        for w in [40usize, 60, 80] {
            for l in detail_lines(&st, h, w) {
                let lw: usize = l.spans.iter().map(|s| width(&s.content)).sum();
                assert!(lw <= w + 2, "line wider than {w}: {lw} {:?}", text(&[l]));
            }
        }
    }
}
