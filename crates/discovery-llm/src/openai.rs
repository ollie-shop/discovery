//! OpenAI Chat Completions compatible provider (`POST {base}/chat/completions`), with presets
//! for `openai`, `openrouter`, `deepseek`, `groq`, `ollama`, `gemini` (OpenAI-compat endpoint)
//! and `litellm`.
//!
//! * Native function calling: tools → `tools: [{type: "function", function: {...}}]`,
//!   `tool_choice: "auto"`; tool results → `role: "tool"` messages. Images returned by tools
//!   cannot go into a `tool` message, so they follow in a `user` message as `image_url` data URLs.
//! * Non-streaming (no [`StreamEvent`](crate::StreamEvent)s are emitted).
//! * `reasoning_effort` is sent only for OpenAI reasoning models (`o1*`/`o3*`/`o4*`/`gpt-5*`
//!   on the `openai` preset); `temperature` is never sent.
//! * Tool-call arguments are parsed strictly; invalid JSON → input `{"INVALID_JSON": "<raw>"}`.
//! * Text-tools mode (`DISCOVERY_OPENAI_TEXT_TOOLS=1`): for models/servers without function
//!   calling (some Ollama models), tools are emulated with [`crate::text_tools`].

use std::collections::BTreeMap;
use std::time::Duration;

use async_trait::async_trait;
use discovery_core::Usage;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::{Map, Value, json};

use crate::config::LlmConfig;
use crate::http_util::{
    Failure, RetryPolicy, error_from_status, join_url, parse_retry_after, transport_error,
};
use crate::pricing;
use crate::text_tools;
use crate::types::{
    ContentBlock, Effort, LlmError, LlmProvider, LlmRequest, LlmResponse, Message,
    ProviderCapabilities, Role, StopReason, StreamSink, ToolResultContent,
};

/// An OpenAI-compatible endpoint preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenAiPreset {
    /// Provider id used in model specs (`openrouter/<model>`).
    pub id: &'static str,
    /// Default base URL (`None`: must be configured, e.g. via `LITELLM_BASE_URL`).
    pub default_base_url: Option<&'static str>,
    /// Environment variable holding the API key.
    pub key_env: Option<&'static str>,
    /// Environment variable overriding the base URL.
    pub base_env: Option<&'static str>,
    /// Whether requests fail fast without a key.
    pub requires_key: bool,
}

/// Built-in presets.
pub const PRESETS: &[OpenAiPreset] = &[
    OpenAiPreset {
        id: "openai",
        default_base_url: Some("https://api.openai.com/v1"),
        key_env: Some("OPENAI_API_KEY"),
        base_env: Some("OPENAI_BASE_URL"),
        requires_key: true,
    },
    OpenAiPreset {
        id: "openrouter",
        default_base_url: Some("https://openrouter.ai/api/v1"),
        key_env: Some("OPENROUTER_API_KEY"),
        base_env: Some("OPENROUTER_BASE_URL"),
        requires_key: true,
    },
    OpenAiPreset {
        id: "deepseek",
        default_base_url: Some("https://api.deepseek.com/v1"),
        key_env: Some("DEEPSEEK_API_KEY"),
        base_env: Some("DEEPSEEK_BASE_URL"),
        requires_key: true,
    },
    OpenAiPreset {
        id: "groq",
        default_base_url: Some("https://api.groq.com/openai/v1"),
        key_env: Some("GROQ_API_KEY"),
        base_env: Some("GROQ_BASE_URL"),
        requires_key: true,
    },
    OpenAiPreset {
        id: "ollama",
        default_base_url: Some("http://localhost:11434/v1"),
        key_env: None,
        base_env: Some("OLLAMA_BASE_URL"),
        requires_key: false,
    },
    OpenAiPreset {
        id: "gemini",
        default_base_url: Some("https://generativelanguage.googleapis.com/v1beta/openai"),
        key_env: Some("GEMINI_API_KEY"),
        base_env: Some("GEMINI_BASE_URL"),
        requires_key: true,
    },
    OpenAiPreset {
        id: "litellm",
        default_base_url: Some("http://localhost:4000"),
        key_env: Some("LITELLM_API_KEY"),
        base_env: Some("LITELLM_BASE_URL"),
        requires_key: false,
    },
];

