//! `read_board`, `add_note` and compact board summaries (also used in prompts).

use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use discovery_core::blackboard::BoardState;
use discovery_core::defs::ShopperProfile;
use discovery_core::model::*;
use discovery_core::{ToolCtx, ToolError, ToolOutput};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

use super::{SyncTool, require};
use crate::util::{fmt_num, fmt_pct, truncate};

/// One line per hypothesis: id, status, kind, title, segments, size, cost.
pub fn hypothesis_line(h: &Hypothesis) -> String {
    let size = match &h.sizing {
        Some(s) => format!(
            "{}–{}–{} {}/mo ({:?})",
            fmt_num(s.per_month.low),
            fmt_num(s.per_month.central),
            fmt_num(s.per_month.high),
            s.unit,
            s.label
        )
        .to_lowercase(),
        None => "unsized".into(),
    };
    let ev = if h.evidence.is_empty() {
        String::new()
    } else {
        format!(" · ev {}", h.evidence.join(","))
    };
    format!(
        "{} [{}] {} · {} · segs {} · {} · cost {:?}{}",
        h.id,
        snake(&format!("{:?}", h.status)),
        snake(&format!("{:?}", h.kind)),
        truncate(&h.title, 90),
        if h.segments.is_empty() {
            "-".into()
        } else {
            h.segments.join(",")
        },
        size,
        h.change.cost,
        ev
    )
}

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

fn observation_line(o: &Observation) -> String {
    format!(
        "{} [{}/{}] {}{} · segs {} · step {} · conf {:.2} · ev {}",
        o.id,
        snake(&format!("{:?}", o.kind)),
        snake(&format!("{:?}", o.severity)),
        truncate(&o.title, 90),
        crate::report::dom_only_mark(o),
        if o.segments.is_empty() {
            "-".into()
        } else {
            o.segments.join(",")
        },
        o.journey_step.as_deref().unwrap_or("-"),
        o.confidence,
        if o.evidence.is_empty() {
            "-".into()
        } else {
            o.evidence.join(",")
        }
    )
}

fn evidence_line(e: &Evidence) -> String {
    let mut s = format!(
        "{} [{}, {}] {}",
        e.id,
        snake(&format!("{:?}", e.kind)),
        snake(&format!("{:?}", e.confidence)),
        truncate(&e.summary, 140)
    );
    if let Some(w) = &e.window {
        let _ = write!(s, " · window {w}");
    }
    if let Some(r) = &e.replicated_in {
        let _ = write!(s, " · replicated {r}");
    }
    if let Some(p) = &e.path {
        let _ = write!(s, " · {p}");
    }
    s
}

fn segment_line(s: &Segment) -> String {
    let mut line = format!("{} — {}", s.id, truncate(&s.label, 60));
    if let Some(sz) = &s.size {
        let _ = write!(
            line,
            " · n={} ({})",
            fmt_num(sz.count as f64),
            fmt_pct(sz.share)
        );
    }
    for (k, v) in s.metrics.iter().take(4) {
        let _ = write!(line, " · {k}={}", crate::util::fmt_metric(k, *v));
    }
    if let Some(z) = s.z_score {
        let _ = write!(line, " · z={z:.2}");
    }
    line
}

fn ruler_text(state: &BoardState) -> String {
    let mut s = String::new();
    if state.ruler.kpis.is_empty() {
        s.push_str("Ruler: no KPI defined yet.\n");
    }
    for k in &state.ruler.kpis {
        let _ = writeln!(
            s,
            "KPI {}: {} ÷ {} (unit {}, window {}){}",
            k.key,
            k.numerator,
            k.denominator,
            k.unit,
            k.window,
            k.value
                .map(|v| format!(" = {}", fmt_num(v)))
                .unwrap_or_default()
        );
    }
    for c in &state.ruler.checks {
        let _ = writeln!(
            s,
            "Check {} [{}] {}",
            c.id,
            snake(&format!("{:?}", c.status)),
            truncate(&c.label, 100)
        );
    }
    if state.ruler.verdicts_blocked {
        s.push_str("⚠ VERDICTS BLOCKED: a measurement check failed.\n");
    }
    s
}

fn gap_text(state: &BoardState) -> String {
    match &state.gap {
        None => "Gap: not recorded.\n".into(),
        Some(g) => {
            let mut s = format!(
                "Gap: N = {} {} on `{}` vs {}\n",
                fmt_num(g.total),
                g.unit,
                g.kpi,
                truncate(&g.reference, 120)
            );
            for c in &g.contributions {
                let _ = writeln!(
                    s,
                    "  - {} [{}] {} {} ({})",
                    truncate(&c.label, 80),
                    snake(&format!("{:?}", c.kind)),
                    fmt_num(c.value),
                    g.unit,
                    fmt_pct(c.share)
                );
            }
            s
        }
    }
}

