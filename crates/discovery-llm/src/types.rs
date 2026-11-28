//! Provider-neutral LLM types. Providers translate to/from their wire formats.
//!
//! Conventions:
//! * Conversations are **append-only**. Never edit or drop earlier messages: some providers
//!   (Anthropic, with preserved thinking) validate the history, and prompt caching depends
//!   on a stable prefix.
//! * Provider-specific blocks that must be replayed verbatim (e.g. Anthropic `thinking`
//!   blocks with signatures) are kept as [`ContentBlock::Opaque`] and sent back unchanged
//!   to the same provider; other providers drop them.

use async_trait::async_trait;
use discovery_core::Usage;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToolResultContent {
    Text { text: String },
    Image { media_type: String, data: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentBlock {
    Text {
        text: String,
    },
    /// Base64 image input.
    Image {
        media_type: String,
        data: String,
    },
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    ToolResult {
        tool_use_id: String,
        content: Vec<ToolResultContent>,
        #[serde(default)]
        is_error: bool,
    },
    /// Provider-specific block replayed verbatim to `provider` (e.g. Anthropic thinking).
    Opaque {
        provider: String,
        raw: Value,
    },
}

impl ContentBlock {
    pub fn text(s: impl Into<String>) -> Self {
        ContentBlock::Text { text: s.into() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: Vec<ContentBlock>,
}

impl Message {
    pub fn user_text(s: impl Into<String>) -> Self {
        Message { role: Role::User, content: vec![ContentBlock::text(s)] }
    }

    pub fn assistant_text(s: impl Into<String>) -> Self {
        Message { role: Role::Assistant, content: vec![ContentBlock::text(s)] }
    }

    /// All text blocks joined.
    pub fn text(&self) -> String {
        self.content
            .iter()
            .filter_map(|b| match b {
                ContentBlock::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn tool_uses(&self) -> Vec<(&str, &str, &Value)> {
        self.content
            .iter()
            .filter_map(|b| match b {
                ContentBlock::ToolUse { id, name, input } => Some((id.as_str(), name.as_str(), input)),
                _ => None,
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effort {
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl Effort {
    pub fn as_str(&self) -> &'static str {
        match self {
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::Xhigh => "xhigh",
            Effort::Max => "max",
        }
    }

    pub fn parse(s: &str) -> Option<Effort> {
        Some(match s.to_ascii_lowercase().as_str() {
            "low" => Effort::Low,
            "medium" => Effort::Medium,
            "high" => Effort::High,
            "xhigh" => Effort::Xhigh,
            "max" => Effort::Max,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmRequest {
    /// Model id *without* provider prefix (e.g. `claude-opus-5-5`).
    pub model: String,
    pub system: String,
    pub messages: Vec<Message>,
    #[serde(default)]
    pub tools: Vec<ToolDef>,
    pub max_tokens: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    /// Hint for logging/transcripts.
    #[serde(default)]
    pub agent_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    EndTurn,
    ToolUse,
    MaxTokens,
    StopSequence,
    /// Provider safety decline. Never execute tool calls from a refused turn.
    Refusal,
    Other(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmResponse {
    /// Assistant content to append to the conversation as-is.
    pub content: Vec<ContentBlock>,
    pub stop_reason: StopReason,
    pub usage: Usage,
    /// Model that actually served the request.
    pub model: String,
}

impl LlmResponse {
    pub fn message(&self) -> Message {
        Message { role: Role::Assistant, content: self.content.clone() }
    }
}

/// Streaming callbacks (best effort; providers that don't stream call nothing).
#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    TextDelta(String),
    ThinkingDelta(String),
    ToolUseStart { id: String, name: String },
}

pub type StreamSink<'a> = &'a (dyn Fn(StreamEvent) + Send + Sync);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProviderCapabilities {
    /// Native tool calling. If false, the runtime uses the text tool protocol.
    pub native_tools: bool,
    pub images: bool,
    pub streaming: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("authentication failed: {0}")]
    Auth(String),
    #[error("rate limited: {0}")]
    RateLimited(String),
    #[error("request rejected: {0}")]
    BadRequest(String),
    #[error("provider overloaded or unavailable: {0}")]
    Unavailable(String),
    #[error("transport error: {0}")]
    Transport(String),
    #[error("could not parse provider response: {0}")]
    Parse(String),
    #[error("configuration error: {0}")]
    Config(String),
    #[error("cancelled")]
    Cancelled,
}

impl LlmError {
    /// Whether retrying the same request may succeed.
    pub fn is_retryable(&self) -> bool {
        matches!(self, LlmError::RateLimited(_) | LlmError::Unavailable(_) | LlmError::Transport(_))
    }
}

#[async_trait]
pub trait LlmProvider: Send + Sync {
    /// Provider id: `anthropic`, `openai`, `claude-code`, `mock`...
    fn id(&self) -> &str;

    fn capabilities(&self) -> ProviderCapabilities;

    async fn complete(
        &self,
        request: LlmRequest,
        on_event: Option<StreamSink<'_>>,
    ) -> Result<LlmResponse, LlmError>;
}
