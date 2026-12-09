//! Headless / CI output: one compact line per interesting event, and the end-of-run
//! summary. No terminal control beyond optional ANSI colors.

use chrono::Local;
use discovery_core::event::{AgentStatus, EventEnvelope, LogLevel, RunEvent};
use discovery_core::{Artifact, RunStatus, with_stability};

use crate::fmt::{
    clean_inline, contribution_kind_str, effort_str, fmt_cost, fmt_duration_ms, fmt_elapsed,
    fmt_num, fmt_pct, fmt_tokens, kind_str, label_str, segment_text, severity_str, size_text,
    truncate, verdict_str,
};
use crate::state::RunState;

#[derive(Clone, Copy)]
enum Tone {
    Plain,
    Dim,
    Ok,
    Warn,
    Err,
    Accent,
}

fn paint(color: bool, tone: Tone, s: &str) -> String {
    if !color {
        return s.to_string();
    }
    let code = match tone {
        Tone::Plain => return s.to_string(),
        Tone::Dim => "2",
        Tone::Ok => "32",
        Tone::Warn => "33",
        Tone::Err => "31",
        // Bold 256-color violet (#AF87FF), close to the TUI accent; Ok stays green.
        Tone::Accent => "1;38;5;141",
    };
    format!("\x1b[{code}m{s}\x1b[0m")
}