/// Look up a preset by provider id.
pub fn preset(id: &str) -> Option<&'static OpenAiPreset> {
    PRESETS.iter().find(|p| p.id == id)
}

/// OpenAI-compatible chat completions provider.
pub struct OpenAiProvider {
    preset: &'static OpenAiPreset,
    client: reqwest::Client,
    base_url: String,
    api_key: Option<String>,
    retry: RetryPolicy,
    extra_headers: BTreeMap<String, String>,
    text_tools: bool,
}

impl std::fmt::Debug for OpenAiProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenAiProvider")
            .field("preset", &self.preset.id)
            .field("base_url", &self.base_url)
            .field("text_tools", &self.text_tools)
            .finish_non_exhaustive()
    }
}

impl OpenAiProvider {
    /// Build a provider for preset `preset_id` (see [`PRESETS`]) from `cfg`.
    /// Text-tools mode follows `DISCOVERY_OPENAI_TEXT_TOOLS`.
    pub fn new(preset_id: &str, cfg: &LlmConfig) -> Result<Self, LlmError> {
        let preset = preset(preset_id).ok_or_else(|| {
            LlmError::Config(format!("unknown OpenAI-compatible preset `{preset_id}`"))
        })?;
        if preset.requires_key && cfg.api_key.is_none() {
            return Err(LlmError::Config(format!(
                "no API key for `{}`: set {} (or DISCOVERY_API_KEY)",
                preset.id,
                preset.key_env.unwrap_or("DISCOVERY_API_KEY")
            )));
        }
        let base_url = cfg
            .base_url
            .clone()
            .or_else(|| preset.default_base_url.map(str::to_string))
            .ok_or_else(|| LlmError::Config(format!("no base URL for `{}`", preset.id)))?;
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(Duration::from_secs(cfg.timeout_secs.max(1)))
            .build()
            .map_err(|e| LlmError::Config(format!("cannot build HTTP client: {e}")))?;
        let text_tools = std::env::var("DISCOVERY_OPENAI_TEXT_TOOLS")
            .map(|v| matches!(v.trim(), "1" | "true" | "yes" | "on"))
            .unwrap_or(false);
        Ok(OpenAiProvider {
            preset,
            client,
            base_url,
            api_key: cfg.api_key.clone(),
            retry: RetryPolicy::new(cfg.max_retries),
            extra_headers: cfg.extra_headers.clone(),
            text_tools,
        })
    }

    /// Emulate tools with the text protocol instead of native function calling.
    pub fn with_text_tools(mut self, on: bool) -> Self {
        self.text_tools = on;
        self
    }

    /// Override the retry policy.
    pub fn with_retry_policy(mut self, retry: RetryPolicy) -> Self {
        self.retry = retry;
        self
    }

    fn is_reasoning_model(&self, model: &str) -> bool {
        let m = model.rsplit('/').next().unwrap_or(model);
        self.preset.id == "openai"
            && (m.starts_with("o1")
                || m.starts_with("o3")
                || m.starts_with("o4")
                || m.starts_with("gpt-5"))
    }

