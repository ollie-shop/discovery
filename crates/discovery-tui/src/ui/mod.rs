//! Rendering. [`draw`] paints one frame of an [`App`]: header bar, responsive panes,
//! footer hints and overlays.

pub mod detail;
pub mod overlays;
pub mod panes;

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Paragraph};

use crate::app::{App, LayoutMode, Overlay, Pane};
use crate::fmt::{fmt_cost, fmt_elapsed, fmt_tokens, truncate, width};
use crate::theme;
use discovery_core::RunStatus;

pub fn draw(app: &mut App, frame: &mut Frame) {
    let area = frame.area();
    app.set_layout((area.width, area.height));
    if area.width < 30 || area.height < 8 {
        let msg = Paragraph::new(Line::from(Span::styled(
            "terminal too small",
            theme::amber(),
        )))
        .alignment(Alignment::Center);
        frame.render_widget(msg, area);
        return;
    }
    let [header, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(1),
    ])
    .areas(area);
    render_header(app, frame, header);
    render_body(app, frame, body);
    render_footer(app, frame, footer);
    overlays::render(app, frame, area);
}

/// Render a full frame of `app` into plain text (one `String` line per terminal row,
/// trailing spaces trimmed). Used by tests and handy for docs / snapshots.
pub fn render_to_text(app: &mut App, w: u16, h: u16) -> String {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    let mut terminal = Terminal::new(TestBackend::new(w, h)).expect("test backend");
    terminal.draw(|f| draw(app, f)).expect("draw");
    buffer_text(terminal.backend().buffer())
}

pub fn buffer_text(buf: &Buffer) -> String {
    let area = buf.area;
    let mut out = String::new();
    for y in 0..area.height {
        let mut line = String::new();
        let mut x = 0;
        while x < area.width {
            let cell = &buf[(area.x + x, area.y + y)];
            let sym = cell.symbol();
            line.push_str(sym);
            // wide glyphs occupy the following cell(s) too
            x += (width(sym).max(1)) as u16;
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

// ------------------------------------------------------------------ chrome

/// A rounded pane with a mint border when focused.
pub fn pane_block<'a>(title: Vec<Span<'a>>, focused: bool) -> Block<'a> {
    let border = if focused {
        theme::accent()
    } else {
        Style::new().fg(theme::BORDER)
    };
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(border)
        .title(Line::from(title))
}

pub fn title_spans(label: &str, focused: bool) -> Vec<Span<'static>> {
    let style = if focused {
        theme::accent_bold()
    } else {
        theme::dim().add_modifier(ratatui::style::Modifier::BOLD)
    };
    vec![
        Span::raw(" "),
        Span::styled(label.to_string(), style),
        Span::raw(" "),
    ]
}

fn status_badge(app: &App) -> Option<Span<'static>> {
    if app.is_replay() {
        return Some(Span::styled(
            " REPLAY ",
            theme::amber().add_modifier(ratatui::style::Modifier::BOLD),
        ));
    }
    if app.state.finished {
        let (word, style) = match app.state.status {
            RunStatus::Completed => ("completed", theme::accent_bold()),
            RunStatus::Partial => ("partial", theme::amber()),
            RunStatus::Cancelled => ("cancelled", theme::amber()),
            RunStatus::Failed => ("failed", theme::red()),
            RunStatus::Running => ("running", theme::accent()),
        };
        return Some(Span::styled(format!("● {word}"), style));
    }
    if app.cancel_requested {
        return Some(Span::styled("cancelling…", theme::amber()));
    }
    if app.disconnected {
        return Some(Span::styled("disconnected", theme::red()));
    }
    None
}

/// `◆ discovery alpha`: the name, plus the release-stability tag when `tag` is set. The tag
/// uses the warning color, so it reads as a caveat rather than as part of the name.
fn brand(tag: bool) -> Vec<Span<'static>> {
    let mut spans = vec![
        Span::styled("◆ ", theme::accent()),
        Span::styled("discovery", theme::accent_bold()),
    ];
    match discovery_core::STABILITY {
        stability if tag && !stability.is_empty() => {
            spans.push(Span::raw(" "));
            spans.push(Span::styled(stability, theme::amber()));
        }
        _ => {}
    }
    spans
}