/// Compact one-line progress for headless / CI runs. Returns `None` for events too noisy
/// to print (deltas, tool starts, usage, evidence, segments, coverage).
///
/// Format: `HH:MM:SS  <icon> <text>` with the local wall-clock time of the event.
pub fn render_line(env: &EventEnvelope, color: bool) -> Option<String> {
    let time = env.ts.with_timezone(&Local).format("%H:%M:%S").to_string();
    let (tone, icon, text): (Tone, &str, String) = match &env.event {
        RunEvent::RunStarted { run, target } => {
            let mut t = format!(
                "discovery {} · run started · {} · profile {} · {}",
                with_stability(&run.harness_version),
                target.display_name,
                run.profile,
                run.model
            );
            if let Some(g) = &run.goal {
                t.push_str(&format!(" · goal: {}", truncate(g, 80)));
            }
            (Tone::Accent, "▶", t)
        }
        RunEvent::PhaseStarted { phase } => {
            (Tone::Accent, "◐", format!("phase {}", phase.as_str()))
        }
        RunEvent::PhaseFinished { phase, summary } => {
            let mut t = format!("phase {} done", phase.as_str());
            if !summary.trim().is_empty() {
                t.push_str(&format!(" · {}", truncate(summary, 100)));
            }
            (Tone::Ok, "✔", t)
        }
        RunEvent::AgentSpawned { agent } => (
            Tone::Dim,
            "+",
            format!(
                "{} ({}) · {}",
                truncate(&agent.name, 60),
                agent.role,
                agent.phase.as_str()
            ),
        ),
        RunEvent::AgentStatus {
            agent_id,
            status,
            detail,
        } => {
            let d = clean_inline(detail);
            let tail = if d.is_empty() {
                String::new()
            } else {
                format!(": {}", truncate(&d, 100))
            };
            match status {
                AgentStatus::Done => (Tone::Ok, "✔", format!("{agent_id} done{tail}")),
                AgentStatus::Failed => (Tone::Err, "✗", format!("{agent_id} failed{tail}")),
                AgentStatus::Cancelled => (Tone::Warn, "■", format!("{agent_id} cancelled{tail}")),
                _ => return None,
            }
        }
        RunEvent::AgentMessage { agent_id, text } => {
            let t = clean_inline(text);
            if t.is_empty() {
                return None;
            }
            (Tone::Dim, "·", format!("{agent_id}: {}", truncate(&t, 140)))
        }
        RunEvent::LlmDelta { .. } | RunEvent::ToolCallStarted { .. } | RunEvent::Usage { .. } => {
            return None;
        }
        RunEvent::ToolCallFinished {
            agent_id,
            tool,
            ok,
            summary,
            duration_ms,
            ..
        } => {
            let s = clean_inline(summary);
            let mut t = format!("{agent_id} {tool} {}", fmt_duration_ms(*duration_ms));
            if !s.is_empty() {
                t.push_str(&format!(" · {}", truncate(&s, 100)));
            }
            if *ok {
                (Tone::Plain, "→", t)
            } else {
                (Tone::Err, "✗", t)
            }
        }
        RunEvent::ArtifactRecorded { artifact } => match artifact {
            Artifact::Hypothesis(h) => {
                let size = h
                    .sizing
                    .as_ref()
                    .map(|s| format!("{} ({})", size_text(s), label_str(s.label)))
                    .unwrap_or_else(|| "unsized".into());
                let cost = effort_str(h.change.cost);
                (
                    Tone::Accent,
                    "★",
                    format!(
                        "{} [{} · {}] {size} · cost {cost} · {}",
                        h.id,
                        kind_str(h.kind),
                        verdict_str(h),
                        truncate(&h.title, 80)
                    ),
                )
            }
            Artifact::Observation(o) => {
                let tone = match o.severity {
                    discovery_core::Severity::Critical | discovery_core::Severity::High => {
                        Tone::Warn
                    }
                    _ => Tone::Plain,
                };
                (
                    tone,
                    "◆",
                    format!(
                        "{} {} · {}",
                        o.id,
                        severity_str(o.severity),
                        truncate(&o.title, 100)
                    ),
                )
            }
            Artifact::Ruler(r) => {
                let warn = r
                    .checks
                    .iter()
                    .filter(|c| c.status == discovery_core::CheckStatus::Warn)
                    .count();
                let fail = r
                    .checks
                    .iter()
                    .filter(|c| c.status == discovery_core::CheckStatus::Fail)
                    .count();
                let tone = if fail > 0 {
                    Tone::Err
                } else if warn > 0 {
                    Tone::Warn
                } else {
                    Tone::Ok
                };
                (
                    tone,
                    "◆",
                    format!(
                        "ruler · {} kpis · {} checks ({warn} warn, {fail} fail)",
                        r.kpis.len(),
                        r.checks.len()
                    ),
                )
            }
            Artifact::Gap(g) => (
                Tone::Accent,
                "◆",
                format!(
                    "gap · N = {} {} · {} contributions",
                    fmt_num(g.total),
                    g.unit,
                    g.contributions.len()
                ),
            ),
            Artifact::Segment(_) | Artifact::Evidence(_) | Artifact::Coverage(_) => return None,
        },
        RunEvent::Log { level, message } => {
            let m = truncate(message, 200);
            match level {
                LogLevel::Debug => return None,
                LogLevel::Info => (Tone::Dim, "i", m),
                LogLevel::Warn => (Tone::Warn, "!", m),
                LogLevel::Error => (Tone::Err, "✗", m),
            }
        }
        RunEvent::RunFinished {
            status,
            report_path,
            usage,
        } => {
            let word = status_word(*status);
            let mut t = format!(
                "run {word} · {} · {} tokens",
                fmt_cost(usage.cost_usd),
                fmt_tokens(usage.total_tokens())
            );
            if let Some(p) = report_path {
                t.push_str(&format!(" · report {p}"));
            }
            let tone = match status {
                RunStatus::Completed => Tone::Ok,
                RunStatus::Partial | RunStatus::Cancelled => Tone::Warn,
                _ => Tone::Err,
            };
            (tone, "■", t)
        }
    };
    let line = format!("{icon} {text}");
    Some(format!(
        "{}  {}",
        paint(color, Tone::Dim, &time),
        paint(color, tone, &line)
    ))
}