    /// The JSON body sent for `req` (public for inspection and tests).
    pub fn build_body(&self, req: &LlmRequest) -> Value {
        let mut body = Map::new();
        body.insert("model".into(), json!(req.model));
        let mut system = req.system.clone();
        if self.text_tools && !req.tools.is_empty() {
            if !system.is_empty() {
                system.push_str("\n\n");
            }
            system.push_str(&text_tools::render_tools_prompt(&req.tools));
        }
        let mut messages = Vec::new();
        if !system.trim().is_empty() {
            messages.push(json!({"role": "system", "content": system}));
        }
        if self.text_tools {
            for m in &req.messages {
                let text = text_tools::render_message(m, &req.messages);
                if text.trim().is_empty() {
                    continue;
                }
                let role = if m.role == Role::User {
                    "user"
                } else {
                    "assistant"
                };
                messages.push(json!({"role": role, "content": text}));
            }
        } else {
            for m in &req.messages {
                convert_message(m, &mut messages);
            }
        }
        body.insert("messages".into(), Value::Array(messages));
        if req.max_tokens > 0 {
            let key = if self.preset.id == "openai" {
                "max_completion_tokens"
            } else {
                "max_tokens"
            };
            body.insert(key.into(), json!(req.max_tokens));
        }
        if !self.text_tools && !req.tools.is_empty() {
            let tools: Vec<Value> = req
                .tools
                .iter()
                .map(|t| {
                    json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.input_schema}})
                })
                .collect();
            body.insert("tools".into(), Value::Array(tools));
            body.insert("tool_choice".into(), json!("auto"));
        }
        if let Some(effort) = req.effort
            && self.is_reasoning_model(&req.model)
        {
            let level = match effort {
                Effort::Low => "low",
                Effort::Medium => "medium",
                Effort::High | Effort::Xhigh | Effort::Max => "high",
            };
            body.insert("reasoning_effort".into(), json!(level));
        }
        Value::Object(body)
    }

    fn headers(&self) -> Result<HeaderMap, LlmError> {
        let mut h = HeaderMap::new();
        let val = |s: &str| {
            HeaderValue::from_str(s).map_err(|_| LlmError::Config("invalid header value".into()))
        };
        h.insert("content-type", HeaderValue::from_static("application/json"));
        if let Some(k) = &self.api_key {
            h.insert("authorization", val(&format!("Bearer {k}"))?);
        }
        for (k, v) in &self.extra_headers {
            let name = HeaderName::from_bytes(k.as_bytes())
                .map_err(|_| LlmError::Config(format!("invalid extra header name `{k}`")))?;
            h.insert(name, val(v)?);
        }
        Ok(h)
    }

    async fn send_once(&self, body: &Value, req: &LlmRequest) -> Result<LlmResponse, Failure> {
        let resp = self
            .client
            .post(join_url(&self.base_url, "chat/completions"))
            .headers(self.headers()?)
            .json(body)
            .send()
            .await
            .map_err(|e| Failure::new(transport_error(&e)))?;
        let status = resp.status();
        let retry_after = parse_retry_after(resp.headers());
        let text = resp
            .text()
            .await
            .map_err(|e| Failure::new(transport_error(&e)))?;
        if !status.is_success() {
            return Err(Failure {
                err: error_from_status(status.as_u16(), &text),
                retry_after,
            });
        }
        let v: Value = serde_json::from_str(&text)
            .map_err(|e| Failure::new(LlmError::Parse(format!("invalid JSON response: {e}"))))?;
        let next_id = text_tools::count_tool_uses(&req.messages) + 1;
        parse_chat_response(&v, &req.model, self.text_tools, next_id).map_err(Failure::new)
    }
}

#[async_trait]
impl LlmProvider for OpenAiProvider {
    fn id(&self) -> &str {
        self.preset.id
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            native_tools: !self.text_tools,
            images: !self.text_tools,
            streaming: false,
        }
    }

    async fn complete(
        &self,
        request: LlmRequest,
        _on_event: Option<StreamSink<'_>>,
    ) -> Result<LlmResponse, LlmError> {
        let body = self.build_body(&request);
        let mut attempt = 0u32;
        loop {
            match self.send_once(&body, &request).await {
                Ok(r) => return Ok(r),
                Err(f) if f.err.is_retryable() && attempt < self.retry.max_retries => {
                    let delay = self.retry.delay(attempt, f.retry_after);
                    tracing::warn!(provider = self.preset.id, error = %f.err, attempt = attempt + 1, "openai-compatible: retrying");
                    tokio::time::sleep(delay).await;
                    attempt += 1;
                }
                Err(f) => return Err(f.err),
            }
        }
    }
}

fn data_url(media_type: &str, data: &str) -> String {
    format!("data:{media_type};base64,{data}")
}