fn render_header(app: &App, frame: &mut Frame, area: Rect) {
    let st = &app.state;
    let w = area.width as usize;
    let target = if st.target_name().is_empty() {
        app.title.clone()
    } else {
        st.target_name().to_string()
    };
    let target = if target.is_empty() {
        "starting…".to_string()
    } else {
        target
    };
    let sep = || Span::styled(" ▸ ", theme::dim());

    let elapsed = fmt_elapsed(st.elapsed(app.now));
    let cost = fmt_cost(st.usage.cost_usd);
    let tokens = format!("{} tok", fmt_tokens(st.usage.total_tokens()));

    // Progressively drop optional pieces until it fits. The stability tag goes last, just
    // before the target gets truncated.
    struct Cfg {
        profile: bool,
        model: bool,
        tokens: bool,
        cost: bool,
        badge: bool,
        tag: bool,
    }
    let cfgs = [
        Cfg {
            profile: true,
            model: true,
            tokens: true,
            cost: true,
            badge: true,
            tag: true,
        },
        Cfg {
            profile: true,
            model: false,
            tokens: true,
            cost: true,
            badge: true,
            tag: true,
        },
        Cfg {
            profile: false,
            model: false,
            tokens: true,
            cost: true,
            badge: true,
            tag: true,
        },
        Cfg {
            profile: false,
            model: false,
            tokens: false,
            cost: true,
            badge: true,
            tag: true,
        },
        Cfg {
            profile: false,
            model: false,
            tokens: false,
            cost: true,
            badge: false,
            tag: true,
        },
        Cfg {
            profile: false,
            model: false,
            tokens: false,
            cost: false,
            badge: false,
            tag: true,
        },
        Cfg {
            profile: false,
            model: false,
            tokens: false,
            cost: false,
            badge: false,
            tag: false,
        },
    ];
    let mut best: Option<(Vec<Span>, Vec<Span>)> = None;
    for (i, c) in cfgs.iter().enumerate() {
        let mut left = brand(c.tag);
        left.push(sep());
        let last = i == cfgs.len() - 1;
        let tshown = if last {
            truncate(&target, w.saturating_sub(12 + elapsed.len()).max(6))
        } else {
            target.clone()
        };
        left.push(Span::styled(tshown, theme::bold()));
        if c.profile && !st.profile().is_empty() {
            left.push(sep());
            left.push(Span::styled(
                format!("profile {}", st.profile()),
                theme::soft(),
            ));
        }
        if c.model && !st.model().is_empty() {
            left.push(sep());
            left.push(Span::styled(st.model().to_string(), theme::soft()));
        }
        let mut right: Vec<Span> = Vec::new();
        if c.badge
            && let Some(b) = status_badge(app)
        {
            right.push(b);
            right.push(sep());
        }
        right.push(Span::styled(elapsed.clone(), theme::text()));
        if c.cost {
            right.push(sep());
            right.push(Span::styled(cost.clone(), theme::accent()));
        }
        if c.tokens {
            right.push(sep());
            right.push(Span::styled(tokens.clone(), theme::soft()));
        }
        let lw: usize = left.iter().map(|s| width(&s.content)).sum();
        let rw: usize = right.iter().map(|s| width(&s.content)).sum();
        let fits = lw + rw + 2 <= w;
        best = Some((left, right));
        if fits {
            break;
        }
    }
    let (mut left, right) = best.expect("at least one config");
    let lw: usize = left.iter().map(|s| width(&s.content)).sum();
    let rw: usize = right.iter().map(|s| width(&s.content)).sum();
    let pad = w.saturating_sub(lw + rw);
    left.push(Span::raw(" ".repeat(pad)));
    left.extend(right);
    frame.render_widget(Paragraph::new(Line::from(left)), area);
}

fn render_body(app: &mut App, frame: &mut Frame, area: Rect) {
    match app.layout {
        LayoutMode::Wide => {
            let left_w = (area.width / 5).clamp(26, 34);
            if app.findings_visible() {
                let right_w = (area.width * 28 / 100).clamp(36, 52);
                let [l, c, r] = Layout::horizontal([
                    Constraint::Length(left_w),
                    Constraint::Min(30),
                    Constraint::Length(right_w),
                ])
                .areas(area);
                panes::run_pane(app, frame, l);
                panes::activity_pane(app, frame, c);
                panes::findings_pane(app, frame, r);
            } else {
                let [l, c] = Layout::horizontal([Constraint::Length(left_w), Constraint::Min(30)])
                    .areas(area);
                panes::run_pane(app, frame, l);
                panes::activity_pane(app, frame, c);
            }
        }
        LayoutMode::Medium => {
            let left_w = (area.width / 4).clamp(24, 30);
            let [l, c] =
                Layout::horizontal([Constraint::Length(left_w), Constraint::Min(30)]).areas(area);
            panes::run_pane(app, frame, l);
            if app.findings_visible() {
                panes::findings_pane(app, frame, c);
            } else {
                panes::activity_pane(app, frame, c);
            }
        }
        LayoutMode::Narrow => match app.focus {
            Pane::Run => panes::run_pane(app, frame, area),
            Pane::Activity => panes::activity_pane(app, frame, area),
            Pane::Findings => panes::findings_pane(app, frame, area),
        },
    }
}