fn status_word(s: RunStatus) -> &'static str {
    match s {
        RunStatus::Running => "running",
        RunStatus::Completed => "completed",
        RunStatus::Partial => "partial",
        RunStatus::Failed => "failed",
        RunStatus::Cancelled => "cancelled",
    }
}

/// Plain-text end-of-run summary for headless runs (also a fine `--no-tui` epilogue).
pub fn summary_text(state: &RunState) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let status = if state.finished {
        status_word(state.status)
    } else {
        "in progress"
    };
    let _ = writeln!(
        out,
        "discovery · {status} · {} · {} · {} tokens",
        fmt_elapsed(state.elapsed(None)),
        fmt_cost(state.usage.cost_usd),
        fmt_tokens(state.usage.total_tokens())
    );
    let mut meta = Vec::new();
    if !state.target_name().is_empty() {
        meta.push(format!("target {}", state.target_name()));
    }
    if !state.profile().is_empty() {
        meta.push(format!("profile {}", state.profile()));
    }
    if !state.model().is_empty() {
        meta.push(format!("model {}", state.model()));
    }
    if !meta.is_empty() {
        let _ = writeln!(out, "{}", meta.join(" · "));
    }
    if let Some(g) = state.goal() {
        let _ = writeln!(out, "goal   {g}");
    }

    let _ = writeln!(out);
    if state.has_ruler {
        let r = state.ruler_summary();
        let mut line = format!(
            "Ruler       {} kpis · {} pass · {} warn · {} fail",
            r.kpis, r.pass, r.warn, r.fail
        );
        if state.ruler.verdicts_blocked {
            line.push_str(" · verdicts blocked");
        }
        let _ = writeln!(out, "{line}");
    }
    if let Some(g) = &state.gap {
        let parts: Vec<String> = state
            .gap_breakdown()
            .iter()
            .map(|s| format!("{} {}", contribution_kind_str(s.kind), fmt_pct(s.share)))
            .collect();
        let _ = writeln!(
            out,
            "Gap         N = {} {} ({})",
            fmt_num(g.total),
            g.unit,
            parts.join(" · ")
        );
    }
    let _ = writeln!(
        out,
        "Board       {} segments · {} observations · {} evidence · {} coverage · {} hypotheses",
        state.segments.len(),
        state.observations.len(),
        state.evidence.len(),
        state.coverage.len(),
        state.hypotheses.len()
    );
    let (warns, errs) = (state.warn_count(), state.error_count());
    if warns + errs > 0 {
        let _ = writeln!(
            out,
            "Logs        {} · {}",
            crate::fmt::plural(warns, "warning"),
            crate::fmt::plural(errs, "error")
        );
    }

    let ran: Vec<_> = state
        .phases
        .iter()
        .filter(|p| p.started_ts.is_some())
        .collect();
    if !ran.is_empty() {
        let _ = writeln!(out, "\nPhases");
        for p in ran {
            let time = match (p.started_ts, p.finished_ts) {
                _ if p.summary.starts_with("skipped") => "skipped".to_string(),
                (Some(a), Some(b)) => {
                    fmt_duration_ms(u64::try_from((b - a).num_milliseconds()).unwrap_or(0))
                }
                _ => "running".to_string(),
            };
            let u = state.phase_usage(p.phase);
            let _ = writeln!(
                out,
                "  {:<12} {time:>8} · {:>3} calls · {:>6} tokens · {}",
                p.phase.as_str(),
                u.llm_calls,
                fmt_tokens(u.total_tokens()),
                fmt_cost(u.cost_usd)
            );
        }
    }

    if let Some(id) = state.recommended_id()
        && let Some(h) = state.hypothesis(id)
    {
        let _ = writeln!(out, "\nRecommended first");
        let _ = writeln!(out, "  ★ {} [{}] {}", h.id, kind_str(h.kind), h.title);
        let _ = writeln!(out, "    {}", hypothesis_facts(h));
    }
    let top = state.top_hypotheses(5);
    if !top.is_empty() {
        let _ = writeln!(out, "\nTop hypotheses");
        for (i, h) in top.iter().enumerate() {
            let star = if state.recommended_id() == Some(h.id.as_str()) {
                "★"
            } else {
                " "
            };
            let _ = writeln!(
                out,
                "  {}. {star} {} [{}] {}",
                i + 1,
                h.id,
                verdict_str(h),
                truncate(&h.title, 90)
            );
            let _ = writeln!(out, "       {}", hypothesis_facts(h));
        }
    }
    if !state.summary.trim().is_empty() {
        let _ = writeln!(out, "\nSummary");
        for l in crate::fmt::wrap(state.summary.trim(), 96) {
            let _ = writeln!(out, "  {l}");
        }
    }
    if let Some(p) = &state.report_path {
        let _ = writeln!(out, "\nReport: {p}");
    }
    out
}

