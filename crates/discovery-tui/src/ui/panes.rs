//! The three main panes: RUN (phases + agents), ACTIVITY (selected agent), FINDINGS.

use discovery_core::event::{AgentStatus, LogLevel};
use discovery_core::model::ContributionKind;
use discovery_core::{Hypothesis, HypothesisStatus};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::{pane_block, title_spans};
use crate::app::{App, Pane};
use crate::fmt::{
    agent_short_name, clip, effort_str, fmt_cost, fmt_duration_ms, fmt_num, fmt_pct, kind_str,
    label_str, size_text, truncate, verdict_str, width, wrap,
};
use crate::state::{ActivityItem, AgentState, PhaseStatus, RunRow, RunState, ToolCall, ToolStatus};
use crate::theme;

fn spans_width(spans: &[Span]) -> usize {
    spans.iter().map(|s| width(&s.content)).sum()
}

/// `left` flush left, `right` flush right, padded to `w` cells.
fn row<'a>(mut left: Vec<Span<'a>>, right: Vec<Span<'a>>, w: usize) -> Line<'a> {
    let lw = spans_width(&left);
    let rw = spans_width(&right);
    if lw + rw < w {
        left.push(Span::raw(" ".repeat(w - lw - rw)));
        left.extend(right);
    }
    Line::from(left)
}

// ====================================================================== RUN

fn agent_icon(status: AgentStatus, tick: u64) -> Span<'static> {
    match status {
        AgentStatus::Pending => Span::styled("○", theme::dim()),
        AgentStatus::Running => Span::styled(theme::spinner(tick), theme::accent()),
        AgentStatus::Thinking => {
            Span::styled(theme::spinner(tick), Style::new().fg(theme::MINT_DIM))
        }
        AgentStatus::Acting => Span::styled(theme::spinner(tick), theme::accent_bold()),
        AgentStatus::Done => Span::styled("✔", theme::accent()),
        AgentStatus::Failed => Span::styled("✗", theme::red()),
        AgentStatus::Cancelled => Span::styled("■", theme::amber()),
    }
}

fn phase_icon(status: PhaseStatus, tick: u64) -> Span<'static> {
    match status {
        PhaseStatus::Pending => Span::styled("○", theme::dim()),
        PhaseStatus::Running => Span::styled(theme::phase_spinner(tick), theme::accent_bold()),
        PhaseStatus::Done => Span::styled("✔", theme::accent()),
        PhaseStatus::Skipped => Span::styled("–", theme::dim()),
        PhaseStatus::Failed => Span::styled("✗", theme::red()),
    }
}

fn phase_duration(p: &crate::state::PhaseState) -> Option<String> {
    let (a, b) = (p.started_ts?, p.finished_ts?);
    let ms = (b - a).num_milliseconds().max(0) as u64;
    Some(if ms < 60_000 {
        format!("{}s", ms / 1000)
    } else {
        fmt_duration_ms(ms)
    })
}

