//! # discovery-llm
//!
//! Bring-your-own-key LLM layer. Model specs are `provider/model`:
//!
//! | spec                                   | provider        | auth                                   |
//! |----------------------------------------|-----------------|----------------------------------------|
//! | `anthropic/claude-opus-5-5`            | Anthropic API   | `ANTHROPIC_API_KEY`                    |
//! | `openai/gpt-5`                         | OpenAI-compatible (`/v1/chat/completions`) | `OPENAI_API_KEY`, `OPENAI_BASE_URL` |
//! | `openrouter/<model>`                   | OpenAI-compatible @ openrouter.ai | `OPENROUTER_API_KEY` |
//! | `deepseek/<model>`, `ollama/<model>`   | OpenAI-compatible presets | provider key / none          |
//! | `claude-code/<model>`                  | local `claude -p` (Claude Code headless) | your Claude Code login or `CLAUDE_CODE_OAUTH_TOKEN` |
//! | `mock/<script>`                        | scripted, for tests | none                                |
//!
//! `DISCOVERY_API_KEY` / `DISCOVERY_API_BASE` override key / base URL for any provider.

pub mod types;

pub use types::*;