/// Append the Chat Completions messages for one neutral message.
fn convert_message(m: &Message, out: &mut Vec<Value>) {
    match m.role {
        Role::Assistant => {
            let text = m.text();
            let calls: Vec<Value> = m
                .tool_uses()
                .into_iter()
                .map(|(id, name, input)| {
                    json!({"id": id, "type": "function", "function": {"name": name, "arguments": input.to_string()}})
                })
                .collect();
            if text.is_empty() && calls.is_empty() {
                return;
            }
            let mut v = json!({"role": "assistant", "content": if text.is_empty() { Value::Null } else { json!(text) }});
            if !calls.is_empty() {
                v["tool_calls"] = Value::Array(calls);
            }
            out.push(v);
        }
        Role::User => {
            let mut tool_images: Vec<Value> = Vec::new();
            let mut parts: Vec<Value> = Vec::new();
            for b in &m.content {
                match b {
                    ContentBlock::ToolResult { tool_use_id, content, is_error } => {
                        let mut text = content
                            .iter()
                            .map(|c| match c {
                                ToolResultContent::Text { text } => text.clone(),
                                ToolResultContent::Image { .. } => "[image attached in the next user message]".into(),
                            })
                            .collect::<Vec<_>>()
                            .join("\n");
                        if *is_error {
                            text = format!("ERROR: {text}");
                        }
                        out.push(json!({"role": "tool", "tool_call_id": tool_use_id, "content": text}));
                        for c in content {
                            if let ToolResultContent::Image { media_type, data } = c {
                                if tool_images.is_empty() {
                                    tool_images.push(json!({"type": "text", "text": "Images returned by the tool calls above:"}));
                                }
                                tool_images.push(json!({"type": "image_url", "image_url": {"url": data_url(media_type, data)}}));
                            }
                        }
                    }
                    ContentBlock::Text { text } if !text.is_empty() => parts.push(json!({"type": "text", "text": text})),
                    ContentBlock::Image { media_type, data } => {
                        parts.push(json!({"type": "image_url", "image_url": {"url": data_url(media_type, data)}}))
                    }
                    _ => {}
                }
            }
            if !tool_images.is_empty() {
                out.push(json!({"role": "user", "content": tool_images}));
            }
            if parts.is_empty() {
                return;
            }
            let only_text = parts.iter().all(|p| p["type"] == "text");
            let content = if only_text {
                json!(
                    parts
                        .iter()
                        .filter_map(|p| p["text"].as_str())
                        .collect::<Vec<_>>()
                        .join("\n")
                )
            } else {
                Value::Array(parts)
            };
            out.push(json!({"role": "user", "content": content}));
        }
    }
}