/// Compact text view of the board for prompts (bounded by `max_items` per list).
pub fn board_summary(state: &BoardState, max_items: usize) -> String {
    let mut s = String::new();
    let _ = writeln!(
        s,
        "Board: {} segments · {} evidence · {} observations · {} hypotheses · {} coverage entries",
        state.segments.len(),
        state.evidence.len(),
        state.observations.len(),
        state.hypotheses.len(),
        state.coverage.len()
    );
    s.push_str(&ruler_text(state));
    s.push_str(&gap_text(state));
    let list = |s: &mut String, title: &str, lines: Vec<String>| {
        if lines.is_empty() {
            return;
        }
        let _ = writeln!(s, "{title}:");
        let n = lines.len();
        for l in lines.into_iter().take(max_items) {
            let _ = writeln!(s, "  {l}");
        }
        if n > max_items {
            let _ = writeln!(s, "  … {} more (read_board)", n - max_items);
        }
    };
    list(
        &mut s,
        "Segments",
        state.segments.iter().map(segment_line).collect(),
    );
    list(
        &mut s,
        "Observations",
        state.observations.iter().map(observation_line).collect(),
    );
    list(
        &mut s,
        "Hypotheses",
        state.hypotheses.iter().map(hypothesis_line).collect(),
    );
    list(
        &mut s,
        "Coverage",
        state
            .coverage
            .iter()
            .map(|c| {
                format!(
                    "{} [{}] {}",
                    c.area,
                    snake(&format!("{:?}", c.status)),
                    truncate(&c.conclusion, 100)
                )
            })
            .collect(),
    );
    s
}

// ------------------------------------------------------------------ read_board

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ReadBoardInput {
    /// `summary` (default), `segments`, `evidence`, `observations`, `hypotheses`, `ruler`, `gap`,
    /// `coverage`, `notes`, `shoppers`.
    #[serde(default)]
    pub section: Option<String>,
    /// Full detail (JSON) for these ids (E-…, O-…, H-…, segment ids). Overrides `section`.
    #[serde(default)]
    pub ids: Vec<String>,
    /// Hypotheses only: filter by status (`candidate`, `accepted`, `needs_revision`, `rejected`…).
    #[serde(default)]
    pub status: Option<HypothesisStatus>,
    /// Filter by kind (hypothesis kind, observation kind or evidence kind, snake_case).
    #[serde(default)]
    pub kind: Option<String>,
    /// Only items targeting this segment id.
    #[serde(default)]
    pub segment: Option<String>,
    /// Max items (default 50).
    #[serde(default)]
    pub limit: Option<usize>,
}

pub struct ReadBoard {
    pub shoppers: Arc<Mutex<Vec<ShopperProfile>>>,
}

fn kind_matches<T: serde::Serialize>(kind: &Option<String>, v: &T) -> bool {
    match kind {
        None => true,
        Some(k) => serde_json::to_value(v)
            .ok()
            .and_then(|x| x.as_str().map(|s| s == k))
            .unwrap_or(false),
    }
}

