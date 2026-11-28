//! Overlays: hypothesis detail, findings list, help, logs, confirmations, final summary.

use discovery_core::RunStatus;
use discovery_core::event::LogLevel;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};

use super::centered;
use super::detail::detail_lines;
use super::panes::{kind_color, verdict_style};
use crate::app::{App, FindingsTab, Overlay};
use crate::fmt::{
    clean_inline, clip, contribution_kind_str, coverage_status_str, effort_str, fmt_cost,
    fmt_elapsed, fmt_num, fmt_pct, fmt_range, fmt_tokens, kind_str, label_str, pad_right, plural,
    severity_str, size_text, truncate, verdict_str, wrap,
};
use crate::headless::hypothesis_facts;
use crate::theme;

/// Region overlays may use: everything between the header and footer rows.
fn body_area(area: Rect) -> Rect {
    Rect {
        x: area.x,
        y: area.y + 1,
        width: area.width,
        height: area.height.saturating_sub(2),
    }
}

/// Preferred popup width, or the whole body when it would leave only a sliver of the
/// panes behind (double borders look broken).
fn popup_width(body: Rect, pref: u16) -> u16 {
    if body.width < pref + 10 {
        body.width
    } else {
        pref
    }
}

fn popup_block<'a>(title: Vec<Span<'a>>, border: Style) -> Block<'a> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(border)
        .title(Line::from(title))
}

fn title(label: &str) -> Vec<Span<'static>> {
    vec![
        Span::raw(" "),
        Span::styled(label.to_string(), theme::accent_bold()),
        Span::raw(" "),
    ]
}

pub fn render(app: &mut App, frame: &mut Frame, area: Rect) {
    let Some(ov) = app.overlay.clone() else {
        return;
    };
    let body = body_area(area);
    // dim whatever is behind
    frame
        .buffer_mut()
        .set_style(body, Style::new().add_modifier(Modifier::DIM));
    match ov {
        Overlay::Help => help(frame, body),
        Overlay::ConfirmCancel => confirm(
            frame,
            body,
            "Cancel the run?",
            "Agents stop now; whatever is on the board is kept and a partial report is written.",
        ),
        Overlay::ConfirmQuit => confirm(
            frame,
            body,
            "Quit and cancel the run?",
            "The run is still in progress. Quitting cancels it (partial results are kept).",
        ),
        Overlay::Summary => summary(app, frame, body),
        Overlay::Logs { scroll } => {
            let s = logs(app, frame, body, scroll);
            if let Some(Overlay::Logs { scroll }) = &mut app.overlay {
                *scroll = s;
            }
        }
        Overlay::Detail { id, scroll, .. } => {
            let s = detail(app, frame, body, &id, scroll);
            if let Some(Overlay::Detail { scroll, .. }) = &mut app.overlay {
                *scroll = s;
            }
        }
        Overlay::Findings { tab, selected, .. } => {
            let sel = findings_list(app, frame, body, tab, selected);
            if let Some(Overlay::Findings { selected, .. }) = &mut app.overlay {
                *selected = sel;
            }
        }
    }
}

// ---------------------------------------------------------------- small ones

fn confirm(frame: &mut Frame, body: Rect, q: &str, detail: &str) {
    let w = 62.min(body.width);
    let wrapped = wrap(detail, w.saturating_sub(4) as usize);
    let h = (wrapped.len() as u16 + 6).min(body.height);
    let r = centered(body, w, h);
    frame.render_widget(Clear, r);
    let block = popup_block(title(q), theme::amber());
    let inner = block.inner(r);
    frame.render_widget(block, r);
    let mut lines: Vec<Line> = vec![Line::default()];
    for l in wrapped {
        lines.push(Line::from(vec![
            Span::raw(" "),
            Span::styled(l, theme::soft()),
        ]));
    }
    lines.push(Line::default());
    lines.push(Line::from(vec![
        Span::raw(" "),
        Span::styled("y", theme::key()),
        Span::styled(" yes     ", theme::soft()),
        Span::styled("n", theme::key()),
        Span::styled(" no", theme::soft()),
    ]));
    frame.render_widget(Paragraph::new(lines), inner);
}

