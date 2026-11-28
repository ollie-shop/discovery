//! # discovery-llm
//!
//! Bring-your-own-key LLM layer. Model specs are `provider/model`:
//!
//! | spec                                   | provider        | auth                                   |
//! |----------------------------------------|-----------------|----------------------------------------|
//! | `anthropic/claude-opus-5-5`            | Anthropic Messages API (SSE) | `ANTHROPIC_API_KEY` or `ANTHROPIC_AUTH_TOKEN` |
//! | `openai/gpt-5`                         | OpenAI-compatible (`/chat/completions`) | `OPENAI_API_KEY`, `OPENAI_BASE_URL` |
//! | `openrouter/<model>`                   | OpenAI-compatible @ openrouter.ai | `OPENROUTER_API_KEY` |
//! | `deepseek/…`, `groq/…`, `gemini/…`     | OpenAI-compatible presets | `<NAME>_API_KEY`             |
//! | `ollama/<model>`, `litellm/<model>`    | OpenAI-compatible, local  | none / `LITELLM_API_KEY` + `LITELLM_BASE_URL` |
//! | `claude-code/<model>`                  | local `claude -p` (Claude Code headless) | your Claude Code login or `CLAUDE_CODE_OAUTH_TOKEN` |
//! | `mock/<script.json>`, `mock/echo`      | scripted, for tests | none                                |
//!
//! `DISCOVERY_API_KEY` / `DISCOVERY_API_BASE` override key / base URL for any provider.
//! A bare `claude-*` id means `anthropic/claude-*`.
//!
//! ```no_run
//! # async fn demo() -> Result<(), discovery_llm::LlmError> {
//! use discovery_llm::*;
//! let spec = parse_model_spec(&default_model())?;
//! let llm = provider_from_spec(&spec, &LlmConfig::from_env(&spec.provider))?;
//! let resp = llm
//!     .complete(
//!         LlmRequest {
//!             model: spec.model.clone(),
//!             system: "You are terse.".into(),
//!             messages: vec![Message::user_text("Say hi")],
//!             tools: vec![],
//!             max_tokens: 0, // provider default
//!             effort: None,
//!             agent_id: "demo".into(),
//!         },
//!         None,
//!     )
//!     .await?;
//! println!("{}", resp.message().text());
//! # Ok(()) }
//! ```
//!
//! Contract: requests always carry `tools`; responses always express tool calls as
//! [`ContentBlock::ToolUse`]. Providers without native tool use (claude-code) emulate them
//! internally with [`text_tools`].

pub mod anthropic;
pub mod claude_code;
pub mod config;
pub mod http_util;
pub mod mock;
pub mod openai;
pub mod pricing;
pub mod text_tools;
pub mod types;

#[cfg(test)]
mod test_server;

pub use anthropic::AnthropicProvider;
pub use claude_code::ClaudeCodeProvider;
pub use config::{
    LlmConfig, ModelSpec, ProviderOverride, default_model, default_model_with, parse_model_spec,
    provider_from_spec, register_provider, unregister_provider,
};
pub use http_util::RetryPolicy;
pub use mock::MockProvider;
pub use openai::OpenAiProvider;
pub use types::*;