impl SyncTool for ReadBoard {
    type Input = ReadBoardInput;
    fn enum_fields(&self) -> &'static [&'static str] {
        &["status"]
    }
    fn name(&self) -> &'static str {
        "read_board"
    }
    fn description(&self) -> String {
        "Read the shared board: compact summaries by section (with filters), or full detail by id. Use it to \
         see what other agents recorded before adding to it, and to get exact ids to cite."
            .into()
    }
    fn read_only(&self) -> bool {
        true
    }
    fn run(&self, ctx: &ToolCtx, i: ReadBoardInput) -> Result<ToolOutput, ToolError> {
        let state = ctx.run.blackboard.snapshot();
        if !i.ids.is_empty() {
            let mut out = serde_json::Map::new();
            for id in &i.ids {
                let v: Option<Value> = state
                    .hypotheses
                    .iter()
                    .find(|x| &x.id == id)
                    .and_then(|x| serde_json::to_value(x).ok())
                    .or_else(|| {
                        state
                            .observations
                            .iter()
                            .find(|x| &x.id == id)
                            .and_then(|x| serde_json::to_value(x).ok())
                    })
                    .or_else(|| {
                        state
                            .evidence
                            .iter()
                            .find(|x| &x.id == id)
                            .and_then(|x| serde_json::to_value(x).ok())
                    })
                    .or_else(|| {
                        state
                            .segments
                            .iter()
                            .find(|x| &x.id == id)
                            .and_then(|x| serde_json::to_value(x).ok())
                    });
                out.insert(id.clone(), v.unwrap_or(Value::String("not found".into())));
            }
            return Ok(ToolOutput::json(&Value::Object(out))
                .with_summary(format!("detail {}", i.ids.join(","))));
        }
        let limit = i.limit.unwrap_or(50).max(1);
        let seg_ok = |segs: &[String]| {
            i.segment
                .as_ref()
                .map(|s| segs.iter().any(|x| x == s))
                .unwrap_or(true)
        };
        let section = i
            .section
            .as_deref()
            .unwrap_or("summary")
            .to_ascii_lowercase();
        let lines: Vec<String> = match section.as_str() {
            "summary" | "all" | "" => {
                return Ok(ToolOutput::text(board_summary(&state, limit.min(30)))
                    .with_summary("board summary"));
            }
            "ruler" => return Ok(ToolOutput::text(ruler_text(&state)).with_summary("ruler")),
            "gap" => return Ok(ToolOutput::text(gap_text(&state)).with_summary("gap")),
            "segments" => state
                .segments
                .iter()
                .filter(|s| {
                    i.segment
                        .as_ref()
                        .map(|x| s.id.starts_with(x.as_str()))
                        .unwrap_or(true)
                })
                .map(segment_line)
                .collect(),
            "evidence" => state
                .evidence
                .iter()
                .filter(|e| kind_matches(&i.kind, &e.kind))
                .map(evidence_line)
                .collect(),
            "observations" => state
                .observations
                .iter()
                .filter(|o| kind_matches(&i.kind, &o.kind) && seg_ok(&o.segments))
                .map(observation_line)
                .collect(),
            "hypotheses" => state
                .hypotheses
                .iter()
                .filter(|h| i.status.map(|s| h.status == s).unwrap_or(true))
                .filter(|h| kind_matches(&i.kind, &h.kind) && seg_ok(&h.segments))
                .map(hypothesis_line)
                .collect(),
            "coverage" => state
                .coverage
                .iter()
                .map(|c| {
                    format!(
                        "{} [{}] {}{} (by {})",
                        c.area,
                        snake(&format!("{:?}", c.status)),
                        c.conclusion,
                        c.number
                            .as_ref()
                            .map(|n| format!(" · {n}"))
                            .unwrap_or_default(),
                        c.created_by
                    )
                })
                .collect(),
            "notes" => state
                .notes
                .iter()
                .rev()
                .take(limit)
                .rev()
                .map(|n| format!("[{}] {}", n.agent, truncate(&n.text, 600)))
                .collect(),
            "shoppers" => self
                .shoppers
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .map(|s| {
                    format!(
                        "{} — {} ({}; traits {}) mission: {}",
                        s.id,
                        s.label,
                        s.device,
                        s.traits.join(","),
                        s.mission
                    )
                })
                .collect(),
            other => {
                return Err(ToolError::invalid(format!(
                    "unknown section `{other}`; use summary, segments, evidence, observations, hypotheses, ruler, gap, coverage, notes or shoppers"
                )));
            }
        };
        let n = lines.len();
        let mut text = lines.into_iter().take(limit).collect::<Vec<_>>().join("\n");
        if text.is_empty() {
            text = format!("No {section} match.");
        } else if n > limit {
            let _ = write!(text, "\n… {} more (raise `limit` or filter)", n - limit);
        }
        Ok(ToolOutput::text(text).with_summary(format!("{section}: {n}")))
    }
}

// ------------------------------------------------------------------ add_note

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddNoteInput {
    /// A note for later phases: plan, business rule verified (with source), caveat, what already exists.
    pub text: String,
}

pub struct AddNote;

impl SyncTool for AddNote {
    type Input = AddNoteInput;
    fn name(&self) -> &'static str {
        "add_note"
    }
    fn description(&self) -> String {
        "Leave a short note on the board for later phases: the plan, a verified business rule (with its \
         source), what already exists on the target, caveats."
            .into()
    }
    fn run(&self, ctx: &ToolCtx, i: AddNoteInput) -> Result<ToolOutput, ToolError> {
        require("text", &i.text)?;
        ctx.run
            .blackboard
            .add_note(&ctx.agent_id, truncate(i.text.trim(), 4000));
        Ok(ToolOutput::text("Note saved.").with_summary("note"))
    }
}