pub fn run_pane(app: &mut App, frame: &mut Frame, area: Rect) {
    let focused = app.focus == Pane::Run;
    let block = pane_block(title_spans("RUN", focused), focused);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width < 6 || inner.height == 0 {
        return;
    }
    let w = inner.width as usize;
    let st = &app.state;
    let rows = st.run_rows();
    if rows.is_empty() {
        let l = Line::from(vec![
            Span::styled(format!(" {} ", theme::spinner(app.tick)), theme::accent()),
            Span::styled("starting…", theme::dim()),
        ]);
        frame.render_widget(Paragraph::new(l), inner);
        return;
    }
    let sel = app.selected_agent_index();
    let mut lines: Vec<Line> = Vec::new();
    let mut sel_line = 0usize;
    for r in &rows {
        match *r {
            RunRow::Phase(pi) => {
                let p = &st.phases[pi];
                let name_style = match p.status {
                    PhaseStatus::Running => theme::bold(),
                    PhaseStatus::Done => theme::soft(),
                    PhaseStatus::Failed => theme::red(),
                    _ => theme::dim(),
                };
                let left = vec![
                    Span::raw(" "),
                    phase_icon(p.status, app.tick),
                    Span::raw(" "),
                    Span::styled(truncate(p.phase.as_str(), w.saturating_sub(12)), name_style),
                ];
                let right = match p.status {
                    PhaseStatus::Done => phase_duration(p).map(|d| {
                        let cost = st.phase_usage(p.phase).cost_usd;
                        let full = cost.map(|_| format!("{d} · {}", fmt_cost(cost)));
                        // The cost only where it fits beside the name: else the duration alone.
                        let d = full
                            .filter(|f| spans_width(&left) + width(f) + 1 < w)
                            .unwrap_or(d);
                        vec![Span::styled(d, theme::dim()), Span::raw(" ")]
                    }),
                    PhaseStatus::Skipped => Some(vec![Span::styled("skipped ", theme::dim())]),
                    _ => None,
                }
                .unwrap_or_default();
                lines.push(row(left, right, w));
            }
            RunRow::Agent { index, depth } => {
                let a = &st.agents[index];
                let is_sel = Some(index) == sel;
                if is_sel {
                    sel_line = lines.len();
                }
                let indent = 3 + depth * 2;
                let calls = if a.tool_calls > 0 {
                    a.tool_calls.to_string()
                } else {
                    String::new()
                };
                let name_max = w.saturating_sub(indent + 3 + calls.len() + 2);
                let name = truncate(&agent_short_name(&a.info.role, &a.info.name), name_max);
                let mut name_style = match a.status {
                    AgentStatus::Failed => theme::red(),
                    AgentStatus::Done | AgentStatus::Cancelled => theme::soft(),
                    AgentStatus::Pending => theme::dim(),
                    _ => theme::text(),
                };
                if is_sel {
                    name_style = name_style.add_modifier(Modifier::BOLD);
                }
                let left = vec![
                    Span::raw(" ".repeat(indent)),
                    agent_icon(a.status, app.tick),
                    Span::raw(" "),
                    Span::styled(name, name_style),
                ];
                let right = if calls.is_empty() {
                    vec![]
                } else {
                    vec![Span::styled(calls, theme::dim()), Span::raw(" ")]
                };
                let mut line = row(left, right, w);
                if is_sel {
                    line = line.style(Style::new().bg(if focused {
                        theme::SEL_BG_FOCUS
                    } else {
                        theme::SEL_BG
                    }));
                }
                lines.push(line);
                if a.is_active() && !a.last_action.is_empty() && w > 22 {
                    let txt = truncate(&a.last_action, w.saturating_sub(indent + 3));
                    let mut l = Line::from(vec![
                        Span::raw(" ".repeat(indent + 2)),
                        Span::styled("→ ", theme::dim()),
                        Span::styled(txt, theme::dim()),
                    ]);
                    if is_sel {
                        l = l.style(Style::new().bg(if focused {
                            theme::SEL_BG_FOCUS
                        } else {
                            theme::SEL_BG
                        }));
                    }
                    lines.push(l);
                }
            }
        }
    }
    let h = inner.height as usize;
    let offset = (sel_line + 1).saturating_sub(h);
    let visible: Vec<Line> = lines.into_iter().skip(offset).take(h).collect();
    frame.render_widget(Paragraph::new(visible), inner);
}

// ====================================================================== ACTIVITY

fn agent_status_word(a: &AgentState) -> (&'static str, Style) {
    match a.status {
        AgentStatus::Pending => ("queued", theme::dim()),
        AgentStatus::Running => ("running", theme::accent()),
        AgentStatus::Thinking => ("thinking", theme::accent()),
        AgentStatus::Acting => ("acting", theme::accent()),
        AgentStatus::Done => ("done", theme::soft()),
        AgentStatus::Failed => ("failed", theme::red()),
        AgentStatus::Cancelled => ("cancelled", theme::amber()),
    }
}

