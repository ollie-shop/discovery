//! UI state and input handling. [`App`] owns a [`RunState`] (the data) plus everything
//! that is purely about the view: focus, selection, scroll positions, overlays, replay
//! transport. Rendering lives in [`crate::ui`]; terminal plumbing in [`crate::runner`].

use std::path::PathBuf;
use std::time::Duration;

use chrono::{DateTime, Utc};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use discovery_core::event::EventEnvelope;
use discovery_core::{Report, RunStatus};
use tokio_util::sync::CancellationToken;

use crate::TuiExit;
use crate::state::RunState;

/// Width thresholds of the responsive layout.
pub const WIDE_MIN: u16 = 120;
pub const MEDIUM_MIN: u16 = 80;

/// How long a transient footer notice stays (in ticks of ~100ms).
const NOTICE_TICKS: u64 = 30;
/// Longest pause between two replayed events (virtual milliseconds).
const MAX_REPLAY_GAP_MS: f64 = 3000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Run,
    Activity,
    Findings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutMode {
    /// >= 120 cols: RUN | ACTIVITY | FINDINGS.
    Wide,
    /// 80..120 cols: RUN | ACTIVITY (or FINDINGS, toggled with `f`).
    Medium,
    /// < 80 cols: a single pane, `tab` switches.
    Narrow,
}