fn help(frame: &mut Frame, body: Rect) {
    let rows: &[(&str, &[(&str, &str)])] = &[
        (
            "Move",
            &[
                (
                    "↑ ↓  j k",
                    "select agent / scroll activity / select hypothesis (focused pane)",
                ),
                ("tab  shift-tab", "cycle focus: RUN, ACTIVITY, FINDINGS"),
                ("PgUp PgDn", "scroll the activity"),
                ("Home  End", "oldest / follow the tail"),
                ("a", "follow the latest agent again"),
            ],
        ),
        (
            "Views",
            &[
                ("enter", "open the selected hypothesis (FINDINGS focused)"),
                ("f", "show / hide the findings pane"),
                (
                    "F",
                    "full findings list: hypotheses, observations, segments, coverage",
                ),
                ("l", "run log (warnings and errors highlighted)"),
                ("v", "show / hide tool result lines"),
                ("s", "final summary (after the run)"),
                ("o", "open report.md (after the run)"),
            ],
        ),
        (
            "Run",
            &[
                ("esc", "cancel the run (asks first)"),
                ("q", "quit (asks while the run is going)"),
                ("ctrl-c", "leave immediately, cancelling a live run"),
                (
                    "replay",
                    "space pause · → step · + / - speed · e jump to end",
                ),
            ],
        ),
    ];
    let mut lines: Vec<Line> = vec![Line::default()];
    for (sec, items) in rows {
        lines.push(Line::from(vec![
            Span::raw(" "),
            Span::styled((*sec).to_string(), theme::accent_bold()),
        ]));
        for (k, d) in *items {
            lines.push(Line::from(vec![
                Span::raw("   "),
                Span::styled(pad_right(k, 16), theme::key()),
                Span::styled((*d).to_string(), theme::soft()),
            ]));
        }
        lines.push(Line::default());
    }
    lines.push(Line::from(vec![
        Span::raw(" "),
        Span::styled("Layout: ", theme::dim()),
        Span::styled(
            "≥120 cols three panes · 80–119 two panes (f swaps findings) · <80 one pane (tab)",
            theme::dim(),
        ),
    ]));
    let w = popup_width(body, 92);
    let h = (lines.len() as u16 + 2).min(body.height);
    let r = centered(body, w, h);
    frame.render_widget(Clear, r);
    let block = popup_block(title("Help"), theme::accent());
    let inner = block.inner(r);
    frame.render_widget(block, r);
    frame.render_widget(Paragraph::new(lines), inner);
}

// ---------------------------------------------------------------- logs

fn logs(app: &App, frame: &mut Frame, body: Rect, scroll: usize) -> usize {
    let r = body;
    frame.render_widget(Clear, r);
    let st = &app.state;
    let (nw, ne) = (st.warn_count(), st.error_count());
    let mut t = title("Log");
    if nw + ne > 0 {
        t.push(Span::styled(
            format!("{} · {} ", plural(ne, "error"), plural(nw, "warning")),
            if ne > 0 { theme::red() } else { theme::amber() },
        ));
    }
    let mut block = popup_block(t, theme::accent());
    let inner = block.inner(r);
    let w = inner.width as usize;
    let h = inner.height as usize;
    let start = st.start_ts();
    let mut lines: Vec<Line> = Vec::new();
    for e in &st.logs {
        let rel = start
            .and_then(|s| (e.ts - s).to_std().ok())
            .unwrap_or_default();
        let (tag, style) = match e.level {
            LogLevel::Debug => ("DEBUG", theme::dim()),
            LogLevel::Info => ("INFO ", theme::soft()),
            LogLevel::Warn => ("WARN ", theme::amber().add_modifier(Modifier::BOLD)),
            LogLevel::Error => ("ERROR", theme::red().add_modifier(Modifier::BOLD)),
        };
        let msg_style = match e.level {
            LogLevel::Warn => theme::amber(),
            LogLevel::Error => theme::red(),
            LogLevel::Debug => theme::dim(),
            LogLevel::Info => theme::text(),
        };
        let prefix_w = 8 + 2 + 5 + 2;
        for (i, l) in wrap(&e.message, w.saturating_sub(prefix_w + 1).max(10))
            .into_iter()
            .enumerate()
        {
            let lead: Vec<Span> = if i == 0 {
                vec![
                    Span::styled(fmt_elapsed(rel), theme::dim()),
                    Span::raw("  "),
                    Span::styled(tag, style),
                    Span::raw("  "),
                ]
            } else {
                vec![Span::raw(" ".repeat(prefix_w))]
            };
            let mut spans = lead;
            spans.push(Span::styled(l, msg_style));
            lines.push(Line::from(spans));
        }
    }
    if lines.is_empty() {
        lines.push(Line::from(Span::styled(" no log lines yet", theme::dim())));
    }
    let total = lines.len();
    let max_scroll = total.saturating_sub(h);
    let scroll = scroll.min(max_scroll);
    if scroll > 0 {
        block = block.title_bottom(
            Line::from(Span::styled(
                format!(" ↓ {scroll} newer · End to follow "),
                theme::amber(),
            ))
            .right_aligned(),
        );
    }
    frame.render_widget(block, r);
    let end = total - scroll;
    let begin = end.saturating_sub(h);
    let visible: Vec<Line> = lines.into_iter().skip(begin).take(end - begin).collect();
    frame.render_widget(Paragraph::new(visible), inner);
    scroll
}