/// `410–880–1.2k orders/mo · estimate · cost M · mobile > returning`.
pub fn hypothesis_facts(h: &discovery_core::Hypothesis) -> String {
    let mut parts = Vec::new();
    match &h.sizing {
        Some(s) => {
            parts.push(size_text(s));
            parts.push(label_str(s.label).to_string());
        }
        None => parts.push("unsized".into()),
    }
    parts.push(format!("cost {}", effort_str(h.change.cost)));
    let seg = segment_text(h);
    if !seg.is_empty() {
        parts.push(truncate(&seg, 50));
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    fn line_for(pred: impl Fn(&RunEvent) -> bool, color: bool) -> String {
        let events = fixtures::sample_events();
        let e = events
            .iter()
            .find(|e| pred(&e.event))
            .expect("event in fixture");
        render_line(e, color).expect("printed")
    }

    #[test]
    fn plain_lines_have_no_ansi() {
        for e in fixtures::sample_events() {
            if let Some(l) = render_line(&e, false) {
                assert!(!l.contains('\x1b'), "{l}");
                assert!(!l.contains('\n'));
                assert!(l.chars().nth(2) == Some(':'), "starts with HH:MM:SS: {l}");
            }
        }
    }

    #[test]
    fn colored_lines_carry_ansi_and_reset() {
        let l = line_for(|e| matches!(e, RunEvent::PhaseFinished { .. }), true);
        assert!(l.contains("\x1b[32m") && l.ends_with("\x1b[0m"), "{l:?}");
        let err = line_for(
            |e| matches!(e, RunEvent::ToolCallFinished { ok: false, .. }),
            true,
        );
        assert!(err.contains("\x1b[31m"));
        let warn = line_for(
            |e| {
                matches!(
                    e,
                    RunEvent::Log {
                        level: LogLevel::Warn,
                        ..
                    }
                )
            },
            true,
        );
        assert!(warn.contains("\x1b[33m"));
    }

    #[test]
    fn key_lines_read_well() {
        let start = line_for(|e| matches!(e, RunEvent::RunStarted { .. }), false);
        assert!(
            start.contains(
                "▶ discovery 0.1.0 (alpha) · run started · www.store.com · profile commerce · anthropic/claude-opus-5-5"
            ),
            "{start}"
        );
        let phase = line_for(|e| matches!(e, RunEvent::PhaseStarted { .. }), false);
        assert!(phase.ends_with("◐ phase recon"), "{phase}");
        let spawned = line_for(|e| matches!(e, RunEvent::AgentSpawned { .. }), false);
        assert!(spawned.contains("+ Recon (recon) · recon"), "{spawned}");
        let tool = line_for(
            |e| matches!(e, RunEvent::ToolCallFinished { ok: true, .. }),
            false,
        );
        assert!(
            tool.contains("→ recon knowledge_search 640ms · 4 packs matched"),
            "{tool}"
        );
        let failed = line_for(
            |e| matches!(e, RunEvent::ToolCallFinished { ok: false, .. }),
            false,
        );
        assert!(
            failed.contains("✗ data_analyst data_query 140ms · column checkout_step not found"),
            "{failed}"
        );
        let agent_failed = line_for(
            |e| {
                matches!(
                    e,
                    RunEvent::AgentStatus {
                        status: AgentStatus::Failed,
                        ..
                    }
                )
            },
            false,
        );
        assert!(
            agent_failed.contains("taster-3 failed: browser session crashed"),
            "{agent_failed}"
        );
        let h = line_for(
            |e| matches!(e, RunEvent::ArtifactRecorded { artifact: Artifact::Hypothesis(h) } if h.id == "H-003" && h.judgement.is_some()),
            false,
        );
        assert!(
            h.contains("H-003 [loss · accept] 410–880–1.2k orders/mo (estimate) · cost M"),
            "{h}"
        );
        let gap = line_for(
            |e| {
                matches!(
                    e,
                    RunEvent::ArtifactRecorded {
                        artifact: Artifact::Gap(_)
                    }
                )
            },
            false,
        );
        assert!(
            gap.contains("gap · N = 412 orders/month · 6 contributions"),
            "{gap}"
        );
        let fin = line_for(|e| matches!(e, RunEvent::RunFinished { .. }), false);
        assert!(
            fin.contains("run completed · $3.73 · 696k tokens · report .discovery/runs/"),
            "{fin}"
        );
    }

    #[test]
    fn noisy_events_are_skipped() {
        let events = fixtures::sample_events();
        let printed = events.iter().filter_map(|e| render_line(e, false)).count();
        assert!(printed > 30 && printed < events.len());
        for e in &events {
            if matches!(
                e.event,
                RunEvent::LlmDelta { .. }
                    | RunEvent::ToolCallStarted { .. }
                    | RunEvent::Usage { .. }
                    | RunEvent::ArtifactRecorded {
                        artifact: Artifact::Evidence(_)
                            | Artifact::Segment(_)
                            | Artifact::Coverage(_)
                    }
            ) {
                assert!(render_line(e, false).is_none());
            }
        }
        // Thinking/acting transitions are not printed
        assert!(
            render_line(
                &EventEnvelope {
                    seq: 0,
                    ts: fixtures::base_time(),
                    event: RunEvent::AgentStatus {
                        agent_id: "a".into(),
                        status: AgentStatus::Thinking,
                        detail: String::new()
                    }
                },
                false
            )
            .is_none()
        );
    }

    #[test]
    fn multiline_and_control_text_stay_on_one_line() {
        let env = EventEnvelope {
            seq: 0,
            ts: fixtures::base_time(),
            event: RunEvent::Log {
                level: LogLevel::Error,
                message: "boom\n\x1b[2Jsecond line".into(),
            },
        };
        let l = render_line(&env, false).unwrap();
        assert_eq!(l.lines().count(), 1);
        assert!(!l.contains('\x1b'));
    }

    #[test]
    fn summary_text_covers_the_essentials() {
        let state = fixtures::sample_state();
        let t = summary_text(&state);
        for needle in [
            "discovery · completed · 00:",
            "$3.73",
            "target www.store.com · profile commerce",
            "Ruler       2 kpis · 2 pass · 1 warn · 0 fail",
            "Gap         N = 412 orders/month",
            "bug 31%",
            "Board       9 segments",
            "\nPhases\n  recon ",
            "Recommended first",
            "★ H-003 [loss]",
            "410–880–1.2k orders/mo · estimate · cost M",
            "Top hypotheses",
            "Report: .discovery/runs/",
        ] {
            assert!(t.contains(needle), "missing {needle:?} in:\n{t}");
        }
        assert!(
            !t.contains("H-005"),
            "rejected hypotheses are not in the top list:\n{t}"
        );
        assert!(!t.contains('\x1b'));
    }

    #[test]
    fn summary_text_of_empty_state_does_not_panic() {
        let t = summary_text(&RunState::new());
        assert!(t.starts_with("discovery · in progress"));
    }
}
