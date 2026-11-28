//! Terminal plumbing: raw mode, the async event loop, replay driver.

use std::io;
use std::time::{Duration, Instant};

use anyhow::Result;
use crossterm::event::{Event, EventStream};
use discovery_core::event::EventEnvelope;
use futures::StreamExt;
use ratatui::DefaultTerminal;
use tokio::sync::broadcast::{self, error::RecvError, error::TryRecvError};

use crate::app::{App, Outcome};
use crate::{TuiControl, TuiExit};

const TICK: Duration = Duration::from_millis(100);
/// Events folded in per redraw when the bus is bursty.
const MAX_BATCH: usize = 512;

/// Restores the terminal on drop (normal exit, `?` and unwinding alike). `ratatui::init`
/// additionally installs a panic hook that restores before the panic message prints.
struct TerminalGuard {
    terminal: DefaultTerminal,
}

impl TerminalGuard {
    fn new(title: &str) -> Result<Self> {
        let terminal = ratatui::try_init()?;
        let _ = crossterm::execute!(io::stdout(), crossterm::terminal::SetTitle(title));
        Ok(TerminalGuard { terminal })
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        ratatui::restore();
    }
}

fn handle_outcome(outcome: Outcome, app: &mut App) -> Option<TuiExit> {
    match outcome {
        Outcome::Continue => None,
        Outcome::Exit(x) => Some(x),
        Outcome::OpenReport(path) => {
            match open::that_detached(&path) {
                Ok(()) => app.notify(format!("opened {}", path.display())),
                Err(e) => app.notify(format!("could not open {}: {e}", path.display())),
            }
            None
        }
    }
}

/// Show the live TUI for a run. Returns when the user leaves (after the final summary, or
/// earlier via cancel/quit). The terminal is always restored.
///
/// Lagging behind the bus (`RecvError::Lagged`) is handled by noting the gap in the log
/// view and carrying on; `events.jsonl` stays the source of truth.
pub async fn run_live(
    mut rx: broadcast::Receiver<EventEnvelope>,
    ctl: TuiControl,
) -> Result<TuiExit> {
    let mut guard = TerminalGuard::new(&format!("discovery · {}", ctl.title))?;
    let mut app = App::new_live(ctl.title.clone(), ctl.cancel.clone());
    let mut keys = EventStream::new();
    let mut ticker = tokio::time::interval(TICK);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut rx_open = true;
    let mut dirty = true;
    let mut last_tick = Instant::now();

    loop {
        if dirty {
            guard.terminal.draw(|f| crate::ui::draw(&mut app, f))?;
            dirty = false;
        }
        tokio::select! {
            ev = keys.next() => match ev {
                Some(Ok(Event::Key(k))) => {
                    if let Some(exit) = handle_outcome(app.on_key(k), &mut app) {
                        return Ok(exit);
                    }
                    dirty = true;
                }
                Some(Ok(Event::Resize(..))) => dirty = true,
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(e.into()),
                None => return Ok(app.exit_kind()),
            },
            r = rx.recv(), if rx_open => {
                match r {
                    Ok(env) => {
                        app.apply(&env);
                        // Drain a burst before redrawing.
                        for _ in 0..MAX_BATCH {
                            match rx.try_recv() {
                                Ok(env) => app.apply(&env),
                                Err(TryRecvError::Lagged(n)) => app.note_lag(n),
                                Err(TryRecvError::Empty) => break,
                                Err(TryRecvError::Closed) => { rx_open = false; break; }
                            }
                        }
                    }
                    Err(RecvError::Lagged(n)) => app.note_lag(n),
                    Err(RecvError::Closed) => rx_open = false,
                }
                if !rx_open {
                    app.mark_disconnected();
                }
                dirty = true;
            }
            _ = ticker.tick() => {
                let now = Instant::now();
                dirty |= app.on_tick(now - last_tick);
                last_tick = now;
            }
        }
    }
}

/// Replay a recorded run (`events.jsonl`) with timing scaled by `speed` (1.0 = as
/// recorded, gaps longer than 3s are shortened). Space pauses, → steps one event.
pub async fn run_replay(events: Vec<EventEnvelope>, speed: f32) -> Result<()> {
    let mut guard = TerminalGuard::new("discovery · replay")?;
    let mut app = App::new_replay(events, speed);
    let mut keys = EventStream::new();
    let mut ticker = tokio::time::interval(TICK);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut dirty = true;
    let mut last_tick = Instant::now();

    loop {
        if dirty {
            guard.terminal.draw(|f| crate::ui::draw(&mut app, f))?;
            dirty = false;
        }
        tokio::select! {
            ev = keys.next() => match ev {
                Some(Ok(Event::Key(k))) => {
                    if handle_outcome(app.on_key(k), &mut app).is_some() {
                        return Ok(());
                    }
                    dirty = true;
                }
                Some(Ok(Event::Resize(..))) => dirty = true,
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(e.into()),
                None => return Ok(()),
            },
            _ = ticker.tick() => {
                let now = Instant::now();
                dirty |= app.on_tick(now - last_tick);
                last_tick = now;
            }
        }
    }
}