fn tool_lines(t: &ToolCall, w: usize, show_results: bool, tick: u64) -> Vec<Line<'static>> {
    let right: Vec<Span<'static>> = match t.status {
        ToolStatus::Running => vec![Span::styled(theme::spinner(tick), theme::accent())],
        ToolStatus::Ok => {
            let mut v = vec![Span::styled("✓", theme::accent())];
            if let Some(ms) = t.duration_ms {
                v.push(Span::styled(
                    format!(" {}", fmt_duration_ms(ms)),
                    theme::dim(),
                ));
            }
            v
        }
        ToolStatus::Failed => {
            let mut v = vec![Span::styled("✗", theme::red())];
            if let Some(ms) = t.duration_ms {
                v.push(Span::styled(
                    format!(" {}", fmt_duration_ms(ms)),
                    theme::dim(),
                ));
            }
            v
        }
    };
    let rw = spans_width(&right);
    let max_left = w.saturating_sub(rw + 1);
    let tool = truncate(&t.tool, max_left.saturating_sub(2));
    let key_max = max_left.saturating_sub(2 + width(&tool) + 2);
    let mut left = vec![
        Span::styled("→ ", Style::new().fg(theme::MINT_DIM)),
        Span::styled(tool, theme::bold()),
    ];
    if key_max >= 4 && !t.key_arg.is_empty() {
        left.push(Span::raw("  "));
        left.push(Span::styled(truncate(&t.key_arg, key_max), theme::soft()));
    }
    let mut out = vec![row(left, right, w)];
    if show_results && t.status != ToolStatus::Running && !t.summary.trim().is_empty() {
        let style = if t.status == ToolStatus::Failed {
            theme::red()
        } else {
            theme::dim()
        };
        out.push(Line::from(vec![
            Span::raw("  "),
            Span::styled(truncate(&t.summary, w.saturating_sub(2)), style),
        ]));
    }
    out
}

fn item_lines(
    item: &ActivityItem,
    prev_is_tool: bool,
    w: usize,
    show_results: bool,
    tick: u64,
) -> Vec<Line<'static>> {
    match item {
        ActivityItem::Tool(t) => tool_lines(t, w, show_results, tick),
        ActivityItem::Message { text, streaming } => {
            let mut lines: Vec<Line<'static>> = Vec::new();
            if prev_is_tool {
                lines.push(Line::default());
            }
            let wrapped = wrap(text.trim_end(), w.saturating_sub(2).max(8));
            let n = wrapped.len();
            for (i, l) in wrapped.into_iter().enumerate() {
                let mut spans = vec![Span::raw("  "), Span::styled(l, theme::soft())];
                if *streaming && i + 1 == n {
                    spans.push(Span::styled("▍", theme::accent()));
                }
                lines.push(Line::from(spans));
            }
            if n == 0 && *streaming {
                lines.push(Line::from(vec![
                    Span::raw("  "),
                    Span::styled("▍", theme::accent()),
                ]));
            }
            lines
        }
        ActivityItem::Note { level, text } => {
            let (icon, style) = match level {
                LogLevel::Error => ("✗", theme::red()),
                LogLevel::Warn => ("!", theme::amber()),
                _ => ("·", theme::dim()),
            };
            let mut lines = Vec::new();
            for (i, l) in wrap(text, w.saturating_sub(4).max(8))
                .into_iter()
                .enumerate()
            {
                let prefix = if i == 0 {
                    format!("  {icon} ")
                } else {
                    "    ".to_string()
                };
                lines.push(Line::from(vec![
                    Span::styled(prefix, style),
                    Span::styled(l, style),
                ]));
            }
            lines
        }
    }
}

/// Render the tail of an agent's log. Walks backwards so only what the viewport needs
/// (plus scrollback) is wrapped. Returns the lines (oldest first) and whether the start
/// of the log is included.
fn activity_lines(
    a: &AgentState,
    w: usize,
    show_results: bool,
    tick: u64,
    want: usize,
) -> (Vec<Line<'static>>, bool) {
    let mut chunks: Vec<Vec<Line<'static>>> = Vec::new();
    let mut total = 0usize;
    let mut reached_top = true;
    for i in (0..a.log.len()).rev() {
        let prev_is_tool = i > 0 && matches!(a.log[i - 1], ActivityItem::Tool(_));
        let lines = item_lines(&a.log[i], prev_is_tool, w, show_results, tick);
        total += lines.len();
        chunks.push(lines);
        if total >= want && i > 0 {
            reached_top = false;
            break;
        }
    }
    let mut out: Vec<Line<'static>> = Vec::with_capacity(total + 4);
    if reached_top && !a.info.task.trim().is_empty() {
        let task = wrap(&a.info.task, w.saturating_sub(2).max(8));
        for (i, l) in task.into_iter().enumerate() {
            let lead = if i == 0 { "◆ " } else { "  " };
            out.push(Line::from(vec![
                Span::styled(lead, Style::new().fg(theme::MINT_DIM)),
                Span::styled(l, theme::dim().add_modifier(Modifier::ITALIC)),
            ]));
        }
        out.push(Line::default());
    }
    for c in chunks.into_iter().rev() {
        out.extend(c);
    }
    (out, reached_top)
}