/// Parse a Chat Completions response. `next_id` numbers generated tool-call ids.
pub fn parse_chat_response(
    v: &Value,
    request_model: &str,
    text_tools_mode: bool,
    next_id: usize,
) -> Result<LlmResponse, LlmError> {
    if let Some(err) = v.get("error") {
        let msg = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("provider error")
            .to_string();
        return Err(LlmError::BadRequest(msg));
    }
    let choice = v
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|c| c.first())
        .ok_or_else(|| LlmError::Parse("response has no choices".into()))?;
    let msg = &choice["message"];
    let mut content = Vec::new();
    let text = msg.get("content").and_then(Value::as_str).unwrap_or("");
    let mut n = next_id;
    if text_tools_mode {
        content.extend(text_tools::parse_tool_calls(text, n));
    } else {
        if !text.trim().is_empty() {
            content.push(ContentBlock::text(text));
        }
        if let Some(calls) = msg.get("tool_calls").and_then(Value::as_array) {
            for c in calls {
                let f = &c["function"];
                let name = f
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or(text_tools::INVALID_TOOL_NAME)
                    .to_string();
                let id = c
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("call_{n}"));
                n += 1;
                let input = match f.get("arguments") {
                    Some(Value::String(s)) if s.trim().is_empty() => json!({}),
                    Some(Value::String(s)) => match serde_json::from_str::<Value>(s) {
                        Ok(v @ Value::Object(_)) => v,
                        _ => text_tools::invalid_json_input(s),
                    },
                    Some(v @ Value::Object(_)) => v.clone(),
                    Some(Value::Null) | None => json!({}),
                    Some(other) => text_tools::invalid_json_input(&other.to_string()),
                };
                content.push(ContentBlock::ToolUse { id, name, input });
            }
        }
    }
    let has_tools = content
        .iter()
        .any(|b| matches!(b, ContentBlock::ToolUse { .. }));
    let mut stop = match choice.get("finish_reason").and_then(Value::as_str) {
        Some("tool_calls") | Some("function_call") => StopReason::ToolUse,
        Some("length") => StopReason::MaxTokens,
        Some("content_filter") => StopReason::Refusal,
        Some("stop") | None => StopReason::EndTurn,
        Some(other) => StopReason::Other(other.to_string()),
    };
    if has_tools && matches!(stop, StopReason::EndTurn) {
        stop = StopReason::ToolUse;
    }
    if stop == StopReason::Refusal {
        content.retain(|b| !matches!(b, ContentBlock::ToolUse { .. }));
    }
    let u = v.get("usage").cloned().unwrap_or(Value::Null);
    let prompt = u.get("prompt_tokens").and_then(Value::as_u64).unwrap_or(0);
    let cached = u
        .pointer("/prompt_tokens_details/cached_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .min(prompt);
    let mut usage = Usage {
        llm_calls: 1,
        input_tokens: prompt - cached,
        output_tokens: u
            .get("completion_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        cache_read_tokens: cached,
        cache_write_tokens: 0,
        cost_usd: None,
    };
    let model = v
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or(request_model)
        .to_string();
    usage.cost_usd = pricing::estimate_cost(&model, &usage);
    Ok(LlmResponse {
        content,
        stop_reason: stop,
        usage,
        model,
        raw: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_server::{Canned, serve};
    use crate::text_tools::INVALID_JSON_KEY;
    use crate::types::ToolDef;

    fn cfg(base: Option<String>) -> LlmConfig {
        LlmConfig {
            api_key: Some("sk-test".into()),
            base_url: base,
            ..LlmConfig::default()
        }
    }

    fn request(model: &str) -> LlmRequest {
        LlmRequest {
            model: model.into(),
            system: "sys".into(),
            messages: vec![
                Message::user_text("hi"),
                Message {
                    role: Role::Assistant,
                    content: vec![
                        ContentBlock::text("Looking."),
                        ContentBlock::Opaque {
                            provider: "anthropic".into(),
                            raw: json!({"type":"thinking"}),
                        },
                        ContentBlock::ToolUse {
                            id: "c1".into(),
                            name: "shot".into(),
                            input: json!({"full": true}),
                        },
                        ContentBlock::ToolUse {
                            id: "c2".into(),
                            name: "q".into(),
                            input: json!({}),
                        },
                    ],
                },
                Message {
                    role: Role::User,
                    content: vec![
                        ContentBlock::ToolResult {
                            tool_use_id: "c1".into(),
                            content: vec![
                                ToolResultContent::Text { text: "E-1".into() },
                                ToolResultContent::Image {
                                    media_type: "image/png".into(),
                                    data: "AAA".into(),
                                },
                            ],
                            is_error: false,
                        },
                        ContentBlock::ToolResult {
                            tool_use_id: "c2".into(),
                            content: vec![ToolResultContent::Text {
                                text: "bad sql".into(),
                            }],
                            is_error: true,
                        },
                        ContentBlock::text("continue"),
                    ],
                },
            ],
            tools: vec![ToolDef {
                name: "shot".into(),
                description: "d".into(),
                input_schema: json!({"type":"object"}),
            }],
            max_tokens: 500,
            effort: Some(Effort::Max),
            agent_id: String::new(),
        }
    }

    #[test]
    fn body_conversion() {
        let p = OpenAiProvider::new("openai", &cfg(None))
            .unwrap()
            .with_text_tools(false);
        let b = p.build_body(&request("gpt-5"));
        assert!(b.get("temperature").is_none());
        assert_eq!(b["reasoning_effort"], "high");
        assert_eq!(b["max_completion_tokens"], 500);
        assert_eq!(b["tool_choice"], "auto");
        assert_eq!(
            b["tools"][0],
            json!({"type":"function","function":{"name":"shot","description":"d","parameters":{"type":"object"}}})
        );
        let m = b["messages"].as_array().unwrap();
        let roles: Vec<&str> = m.iter().map(|x| x["role"].as_str().unwrap()).collect();
        assert_eq!(
            roles,
            vec![
                "system",
                "user",
                "assistant",
                "tool",
                "tool",
                "user",
                "user"
            ]
        );
        assert_eq!(m[1]["content"], "hi");
        assert_eq!(m[2]["content"], "Looking.");
        assert_eq!(
            m[2]["tool_calls"][0]["function"]["arguments"],
            "{\"full\":true}"
        );
        assert_eq!(m[3]["tool_call_id"], "c1");
        assert_eq!(m[4]["content"], "ERROR: bad sql");
        assert_eq!(
            m[5]["content"][1]["image_url"]["url"],
            "data:image/png;base64,AAA"
        );
        assert_eq!(m[6]["content"], "continue");

        // non-openai presets: max_tokens, no reasoning_effort
        let p = OpenAiProvider::new("ollama", &LlmConfig::default())
            .unwrap()
            .with_text_tools(false);
        let b = p.build_body(&request("llama3.2"));
        assert_eq!(b["max_tokens"], 500);
        assert!(b.get("reasoning_effort").is_none() && b.get("max_completion_tokens").is_none());
        // openai non-reasoning model: no reasoning_effort
        let p = OpenAiProvider::new("openai", &cfg(None)).unwrap();
        assert!(
            p.build_body(&request("gpt-4.1"))
                .get("reasoning_effort")
                .is_none()
        );
    }

    #[test]
    fn text_tools_mode_body() {
        let p = OpenAiProvider::new("ollama", &LlmConfig::default())
            .unwrap()
            .with_text_tools(true);
        let b = p.build_body(&request("llama3.2"));
        assert!(b.get("tools").is_none());
        let m = b["messages"].as_array().unwrap();
        assert!(m[0]["content"].as_str().unwrap().contains("### shot"));
        assert!(
            m[2]["content"]
                .as_str()
                .unwrap()
                .contains("<tool_call>{\"name\":\"shot\"")
        );
        assert!(
            m[3]["content"]
                .as_str()
                .unwrap()
                .contains("<tool_result id=\"c2\" name=\"q\" status=\"error\">")
        );
        assert!(!p.capabilities().native_tools);
    }

    #[test]
    fn parses_tool_calls() {
        let v = json!({
            "model": "gpt-5",
            "choices": [{"finish_reason": "tool_calls", "message": {"role": "assistant", "content": null, "tool_calls": [
                {"id": "call_abc", "type": "function", "function": {"name": "data_query", "arguments": "{\"sql\":\"select 1\"}"}},
                {"type": "function", "function": {"name": "broken", "arguments": "{\"x\": "}},
                {"id": "", "type": "function", "function": {"name": "empty", "arguments": ""}}
            ]}}],
            "usage": {"prompt_tokens": 100, "completion_tokens": 20, "prompt_tokens_details": {"cached_tokens": 40}}
        });
        let r = parse_chat_response(&v, "gpt-5", false, 7).unwrap();
        assert_eq!(r.stop_reason, StopReason::ToolUse);
        let msg = r.message();
        let uses = msg.tool_uses();
        assert_eq!(
            uses[0],
            ("call_abc", "data_query", &json!({"sql": "select 1"}))
        );
        assert_eq!(uses[1].0, "call_8");
        assert_eq!(uses[1].2[INVALID_JSON_KEY], "{\"x\": ");
        assert_eq!(uses[2], ("call_9", "empty", &json!({})));
        assert_eq!(
            (
                r.usage.input_tokens,
                r.usage.cache_read_tokens,
                r.usage.output_tokens
            ),
            (60, 40, 20)
        );
        assert_eq!(r.usage.cost_usd, None);

        let v = json!({"choices": [{"finish_reason": "stop", "message": {"content": "hello"}}]});
        let r = parse_chat_response(&v, "m", false, 1).unwrap();
        assert_eq!(
            (r.stop_reason.clone(), r.message().text(), r.model.as_str()),
            (StopReason::EndTurn, "hello".to_string(), "m")
        );

        let v = json!({"choices": [{"finish_reason": "length", "message": {"content": "cut"}}]});
        assert_eq!(
            parse_chat_response(&v, "m", false, 1).unwrap().stop_reason,
            StopReason::MaxTokens
        );
        let v =
            json!({"choices": [{"finish_reason": "content_filter", "message": {"content": ""}}]});
        assert_eq!(
            parse_chat_response(&v, "m", false, 1).unwrap().stop_reason,
            StopReason::Refusal
        );
        // text-tools mode
        let v = json!({"choices": [{"finish_reason": "stop", "message": {"content": "ok <tool_call>{\"name\":\"a\",\"input\":{}}</tool_call>"}}]});
        let r = parse_chat_response(&v, "m", true, 3).unwrap();
        assert_eq!(r.stop_reason, StopReason::ToolUse);
        assert_eq!(r.message().tool_uses()[0].0, "call_3");

        assert!(matches!(
            parse_chat_response(&json!({"choices": []}), "m", false, 1),
            Err(LlmError::Parse(_))
        ));
        assert!(matches!(
            parse_chat_response(&json!({"error": {"message": "x"}}), "m", false, 1),
            Err(LlmError::BadRequest(_))
        ));
    }

    #[test]
    fn presets_and_config() {
        assert!(matches!(
            OpenAiProvider::new("openai", &LlmConfig::default()),
            Err(LlmError::Config(_))
        ));
        assert!(OpenAiProvider::new("litellm", &LlmConfig::default()).is_ok());
        assert!(OpenAiProvider::new("nope", &cfg(None)).is_err());
        for p in PRESETS {
            assert!(p.default_base_url.is_some());
        }
        assert_eq!(
            preset("gemini").unwrap().default_base_url,
            Some("https://generativelanguage.googleapis.com/v1beta/openai")
        );
    }

    #[tokio::test]
    async fn e2e_with_retry() {
        let ok = json!({"model": "gpt-5", "choices": [{"finish_reason": "stop", "message": {"content": "pong"}}],
            "usage": {"prompt_tokens": 5, "completion_tokens": 1}});
        let (base, log) = serve(vec![
            Canned::json(503, r#"{"error":{"message":"busy"}}"#).header("retry-after", "0"),
            Canned::json(200, &ok.to_string()),
        ])
        .await;
        let p = OpenAiProvider::new("openai", &cfg(Some(format!("{base}/v1"))))
            .unwrap()
            .with_text_tools(false)
            .with_retry_policy(RetryPolicy {
                base: Duration::from_millis(1),
                ..RetryPolicy::new(2)
            });
        let r = p.complete(request("gpt-5"), None).await.unwrap();
        assert_eq!(r.message().text(), "pong");
        {
            let log = log.lock().unwrap();
            assert_eq!(log.len(), 2);
            assert_eq!(log[1].request_line, "POST /v1/chat/completions HTTP/1.1");
            assert_eq!(log[1].header("authorization"), Some("Bearer sk-test"));
            assert_eq!(log[1].json()["model"], "gpt-5");
        }

        let (base, _) = serve(vec![Canned::json(
            401,
            r#"{"error":{"message":"bad key"}}"#,
        )])
        .await;
        let p = OpenAiProvider::new("openai", &cfg(Some(base))).unwrap();
        assert!(matches!(
            p.complete(request("gpt-5"), None).await,
            Err(LlmError::Auth(_))
        ));
    }
}