// ------------------------------------------------------------------ footer

type Hint = (&'static str, &'static str);

fn main_hints(app: &App) -> Vec<Hint> {
    let mut h: Vec<Hint> = Vec::new();
    if app.is_replay() {
        h.push(("space", "pause"));
        h.push(("→", "step"));
        h.push(("+/-", "speed"));
    }
    match app.focus {
        Pane::Run => h.push(("↑↓", "agents")),
        Pane::Activity => h.push(("↑↓", "scroll")),
        Pane::Findings => h.push(("↑↓", "select")),
    }
    h.push(("tab", "focus"));
    if app.focus == Pane::Findings {
        h.push(("enter", "open"));
    }
    if app.layout != LayoutMode::Narrow {
        h.push(("f", "findings"));
    }
    h.push(("F", "all"));
    if app.state.finished {
        h.push(("s", "summary"));
        h.push(("o", "report"));
    }
    h.push(("l", "logs"));
    h.push(("?", "help"));
    if !app.state.finished && !app.is_replay() {
        h.push(("esc", "cancel"));
    }
    h.push(("q", "quit"));
    h
}

fn overlay_hints(ov: &Overlay, app: &App) -> Vec<Hint> {
    match ov {
        Overlay::Detail { .. } => vec![("↑↓", "scroll"), ("←→", "prev/next"), ("esc", "back")],
        Overlay::Findings { .. } => vec![
            ("↑↓", "select"),
            ("tab", "section"),
            ("enter", "detail"),
            ("esc", "close"),
        ],
        Overlay::Help => vec![("esc", "close")],
        Overlay::Logs { .. } => vec![("↑↓", "scroll"), ("End", "follow"), ("esc", "close")],
        Overlay::ConfirmCancel | Overlay::ConfirmQuit => vec![("y", "yes"), ("n", "no")],
        Overlay::Summary => {
            let mut v = vec![];
            if app.state.report_path.is_some() {
                v.push(("o", "open report"));
            }
            v.push(("F", "findings"));
            v.push(("enter", "browse"));
            v.push(("q", "quit"));
            v
        }
    }
}