pub fn activity_pane(app: &mut App, frame: &mut Frame, area: Rect) {
    let focused = app.focus == Pane::Activity;
    let idx = app.selected_agent_index();
    let mut title = title_spans("ACTIVITY", focused);
    let mut right_title: Vec<Span<'static>> = Vec::new();
    if let Some(i) = idx {
        let a = &app.state.agents[i];
        title.insert(
            2,
            Span::styled(
                format!(
                    " · {}",
                    truncate(
                        &a.info.name,
                        (area.width as usize).saturating_sub(40).max(12)
                    )
                ),
                theme::text(),
            ),
        );
        if app.auto_follow && app.state.agents.len() > 1 {
            title.push(Span::styled("⟳ following ", theme::dim()));
        }
        let (word, style) = agent_status_word(a);
        right_title.push(Span::raw(" "));
        right_title.push(Span::styled(word, style));
        if a.tool_calls > 0 {
            right_title.push(Span::styled(
                format!(" · {} calls", a.tool_calls),
                theme::dim(),
            ));
        }
        right_title.push(Span::raw(" "));
    }
    let mut block = pane_block(title, focused);
    if !right_title.is_empty() {
        block = block.title(Line::from(right_title).right_aligned());
    }
    let inner = block.inner(area);
    let Some(i) = idx else {
        frame.render_widget(block, area);
        let l = Line::from(vec![
            Span::styled(format!(" {} ", theme::spinner(app.tick)), theme::accent()),
            Span::styled("waiting for the first agent…", theme::dim()),
        ]);
        frame.render_widget(Paragraph::new(l), inner);
        return;
    };
    let w = inner.width.saturating_sub(1) as usize; // 1 col right margin
    let h = inner.height as usize;
    if w < 8 || h == 0 {
        frame.render_widget(block, area);
        return;
    }
    let want = h + app.activity_scroll + 1;
    let (lines, reached_top) =
        activity_lines(&app.state.agents[i], w, app.show_results, app.tick, want);
    let total = lines.len();
    let max_scroll = total.saturating_sub(h);
    if reached_top {
        app.activity_scroll = app.activity_scroll.min(max_scroll);
    } else {
        app.activity_scroll = app.activity_scroll.min(total.saturating_sub(h));
    }
    let scroll = app.activity_scroll;
    if scroll > 0 {
        let hint = if reached_top && scroll >= max_scroll {
            "top · End to follow"
        } else {
            "scrolled · End to follow"
        };
        block = block.title_bottom(
            Line::from(Span::styled(
                format!(" ↓ {scroll} below · {hint} "),
                theme::amber(),
            ))
            .right_aligned(),
        );
    }
    frame.render_widget(block, area);
    let end = total - scroll;
    let start = end.saturating_sub(h);
    let visible: Vec<Line> = lines.into_iter().skip(start).take(end - start).collect();
    let text_area = Rect {
        width: inner.width.saturating_sub(1),
        ..inner
    };
    frame.render_widget(Paragraph::new(visible), text_area);
}

// ====================================================================== FINDINGS

