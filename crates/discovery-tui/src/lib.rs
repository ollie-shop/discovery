//! # discovery-tui
//!
//! Terminal UI for live and replayed discovery runs, plus the headless one-line printer.
//! It depends only on `discovery-core` and renders [`EventEnvelope`]s, so it can replay any
//! `events.jsonl`.
//!
//! * [`run_live`] — drive the TUI from an [`EventBus`](discovery_core::EventBus) subscription.
//! * [`run_replay`] — replay a recorded run, timing scaled by `speed`.
//! * [`render_line`] / [`summary_text`] — headless / CI progress lines and end summary.
//! * [`state::RunState`] — the pure reducer behind every view (also usable on its own).
//! * [`fixtures`] — a deterministic sample run for tests and demos.

pub mod app;
pub mod fixtures;
pub mod fmt;
pub mod headless;
pub mod runner;
pub mod state;
pub mod theme;
pub mod ui;

pub use headless::{render_line, summary_text};
pub use runner::{run_live, run_replay};
pub use state::RunState;

use tokio_util::sync::CancellationToken;

/// Handed to [`run_live`] by the host.
#[derive(Debug, Clone)]
pub struct TuiControl {
    /// Fired when the user confirms cancelling (Esc → y) or quits a running run.
    pub cancel: CancellationToken,
    /// Terminal window title and header fallback until the target is known.
    pub title: String,
}

/// How the TUI ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuiExit {
    /// The run finished and the user closed the final screen.
    Finished,
    /// The user cancelled the run (the token was fired) or the run ended as cancelled.
    Cancelled,
    /// The user left (Ctrl-C / `q`) or the event stream closed without a final event.
    Quit,
}