// ---------------------------------------------------------------- detail

fn detail(app: &App, frame: &mut Frame, body: Rect, id: &str, scroll: usize) -> usize {
    let st = &app.state;
    let r = centered(body, popup_width(body, 120), body.height);
    frame.render_widget(Clear, r);
    let Some(h) = st.hypothesis(id) else {
        let block = popup_block(title(id), theme::amber());
        let inner = block.inner(r);
        frame.render_widget(block, r);
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                " hypothesis not found",
                theme::amber(),
            ))),
            inner,
        );
        return 0;
    };
    let n = st.hypotheses.len();
    let pos = st
        .hypotheses
        .iter()
        .position(|x| x.id == id)
        .map(|i| i + 1)
        .unwrap_or(0);
    let mut t = title(&format!("{} · detail", h.id));
    t.push(Span::styled(format!("{pos}/{n} "), theme::dim()));
    let mut block = popup_block(t, theme::accent());
    let inner = block.inner(r);
    let text_w = inner.width.saturating_sub(3) as usize;
    let lines = detail_lines(st, h, text_w);
    let hgt = inner.height as usize;
    let total = lines.len();
    let max = total.saturating_sub(hgt);
    let scroll = scroll.min(max);
    if total > hgt {
        let pct = (scroll * 100).checked_div(max).unwrap_or(100);
        block = block.title_bottom(
            Line::from(Span::styled(format!(" {pct}% "), theme::dim())).right_aligned(),
        );
    }
    frame.render_widget(block, r);
    let visible: Vec<Line> = lines
        .into_iter()
        .skip(scroll)
        .take(hgt)
        .map(|l| {
            let mut spans = vec![Span::raw(" ")];
            spans.extend(l.spans);
            Line::from(spans)
        })
        .collect();
    frame.render_widget(Paragraph::new(visible), inner);
    scroll
}

// ---------------------------------------------------------------- findings list

fn tab_bar(app: &App, active: FindingsTab) -> Line<'static> {
    let mut spans: Vec<Span<'static>> = vec![Span::raw(" ")];
    for (i, t) in FindingsTab::ALL.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled("  │  ", theme::dim()));
        }
        let n = app.findings_rows(*t);
        let style = if *t == active {
            theme::accent_bold().add_modifier(Modifier::UNDERLINED)
        } else {
            theme::soft()
        };
        spans.push(Span::styled(format!("{} {}", t.label(), n), style));
    }
    Line::from(spans)
}