pub fn verdict_style(h: &Hypothesis) -> Style {
    match h.status {
        HypothesisStatus::Accepted
        | HypothesisStatus::Picked
        | HypothesisStatus::Testing
        | HypothesisStatus::Won => theme::accent(),
        HypothesisStatus::NeedsRevision => theme::amber(),
        HypothesisStatus::Rejected | HypothesisStatus::Lost | HypothesisStatus::Dropped => {
            theme::red()
        }
        HypothesisStatus::Candidate => match h.judgement.as_ref().map(|j| j.verdict) {
            Some(discovery_core::Verdict::Accept) => theme::accent(),
            Some(discovery_core::Verdict::Revise) => theme::amber(),
            Some(discovery_core::Verdict::Reject) => theme::red(),
            None => theme::dim(),
        },
    }
}

pub fn kind_color(k: ContributionKind) -> ratatui::style::Color {
    match k {
        ContributionKind::Bug => theme::RED,
        ContributionKind::Segment => theme::MINT,
        ContributionKind::Step => theme::BLUE,
        ContributionKind::Measurement => theme::AMBER,
        ContributionKind::Unexplained => theme::DIM,
    }
}

fn kind_short(k: ContributionKind) -> &'static str {
    match k {
        ContributionKind::Bug => "bug",
        ContributionKind::Segment => "seg",
        ContributionKind::Step => "step",
        ContributionKind::Measurement => "meas",
        ContributionKind::Unexplained => "none",
    }
}

const LABEL_W: usize = 10;

fn label(s: &str) -> Span<'static> {
    Span::styled(
        format!("{s:<LABEL_W$}"),
        theme::dim().add_modifier(Modifier::BOLD),
    )
}

