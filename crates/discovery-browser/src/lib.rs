//! # discovery-browser
//!
//! The experience taster's hands: isolated browser sessions backed by
//! [Playwright MCP](https://github.com/microsoft/playwright-mcp) (pinned version, stdio,
//! `--isolated`), exposed to agents as `browser_*` tools plus `draft_*` tools, and
//! `http_fetch`, which reads what the site serves (files, JSON, headers) without the browser.
//!
//! * [`BrowserFactory`] implements `discovery_core::ToolsetFactory`: every `create(run, label)`
//!   spawns its own Playwright MCP process, so parallel tasters never share cookies or state.
//!   Label hints choose the device (`mobile`, `tablet`, `desktop`, `device=<name>`, `safari`).
//! * Safety: a [`guard::TransactionGuard`] refuses clicks/keys that would place an order and
//!   typing into payment fields (unless `allow_transactions`); analytics hosts are blocked by
//!   default; screenshots become verified-firsthand `Evidence` on the blackboard.
//!   `http_fetch` sends GET and HEAD only, without cookies, to the same hosts the browser may
//!   open, and checks every redirect hop against them.
//! * Drafts: CSS/JS injection with before/after evidence recorded on the hypothesis, and an
//!   experimental generic WebMCP mode for pages that register tools for agents.

pub mod config;
mod draft;
mod factory;
mod fetch;
pub mod guard;
pub mod session;
mod tools;

pub use config::{BackendKind, BrowserConfig, DraftMode, PLAYWRIGHT_MCP_VERSION};
pub use factory::BrowserFactory;
pub use guard::TransactionGuard;
pub use session::BrowserSession;