fn findings_list(
    app: &App,
    frame: &mut Frame,
    body: Rect,
    tab: FindingsTab,
    selected: usize,
) -> usize {
    frame.render_widget(Clear, body);
    let st = &app.state;
    let block = popup_block(title("Findings"), theme::accent());
    let inner = block.inner(body);
    frame.render_widget(block, body);
    if inner.height < 4 {
        return selected;
    }
    let w = inner.width as usize;
    frame.render_widget(
        Paragraph::new(tab_bar(app, tab)),
        Rect { height: 1, ..inner },
    );
    let rows_area = Rect {
        y: inner.y + 2,
        height: inner.height.saturating_sub(2),
        ..inner
    };
    let n = app.findings_rows(tab);
    let sel = selected.min(n.saturating_sub(1));

    // header + rows as (line, selectable) pairs
    let header: Option<Line<'static>>;
    let mut rows: Vec<Line<'static>> = Vec::new();
    let mut preview: Vec<Line<'static>> = Vec::new();
    match tab {
        FindingsTab::Hypotheses => {
            let wide = w >= 110;
            let id_w = 6;
            let kind_w = 11;
            let verdict_w = 9;
            let size_w = 26;
            let label_w = 11;
            let fixed = 2
                + 3
                + id_w
                + 1
                + verdict_w
                + 1
                + size_w
                + 1
                + 4
                + 1
                + if wide { kind_w + 1 + label_w + 1 } else { 0 };
            let title_w = w.saturating_sub(fixed + 1);
            let mut hd = format!("   {:<3}{:<id_w$} ", "#", "ID");
            if wide {
                hd.push_str(&format!("{:<kind_w$} ", "KIND"));
            }
            hd.push_str(&format!(
                "{:<verdict_w$} {:<size_w$} ",
                "VERDICT", "SIZE low–central–high"
            ));
            if wide {
                hd.push_str(&format!("{:<label_w$} ", "LABEL"));
            }
            hd.push_str(&format!("{:<4} {}", "COST", "TITLE"));
            header = Some(Line::from(Span::styled(
                clip(&hd, w),
                theme::dim().add_modifier(Modifier::BOLD),
            )));
            let rec = st.recommended_id().map(str::to_string);
            for (i, h) in st.hypotheses.iter().enumerate() {
                let star = if rec.as_deref() == Some(h.id.as_str()) {
                    "★"
                } else {
                    " "
                };
                let size = match &h.sizing {
                    Some(s) => truncate(&size_text(s), size_w),
                    None => "unsized".to_string(),
                };
                let mut spans = vec![
                    Span::raw(" "),
                    Span::styled(star, theme::accent_bold()),
                    Span::styled(format!(" {:<3}", i + 1), theme::dim()),
                    Span::styled(format!("{:<id_w$} ", h.id), theme::bold()),
                ];
                if wide {
                    spans.push(Span::styled(
                        format!("{:<kind_w$} ", kind_str(h.kind)),
                        theme::soft(),
                    ));
                }
                spans.push(Span::styled(
                    format!("{:<verdict_w$} ", verdict_str(h)),
                    verdict_style(h),
                ));
                spans.push(Span::styled(
                    pad_right(&size, size_w + 1),
                    if h.sizing.is_some() {
                        theme::accent()
                    } else {
                        theme::amber()
                    },
                ));
                if wide {
                    let lab = h.sizing.as_ref().map(|s| label_str(s.label)).unwrap_or("-");
                    spans.push(Span::styled(format!("{lab:<label_w$} "), theme::soft()));
                }
                spans.push(Span::styled(
                    format!("{:<4} ", effort_str(h.change.cost)),
                    theme::dim(),
                ));
                spans.push(Span::styled(truncate(&h.title, title_w), theme::text()));
                rows.push(Line::from(spans));
            }
            if let Some(h) = st.hypotheses.get(sel) {
                preview.push(Line::from(Span::styled(
                    "─".repeat(w),
                    Style::new().fg(theme::BORDER),
                )));
                for l in wrap(
                    &format!("If {}, then {}.", h.statement.if_we, h.statement.then),
                    w.saturating_sub(2),
                )
                .into_iter()
                .take(2)
                {
                    preview.push(Line::from(vec![
                        Span::raw(" "),
                        Span::styled(l, theme::soft()),
                    ]));
                }
                preview.push(Line::from(vec![
                    Span::raw(" "),
                    Span::styled(
                        truncate(&hypothesis_facts(h), w.saturating_sub(2)),
                        theme::dim(),
                    ),
                ]));
            }
        }
        FindingsTab::Observations => {
            header = Some(Line::from(Span::styled(
                clip(
                    &format!(
                        "   {:<7}{:<9}{:<15}{}",
                        "ID", "SEVERITY", "STEP", "OBSERVED"
                    ),
                    w,
                ),
                theme::dim().add_modifier(Modifier::BOLD),
            )));
            for o in &st.observations {
                let sev_style = match o.severity {
                    discovery_core::Severity::Critical => theme::red().add_modifier(Modifier::BOLD),
                    discovery_core::Severity::High => theme::amber(),
                    _ => theme::soft(),
                };
                let step = o.journey_step.clone().unwrap_or_default();
                let used = 3 + 7 + 9 + 15;
                rows.push(Line::from(vec![
                    Span::raw("   "),
                    Span::styled(format!("{:<7}", o.id), theme::bold()),
                    Span::styled(format!("{:<9}", severity_str(o.severity)), sev_style),
                    Span::styled(format!("{:<15}", truncate(&step, 14)), theme::soft()),
                    Span::styled(
                        truncate(
                            &format!("{} — {}", o.title, o.observed),
                            w.saturating_sub(used + 1),
                        ),
                        theme::text(),
                    ),
                ]));
            }
            if let Some(o) = st.observations.get(sel) {
                preview.push(Line::from(Span::styled(
                    "─".repeat(w),
                    Style::new().fg(theme::BORDER),
                )));
                for l in wrap(&format!("observed: {}", o.observed), w.saturating_sub(2))
                    .into_iter()
                    .take(2)
                {
                    preview.push(Line::from(vec![
                        Span::raw(" "),
                        Span::styled(l, theme::soft()),
                    ]));
                }
                if !o.inferred.trim().is_empty() {
                    preview.push(Line::from(vec![
                        Span::raw(" "),
                        Span::styled(
                            truncate(&format!("inferred: {}", o.inferred), w.saturating_sub(2)),
                            theme::dim(),
                        ),
                    ]));
                }
            }
        }
        FindingsTab::Segments => {
            header = Some(Line::from(Span::styled(
                clip(
                    &format!(
                        "   {:<26}{:<10}{:>9}{:>8}{:>7}  {}",
                        "ID", "KIND", "SIZE", "SHARE", "Z", "LABEL"
                    ),
                    w,
                ),
                theme::dim().add_modifier(Modifier::BOLD),
            )));
            for s in &st.segments {
                let (count, share) = s
                    .size
                    .as_ref()
                    .map(|z| (fmt_num(z.count as f64), fmt_pct(z.share)))
                    .unwrap_or_default();
                let z = s.z_score.map(|z| format!("{z:+.1}")).unwrap_or_default();
                let z_style = match s.z_score {
                    Some(z) if z.abs() >= 1.0 && z < 0.0 => theme::red(),
                    Some(z) if z.abs() >= 1.0 => theme::accent(),
                    _ => theme::dim(),
                };
                let tax = match &s.taxonomy {
                    discovery_core::Taxonomy::Dimension => "dimension".to_string(),
                    discovery_core::Taxonomy::Persona => "persona".to_string(),
                    discovery_core::Taxonomy::Flow => "flow".to_string(),
                    discovery_core::Taxonomy::Cluster => "cluster".to_string(),
                    discovery_core::Taxonomy::Custom(c) => c.clone(),
                };
                rows.push(Line::from(vec![
                    Span::raw("   "),
                    Span::styled(format!("{:<26}", truncate(&s.id, 25)), theme::bold()),
                    Span::styled(format!("{:<10}", truncate(&tax, 9)), theme::soft()),
                    Span::styled(format!("{count:>9}"), theme::text()),
                    Span::styled(format!("{share:>8}"), theme::text()),
                    Span::styled(format!("{z:>7}"), z_style),
                    Span::styled(
                        format!("  {}", truncate(&s.label, w.saturating_sub(64).max(8))),
                        theme::soft(),
                    ),
                ]));
            }
        }
        FindingsTab::Coverage => {
            header = Some(Line::from(Span::styled(
                clip(
                    &format!("   {:<11}{:<28}{}", "STATUS", "AREA", "CONCLUSION"),
                    w,
                ),
                theme::dim().add_modifier(Modifier::BOLD),
            )));
            for c in &st.coverage {
                let style = match c.status {
                    discovery_core::CoverageStatus::NeedsFollowUp => theme::amber(),
                    discovery_core::CoverageStatus::Skipped => theme::dim(),
                    _ => theme::accent(),
                };
                rows.push(Line::from(vec![
                    Span::raw("   "),
                    Span::styled(format!("{:<11}", coverage_status_str(c.status)), style),
                    Span::styled(format!("{:<28}", truncate(&c.area, 27)), theme::bold()),
                    Span::styled(
                        truncate(&c.conclusion, w.saturating_sub(43).max(8)),
                        theme::text(),
                    ),
                ]));
            }
        }
    }

    let preview_h = preview.len() as u16;
    let list_h = rows_area.height.saturating_sub(1 + preview_h) as usize; // minus header
    if let Some(hd) = header {
        frame.render_widget(
            Paragraph::new(hd),
            Rect {
                height: 1,
                ..rows_area
            },
        );
    }
    if rows.is_empty() {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "   nothing recorded yet",
                theme::dim(),
            ))),
            Rect {
                y: rows_area.y + 1,
                height: 1,
                ..rows_area
            },
        );
        return 0;
    }
    let offset = if list_h > 0 && sel + 1 > list_h {
        sel + 1 - list_h
    } else {
        0
    };
    let visible: Vec<Line> = rows
        .into_iter()
        .enumerate()
        .skip(offset)
        .take(list_h)
        .map(|(i, l)| {
            if i == sel {
                l.style(Style::new().bg(theme::SEL_BG_FOCUS))
            } else {
                l
            }
        })
        .collect();
    frame.render_widget(
        Paragraph::new(visible),
        Rect {
            y: rows_area.y + 1,
            height: list_h as u16,
            ..rows_area
        },
    );
    if preview_h > 0 {
        frame.render_widget(
            Paragraph::new(preview),
            Rect {
                y: rows_area.y + rows_area.height.saturating_sub(preview_h),
                height: preview_h,
                ..rows_area
            },
        );
    }
    sel
}