/// Stacked bar for the gap breakdown, `w` cells wide.
fn gap_bar(state: &RunState, w: usize) -> Line<'static> {
    let slices = state.gap_breakdown();
    let total: f64 = slices.iter().map(|s| s.share.max(0.0)).sum();
    if slices.is_empty() || total <= 0.0 || w == 0 {
        return Line::default();
    }
    // largest remainder so the bar always fills `w` cells and no slice vanishes
    let raw: Vec<f64> = slices
        .iter()
        .map(|s| s.share.max(0.0) / total * w as f64)
        .collect();
    let mut cells: Vec<usize> = raw.iter().map(|r| r.floor() as usize).collect();
    for (i, c) in cells.iter_mut().enumerate() {
        if *c == 0 && raw[i] > 0.0 {
            *c = 1;
        }
    }
    while cells.iter().sum::<usize>() > w {
        if let Some(m) = (0..cells.len()).max_by_key(|&i| cells[i]) {
            cells[m] -= 1;
        }
    }
    while cells.iter().sum::<usize>() < w {
        let m = (0..cells.len())
            .max_by(|&a, &b| {
                (raw[a] - cells[a] as f64)
                    .partial_cmp(&(raw[b] - cells[b] as f64))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap_or(0);
        cells[m] += 1;
    }
    let spans: Vec<Span<'static>> = slices
        .iter()
        .zip(cells)
        .map(|(s, n)| {
            let glyph = if s.kind == ContributionKind::Unexplained {
                "░"
            } else {
                "█"
            };
            Span::styled(glyph.repeat(n), Style::new().fg(kind_color(s.kind)))
        })
        .collect();
    Line::from(spans)
}

/// Flow `items` (already styled) into lines no wider than `w`.
pub(super) fn flow(items: Vec<Vec<Span<'static>>>, w: usize, indent: usize) -> Vec<Line<'static>> {
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut cur: Vec<Span<'static>> = vec![Span::raw(" ".repeat(indent))];
    let mut cw = indent;
    for it in items {
        let iw = spans_width(&it);
        let gap = if cw > indent { 2 } else { 0 };
        if cw + gap + iw > w && cw > indent {
            lines.push(Line::from(std::mem::replace(
                &mut cur,
                vec![Span::raw(" ".repeat(indent))],
            )));
            cw = indent;
        }
        if cw > indent {
            cur.push(Span::raw("  "));
            cw += 2;
        }
        cw += iw;
        cur.extend(it);
    }
    if cw > indent {
        lines.push(Line::from(cur));
    }
    lines
}

pub fn findings_pane(app: &mut App, frame: &mut Frame, area: Rect) {
    let focused = app.focus == Pane::Findings;
    let block = pane_block(title_spans("FINDINGS", focused), focused);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width < 16 || inner.height < 3 {
        return;
    }
    let w = inner.width as usize - 1;
    let st = &app.state;
    let tall = inner.height >= 30;
    let mut top: Vec<Line<'static>> = Vec::new();

    // RULER
    let mut r: Vec<Span<'static>> = vec![label("RULER")];
    if !st.has_ruler {
        r.push(Span::styled("not set yet", theme::dim()));
    } else {
        let rs = st.ruler_summary();
        r.push(Span::styled(format!("{} kpis", rs.kpis), theme::text()));
        if rs.fail > 0 {
            r.push(Span::styled(format!(" · {} fail", rs.fail), theme::red()));
        }
        if rs.warn > 0 {
            r.push(Span::styled(format!(" · {} warn", rs.warn), theme::amber()));
        }
        if rs.fail == 0 && rs.warn == 0 && rs.pass > 0 {
            r.push(Span::styled(" · checks pass", theme::accent()));
        }
        if st.ruler.verdicts_blocked {
            r.push(Span::styled(" · verdicts blocked", theme::red()));
        }
    }
    top.push(Line::from(r));

    // GAP
    let mut g: Vec<Span<'static>> = vec![label("GAP")];
    match &st.gap {
        None => g.push(Span::styled("not accounted yet", theme::dim())),
        Some(gap) => {
            g.push(Span::styled("N = ", theme::dim()));
            g.push(Span::styled(fmt_num(gap.total), theme::accent_bold()));
            g.push(Span::styled(format!(" {}", gap.unit), theme::soft()));
        }
    }
    top.push(Line::from(g));
    if let Some(gap) = &st.gap {
        let bar_w = w.saturating_sub(LABEL_W);
        let mut bar = vec![Span::raw(" ".repeat(LABEL_W))];
        bar.extend(gap_bar(st, bar_w).spans);
        top.push(Line::from(bar));
        let legend: Vec<Vec<Span<'static>>> = st
            .gap_breakdown()
            .iter()
            .map(|s| {
                vec![
                    Span::styled("■ ", Style::new().fg(kind_color(s.kind))),
                    Span::styled(
                        format!("{} {}", kind_short(s.kind), fmt_pct(s.share)),
                        theme::soft(),
                    ),
                ]
            })
            .collect();
        top.extend(flow(legend, w, LABEL_W));
        if tall {
            let mut cs: Vec<_> = gap
                .contributions
                .iter()
                .filter(|c| c.kind != ContributionKind::Unexplained)
                .collect();
            cs.sort_by(|a, b| {
                b.value
                    .partial_cmp(&a.value)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            for c in cs.into_iter().take(3) {
                let tail = fmt_num(c.value);
                let lab = truncate(&c.label, w.saturating_sub(LABEL_W + 2 + tail.len() + 1));
                top.push(row(
                    vec![
                        Span::raw(" ".repeat(LABEL_W)),
                        Span::styled("▸ ", Style::new().fg(kind_color(c.kind))),
                        Span::styled(lab, theme::soft()),
                    ],
                    vec![Span::styled(tail, theme::dim())],
                    w,
                ));
            }
        }
    }

    // counts, two per line
    let kv = |name: &str, n: usize| -> Vec<Span<'static>> {
        vec![
            Span::styled(
                format!("{name:<LABEL_W$}"),
                theme::dim().add_modifier(Modifier::BOLD),
            ),
            Span::styled(n.to_string(), theme::bold()),
        ]
    };
    let half = w / 2;
    let pair = |a: Vec<Span<'static>>, b: Vec<Span<'static>>| -> Line<'static> {
        let aw = spans_width(&a);
        let mut v = a;
        v.push(Span::raw(" ".repeat(half.saturating_sub(aw).max(1))));
        v.extend(b);
        Line::from(v)
    };
    if w >= 40 {
        // compact labels for the second column
        let kv2 = |name: &str, n: usize| -> Vec<Span<'static>> {
            vec![
                Span::styled(
                    format!("{name:<6}"),
                    theme::dim().add_modifier(Modifier::BOLD),
                ),
                Span::styled(n.to_string(), theme::bold()),
            ]
        };
        top.push(pair(
            kv("SEGMENTS", st.segments.len()),
            kv2("OBS", st.observations.len()),
        ));
        top.push(pair(
            kv("EVIDENCE", st.evidence.len()),
            kv2("COV", st.coverage.len()),
        ));
    } else {
        top.push(Line::from(kv("SEGMENTS", st.segments.len())));
        top.push(Line::from(kv("OBS", st.observations.len())));
        top.push(Line::from(kv("EVIDENCE", st.evidence.len())));
    }
    top.push(Line::default());
    let n_h = st.hypotheses.len();
    top.push(row(
        vec![
            Span::styled("HYPOTHESES", theme::dim().add_modifier(Modifier::BOLD)),
            Span::styled(format!(" {n_h}"), theme::bold()),
        ],
        vec![Span::styled("F all ", theme::dim())],
        w,
    ));

    let top_h = (top.len() as u16).min(inner.height);
    let top_area = Rect {
        x: inner.x,
        y: inner.y,
        width: inner.width.saturating_sub(1),
        height: top_h,
    };
    frame.render_widget(Paragraph::new(top), top_area);

    // hypotheses list
    let list_area = Rect {
        x: inner.x,
        y: inner.y + top_h,
        width: inner.width.saturating_sub(1),
        height: inner.height.saturating_sub(top_h),
    };
    if list_area.height == 0 {
        return;
    }
    if st.hypotheses.is_empty() {
        let l = Line::from(Span::styled("none yet", theme::dim()));
        frame.render_widget(Paragraph::new(l), list_area);
        return;
    }
    let sel = app.selected_hyp_index();
    let item_h = 3usize;
    let hh = list_area.height as usize;
    let spacer = usize::from(hh >= n_h * (item_h + 1));
    let per = item_h + spacer;
    let visible = ((hh + spacer) / per).max(1);
    let first = if sel >= visible { sel + 1 - visible } else { 0 };
    let rec = st.recommended_id().map(str::to_string);
    let mut lines: Vec<Line<'static>> = Vec::new();
    for (i, h) in st.hypotheses.iter().enumerate().skip(first).take(visible) {
        let is_sel = focused && i == sel;
        let bg = Style::new().bg(theme::SEL_BG_FOCUS);
        let star = if rec.as_deref() == Some(h.id.as_str()) {
            Span::styled("★ ", theme::accent_bold())
        } else {
            Span::raw("  ")
        };
        let verdict = verdict_str(h);
        // the verdict always wins space over the kind label
        let cost = format!(" · cost {}", effort_str(h.change.cost));
        let right_w = width(verdict) + width(&cost) + 1;
        let kind_budget = w.saturating_sub(2 + width(&h.id) + right_w + 1);
        let kind = clip(&format!(" · {}", kind_str(h.kind)), kind_budget);
        let l1 = row(
            vec![
                star,
                Span::styled(h.id.clone(), theme::bold()),
                Span::styled(kind, theme::dim()),
            ],
            vec![
                Span::styled(verdict, verdict_style(h)),
                Span::styled(cost, theme::dim()),
                Span::raw(" "),
            ],
            w,
        );
        let l2 = Line::from(vec![
            Span::raw("  "),
            Span::styled(truncate(&h.title, w.saturating_sub(3)), theme::text()),
        ]);
        let mut l3: Vec<Span<'static>> = vec![Span::raw("  ")];
        match &h.sizing {
            Some(s) => {
                let size = size_text(s);
                let label = format!(" · {}", label_str(s.label));
                let fits = 2 + width(&size) + width(&label) <= w;
                l3.push(Span::styled(
                    truncate(&size, w.saturating_sub(2)),
                    theme::accent(),
                ));
                if fits {
                    l3.push(Span::styled(label, theme::soft()));
                }
            }
            None => l3.push(Span::styled("unsized · no rank", theme::amber())),
        }
        let l3 = Line::from(l3);
        for l in [l1, l2, l3] {
            lines.push(if is_sel { l.style(bg) } else { l });
        }
        if spacer == 1 {
            lines.push(Line::default());
        }
    }
    // clip long l3 lines safely: Paragraph truncates at the area edge
    frame.render_widget(Paragraph::new(lines), list_area);
}
