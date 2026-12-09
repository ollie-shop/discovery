//! # discovery-browser
//!
//! The experience taster's hands: isolated browser sessions backed by
//! [Playwright MCP](https://github.com/microsoft/playwright-mcp) (pinned version, stdio,
//! `--isolated`), exposed to agents as `browser_*` tools plus `draft_*` tools.
//!
//! * [`runtime`] picks and installs what runs the server: the pinned `playwright-core` on
//!   `node` from PATH (≥ 20) or on a pinned Node downloaded into the cache (ADR 0019).
//!
//! * [`BrowserFactory`] implements `discovery_core::ToolsetFactory`: every `create(run, label)`
//!   spawns its own Playwright MCP process, so parallel tasters never share cookies or state.
//!   Label hints choose the device (`mobile`, `tablet`, `desktop`, `device=<name>`, `safari`).
//! * Safety: a [`guard::TransactionGuard`] refuses clicks/keys that would place an order and
//!   typing into payment fields (unless `allow_transactions`); analytics hosts are blocked by
//!   default; screenshots become verified-firsthand `Evidence` on the blackboard.
//! * Drafts: CSS/JS injection with before/after evidence recorded on the hypothesis, and an
//!   experimental generic WebMCP mode for pages that register tools for agents.

pub mod config;
mod draft;
mod factory;
pub mod guard;
pub mod runtime;
pub mod session;
mod tools;

pub use config::{BackendKind, BrowserConfig, DraftMode};
pub use factory::{BrowserFactory, CheckLine};
pub use guard::TransactionGuard;
pub use runtime::{
    Launcher, NoProgress, PLAYWRIGHT_CORE_VERSION, Progress, Runtime, RuntimeError, RuntimeOptions,
};
pub use session::BrowserSession;