// ---------------------------------------------------------------- summary

fn status_style(s: RunStatus) -> (Style, &'static str, &'static str) {
    match s {
        RunStatus::Completed => (theme::accent_bold(), "✔", "completed"),
        RunStatus::Partial => (theme::amber(), "◐", "partial"),
        RunStatus::Cancelled => (theme::amber(), "■", "cancelled"),
        RunStatus::Failed => (theme::red(), "✗", "failed"),
        RunStatus::Running => (theme::accent(), "◐", "running"),
    }
}

fn summary(app: &App, frame: &mut Frame, body: Rect) {
    let st = &app.state;
    let (style, icon, word) = status_style(st.status);
    let w_total = popup_width(body, 100);
    let w = w_total.saturating_sub(4) as usize;
    let mut lines: Vec<Line<'static>> = vec![Line::default()];
    let pad = |mut v: Vec<Span<'static>>| {
        v.insert(0, Span::raw("  "));
        Line::from(v)
    };
    lines.push(pad(vec![
        Span::styled(format!("{icon} {word}"), style),
        Span::styled(
            format!(
                "  ·  {}  ·  {}  ·  {} tokens",
                fmt_elapsed(st.elapsed(None)),
                fmt_cost(st.usage.cost_usd),
                fmt_tokens(st.usage.total_tokens())
            ),
            theme::soft(),
        ),
    ]));
    let mut meta = vec![];
    if !st.target_name().is_empty() {
        meta.push(st.target_name().to_string());
    }
    if !st.profile().is_empty() {
        meta.push(format!("profile {}", st.profile()));
    }
    if !st.model().is_empty() {
        meta.push(st.model().to_string());
    }
    if !meta.is_empty() {
        lines.push(pad(vec![Span::styled(
            truncate(&meta.join("  ·  "), w),
            theme::dim(),
        )]));
    }
    if app.disconnected && !st.finished {
        lines.push(pad(vec![Span::styled(
            "event stream closed before the run finished",
            theme::red(),
        )]));
    }

    // board facts
    lines.push(Line::default());
    if st.has_ruler {
        let r = st.ruler_summary();
        let mut v = vec![
            Span::styled(format!("{:<9}", "Ruler"), theme::dim()),
            Span::styled(format!("{} kpis", r.kpis), theme::text()),
        ];
        if r.fail > 0 {
            v.push(Span::styled(format!(" · {} fail", r.fail), theme::red()));
        }
        if r.warn > 0 {
            v.push(Span::styled(format!(" · {} warn", r.warn), theme::amber()));
        }
        if r.fail == 0 && r.warn == 0 {
            v.push(Span::styled(" · checks pass", theme::accent()));
        }
        if st.ruler.verdicts_blocked {
            v.push(Span::styled(" · verdicts blocked", theme::red()));
        }
        lines.push(pad(v));
    }
    if let Some(g) = &st.gap {
        let mut v = vec![
            Span::styled(format!("{:<9}", "Gap"), theme::dim()),
            Span::styled("N = ", theme::dim()),
            Span::styled(fmt_num(g.total), theme::accent_bold()),
            Span::styled(format!(" {}  ", g.unit), theme::soft()),
        ];
        for (i, s) in st.gap_breakdown().iter().enumerate() {
            if i > 0 {
                v.push(Span::styled(" · ", theme::dim()));
            }
            v.push(Span::styled(
                format!("{} ", contribution_kind_str(s.kind)),
                Style::new().fg(kind_color(s.kind)),
            ));
            v.push(Span::styled(fmt_pct(s.share), theme::soft()));
        }
        lines.push(pad(v));
    }
    lines.push(pad(vec![
        Span::styled(format!("{:<9}", "Board"), theme::dim()),
        Span::styled(
            format!(
                "{} segments · {} observations · {} evidence · {} hypotheses",
                st.segments.len(),
                st.observations.len(),
                st.evidence.len(),
                st.hypotheses.len()
            ),
            theme::soft(),
        ),
    ]));
    let (nw, ne) = (st.warn_count(), st.error_count());
    if nw + ne > 0 {
        lines.push(pad(vec![
            Span::styled(format!("{:<9}", "Log"), theme::dim()),
            Span::styled(
                plural(ne, "error"),
                if ne > 0 { theme::red() } else { theme::soft() },
            ),
            Span::styled(" · ", theme::dim()),
            Span::styled(
                plural(nw, "warning"),
                if nw > 0 {
                    theme::amber()
                } else {
                    theme::soft()
                },
            ),
            Span::styled("   (l to read)", theme::dim()),
        ]));
    }

    // recommended
    lines.push(Line::default());
    lines.push(pad(vec![Span::styled(
        "RECOMMENDED FIRST",
        theme::dim().add_modifier(Modifier::BOLD),
    )]));
    match st.recommended_id().and_then(|id| st.hypothesis(id)) {
        Some(h) => {
            lines.push(pad(vec![
                Span::styled("★ ", theme::accent_bold()),
                Span::styled(h.id.clone(), theme::accent_bold()),
                Span::styled(format!("  {}", kind_str(h.kind)), theme::dim()),
            ]));
            for l in wrap(&h.title, w.saturating_sub(2)) {
                lines.push(pad(vec![Span::raw("  "), Span::styled(l, theme::bold())]));
            }
            lines.push(pad(vec![
                Span::raw("  "),
                Span::styled(
                    truncate(&hypothesis_facts(h), w.saturating_sub(2)),
                    theme::accent(),
                ),
            ]));
        }
        None => lines.push(pad(vec![Span::styled(
            "no hypothesis cleared the judge",
            theme::dim(),
        )])),
    }

    // top hypotheses
    let top = st.top_hypotheses(5);
    if top.len() > 1 {
        lines.push(Line::default());
        lines.push(pad(vec![Span::styled(
            "TOP HYPOTHESES",
            theme::dim().add_modifier(Modifier::BOLD),
        )]));
        let rec = st.recommended_id();
        for (i, h) in top.iter().enumerate() {
            let size = h
                .sizing
                .as_ref()
                .map(|s| fmt_range(&s.per_month))
                .unwrap_or_else(|| "unsized".into());
            let tail = format!("{size}  {}", verdict_str(h));
            let star = if rec == Some(h.id.as_str()) {
                "★"
            } else {
                " "
            };
            let title_w = w.saturating_sub(4 + 2 + 7 + tail.chars().count() + 2);
            let mut v = vec![
                Span::styled(format!("{} ", i + 1), theme::dim()),
                Span::styled(star, theme::accent_bold()),
                Span::styled(format!(" {:<6} ", h.id), theme::bold()),
                Span::styled(
                    pad_right(&truncate(&h.title, title_w), title_w),
                    theme::text(),
                ),
                Span::raw("  "),
                Span::styled(size, theme::accent()),
                Span::raw("  "),
                Span::styled(verdict_str(h), verdict_style(h)),
            ];
            v.shrink_to_fit();
            lines.push(pad(v));
        }
    }

    // exec summary + next steps
    let text = clean_inline(&st.summary);
    if !text.is_empty() {
        lines.push(Line::default());
        lines.push(pad(vec![Span::styled(
            "SUMMARY",
            theme::dim().add_modifier(Modifier::BOLD),
        )]));
        for l in wrap(&text, w).into_iter().take(4) {
            lines.push(pad(vec![Span::styled(l, theme::soft())]));
        }
    }
    for (i, s) in st.next_steps.iter().take(3).enumerate() {
        if i == 0 {
            lines.push(Line::default());
            lines.push(pad(vec![Span::styled(
                "NEXT",
                theme::dim().add_modifier(Modifier::BOLD),
            )]));
        }
        lines.push(pad(vec![Span::styled(
            truncate(&format!("• {s}"), w),
            theme::soft(),
        )]));
    }

    // report
    lines.push(Line::default());
    match &st.report_path {
        Some(p) => {
            lines.push(pad(vec![
                Span::styled(format!("{:<9}", "Report"), theme::dim()),
                Span::styled(truncate(p, w.saturating_sub(10)), theme::accent()),
            ]));
        }
        None => lines.push(pad(vec![Span::styled(
            "no report was written",
            theme::amber(),
        )])),
    }
    lines.push(Line::default());
    let mut keys = vec![];
    if st.report_path.is_some() {
        keys.push(("o", "open report"));
    }
    keys.push(("F", "all findings"));
    keys.push(("l", "log"));
    keys.push(("enter", "browse"));
    keys.push(("q", "quit"));
    let mut kv: Vec<Span<'static>> = Vec::new();
    for (i, (k, l)) in keys.into_iter().enumerate() {
        if i > 0 {
            kv.push(Span::styled("  ·  ", theme::dim()));
        }
        kv.push(Span::styled(k.to_string(), theme::key()));
        kv.push(Span::styled(format!(" {l}"), theme::soft()));
    }
    lines.push(pad(kv));

    let h = (lines.len() as u16 + 2).min(body.height);
    let r = centered(body, w_total, h);
    frame.render_widget(Clear, r);
    let t = match st.status {
        RunStatus::Completed => " Run complete ",
        RunStatus::Partial => " Run finished (partial) ",
        RunStatus::Cancelled => " Run cancelled ",
        RunStatus::Failed => " Run failed ",
        RunStatus::Running => " Run ",
    };
    let border = match st.status {
        RunStatus::Completed => theme::accent(),
        RunStatus::Partial | RunStatus::Cancelled => theme::amber(),
        _ => theme::red(),
    };
    let title_style = style.add_modifier(Modifier::BOLD);
    let block = popup_block(vec![Span::styled(t, title_style)], border);
    let inner = block.inner(r);
    frame.render_widget(block, r);
    frame.render_widget(Paragraph::new(lines), inner);
}