impl LayoutMode {
    pub fn for_width(w: u16) -> Self {
        if w >= WIDE_MIN {
            LayoutMode::Wide
        } else if w >= MEDIUM_MIN {
            LayoutMode::Medium
        } else {
            LayoutMode::Narrow
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindingsTab {
    Hypotheses,
    Observations,
    Segments,
    Coverage,
}

impl FindingsTab {
    pub const ALL: [FindingsTab; 4] = [
        FindingsTab::Hypotheses,
        FindingsTab::Observations,
        FindingsTab::Segments,
        FindingsTab::Coverage,
    ];

    pub fn label(self) -> &'static str {
        match self {
            FindingsTab::Hypotheses => "Hypotheses",
            FindingsTab::Observations => "Observations",
            FindingsTab::Segments => "Segments",
            FindingsTab::Coverage => "Coverage",
        }
    }

    fn step(self, delta: i32) -> FindingsTab {
        let i = Self::ALL.iter().position(|t| *t == self).unwrap_or(0) as i32;
        Self::ALL[(i + delta).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Overlay {
    /// Hypothesis detail. `from_list` returns to the full-screen list on close.
    Detail {
        id: String,
        scroll: usize,
        from_list: bool,
    },
    Findings {
        tab: FindingsTab,
        selected: usize,
        scroll: usize,
    },
    Help,
    /// `scroll` counts lines up from the bottom (0 follows).
    Logs {
        scroll: usize,
    },
    ConfirmCancel,
    ConfirmQuit,
    Summary,
}

/// What the event loop must do after a key press.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Continue,
    Exit(TuiExit),
    OpenReport(PathBuf),
}

/// Replay transport.
#[derive(Debug, Clone)]
pub struct Replay {
    pub events: Vec<EventEnvelope>,
    pub idx: usize,
    pub paused: bool,
    pub speed: f32,
    /// Virtual milliseconds banked towards the next event.
    acc_ms: f64,
}

impl Replay {
    pub fn new(events: Vec<EventEnvelope>, speed: f32) -> Self {
        Replay {
            events,
            idx: 0,
            paused: false,
            speed: speed.clamp(0.05, 1000.0),
            acc_ms: 0.0,
        }
    }

    pub fn done(&self) -> bool {
        self.idx >= self.events.len()
    }

    /// Virtual gap before event `i` (capped so idle stretches don't stall a replay).
    fn gap_ms(&self, i: usize) -> f64 {
        if i == 0 {
            return 0.0;
        }
        let d = self.events[i].ts - self.events[i - 1].ts;
        (d.num_milliseconds().max(0) as f64).min(MAX_REPLAY_GAP_MS)
    }
}

pub struct App {
    pub state: RunState,
    pub focus: Pane,
    pub overlay: Option<Overlay>,
    /// Selected agent (index into `state.agents`); `None` until there is one.
    pub sel_agent: Option<usize>,
    /// While true the selection tracks the most recent live agent.
    pub auto_follow: bool,
    /// Activity scroll, in lines up from the bottom (0 = follow the tail).
    pub activity_scroll: usize,
    pub sel_hyp: Option<String>,
    /// `Some` once the user toggled the findings pane; `None` = layout default.
    pub findings_pref: Option<bool>,
    pub show_results: bool,
    pub tick: u64,
    pub cancel: Option<CancellationToken>,
    pub cancel_requested: bool,
    pub title: String,
    /// Live wall clock (updated on tick); `None` in replays and tests so elapsed comes
    /// from event timestamps.
    pub now: Option<DateTime<Utc>>,
    pub replay: Option<Replay>,
    /// Events source went away before `RunFinished`.
    pub disconnected: bool,
    pub notice: Option<(String, u64)>,
    /// Last drawn terminal size (for page-sized scrolling).
    pub size: (u16, u16),
    pub layout: LayoutMode,
}

impl App {
    fn base(state: RunState) -> Self {
        App {
            state,
            focus: Pane::Activity,
            overlay: None,
            sel_agent: None,
            auto_follow: true,
            activity_scroll: 0,
            sel_hyp: None,
            findings_pref: None,
            show_results: true,
            tick: 0,
            cancel: None,
            cancel_requested: false,
            title: String::new(),
            now: None,
            replay: None,
            disconnected: false,
            notice: None,
            size: (160, 45),
            layout: LayoutMode::Wide,
        }
    }

    /// An app over an existing state (tests, snapshots).
    pub fn from_state(state: RunState) -> Self {
        let mut a = Self::base(state);
        a.sync_follow();
        a
    }

    pub fn new_live(title: impl Into<String>, cancel: CancellationToken) -> Self {
        let mut a = Self::base(RunState::new());
        a.title = title.into();
        a.cancel = Some(cancel);
        a.now = Some(Utc::now());
        a
    }

    pub fn new_replay(events: Vec<EventEnvelope>, speed: f32) -> Self {
        let mut a = Self::base(RunState::new());
        a.title = "replay".into();
        a.replay = Some(Replay::new(events, speed));
        a
    }

    pub fn is_replay(&self) -> bool {
        self.replay.is_some()
    }

    // ------------------------------------------------------------------ data in

    /// Fold an event in, keep selection in sync, and pop the summary at the end.
    pub fn apply(&mut self, env: &EventEnvelope) {
        let was_finished = self.state.finished;
        self.state.apply(env);
        self.sync_follow();
        if !was_finished && self.state.finished {
            self.load_report();
            if !matches!(self.overlay, Some(Overlay::Help | Overlay::Logs { .. })) {
                self.overlay = Some(Overlay::Summary);
            }
        }
    }

    pub fn note_lag(&mut self, skipped: u64) {
        self.state.note_lag(skipped);
        self.notify(format!("skipped {skipped} events (slow terminal)"));
    }

    pub fn mark_disconnected(&mut self) {
        if !self.state.finished && !self.disconnected {
            self.disconnected = true;
            self.notify("event stream closed before the run finished");
            self.overlay = None;
        }
    }

    /// Merge `report.json` from disk after the run finished (final ranking, recommended).
    fn load_report(&mut self) {
        let Some(path) = self.state.report_path.clone() else {
            return;
        };
        if let Ok(text) = std::fs::read_to_string(&path)
            && let Ok(report) = serde_json::from_str::<Report>(&text)
        {
            self.state.apply_report(&report);
        }
    }

    fn sync_follow(&mut self) {
        if self.auto_follow {
            let target = self.state.follow_target();
            if target != self.sel_agent {
                self.activity_scroll = 0;
            }
            self.sel_agent = target;
        } else if self.sel_agent.is_none() {
            self.sel_agent = self.state.follow_target();
        }
    }

    pub fn notify(&mut self, msg: impl Into<String>) {
        self.notice = Some((msg.into(), self.tick + NOTICE_TICKS));
    }

    /// Advance animations and the live clock. Returns true when a redraw is needed.
    pub fn on_tick(&mut self, dt: Duration) -> bool {
        self.tick += 1;
        let mut dirty = self.state.is_working() || self.cancel_requested;
        if self.cancel.is_some() && !self.state.finished {
            self.now = Some(Utc::now());
            dirty = true; // the header clock moves
        }
        if let Some((_, until)) = &self.notice
            && self.tick >= *until
        {
            self.notice = None;
            dirty = true;
        }
        if self.replay.is_some() {
            dirty |= self.advance_replay(dt);
        }
        dirty
    }

    fn advance_replay(&mut self, dt: Duration) -> bool {
        let mut due: Vec<EventEnvelope> = Vec::new();
        if let Some(r) = &mut self.replay {
            if r.paused || r.done() {
                return false;
            }
            r.acc_ms += dt.as_secs_f64() * 1000.0 * r.speed as f64;
            // Bounded per tick so very high speeds stay responsive.
            while !r.done() && due.len() < 500 {
                let gap = r.gap_ms(r.idx);
                if r.acc_ms + 1e-9 < gap {
                    break;
                }
                r.acc_ms -= gap;
                due.push(r.events[r.idx].clone());
                r.idx += 1;
            }
            if r.done() {
                r.acc_ms = 0.0;
            }
        }
        let any = !due.is_empty();
        for e in &due {
            self.apply(e);
        }
        any
    }

    fn replay_step(&mut self) {
        let next = self.replay.as_mut().and_then(|r| {
            if r.done() {
                None
            } else {
                let e = r.events[r.idx].clone();
                r.idx += 1;
                r.acc_ms = 0.0;
                Some(e)
            }
        });
        if let Some(e) = next {
            self.apply(&e);
        }
    }

    fn replay_to_end(&mut self) {
        let rest: Vec<EventEnvelope> = match &mut self.replay {
            Some(r) => {
                let rest = r.events[r.idx..].to_vec();
                r.idx = r.events.len();
                rest
            }
            None => return,
        };
        for e in &rest {
            self.apply(e);
        }
    }

    // ------------------------------------------------------------------ queries

    /// Index of the agent the ACTIVITY pane shows.
    pub fn selected_agent_index(&self) -> Option<usize> {
        self.sel_agent
            .filter(|&i| i < self.state.agents.len())
            .or_else(|| self.state.follow_target())
    }

    pub fn selected_hyp_index(&self) -> usize {
        self.sel_hyp
            .as_ref()
            .and_then(|id| self.state.hypotheses.iter().position(|h| &h.id == id))
            .unwrap_or(0)
    }

    /// Whether the findings pane is part of the layout right now (wide) or swapped in
    /// (medium).
    pub fn findings_visible(&self) -> bool {
        match self.layout {
            LayoutMode::Wide => self.findings_pref.unwrap_or(true),
            LayoutMode::Medium => self.findings_pref.unwrap_or(false),
            LayoutMode::Narrow => self.focus == Pane::Findings,
        }
    }

    /// Panes that can take focus in the current layout, in `tab` order.
    pub fn focus_cycle(&self) -> Vec<Pane> {
        match self.layout {
            LayoutMode::Wide if self.findings_visible() => {
                vec![Pane::Run, Pane::Activity, Pane::Findings]
            }
            LayoutMode::Medium if self.findings_visible() => vec![Pane::Run, Pane::Findings],
            LayoutMode::Narrow => vec![Pane::Run, Pane::Activity, Pane::Findings],
            _ => vec![Pane::Run, Pane::Activity],
        }
    }

    /// Re-validate focus after a resize or toggle.
    pub fn fix_focus(&mut self) {
        if !self.focus_cycle().contains(&self.focus) {
            self.focus = Pane::Activity;
            if !self.focus_cycle().contains(&self.focus) {
                self.focus = Pane::Findings;
            }
        }
    }

    pub fn set_layout(&mut self, size: (u16, u16)) {
        self.size = size;
        self.layout = LayoutMode::for_width(size.0);
        self.fix_focus();
    }

    /// `report.md` next to `report.json` (or the path itself when it is not a json file).
    pub fn report_md_path(&self) -> Option<PathBuf> {
        let p = PathBuf::from(self.state.report_path.as_ref()?);
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        Some(if name.ends_with(".md") {
            p
        } else if name.ends_with(".json") {
            p.with_file_name("report.md")
        } else {
            p.join("report.md")
        })
    }

    pub fn exit_kind(&self) -> TuiExit {
        if self.cancel_requested
            || (self.state.finished && self.state.status == RunStatus::Cancelled)
        {
            TuiExit::Cancelled
        } else if self.state.finished {
            TuiExit::Finished
        } else {
            TuiExit::Quit
        }
    }

    fn page(&self) -> usize {
        (self.size.1 as usize).saturating_sub(8).max(3)
    }

    // ------------------------------------------------------------------ input

    pub fn on_key(&mut self, key: KeyEvent) -> Outcome {
        if key.kind == KeyEventKind::Release {
            return Outcome::Continue;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return self.hard_quit();
        }
        match self.overlay.clone() {
            Some(ov) => self.on_key_overlay(ov, key),
            None => self.on_key_main(key),
        }
    }

    /// Leave immediately (Ctrl-C). A live run that is still going gets cancelled.
    fn hard_quit(&mut self) -> Outcome {
        self.fire_cancel();
        Outcome::Exit(self.exit_kind_after_quit())
    }

    fn exit_kind_after_quit(&self) -> TuiExit {
        if self.cancel_requested {
            TuiExit::Cancelled
        } else {
            self.exit_kind()
        }
    }

    fn fire_cancel(&mut self) {
        if !self.state.finished && !self.is_replay() {
            if let Some(c) = &self.cancel {
                c.cancel();
            }
            self.cancel_requested = true;
        }
    }

    fn on_key_main(&mut self, key: KeyEvent) -> Outcome {
        let code = key.code;
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        match code {
            KeyCode::Char('q') => {
                if self.state.finished || self.is_replay() || self.disconnected {
                    return Outcome::Exit(self.exit_kind());
                }
                self.overlay = Some(Overlay::ConfirmQuit);
            }
            KeyCode::Esc => {
                if self.is_replay() {
                    return Outcome::Exit(TuiExit::Quit);
                }
                if self.state.finished || self.disconnected {
                    // nothing to cancel; Esc re-opens the summary
                    if self.state.finished {
                        self.overlay = Some(Overlay::Summary);
                    }
                } else if self.cancel_requested {
                    self.notify("already cancelling, wrapping up…");
                } else {
                    self.overlay = Some(Overlay::ConfirmCancel);
                }
            }
            KeyCode::Tab => self.cycle_focus(1),
            KeyCode::BackTab => self.cycle_focus(-1),
            KeyCode::Char('?') | KeyCode::F(1) => self.overlay = Some(Overlay::Help),
            KeyCode::Char('l') => self.overlay = Some(Overlay::Logs { scroll: 0 }),
            KeyCode::Char('F') => {
                let sel = self.selected_hyp_index();
                self.overlay = Some(Overlay::Findings {
                    tab: FindingsTab::Hypotheses,
                    selected: sel,
                    scroll: 0,
                });
            }
            KeyCode::Char('f') => self.toggle_findings(),
            KeyCode::Char('s') => {
                if self.state.finished {
                    self.overlay = Some(Overlay::Summary);
                } else {
                    self.notify("the summary appears when the run finishes");
                }
            }
            KeyCode::Char('o') => return self.open_report(),
            KeyCode::Char('v') => {
                self.show_results = !self.show_results;
                self.notify(if self.show_results {
                    "tool results shown"
                } else {
                    "tool results hidden"
                });
            }
            KeyCode::Char('a') => {
                self.auto_follow = true;
                self.activity_scroll = 0;
                self.sync_follow();
                self.notify("following the latest agent");
            }
            KeyCode::Up | KeyCode::Char('k') => self.move_selection(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_selection(1),
            KeyCode::PageUp => self.scroll_activity(self.page() as isize),
            KeyCode::PageDown => self.scroll_activity(-(self.page() as isize)),
            KeyCode::Home | KeyCode::Char('g') => self.activity_scroll = usize::MAX / 2,
            KeyCode::End | KeyCode::Char('G') => self.activity_scroll = 0,
            KeyCode::Enter => match self.focus {
                Pane::Findings => self.open_selected_detail(false),
                Pane::Run => self.focus = Pane::Activity,
                Pane::Activity => {}
            },
            // replay transport
            KeyCode::Char(' ') if self.is_replay() => {
                if let Some(r) = &mut self.replay {
                    r.paused = !r.paused;
                }
            }
            KeyCode::Right if self.is_replay() && !shift => {
                if let Some(r) = &mut self.replay {
                    r.paused = true;
                }
                self.replay_step();
            }
            KeyCode::Char('+') | KeyCode::Char('=') if self.is_replay() => self.replay_speed(2.0),
            KeyCode::Char('-') | KeyCode::Char('_') if self.is_replay() => self.replay_speed(0.5),
            KeyCode::Char('e') if self.is_replay() => self.replay_to_end(),
            _ => {}
        }
        Outcome::Continue
    }

    fn replay_speed(&mut self, factor: f32) {
        if let Some(r) = &mut self.replay {
            r.speed = (r.speed * factor).clamp(0.25, 1024.0);
            let s = r.speed;
            self.notify(format!("replay speed {}x", crate::fmt::fmt_num(s as f64)));
        }
    }

    fn open_report(&mut self) -> Outcome {
        if !self.state.finished {
            self.notify("no report yet: the run is still going");
            return Outcome::Continue;
        }
        match self.report_md_path() {
            Some(p) if p.exists() => Outcome::OpenReport(p),
            Some(p) => {
                self.notify(format!("report not found: {}", p.display()));
                Outcome::Continue
            }
            None => {
                self.notify("this run wrote no report");
                Outcome::Continue
            }
        }
    }

    fn toggle_findings(&mut self) {
        let now = self.findings_visible();
        match self.layout {
            LayoutMode::Narrow => self.focus = Pane::Findings,
            _ => {
                self.findings_pref = Some(!now);
                if !now {
                    // opening: focus it where it replaces the activity pane
                    if self.layout == LayoutMode::Medium {
                        self.focus = Pane::Findings;
                    }
                } else if self.focus == Pane::Findings {
                    self.focus = Pane::Activity;
                }
            }
        }
        self.fix_focus();
    }

    fn cycle_focus(&mut self, dir: i32) {
        let cycle = self.focus_cycle();
        let i = cycle.iter().position(|p| *p == self.focus).unwrap_or(0) as i32;
        self.focus = cycle[(i + dir).rem_euclid(cycle.len() as i32) as usize];
    }

    fn move_selection(&mut self, delta: i32) {
        match self.focus {
            Pane::Run => {
                let order = self.state.visible_agent_order();
                if order.is_empty() {
                    return;
                }
                let cur = self
                    .selected_agent_index()
                    .and_then(|a| order.iter().position(|&i| i == a))
                    .unwrap_or(0);
                let next = (cur as i32 + delta).clamp(0, order.len() as i32 - 1) as usize;
                self.auto_follow = false;
                if self.sel_agent != Some(order[next]) {
                    self.activity_scroll = 0;
                }
                self.sel_agent = Some(order[next]);
            }
            Pane::Activity => self.scroll_activity(-(delta as isize)),
            Pane::Findings => {
                let n = self.state.hypotheses.len();
                if n == 0 {
                    return;
                }
                let cur = self.selected_hyp_index() as i32;
                let next = (cur + delta).clamp(0, n as i32 - 1) as usize;
                self.sel_hyp = Some(self.state.hypotheses[next].id.clone());
            }
        }
    }

    /// Positive = towards older lines.
    fn scroll_activity(&mut self, delta: isize) {
        self.activity_scroll = if delta >= 0 {
            self.activity_scroll.saturating_add(delta as usize)
        } else {
            self.activity_scroll.saturating_sub(delta.unsigned_abs())
        };
    }

    fn open_selected_detail(&mut self, from_list: bool) {
        let id = self
            .sel_hyp
            .clone()
            .filter(|id| self.state.hypothesis(id).is_some())
            .or_else(|| self.state.hypotheses.first().map(|h| h.id.clone()));
        match id {
            Some(id) => {
                self.sel_hyp = Some(id.clone());
                self.overlay = Some(Overlay::Detail {
                    id,
                    scroll: 0,
                    from_list,
                });
            }
            None => self.notify("no hypotheses yet"),
        }
    }

    fn on_key_overlay(&mut self, ov: Overlay, key: KeyEvent) -> Outcome {
        let code = key.code;
        let page = self.page();
        let close = |app: &mut App| app.overlay = None;
        match ov {
            Overlay::Help => {
                if matches!(
                    code,
                    KeyCode::Esc | KeyCode::Char('q' | '?' | 'h') | KeyCode::Enter | KeyCode::F(1)
                ) {
                    close(self);
                }
            }
            Overlay::Summary => match code {
                KeyCode::Char('q') => return Outcome::Exit(self.exit_kind()),
                KeyCode::Char('o') => return self.open_report(),
                KeyCode::Char('F') => {
                    let sel = self.selected_hyp_index();
                    self.overlay = Some(Overlay::Findings {
                        tab: FindingsTab::Hypotheses,
                        selected: sel,
                        scroll: 0,
                    });
                }
                KeyCode::Char('?') => self.overlay = Some(Overlay::Help),
                KeyCode::Char('l') => self.overlay = Some(Overlay::Logs { scroll: 0 }),
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char(' ' | 's') => close(self),
                _ => {}
            },
            Overlay::ConfirmCancel => match code {
                KeyCode::Char('y' | 'Y') | KeyCode::Enter => {
                    self.fire_cancel();
                    self.notify("cancelling the run…");
                    close(self);
                }
                KeyCode::Char('n' | 'N' | 'q') | KeyCode::Esc => close(self),
                _ => {}
            },
            Overlay::ConfirmQuit => match code {
                KeyCode::Char('y' | 'Y') | KeyCode::Enter => {
                    self.fire_cancel();
                    return Outcome::Exit(if self.cancel_requested {
                        TuiExit::Cancelled
                    } else {
                        TuiExit::Quit
                    });
                }
                KeyCode::Char('n' | 'N' | 'q') | KeyCode::Esc => close(self),
                _ => {}
            },
            Overlay::Logs { scroll } => {
                let mut s = scroll as isize;
                match code {
                    KeyCode::Esc | KeyCode::Char('q' | 'l') => return self.close_overlay(),
                    KeyCode::Up | KeyCode::Char('k') => s += 1,
                    KeyCode::Down | KeyCode::Char('j') => s -= 1,
                    KeyCode::PageUp => s += page as isize,
                    KeyCode::PageDown => s -= page as isize,
                    KeyCode::Home | KeyCode::Char('g') => s = isize::MAX / 2,
                    KeyCode::End | KeyCode::Char('G') => s = 0,
                    _ => {}
                }
                self.overlay = Some(Overlay::Logs {
                    scroll: s.max(0) as usize,
                });
            }
            Overlay::Detail {
                id,
                scroll,
                from_list,
            } => {
                let mut s = scroll as isize;
                let mut new_id = id.clone();
                match code {
                    KeyCode::Esc | KeyCode::Char('q') | KeyCode::Enter | KeyCode::Backspace => {
                        if from_list {
                            let idx = self
                                .state
                                .hypotheses
                                .iter()
                                .position(|h| h.id == id)
                                .unwrap_or(0);
                            self.overlay = Some(Overlay::Findings {
                                tab: FindingsTab::Hypotheses,
                                selected: idx,
                                scroll: 0,
                            });
                        } else {
                            close(self);
                        }
                        return Outcome::Continue;
                    }
                    KeyCode::Up | KeyCode::Char('k') => s -= 1,
                    KeyCode::Down | KeyCode::Char('j') => s += 1,
                    KeyCode::PageUp => s -= page as isize,
                    KeyCode::PageDown | KeyCode::Char(' ') => s += page as isize,
                    KeyCode::Home | KeyCode::Char('g') => s = 0,
                    KeyCode::End | KeyCode::Char('G') => s = isize::MAX / 2,
                    KeyCode::Left | KeyCode::Char('p') | KeyCode::Right | KeyCode::Char('n') => {
                        let forward = matches!(code, KeyCode::Right | KeyCode::Char('n'));
                        let n = self.state.hypotheses.len();
                        if n > 0 {
                            let cur = self
                                .state
                                .hypotheses
                                .iter()
                                .position(|h| h.id == id)
                                .unwrap_or(0);
                            let next = if forward {
                                (cur + 1) % n
                            } else {
                                (cur + n - 1) % n
                            };
                            new_id = self.state.hypotheses[next].id.clone();
                            self.sel_hyp = Some(new_id.clone());
                            s = 0;
                        }
                    }
                    _ => {}
                }
                self.overlay = Some(Overlay::Detail {
                    id: new_id,
                    scroll: s.max(0) as usize,
                    from_list,
                });
            }
            Overlay::Findings {
                tab,
                selected,
                scroll,
            } => {
                let n_rows = self.findings_rows(tab);
                let mut sel = selected as isize;
                let mut tab_new = tab;
                match code {
                    KeyCode::Esc | KeyCode::Char('q' | 'F') => return self.close_overlay(),
                    KeyCode::Tab | KeyCode::Right | KeyCode::Char('L') => tab_new = tab.step(1),
                    KeyCode::BackTab | KeyCode::Left | KeyCode::Char('H') => tab_new = tab.step(-1),
                    KeyCode::Up | KeyCode::Char('k') => sel -= 1,
                    KeyCode::Down | KeyCode::Char('j') => sel += 1,
                    KeyCode::PageUp => sel -= page as isize,
                    KeyCode::PageDown => sel += page as isize,
                    KeyCode::Home | KeyCode::Char('g') => sel = 0,
                    KeyCode::End | KeyCode::Char('G') => sel = isize::MAX / 2,
                    KeyCode::Enter if tab == FindingsTab::Hypotheses => {
                        if let Some(h) = self
                            .state
                            .hypotheses
                            .get(selected.min(n_rows.saturating_sub(1)))
                        {
                            let id = h.id.clone();
                            self.sel_hyp = Some(id.clone());
                            self.overlay = Some(Overlay::Detail {
                                id,
                                scroll: 0,
                                from_list: true,
                            });
                            return Outcome::Continue;
                        }
                    }
                    _ => {}
                }
                let (sel, scroll) = if tab_new != tab {
                    (0, 0)
                } else {
                    (
                        sel.clamp(0, n_rows.saturating_sub(1) as isize) as usize,
                        scroll,
                    )
                };
                if tab_new == FindingsTab::Hypotheses
                    && let Some(h) = self.state.hypotheses.get(sel)
                {
                    self.sel_hyp = Some(h.id.clone());
                }
                self.overlay = Some(Overlay::Findings {
                    tab: tab_new,
                    selected: sel,
                    scroll,
                });
            }
        }
        Outcome::Continue
    }

    fn close_overlay(&mut self) -> Outcome {
        self.overlay = None;
        Outcome::Continue
    }

    /// Number of selectable rows of a findings tab.
    pub fn findings_rows(&self, tab: FindingsTab) -> usize {
        match tab {
            FindingsTab::Hypotheses => self.state.hypotheses.len(),
            FindingsTab::Observations => self.state.observations.len(),
            FindingsTab::Segments => self.state.segments.len(),
            FindingsTab::Coverage => self.state.coverage.len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;
    use crossterm::event::KeyEventState;

    fn key(c: KeyCode) -> KeyEvent {
        KeyEvent {
            code: c,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        }
    }
    fn ch(c: char) -> KeyEvent {
        key(KeyCode::Char(c))
    }
    fn ctrl(c: char) -> KeyEvent {
        KeyEvent {
            modifiers: KeyModifiers::CONTROL,
            ..ch(c)
        }
    }

    fn live_app_at(n: usize) -> (App, CancellationToken) {
        let token = CancellationToken::new();
        let mut app = App::new_live("t", token.clone());
        app.now = None;
        for e in fixtures::sample_events().iter().take(n) {
            app.apply(e);
        }
        (app, token)
    }

    #[test]
    fn layout_thresholds() {
        assert_eq!(LayoutMode::for_width(160), LayoutMode::Wide);
        assert_eq!(LayoutMode::for_width(120), LayoutMode::Wide);
        assert_eq!(LayoutMode::for_width(119), LayoutMode::Medium);
        assert_eq!(LayoutMode::for_width(80), LayoutMode::Medium);
        assert_eq!(LayoutMode::for_width(79), LayoutMode::Narrow);
    }

    #[test]
    fn auto_follow_tracks_latest_live_agent_until_user_moves() {
        let (mut app, _) = live_app_at(fixtures::mid_run_len());
        let idx = app.selected_agent_index().unwrap();
        assert!(
            app.state.agents[idx].info.id.starts_with("taster"),
            "{}",
            app.state.agents[idx].info.id
        );
        assert!(app.auto_follow);
        app.focus = Pane::Run;
        app.on_key(key(KeyCode::Up));
        assert!(!app.auto_follow);
        let manual = app.selected_agent_index().unwrap();
        assert_ne!(manual, idx);
        // new events no longer steal selection
        for e in fixtures::sample_events()
            .iter()
            .skip(fixtures::mid_run_len())
            .take(60)
        {
            app.apply(e);
        }
        assert_eq!(app.selected_agent_index(), Some(manual));
        app.on_key(ch('a'));
        assert!(app.auto_follow);
    }

    #[test]
    fn esc_asks_before_cancelling_and_cancels_token() {
        let (mut app, token) = live_app_at(30);
        assert_eq!(app.on_key(key(KeyCode::Esc)), Outcome::Continue);
        assert_eq!(app.overlay, Some(Overlay::ConfirmCancel));
        // n keeps going
        app.on_key(ch('n'));
        assert!(app.overlay.is_none() && !token.is_cancelled());
        app.on_key(key(KeyCode::Esc));
        assert_eq!(app.on_key(ch('y')), Outcome::Continue);
        assert!(token.is_cancelled());
        assert!(app.cancel_requested);
        assert_eq!(app.exit_kind(), TuiExit::Cancelled);
        // a second Esc only notifies
        app.on_key(key(KeyCode::Esc));
        assert!(app.overlay.is_none());
    }

    #[test]
    fn q_confirms_quit_while_running_and_exits_when_finished() {
        let (mut app, token) = live_app_at(30);
        app.on_key(ch('q'));
        assert_eq!(app.overlay, Some(Overlay::ConfirmQuit));
        app.on_key(ch('n'));
        assert!(app.overlay.is_none());
        app.on_key(ch('q'));
        assert_eq!(app.on_key(ch('y')), Outcome::Exit(TuiExit::Cancelled));
        assert!(token.is_cancelled());

        let (mut done, token2) = live_app_at(usize::MAX);
        assert_eq!(done.overlay, Some(Overlay::Summary));
        assert_eq!(done.on_key(ch('q')), Outcome::Exit(TuiExit::Finished));
        assert!(!token2.is_cancelled());
    }

    #[test]
    fn ctrl_c_always_exits() {
        let (mut app, token) = live_app_at(30);
        assert!(matches!(app.on_key(ctrl('c')), Outcome::Exit(_)));
        assert!(token.is_cancelled());
        let (mut done, _) = live_app_at(usize::MAX);
        assert_eq!(done.on_key(ctrl('c')), Outcome::Exit(TuiExit::Finished));
    }

    #[test]
    fn summary_opens_at_finish_and_dismisses() {
        let (mut app, _) = live_app_at(usize::MAX);
        assert_eq!(app.overlay, Some(Overlay::Summary));
        app.on_key(key(KeyCode::Enter));
        assert!(app.overlay.is_none());
        app.on_key(ch('s'));
        assert_eq!(app.overlay, Some(Overlay::Summary));
    }

    #[test]
    fn open_report_checks_the_file() {
        let (mut app, _) = live_app_at(usize::MAX);
        assert_eq!(
            app.on_key(ch('o')),
            Outcome::Continue,
            "summary overlay: o with missing file notifies"
        );
        assert!(app.notice.as_ref().unwrap().0.contains("not found"));
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("report.md"), "# r").unwrap();
        app.state.report_path = Some(
            dir.path()
                .join("report.json")
                .to_string_lossy()
                .into_owned(),
        );
        assert_eq!(
            app.on_key(ch('o')),
            Outcome::OpenReport(dir.path().join("report.md"))
        );
        // not finished -> notice
        let (mut running, _) = live_app_at(20);
        assert_eq!(running.on_key(ch('o')), Outcome::Continue);
        assert!(running.notice.is_some());
    }

    #[test]
    fn report_json_is_merged_at_finish() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report.json");
        let mut report = fixtures::sample_report();
        report.recommended = Some("H-002".into());
        std::fs::write(&path, serde_json::to_string(&report).unwrap()).unwrap();
        let mut events = fixtures::sample_events();
        if let Some(discovery_core::RunEvent::RunFinished { report_path, .. }) =
            events.last_mut().map(|e| &mut e.event)
        {
            *report_path = Some(path.to_string_lossy().into_owned());
        }
        let mut app = App::from_state(RunState::new());
        for e in &events {
            app.apply(e);
        }
        assert_eq!(app.state.recommended_id(), Some("H-002"));
        assert!(app.state.summary.contains("identification"));
    }

    #[test]
    fn findings_focus_selects_and_opens_detail() {
        let (mut app, _) = live_app_at(usize::MAX);
        app.overlay = None;
        app.on_key(key(KeyCode::Tab)); // activity -> findings
        assert_eq!(app.focus, Pane::Findings);
        app.on_key(key(KeyCode::Down));
        let second = app.state.hypotheses[1].id.clone();
        assert_eq!(app.sel_hyp.as_deref(), Some(second.as_str()));
        app.on_key(key(KeyCode::Enter));
        assert!(matches!(&app.overlay, Some(Overlay::Detail { id, .. }) if *id == second));
        app.on_key(ch('n'));
        assert!(
            matches!(&app.overlay, Some(Overlay::Detail { id, .. }) if *id == app.state.hypotheses[2].id)
        );
        app.on_key(key(KeyCode::Esc));
        assert!(app.overlay.is_none());
    }

    #[test]
    fn full_list_round_trips_into_detail_and_back() {
        let (mut app, _) = live_app_at(usize::MAX);
        app.overlay = None;
        app.on_key(ch('F'));
        assert!(matches!(
            app.overlay,
            Some(Overlay::Findings {
                tab: FindingsTab::Hypotheses,
                ..
            })
        ));
        app.on_key(key(KeyCode::Down));
        app.on_key(key(KeyCode::Down));
        app.on_key(key(KeyCode::Enter));
        assert!(matches!(
            app.overlay,
            Some(Overlay::Detail {
                from_list: true,
                ..
            })
        ));
        app.on_key(key(KeyCode::Esc));
        assert!(matches!(
            app.overlay,
            Some(Overlay::Findings { selected: 2, .. })
        ));
        app.on_key(key(KeyCode::Tab));
        assert!(matches!(
            app.overlay,
            Some(Overlay::Findings {
                tab: FindingsTab::Observations,
                selected: 0,
                ..
            })
        ));
        app.on_key(key(KeyCode::Esc));
        assert!(app.overlay.is_none());
    }

    #[test]
    fn findings_toggle_and_focus_follow_layout() {
        let (mut app, _) = live_app_at(usize::MAX);
        app.overlay = None;
        app.set_layout((160, 45));
        assert!(app.findings_visible());
        app.on_key(key(KeyCode::Tab)); // activity -> findings
        assert_eq!(app.focus, Pane::Findings);
        app.on_key(ch('f'));
        assert!(!app.findings_visible());
        assert_eq!(
            app.focus,
            Pane::Activity,
            "focus must not stay on a hidden pane"
        );
        // medium: hidden by default, f swaps it in and focuses it
        app.findings_pref = None;
        app.set_layout((100, 40));
        assert!(!app.findings_visible());
        app.on_key(ch('f'));
        assert!(app.findings_visible());
        assert_eq!(app.focus, Pane::Findings);
        // narrow: tab cycles three panes
        app.set_layout((70, 30));
        assert_eq!(app.focus_cycle().len(), 3);
    }

    #[test]
    fn activity_scrolls_with_keys_and_follows_on_end() {
        let (mut app, _) = live_app_at(60);
        app.overlay = None;
        app.focus = Pane::Activity;
        app.on_key(key(KeyCode::Up));
        assert_eq!(app.activity_scroll, 1);
        app.on_key(key(KeyCode::PageUp));
        assert!(app.activity_scroll > 5);
        app.on_key(key(KeyCode::End));
        assert_eq!(app.activity_scroll, 0);
        app.on_key(key(KeyCode::Down));
        assert_eq!(app.activity_scroll, 0, "cannot scroll below the tail");
    }

    #[test]
    fn replay_transport_pause_step_speed_end() {
        let events = fixtures::sample_events();
        let n = events.len();
        let mut app = App::new_replay(events, 1.0);
        assert!(app.is_replay());
        // real-time at 1x: first events are within the first second of the fixture
        app.on_tick(Duration::from_secs(2));
        assert!(app.replay.as_ref().unwrap().idx > 1);
        app.on_key(ch(' '));
        let idx = app.replay.as_ref().unwrap().idx;
        assert!(app.replay.as_ref().unwrap().paused);
        app.on_tick(Duration::from_secs(30));
        assert_eq!(
            app.replay.as_ref().unwrap().idx,
            idx,
            "paused replays do not advance"
        );
        app.on_key(key(KeyCode::Right));
        assert_eq!(app.replay.as_ref().unwrap().idx, idx + 1);
        app.on_key(ch('+'));
        assert_eq!(app.replay.as_ref().unwrap().speed, 2.0);
        app.on_key(ch('-'));
        app.on_key(ch('-'));
        assert_eq!(app.replay.as_ref().unwrap().speed, 0.5);
        app.on_key(ch('e'));
        assert_eq!(app.replay.as_ref().unwrap().idx, n);
        assert!(app.state.finished);
        assert_eq!(app.state.events_seen as usize, n);
        assert_eq!(app.on_key(ch('q')), Outcome::Exit(TuiExit::Finished));
    }

    #[test]
    fn replay_speed_scales_time_and_caps_gaps() {
        let events = fixtures::sample_events();
        let total_ms = (events.last().unwrap().ts - events[0].ts).num_milliseconds() as f64;
        let mut fast = App::new_replay(events.clone(), 100.0);
        // enough virtual time to cover the run at 100x, in 100ms ticks
        let mut ticks = 0;
        while !fast.replay.as_ref().unwrap().done() && ticks < 10_000 {
            fast.on_tick(Duration::from_millis(100));
            ticks += 1;
        }
        assert!(fast.replay.as_ref().unwrap().done());
        let real_ms = ticks as f64 * 100.0;
        assert!(
            real_ms <= total_ms / 100.0 + 400.0,
            "ran {real_ms}ms real for {total_ms}ms virtual at 100x"
        );
        assert!(fast.state.finished);
    }

    #[test]
    fn lag_and_disconnect_are_surfaced() {
        let (mut app, _) = live_app_at(10);
        app.note_lag(12);
        assert!(app.state.logs.last().unwrap().message.contains("12"));
        assert!(app.notice.is_some());
        app.mark_disconnected();
        assert!(app.disconnected);
        assert_eq!(app.on_key(ch('q')), Outcome::Exit(TuiExit::Quit));
    }
}
