//! # discovery-integrations
//!
//! Transports that profiles and capability crates use to reach the outside world:
//!
//! * [`mcp`] — MCP client manager ([`McpManager`]): start servers declared by a profile
//!   (stdio child processes or streamable HTTP), list/call their tools and adapt them into
//!   `discovery_core::Tool`s (`<server>__<tool>`).
//! * [`command`] — run external commands with timeout, env, cwd, stdin and output caps.
//! * [`http`] — small HTTP client with `${VAR}` expansion in URLs and headers.
//! * [`template`] — minijinja rendering (strict undefined) and `${VAR:-default}` expansion.

pub mod command;
pub mod http;
pub mod mcp;
pub mod template;

pub use command::{CommandOutput, CommandSpec};
pub use http::{HttpResponse, HttpSpec};
pub use mcp::{McpCallResult, McpManager, McpServerConfig, McpToolInfo};