fn render_footer(app: &App, frame: &mut Frame, area: Rect) {
    let w = area.width as usize;
    let hints = match &app.overlay {
        Some(ov) => overlay_hints(ov, app),
        None => main_hints(app),
    };

    // right-hand status
    let right: Vec<Span> = if let Some((msg, _)) = &app.notice {
        vec![Span::styled(truncate(msg, w / 2), theme::amber())]
    } else if let Some(r) = &app.replay {
        let state = if r.paused {
            "⏸ paused".to_string()
        } else if r.done() {
            "■ end".to_string()
        } else {
            format!("▶ {}x", crate::fmt::fmt_num(r.speed as f64))
        };
        vec![Span::styled(
            format!("{state} · {}/{}", r.idx, r.events.len()),
            theme::dim(),
        )]
    } else if app.state.is_working() {
        vec![
            Span::styled(format!("{} ", theme::spinner(app.tick)), theme::accent()),
            Span::styled(
                format!(
                    "{} · {}",
                    crate::fmt::plural(app.state.active_agents(), "agent"),
                    crate::fmt::plural(app.state.total_tool_calls() as usize, "call")
                ),
                theme::dim(),
            ),
        ]
    } else {
        vec![]
    };
    let rw: usize = right.iter().map(|s| width(&s.content)).sum();
    let avail = w.saturating_sub(rw + 2);

    // Always keep the last two hints (help / quit style) and drop from the front-middle.
    let item_w = |(k, l): &Hint| width(k) + 1 + width(l);
    let keep_tail = hints.len().saturating_sub(2);
    let mut chosen: Vec<bool> = vec![false; hints.len()];
    let mut used = 0usize;
    for i in (keep_tail..hints.len()).rev() {
        used += item_w(&hints[i]) + if used > 0 { 3 } else { 0 };
        chosen[i] = true;
    }
    for i in 0..keep_tail {
        let add = item_w(&hints[i]) + 3;
        if used + add <= avail {
            used += add;
            chosen[i] = true;
        }
    }
    let mut spans: Vec<Span> = vec![Span::raw(" ")];
    let mut first = true;
    for (i, (k, l)) in hints.iter().enumerate() {
        if !chosen[i] {
            continue;
        }
        if !first {
            spans.push(Span::styled(" · ", theme::dim()));
        }
        first = false;
        spans.push(Span::styled((*k).to_string(), theme::key()));
        spans.push(Span::styled(format!(" {l}"), theme::dim()));
    }
    let lw: usize = spans.iter().map(|s| width(&s.content)).sum();
    spans.push(Span::raw(" ".repeat(w.saturating_sub(lw + rw + 1))));
    spans.extend(right);
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// A rect of `w`×`h` centered in `area` (clamped to it).
pub fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect {
        x: area.x + (area.width - w) / 2,
        y: area.y + (area.height - h) / 2,
        width: w,
        height: h,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{FindingsTab, Overlay};
    use crate::fixtures;
    use crate::state::RunState;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use discovery_core::event::{EventEnvelope, RunEvent};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::style::Color;

    fn key(app: &mut App, c: KeyCode) {
        app.on_key(KeyEvent::new(c, KeyModifiers::NONE));
    }

    fn keys(app: &mut App, s: &str) {
        for c in s.chars() {
            key(app, KeyCode::Char(c));
        }
    }

    fn mid_run() -> App {
        let mut app = App::from_state(fixtures::sample_state_at(fixtures::mid_run_len()));
        app.tick = 3;
        app
    }

    fn finished() -> App {
        let mut app = App::from_state(fixtures::sample_state());
        app.tick = 3;
        app
    }

    fn assert_has(text: &str, needles: &[&str]) {
        for n in needles {
            assert!(text.contains(n), "missing {n:?} in:\n{text}");
        }
    }

    fn assert_lacks(text: &str, needles: &[&str]) {
        for n in needles {
            assert!(!text.contains(n), "unexpected {n:?} in:\n{text}");
        }
    }

    #[test]
    fn wide_layout_mid_run() {
        let mut app = mid_run();
        let t = render_to_text(&mut app, 160, 45);
        assert_eq!(t.lines().count(), 45);
        assert!(t.lines().all(|l| width(l) <= 160));
        assert_has(
            &t,
            &[
                "◆ discovery alpha ▸ www.store.com ▸ profile commerce ▸ anthropic/claude-opus-5-5",
                "$0.",
                " tok",
                "RUN",
                "ACTIVITY · Taster · pickup shopper · mobile",
                "FINDINGS",
                "◓ taste",
                "○ hypothesize",
                "✔ recon",
                "promo hunter · mobile",
                "→ browser_navigate",
                "https://www.store.com/checkout#shipping",
                "✓ 1.5s",
                "RULER",
                "2 kpis · 1 warn",
                "N = 412 orders/month",
                "SEGMENTS",
                "HYPOTHESES 0",
                "⟳ following",
                "esc cancel",
                "q quit",
            ],
        );
        // running agents show a braille spinner and their last action
        assert!(
            t.chars().any(|c| ('\u{2800}'..='\u{28ff}').contains(&c)),
            "spinner missing:\n{t}"
        );
        assert_lacks(&t, &["Run complete", "REPLAY"]);
    }

    #[test]
    fn wide_layout_finished_lists_hypotheses_with_star_and_sizes() {
        let mut app = finished();
        let t = render_to_text(&mut app, 160, 45);
        assert_has(
            &t,
            &[
                "● completed",
                "00:02:",
                "$3.73",
                "696k tok",
                "★ H-003 · loss",
                "accept · cost M",
                "410–880–1.2k orders/mo · estimate",
                "H-004 · strategy",
                "revise · cost L",
                "H-005 · lever",
                "reject · cost S",
                "– draft",
                "skipped",
                "✗ pickup shopper",
                "s summary",
                "o report",
            ],
        );
        assert_lacks(&t, &["esc cancel"]);
    }

    #[test]
    fn medium_layout_hides_findings_until_toggled() {
        let mut app = mid_run();
        let t = render_to_text(&mut app, 90, 30);
        assert_has(&t, &["RUN", "ACTIVITY", "f findings"]);
        assert_lacks(&t, &["FINDINGS"]);
        key(&mut app, KeyCode::Char('f'));
        let t = render_to_text(&mut app, 90, 30);
        assert_has(&t, &["RUN", "FINDINGS", "RULER", "GAP"]);
        assert_lacks(&t, &["ACTIVITY"]);
        key(&mut app, KeyCode::Char('f'));
        let t = render_to_text(&mut app, 90, 30);
        assert_has(&t, &["ACTIVITY"]);
        assert_lacks(&t, &["FINDINGS"]);
    }

    #[test]
    fn narrow_layout_is_single_pane_with_tab_switching() {
        let mut app = mid_run();
        let t = render_to_text(&mut app, 70, 28);
        assert_has(&t, &["ACTIVITY", "tab focus"]);
        assert_lacks(&t, &["FINDINGS", "RUN ──"]);
        key(&mut app, KeyCode::Tab);
        let t = render_to_text(&mut app, 70, 28);
        assert_has(&t, &["FINDINGS", "RULER"]);
        assert_lacks(&t, &["ACTIVITY"]);
        key(&mut app, KeyCode::Tab);
        let t = render_to_text(&mut app, 70, 28);
        assert_has(&t, &["RUN", "taste", "agents"]);
        assert!(t.lines().all(|l| width(l) <= 70));
    }

    #[test]
    fn header_degrades_gracefully() {
        let mut app = finished();
        let wide = render_to_text(&mut app, 160, 20);
        let first = wide.lines().next().unwrap();
        assert_has(first, &["profile commerce", "claude-opus-5-5", "696k tok"]);
        let mid = render_to_text(&mut app, 100, 20);
        let first = mid.lines().next().unwrap();
        assert_has(first, &["www.store.com", "$3.73"]);
        let tiny = render_to_text(&mut app, 40, 12);
        let first = tiny.lines().next().unwrap();
        assert_has(first, &["discovery", "00:02:"]);
        assert!(width(first) <= 40);
    }

    #[test]
    fn header_shows_the_stability_tag_at_80_columns() {
        for (running, right) in [
            (true, "00:00:49 ▸ $0.85 ▸ 124k tok"),
            (false, "● completed ▸ 00:02:14 ▸ $3.73 ▸ 696k tok"),
        ] {
            for (w, h) in [(80, 24), (160, 45)] {
                let mut app = if running { mid_run() } else { finished() };
                let t = render_to_text(&mut app, w, h);
                assert_eq!(t.lines().count(), h as usize);
                let first = t.lines().next().unwrap();
                assert!(
                    first.starts_with("◆ discovery alpha ▸ www.store.com"),
                    "{first}"
                );
                assert!(first.ends_with(right), "{first}");
                assert!(width(first) <= w as usize, "{first}");
            }
        }
        // The tag is the last piece to go, before the target gets truncated.
        let mut app = finished();
        let tiny = render_to_text(&mut app, 40, 12);
        let first = tiny.lines().next().unwrap();
        assert!(first.starts_with("◆ discovery ▸ www.store.com"), "{first}");
        assert!(first.ends_with("00:02:14"), "{first}");

        // Warning color, not the accent.
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal.draw(|f| draw(&mut app, f)).unwrap();
        let buf = terminal.backend().buffer();
        let x = 12; // after "◆ discovery "
        let tag: String = (x..x + 5).map(|x| buf[(x, 0)].symbol()).collect();
        assert_eq!(tag, "alpha");
        assert!((x..x + 5).all(|x| buf[(x, 0)].fg == theme::AMBER));
    }

    #[test]
    fn detail_overlay_shows_the_whole_hypothesis() {
        let mut app = finished();
        key(&mut app, KeyCode::Tab); // activity -> findings
        key(&mut app, KeyCode::Enter);
        let t = render_to_text(&mut app, 160, 60);
        assert_has(
            &t,
            &[
                "H-003 · detail",
                "1/6",
                "STATEMENT",
                "IF ",
                "THEN",
                "BECAUSE",
                "FALSIFIER",
                "SIZING",
                "410–880–1.2k orders/month",
                "arithmetic",
                "VALIDATION PLAN",
                "EVIDENCE",
                "JUDGE",
                "esc back",
            ],
        );
        // the tail of the page: scroll to the end
        keys(&mut app, "G");
        let t = render_to_text(&mut app, 160, 60);
        assert_has(
            &t,
            &[
                "PROTOTYPE",
                "prototypes/H-003/shipping-estimate.css",
                "DRAFT",
                "100%",
            ],
        );
        keys(&mut app, "g");
        // next hypothesis
        key(&mut app, KeyCode::Right);
        let t = render_to_text(&mut app, 160, 60);
        assert_has(&t, &["H-002 · detail", "2/6"]);
        // scrolling is clamped and shows the position
        keys(&mut app, "G");
        let t = render_to_text(&mut app, 160, 20);
        assert_has(&t, &["100%"]);
        key(&mut app, KeyCode::Esc);
        assert!(app.overlay.is_none());
    }

    #[test]
    fn findings_list_tabs_render() {
        let mut app = finished();
        keys(&mut app, "F");
        let t = render_to_text(&mut app, 160, 40);
        assert_has(
            &t,
            &[
                "Findings",
                "Hypotheses 6",
                "Observations 5",
                "Segments 9",
                "Coverage 3",
                "VERDICT",
                "H-003",
                "esc close",
            ],
        );
        key(&mut app, KeyCode::Tab);
        let t = render_to_text(&mut app, 160, 40);
        assert_has(&t, &["SEVERITY", "O-002", "critical"]);
        key(&mut app, KeyCode::Tab);
        let t = render_to_text(&mut app, 160, 40);
        assert_has(&t, &["persona:promo_hunter", "Promo hunter", "-1.5"]);
        key(&mut app, KeyCode::Tab);
        let t = render_to_text(&mut app, 160, 40);
        assert_has(&t, &["STATUS", "device × step", "no issue"]);
        assert!(matches!(
            app.overlay,
            Some(Overlay::Findings {
                tab: FindingsTab::Coverage,
                ..
            })
        ));
    }

    #[test]
    fn help_logs_and_confirm_overlays() {
        let mut app = mid_run();
        keys(&mut app, "?");
        let t = render_to_text(&mut app, 120, 40);
        assert_has(&t, &["Help", "cancel the run", "tab", "replay"]);
        key(&mut app, KeyCode::Esc);

        keys(&mut app, "l");
        let t = render_to_text(&mut app, 120, 30);
        assert_has(&t, &["Log", "INFO", "WARN", "purchase event missing"]);
        key(&mut app, KeyCode::Esc);

        key(&mut app, KeyCode::Esc);
        let t = render_to_text(&mut app, 120, 30);
        assert_has(&t, &["Cancel the run?", "y yes", "n no"]);
        key(&mut app, KeyCode::Char('n'));
        keys(&mut app, "q");
        let t = render_to_text(&mut app, 120, 30);
        assert_has(&t, &["Quit and cancel the run?"]);
    }

    #[test]
    fn summary_screen_after_run_finished() {
        let mut app = App::from_state(RunState::new());
        for e in fixtures::sample_events() {
            app.apply(&e);
        }
        assert_eq!(app.overlay, Some(Overlay::Summary));
        let t = render_to_text(&mut app, 160, 45);
        assert_has(
            &t,
            &[
                "Run complete",
                "✔ completed",
                "$3.73",
                "RECOMMENDED FIRST",
                "★ H-003",
                "Show shipping cost before identification",
                "TOP HYPOTHESES",
                "Report",
                "report.json",
                "1 error",
                "2 warnings",
                "o open report",
                "q quit",
            ],
        );
        assert_lacks(&t, &["1 errors"]);
    }

    #[test]
    fn summary_for_failed_and_cancelled_runs() {
        for (status, word) in [
            (discovery_core::RunStatus::Failed, "Run failed"),
            (discovery_core::RunStatus::Cancelled, "Run cancelled"),
            (discovery_core::RunStatus::Partial, "partial"),
        ] {
            let mut events = fixtures::sample_events();
            if let Some(RunEvent::RunFinished {
                status: s,
                report_path,
                ..
            }) = events.last_mut().map(|e| &mut e.event)
            {
                *s = status;
                *report_path = None;
            }
            let mut app = App::from_state(RunState::new());
            for e in &events {
                app.apply(e);
            }
            let t = render_to_text(&mut app, 120, 45);
            assert_has(&t, &[word, "no report was written"]);
        }
    }

    #[test]
    fn replay_chrome_shows_transport() {
        let mut app = App::new_replay(fixtures::sample_events(), 4.0);
        app.on_tick(std::time::Duration::from_secs(1));
        let t = render_to_text(&mut app, 160, 30);
        assert_has(&t, &["REPLAY", "space pause", "▶ 4x", "/247"]);
        keys(&mut app, " ");
        let t = render_to_text(&mut app, 160, 30);
        assert_has(&t, &["⏸ paused"]);
    }

    #[test]
    fn empty_state_renders_waiting_message() {
        let mut app = App::new_live("www.store.com", tokio_util::sync::CancellationToken::new());
        let t = render_to_text(&mut app, 120, 30);
        assert_has(
            &t,
            &["www.store.com", "waiting for the first agent", "starting…"],
        );
    }

    #[test]
    fn errors_are_red_ok_is_mint_and_summaries_are_dim() {
        let mut app = finished();
        // select the failed taster
        app.auto_follow = false;
        app.sel_agent = app
            .state
            .agents
            .iter()
            .position(|a| a.info.id == "taster-3");
        let mut terminal = Terminal::new(TestBackend::new(160, 45)).unwrap();
        terminal.draw(|f| draw(&mut app, f)).unwrap();
        let buf = terminal.backend().buffer();
        let mut found_fail = false;
        let mut found_ok = false;
        for y in 0..buf.area.height {
            for x in 0..buf.area.width {
                let c = &buf[(x, y)];
                if c.symbol() == "✗" && c.fg == theme::RED {
                    found_fail = true;
                }
                if c.symbol() == "✓" && c.fg == theme::MINT {
                    found_ok = true;
                }
            }
        }
        assert!(found_fail, "no red ✗ cell");
        assert!(found_ok, "no mint ✓ cell");
        let t = buffer_text(buf);
        assert_has(
            &t,
            &[
                "TypeError",
                "failed: browser session crashed",
                "navigation timeout",
            ],
        );
        let _ = Color::Reset;
    }

    #[test]
    fn streaming_text_shows_a_cursor_and_wraps() {
        let mut app = App::from_state(RunState::new());
        let base = fixtures::base_time();
        let ev = |seq: u64, event: RunEvent| EventEnvelope {
            seq,
            ts: base,
            event,
        };
        let sample = fixtures::sample_events();
        app.apply(&ev(0, sample[0].event.clone()));
        let spawned = sample
            .iter()
            .find(|e| matches!(e.event, RunEvent::AgentSpawned { .. }))
            .unwrap();
        app.apply(spawned);
        app.apply(&ev(
            2,
            RunEvent::LlmDelta {
                agent_id: "recon".into(),
                text: "A long streamed thought that must be wrapped across several lines of the activity pane because it is verbose, ".repeat(3),
            },
        ));
        let t = render_to_text(&mut app, 100, 24);
        assert_has(&t, &["▍", "A long streamed thought"]);
    }

    #[test]
    fn terminal_control_sequences_in_text_never_reach_the_buffer() {
        let mut app = App::from_state(RunState::new());
        let sample = fixtures::sample_events();
        app.apply(&sample[0]);
        app.apply(
            sample
                .iter()
                .find(|e| matches!(e.event, RunEvent::AgentSpawned { .. }))
                .unwrap(),
        );
        let base = fixtures::base_time();
        for (i, event) in [
            RunEvent::AgentMessage {
                agent_id: "recon".into(),
                text: "hello \x1b[31mred\x1b[0m \x07bell\nnext\x1b]0;pwn\x07 line".into(),
            },
            RunEvent::ToolCallStarted {
                agent_id: "recon".into(),
                call_id: "x".into(),
                tool: "t\x1b[2J".into(),
                input: serde_json::json!({"url": "http://a/\x1b[H"}),
            },
            RunEvent::ToolCallFinished {
                agent_id: "recon".into(),
                call_id: "x".into(),
                tool: "t".into(),
                ok: false,
                summary: "boom\x1b[1;1H".into(),
                duration_ms: 3,
            },
            RunEvent::Log {
                level: discovery_core::event::LogLevel::Error,
                message: "log\x1b[2Jline".into(),
            },
        ]
        .into_iter()
        .enumerate()
        {
            app.apply(&EventEnvelope {
                seq: 10 + i as u64,
                ts: base,
                event,
            });
        }
        for overlay in [None, Some(Overlay::Logs { scroll: 0 })] {
            app.overlay = overlay;
            let t = render_to_text(&mut app, 120, 30);
            assert!(
                !t.chars().any(|c| c.is_control() && c != '\n'),
                "control char leaked:\n{t:?}"
            );
        }
    }

    #[test]
    fn activity_scrollback_shows_indicator() {
        let mut app = App::from_state(fixtures::sample_state_at(130));
        app.sel_agent = app
            .state
            .agents
            .iter()
            .position(|a| a.info.id == "strategist");
        app.auto_follow = false;
        let _ = render_to_text(&mut app, 120, 14);
        key(&mut app, KeyCode::PageUp);
        let t = render_to_text(&mut app, 120, 14);
        assert_has(&t, &["below", "End to follow"]);
        key(&mut app, KeyCode::End);
        let t = render_to_text(&mut app, 120, 14);
        assert_lacks(&t, &["End to follow"]);
    }

    #[test]
    fn many_sizes_and_overlays_never_panic() {
        let overlays: Vec<Option<Overlay>> = vec![
            None,
            Some(Overlay::Help),
            Some(Overlay::Summary),
            Some(Overlay::Logs { scroll: 3 }),
            Some(Overlay::ConfirmCancel),
            Some(Overlay::ConfirmQuit),
            Some(Overlay::Detail {
                id: "H-003".into(),
                scroll: 5,
                from_list: false,
            }),
            Some(Overlay::Detail {
                id: "nope".into(),
                scroll: 0,
                from_list: false,
            }),
            Some(Overlay::Findings {
                tab: FindingsTab::Hypotheses,
                selected: 99,
                scroll: 0,
            }),
            Some(Overlay::Findings {
                tab: FindingsTab::Segments,
                selected: 2,
                scroll: 0,
            }),
            Some(Overlay::Findings {
                tab: FindingsTab::Coverage,
                selected: 0,
                scroll: 0,
            }),
            Some(Overlay::Findings {
                tab: FindingsTab::Observations,
                selected: 1,
                scroll: 0,
            }),
        ];
        for ov in overlays {
            for (w, h) in [
                (1, 1),
                (10, 3),
                (29, 8),
                (30, 8),
                (40, 10),
                (79, 24),
                (80, 12),
                (100, 40),
                (119, 9),
                (120, 20),
                (200, 60),
                (300, 80),
            ] {
                for state_len in [0usize, 20, 120, usize::MAX] {
                    let mut app = App::from_state(fixtures::sample_state_at(state_len));
                    app.overlay = ov.clone();
                    app.tick = 7;
                    let _ = render_to_text(&mut app, w, h);
                    key(&mut app, KeyCode::Tab);
                    let _ = render_to_text(&mut app, w, h);
                }
            }
        }
    }

    #[test]
    fn buffer_text_handles_wide_glyphs() {
        let mut app = App::from_state(RunState::new());
        let sample = fixtures::sample_events();
        app.apply(&sample[0]);
        app.apply(
            sample
                .iter()
                .find(|e| matches!(e.event, RunEvent::AgentSpawned { .. }))
                .unwrap(),
        );
        app.apply(&EventEnvelope {
            seq: 5,
            ts: fixtures::base_time(),
            event: RunEvent::AgentMessage {
                agent_id: "recon".into(),
                text: "日本語のテキストと emoji 🚀 mixed".into(),
            },
        });
        let t = render_to_text(&mut app, 100, 20);
        assert_has(&t, &["日本語のテキスト"]);
        assert!(t.lines().all(|l| width(l) <= 100));
    }

    #[test]
    fn a_phase_row_keeps_its_duration_when_the_cost_does_not_fit() {
        let mut app = finished();
        let t = render_to_text(&mut app, 120, 40);
        let row = |phase: &str| {
            t.lines()
                .find(|l| l.contains(&format!("✔ {phase} ")))
                .unwrap_or_else(|| panic!("no {phase} row in:\n{t}"))
                .to_string()
        };
        // `hypothesize` plus time and cost is wider than the RUN pane at 120 columns.
        assert!(row("hypothesize").contains("23s"), "{t}");
        assert!(!row("hypothesize").contains('$'), "{t}");
        assert!(row("recon").contains("24s · $0.11"), "{t}");
    }
}
