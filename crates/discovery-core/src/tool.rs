//! The tool contract.
//!
//! Every capability an agent can use — data queries, browser actions, knowledge lookups,
//! blackboard writes, MCP tools exposed by a profile — implements [`Tool`]. Tools are
//! provider-agnostic: the agent runtime converts [`ToolSpec`] into native tool definitions
//! (Anthropic / OpenAI) or into a text protocol for providers without native tool use.

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::run::{AgentId, Phase, RunContext};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    /// `snake_case`, unique in a registry. MCP tools are prefixed: `<server>__<tool>`.
    pub name: String,
    /// Tell the model *when* to call it, not only what it does.
    pub description: String,
    /// JSON Schema (object) for the input.
    pub input_schema: Value,
    /// Read-only tools may be run in parallel and never need confirmation.
    #[serde(default)]
    pub read_only: bool,
    /// Grouping for prompts/TUI: `data`, `browser`, `knowledge`, `board`, `profile`, `control`...
    #[serde(default)]
    pub category: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToolContent {
    Text {
        text: String,
    },
    /// Base64 encoded image (screenshots).
    Image {
        media_type: String,
        data: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolOutput {
    pub content: Vec<ToolContent>,
    /// One-line summary for the TUI / logs.
    pub summary: String,
}

impl ToolOutput {
    pub fn text(text: impl Into<String>) -> Self {
        let text = text.into();
        let summary = first_line(&text, 120);
        ToolOutput {
            content: vec![ToolContent::Text { text }],
            summary,
        }
    }

    pub fn json(value: &Value) -> Self {
        let text = serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string());
        Self::text(text)
    }

    pub fn with_summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = summary.into();
        self
    }

    pub fn with_image(
        mut self,
        media_type: impl Into<String>,
        data_base64: impl Into<String>,
    ) -> Self {
        self.content.push(ToolContent::Image {
            media_type: media_type.into(),
            data: data_base64.into(),
        });
        self
    }

    /// Concatenated text content (images omitted).
    pub fn text_content(&self) -> String {
        self.content
            .iter()
            .filter_map(|c| match c {
                ToolContent::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("denied: {0}")]
    Denied(String),
    #[error("not available: {0}")]
    Unavailable(String),
    #[error("cancelled")]
    Cancelled,
    #[error("{0}")]
    Failed(String),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

impl ToolError {
    pub fn failed(msg: impl Into<String>) -> Self {
        ToolError::Failed(msg.into())
    }
    pub fn invalid(msg: impl Into<String>) -> Self {
        ToolError::InvalidInput(msg.into())
    }
}

/// Per-call context.
#[derive(Clone)]
pub struct ToolCtx {
    pub run: RunContext,
    pub agent_id: AgentId,
    pub phase: Phase,
}

#[async_trait]
pub trait Tool: Send + Sync {
    fn spec(&self) -> ToolSpec;
    async fn call(&self, ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError>;
}

/// Deserialize tool input into a typed struct with a model-friendly error.
pub fn parse_input<T: serde::de::DeserializeOwned>(input: Value) -> Result<T, ToolError> {
    serde_json::from_value(input).map_err(|e| ToolError::InvalidInput(e.to_string()))
}

/// A set of tools keyed by name (sorted → deterministic tool lists → stable prompt caching).
#[derive(Clone, Default)]
pub struct ToolRegistry {
    tools: BTreeMap<String, Arc<dyn Tool>>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, tool: Arc<dyn Tool>) {
        let name = tool.spec().name;
        self.tools.insert(name, tool);
    }

    pub fn extend(&mut self, tools: impl IntoIterator<Item = Arc<dyn Tool>>) {
        for t in tools {
            self.register(t);
        }
    }

    pub fn merge(&mut self, other: &ToolRegistry) {
        for (k, v) in &other.tools {
            self.tools.insert(k.clone(), v.clone());
        }
    }

    pub fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.tools.get(name).cloned()
    }

    pub fn names(&self) -> Vec<String> {
        self.tools.keys().cloned().collect()
    }

    pub fn specs(&self) -> Vec<ToolSpec> {
        self.tools.values().map(|t| t.spec()).collect()
    }

    pub fn len(&self) -> usize {
        self.tools.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tools.is_empty()
    }

    /// Keep only tools whose category is in `categories` or whose name is in `names`.
    pub fn filtered(&self, categories: &[&str], names: &[&str]) -> ToolRegistry {
        let tools = self
            .tools
            .iter()
            .filter(|(name, tool)| {
                let spec = tool.spec();
                categories.contains(&spec.category.as_str()) || names.contains(&name.as_str())
            })
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        ToolRegistry { tools }
    }
}

pub fn first_line(s: &str, max: usize) -> String {
    let line = s
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    if line.chars().count() > max {
        let cut: String = line.chars().take(max).collect();
        format!("{cut}…")
    } else {
        line.to_string()
    }
}

/// A live session backing a [`Toolset`] (e.g. a browser process). Closed when the agent ends.
#[async_trait]
pub trait ToolsetSession: Send + Sync {
    async fn close(&self);
}

/// Tools bound to an isolated session for one agent.
pub struct Toolset {
    pub tools: ToolRegistry,
    pub session: Option<Arc<dyn ToolsetSession>>,
}

impl Toolset {
    pub async fn close(&self) {
        if let Some(s) = &self.session {
            s.close().await;
        }
    }
}

/// Creates isolated toolsets per agent (one browser per taster, so tasters can run in parallel).
#[async_trait]
pub trait ToolsetFactory: Send + Sync {
    /// Short description for prompts/doctor output, e.g. "playwright-mcp (chrome, headless)".
    fn describe(&self) -> String;
    async fn create(&self, run: &RunContext, label: &str) -> Result<Toolset, ToolError>;
}
