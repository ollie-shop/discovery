//! Anthropic Messages API provider (raw HTTP via reqwest, SSE streaming).
//!
//! Request shape (see [`AnthropicProvider::build_body`]):
//! * `anthropic-version: 2026-10-21`; auth via `x-api-key` (`ANTHROPIC_API_KEY`) or
//!   `Authorization: Bearer` (`ANTHROPIC_AUTH_TOKEN`, adds `anthropic-beta: oauth-2025-04-20`).
//! * Adaptive thinking only (`thinking: {type: "adaptive"}` on models that support it, with
//!   `display: "summarized"` by default so the TUI can show reasoning) — never `budget_tokens`,
//!   never `disabled`. Depth is controlled by `output_config.effort` from the request.
//! * No `temperature` / `top_p` / `top_k`. `tool_choice` is always `auto` (forced tool choice
//!   400s on current models).
//! * Prompt caching: top-level `cache_control: {type: "ephemeral"}` (moving breakpoint on the
//!   conversation tail) plus an explicit breakpoint on the system block (tools + system).
//! * Streaming (`stream: true`, default) with `eager_input_streaming: true` on every tool.
//!   Accumulated tool JSON is parsed strictly; invalid JSON still yields a `ToolUse` whose
//!   input is `{"INVALID_JSON": "<raw>"}` so the runtime can return an error result.
//! * Server-side refusal fallbacks (`fallbacks: "default"` + `anthropic-beta:
//!   server-side-fallback-2026-07-01`) on Claude Opus 5.5 / Sonnet 5.5 / Fable 5.2 / Fable 5.1
//!   / Opus 5; disable with `DISCOVERY_ANTHROPIC_FALLBACKS=0`.
//!
//! Response handling:
//! * `thinking` / `redacted_thinking` (and any other non-text, non-tool block, including
//!   `fallback` switch markers) are kept as [`ContentBlock::Opaque`] with provider
//!   `anthropic` and replayed verbatim; opaque blocks from other providers are dropped.
//! * After a mid-output fallback, thinking and tool-use blocks that precede the last
//!   `fallback` block are dropped (they belong to the declined attempt); the `fallback`
//!   block itself is kept in place, as the API requires when echoing.
//! * `stop_reason: "refusal"` → [`StopReason::Refusal`]; tool calls from a refused turn are
//!   removed so they can never be executed.
//! * Retries with exponential backoff (+ `retry-after`) on 429 / 5xx / 529 / connection errors.

use std::collections::BTreeMap;
use std::time::Duration;

use async_trait::async_trait;
use discovery_core::Usage;
use futures::StreamExt;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::{Map, Value, json};

use crate::config::LlmConfig;
use crate::http_util::{
    Failure, RetryPolicy, error_from_api_type, error_from_status, parse_retry_after,
    transport_error,
};
use crate::pricing;
use crate::text_tools::invalid_json_input;
use crate::types::{
    ContentBlock, LlmError, LlmProvider, LlmRequest, LlmResponse, Message, ProviderCapabilities,
    Role, StopReason, StreamEvent, StreamSink, ToolResultContent,
};

/// Value of the `anthropic-version` header.
pub const ANTHROPIC_VERSION: &str = "2026-10-21";
/// Default API base URL.
pub const DEFAULT_BASE_URL: &str = "https://api.anthropic.com";
/// `max_tokens` used when the request leaves it at 0.
pub const DEFAULT_MAX_TOKENS: u32 = 32_000;
/// Beta header value enabling `fallbacks: "default"`.
pub const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
/// Beta header value required for OAuth bearer tokens.
pub const OAUTH_BETA: &str = "oauth-2025-04-20";
/// Models that get `fallbacks: "default"` (Haiku 5.5 rejects a fallbacks parameter).
pub const FALLBACK_MODELS: &[&str] = &[
    "claude-opus-5-5",
    "claude-sonnet-5-5",
    "claude-fable-5-2",
    "claude-fable-5-1",
    "claude-opus-5",
];

/// Model families that accept `thinking: {type: "adaptive"}`.
const ADAPTIVE_PREFIXES: &[&str] = &[
    "claude-opus-5",
    "claude-sonnet-5",
    "claude-haiku-5",
    "claude-fable-5",
    "claude-mythos-5",
    "claude-opus-4-6",
    "claude-opus-4-7",
    "claude-opus-4-8",
    "claude-sonnet-4-6",
];

/// How requests authenticate.
#[derive(Clone)]
pub enum AnthropicAuth {
    /// `x-api-key: <key>`.
    ApiKey(String),
    /// `Authorization: Bearer <token>` + `anthropic-beta: oauth-2025-04-20`.
    Bearer(String),
}

impl std::fmt::Debug for AnthropicAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AnthropicAuth::ApiKey(_) => f.write_str("ApiKey(***)"),
            AnthropicAuth::Bearer(_) => f.write_str("Bearer(***)"),
        }
    }
}

/// Behavioural switches (env-driven by default, see [`AnthropicOptions::from_env`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnthropicOptions {
    /// Use SSE streaming (`DISCOVERY_ANTHROPIC_STREAM=0` disables). Default `true`.
    pub stream: bool,
    /// Send server-side refusal fallbacks on supported models (`DISCOVERY_ANTHROPIC_FALLBACKS=0`
    /// disables). Default `true`.
    pub fallbacks: bool,
    /// `thinking.display` (`DISCOVERY_ANTHROPIC_THINKING_DISPLAY=summarized|omitted|none`;
    /// `none` sends no display field). Default `summarized`.
    pub thinking_display: Option<String>,
    /// `max_tokens` when the request has 0. Default [`DEFAULT_MAX_TOKENS`].
    pub default_max_tokens: u32,
}

impl Default for AnthropicOptions {
    fn default() -> Self {
        AnthropicOptions {
            stream: true,
            fallbacks: true,
            thinking_display: Some("summarized".into()),
            default_max_tokens: DEFAULT_MAX_TOKENS,
        }
    }
}

impl AnthropicOptions {
    /// Defaults overridden by `DISCOVERY_ANTHROPIC_*` environment variables.
    pub fn from_env() -> Self {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    /// Like [`AnthropicOptions::from_env`] with a custom lookup.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Self {
        let off = |k: &str| {
            get(k)
                .map(|v| {
                    matches!(
                        v.trim().to_ascii_lowercase().as_str(),
                        "0" | "false" | "no" | "off"
                    )
                })
                .unwrap_or(false)
        };
        let mut o = AnthropicOptions {
            stream: !off("DISCOVERY_ANTHROPIC_STREAM"),
            fallbacks: !off("DISCOVERY_ANTHROPIC_FALLBACKS"),
            ..AnthropicOptions::default()
        };
        if let Some(d) =
            get("DISCOVERY_ANTHROPIC_THINKING_DISPLAY").map(|v| v.trim().to_ascii_lowercase())
        {
            o.thinking_display = match d.as_str() {
                "" | "none" => None,
                other => Some(other.to_string()),
            };
        }
        o
    }
}

/// Anthropic Messages API provider.
pub struct AnthropicProvider {
    client: reqwest::Client,
    base_url: String,
    auth: AnthropicAuth,
    retry: RetryPolicy,
    extra_headers: BTreeMap<String, String>,
    options: AnthropicOptions,
}

impl std::fmt::Debug for AnthropicProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnthropicProvider")
            .field("base_url", &self.base_url)
            .field("auth", &self.auth)
            .field("options", &self.options)
            .finish_non_exhaustive()
    }
}

impl AnthropicProvider {
    /// Build from `cfg` with options from the environment ([`AnthropicOptions::from_env`]).
    pub fn new(cfg: &LlmConfig) -> Result<Self, LlmError> {
        Self::with_options(cfg, AnthropicOptions::from_env())
    }

    /// Build from `cfg` with explicit options.
    pub fn with_options(cfg: &LlmConfig, options: AnthropicOptions) -> Result<Self, LlmError> {
        let auth = match (&cfg.api_key, &cfg.auth_token) {
            (Some(k), _) => AnthropicAuth::ApiKey(k.clone()),
            (None, Some(t)) => AnthropicAuth::Bearer(t.clone()),
            (None, None) => {
                return Err(LlmError::Config(
                    "no Anthropic credentials: set ANTHROPIC_API_KEY (or ANTHROPIC_AUTH_TOKEN / DISCOVERY_API_KEY), \
                     or use claude-code/<model> with a Claude Code login"
                        .into(),
                ));
            }
        };
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(Duration::from_secs(cfg.timeout_secs.max(1)))
            .build()
            .map_err(|e| LlmError::Config(format!("cannot build HTTP client: {e}")))?;
        Ok(AnthropicProvider {
            client,
            base_url: cfg
                .base_url
                .clone()
                .unwrap_or_else(|| DEFAULT_BASE_URL.to_string()),
            auth,
            retry: RetryPolicy::new(cfg.max_retries),
            extra_headers: cfg.extra_headers.clone(),
            options,
        })
    }

    /// Override the retry policy (e.g. shorter backoff in tests).
    pub fn with_retry_policy(mut self, retry: RetryPolicy) -> Self {
        self.retry = retry;
        self
    }

    /// Options in effect.
    pub fn options(&self) -> &AnthropicOptions {
        &self.options
    }

    fn messages_url(&self) -> String {
        let base = self.base_url.trim_end_matches('/');
        if base.ends_with("/v1") {
            format!("{base}/messages")
        } else {
            format!("{base}/v1/messages")
        }
    }

    fn uses_fallbacks(&self, model: &str) -> bool {
        self.options.fallbacks && FALLBACK_MODELS.contains(&model)
    }

    /// The JSON body sent for `req` (public for inspection and tests).
    pub fn build_body(&self, req: &LlmRequest) -> Value {
        let stream = self.options.stream;
        let fallbacks = self.uses_fallbacks(&req.model);
        let mut body = Map::new();
        body.insert("model".into(), json!(req.model));
        let max_tokens = if req.max_tokens == 0 {
            self.options.default_max_tokens
        } else {
            req.max_tokens
        };
        body.insert("max_tokens".into(), json!(max_tokens));
        if !req.system.trim().is_empty() {
            body.insert(
                "system".into(),
                json!([{"type": "text", "text": req.system, "cache_control": {"type": "ephemeral"}}]),
            );
        }
        body.insert(
            "messages".into(),
            Value::Array(convert_messages(&req.messages, fallbacks)),
        );
        if !req.tools.is_empty() {
            let tools: Vec<Value> = req
                .tools
                .iter()
                .map(|t| {
                    let mut v = json!({"name": t.name, "description": t.description, "input_schema": t.input_schema});
                    if stream {
                        v["eager_input_streaming"] = json!(true);
                    }
                    v
                })
                .collect();
            body.insert("tools".into(), Value::Array(tools));
            body.insert("tool_choice".into(), json!({"type": "auto"}));
        }
        if supports_adaptive(&req.model) {
            let mut thinking = json!({"type": "adaptive"});
            if let Some(d) = &self.options.thinking_display {
                thinking["display"] = json!(d);
            }
            body.insert("thinking".into(), thinking);
        }
        if let Some(effort) = req.effort {
            body.insert("output_config".into(), json!({"effort": effort.as_str()}));
        }
        body.insert("cache_control".into(), json!({"type": "ephemeral"}));
        if fallbacks {
            body.insert("fallbacks".into(), json!("default"));
        }
        if stream {
            body.insert("stream".into(), json!(true));
        }
        Value::Object(body)
    }

    fn headers(&self, model: &str) -> Result<HeaderMap, LlmError> {
        let mut h = HeaderMap::new();
        let val = |s: &str| {
            HeaderValue::from_str(s).map_err(|_| LlmError::Config("invalid header value".into()))
        };
        h.insert("content-type", HeaderValue::from_static("application/json"));
        h.insert(
            "anthropic-version",
            HeaderValue::from_static(ANTHROPIC_VERSION),
        );
        if self.options.stream {
            h.insert("accept", HeaderValue::from_static("text/event-stream"));
        }
        let mut betas: Vec<String> = Vec::new();
        match &self.auth {
            AnthropicAuth::ApiKey(k) => {
                h.insert("x-api-key", val(k)?);
            }
            AnthropicAuth::Bearer(t) => {
                h.insert("authorization", val(&format!("Bearer {t}"))?);
                betas.push(OAUTH_BETA.into());
            }
        }
        if self.uses_fallbacks(model) {
            betas.push(FALLBACK_BETA.into());
        }
        for (k, v) in &self.extra_headers {
            if k.eq_ignore_ascii_case("anthropic-beta") {
                betas.extend(
                    v.split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty()),
                );
                continue;
            }
            let name = HeaderName::from_bytes(k.as_bytes())
                .map_err(|_| LlmError::Config(format!("invalid extra header name `{k}`")))?;
            h.insert(name, val(v)?);
        }
        let mut seen = std::collections::HashSet::new();
        betas.retain(|b| seen.insert(b.clone()));
        if !betas.is_empty() {
            h.insert("anthropic-beta", val(&betas.join(","))?);
        }
        Ok(h)
    }

    async fn send_once(
        &self,
        body: &Value,
        model: &str,
        sink: Option<StreamSink<'_>>,
    ) -> Result<LlmResponse, Failure> {
        let resp = self
            .client
            .post(self.messages_url())
            .headers(self.headers(model)?)
            .json(body)
            .send()
            .await
            .map_err(|e| Failure::new(transport_error(&e)))?;
        let status = resp.status();
        if !status.is_success() {
            let retry_after = parse_retry_after(resp.headers());
            let text = resp.text().await.unwrap_or_default();
            return Err(Failure {
                err: error_from_status(status.as_u16(), &text),
                retry_after,
            });
        }
        let is_sse = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .map(|v| v.contains("text/event-stream"))
            .unwrap_or(false);
        if self.options.stream && is_sse {
            read_sse(resp.bytes_stream(), model, sink)
                .await
                .map_err(Failure::new)
        } else {
            let text = resp
                .text()
                .await
                .map_err(|e| Failure::new(transport_error(&e)))?;
            let v: Value = serde_json::from_str(&text).map_err(|e| {
                Failure::new(LlmError::Parse(format!("invalid JSON response: {e}")))
            })?;
            parse_message_json(&v, model).map_err(Failure::new)
        }
    }
}

#[async_trait]
impl LlmProvider for AnthropicProvider {
    fn id(&self) -> &str {
        "anthropic"
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            native_tools: true,
            images: true,
            streaming: self.options.stream,
        }
    }

    async fn complete(
        &self,
        request: LlmRequest,
        on_event: Option<StreamSink<'_>>,
    ) -> Result<LlmResponse, LlmError> {
        let body = self.build_body(&request);
        let mut attempt = 0u32;
        loop {
            match self.send_once(&body, &request.model, on_event).await {
                Ok(r) => return Ok(r),
                Err(f) if f.err.is_retryable() && attempt < self.retry.max_retries => {
                    let delay = self.retry.delay(attempt, f.retry_after);
                    tracing::warn!(error = %f.err, attempt = attempt + 1, delay_ms = delay.as_millis() as u64, "anthropic: retrying");
                    tokio::time::sleep(delay).await;
                    attempt += 1;
                }
                Err(f) => return Err(f.err),
            }
        }
    }
}

/// Whether `model` accepts `thinking: {type: "adaptive"}`.
pub fn supports_adaptive(model: &str) -> bool {
    ADAPTIVE_PREFIXES.iter().any(|p| model.starts_with(p))
}

// ---------------------------------------------------------------------------------------------
// request conversion

fn convert_messages(messages: &[Message], keep_fallback_blocks: bool) -> Vec<Value> {
    let mut out = Vec::with_capacity(messages.len());
    for m in messages {
        let mut results = Vec::new();
        let mut others = Vec::new();
        for b in &m.content {
            let is_result = matches!(b, ContentBlock::ToolResult { .. });
            if let Some(v) = convert_block(b, keep_fallback_blocks) {
                // tool_result blocks must lead a user message
                if is_result && m.role == Role::User {
                    results.push(v)
                } else {
                    others.push(v)
                }
            }
        }
        results.extend(others);
        if results.is_empty() {
            continue;
        }
        let role = match m.role {
            Role::User => "user",
            Role::Assistant => "assistant",
        };
        out.push(json!({"role": role, "content": results}));
    }
    out
}

fn image_block(media_type: &str, data: &str) -> Value {
    json!({"type": "image", "source": {"type": "base64", "media_type": media_type, "data": data}})
}

fn convert_block(b: &ContentBlock, keep_fallback_blocks: bool) -> Option<Value> {
    match b {
        ContentBlock::Text { text } if text.is_empty() => None,
        ContentBlock::Text { text } => Some(json!({"type": "text", "text": text})),
        ContentBlock::Image { media_type, data } => Some(image_block(media_type, data)),
        ContentBlock::ToolUse { id, name, input } => {
            let input = match input {
                Value::Object(_) => input.clone(),
                Value::Null => json!({}),
                other => json!({"value": other}),
            };
            Some(json!({"type": "tool_use", "id": id, "name": name, "input": input}))
        }
        ContentBlock::ToolResult {
            tool_use_id,
            content,
            is_error,
        } => {
            let parts: Vec<Value> = content
                .iter()
                .filter_map(|c| match c {
                    ToolResultContent::Text { text } if text.is_empty() => None,
                    ToolResultContent::Text { text } => Some(json!({"type": "text", "text": text})),
                    ToolResultContent::Image { media_type, data } => {
                        Some(image_block(media_type, data))
                    }
                })
                .collect();
            let mut v = json!({"type": "tool_result", "tool_use_id": tool_use_id});
            if !parts.is_empty() {
                v["content"] = Value::Array(parts);
            }
            if *is_error {
                v["is_error"] = json!(true);
            }
            Some(v)
        }
        ContentBlock::Opaque { provider, raw } if provider == "anthropic" => {
            if !keep_fallback_blocks && raw.get("type").and_then(Value::as_str) == Some("fallback")
            {
                return None;
            }
            Some(raw.clone())
        }
        ContentBlock::Opaque { .. } => None,
    }
}

// ---------------------------------------------------------------------------------------------
// response parsing

fn map_stop_reason(s: Option<&str>) -> StopReason {
    match s {
        Some("end_turn") | None => StopReason::EndTurn,
        Some("tool_use") => StopReason::ToolUse,
        Some("max_tokens") => StopReason::MaxTokens,
        Some("stop_sequence") => StopReason::StopSequence,
        Some("refusal") => StopReason::Refusal,
        Some(other) => StopReason::Other(other.to_string()),
    }
}

fn apply_usage(u: &mut Usage, v: &Value) {
    let get = |k: &str| v.get(k).and_then(Value::as_u64);
    if let Some(n) = get("input_tokens") {
        u.input_tokens = n;
    }
    if let Some(n) = get("output_tokens") {
        u.output_tokens = n;
    }
    if let Some(n) = get("cache_read_input_tokens") {
        u.cache_read_tokens = n;
    }
    if let Some(n) = get("cache_creation_input_tokens") {
        u.cache_write_tokens = n;
    }
}

fn opaque_type(b: &ContentBlock) -> Option<&str> {
    match b {
        ContentBlock::Opaque { raw, .. } => raw.get("type").and_then(Value::as_str),
        _ => None,
    }
}

/// Apply the fallback-boundary and refusal rules (see module docs).
fn finalize_content(mut blocks: Vec<ContentBlock>, stop: &StopReason) -> Vec<ContentBlock> {
    if let Some(boundary) = blocks
        .iter()
        .rposition(|b| opaque_type(b) == Some("fallback"))
    {
        blocks = blocks
            .into_iter()
            .enumerate()
            .filter(|(i, b)| {
                *i >= boundary
                    || !(matches!(b, ContentBlock::ToolUse { .. })
                        || matches!(opaque_type(b), Some("thinking" | "redacted_thinking")))
            })
            .map(|(_, b)| b)
            .collect();
    }
    if *stop == StopReason::Refusal {
        blocks.retain(|b| !matches!(b, ContentBlock::ToolUse { .. }));
    }
    blocks
}

fn finish_response(
    content: Vec<ContentBlock>,
    stop: StopReason,
    mut usage: Usage,
    model: String,
) -> LlmResponse {
    let content = finalize_content(content, &stop);
    usage.llm_calls = 1;
    usage.cost_usd = pricing::estimate_cost(&model, &usage);
    LlmResponse {
        content,
        stop_reason: stop,
        usage,
        model,
        raw: None,
    }
}

/// Parse a non-streaming Messages API response body.
pub fn parse_message_json(v: &Value, request_model: &str) -> Result<LlmResponse, LlmError> {
    if v.get("type").and_then(Value::as_str) == Some("error") {
        let e = &v["error"];
        return Err(error_from_api_type(
            e.get("type").and_then(Value::as_str).unwrap_or("api_error"),
            e.get("message").and_then(Value::as_str).unwrap_or(""),
        ));
    }
    let blocks = v
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| LlmError::Parse("response has no `content` array".into()))?;
    let mut content = Vec::with_capacity(blocks.len());
    for b in blocks {
        match b.get("type").and_then(Value::as_str) {
            Some("text") => {
                let t = b.get("text").and_then(Value::as_str).unwrap_or("");
                if !t.is_empty() {
                    content.push(ContentBlock::text(t));
                }
            }
            Some("tool_use") => content.push(ContentBlock::ToolUse {
                id: b
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                name: b
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                input: b.get("input").cloned().unwrap_or_else(|| json!({})),
            }),
            _ => content.push(ContentBlock::Opaque {
                provider: "anthropic".into(),
                raw: b.clone(),
            }),
        }
    }
    let stop = map_stop_reason(v.get("stop_reason").and_then(Value::as_str));
    let mut usage = Usage::default();
    if let Some(u) = v.get("usage") {
        apply_usage(&mut usage, u);
    }
    let model = v
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or(request_model)
        .to_string();
    Ok(finish_response(content, stop, usage, model))
}

/// Per-index state of a streamed content block.
enum StreamBlock {
    Text(String),
    ToolUse {
        id: String,
        name: String,
        json: String,
        initial: Value,
    },
    /// thinking / redacted_thinking / fallback / anything else, replayed verbatim.
    Raw {
        value: Value,
        thinking: Option<String>,
        signature: Option<String>,
    },
}

/// SSE accumulator for one streamed message.
pub(crate) struct StreamState {
    model: String,
    blocks: BTreeMap<u64, StreamBlock>,
    usage: Usage,
    stop_reason: Option<String>,
    done: bool,
}

impl StreamState {
    pub(crate) fn new(model: &str) -> Self {
        StreamState {
            model: model.to_string(),
            blocks: BTreeMap::new(),
            usage: Usage::default(),
            stop_reason: None,
            done: false,
        }
    }

    /// Handle one SSE `data:` payload.
    pub(crate) fn handle(
        &mut self,
        data: &str,
        sink: Option<StreamSink<'_>>,
    ) -> Result<(), LlmError> {
        let v: Value = serde_json::from_str(data)
            .map_err(|e| LlmError::Parse(format!("invalid SSE payload ({e}): {data}")))?;
        let emit = |ev: StreamEvent| {
            if let Some(s) = sink {
                s(ev)
            }
        };
        let index = v.get("index").and_then(Value::as_u64).unwrap_or(0);
        match v.get("type").and_then(Value::as_str).unwrap_or("") {
            "message_start" => {
                let msg = &v["message"];
                if let Some(m) = msg.get("model").and_then(Value::as_str) {
                    self.model = m.to_string();
                }
                if let Some(u) = msg.get("usage") {
                    apply_usage(&mut self.usage, u);
                }
            }
            "content_block_start" => {
                let cb = v.get("content_block").cloned().unwrap_or_else(|| json!({}));
                let block = match cb.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        let t = cb
                            .get("text")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        if !t.is_empty() {
                            emit(StreamEvent::TextDelta(t.clone()));
                        }
                        StreamBlock::Text(t)
                    }
                    Some("tool_use") => {
                        let id = cb
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        let name = cb
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string();
                        emit(StreamEvent::ToolUseStart {
                            id: id.clone(),
                            name: name.clone(),
                        });
                        let initial = cb.get("input").cloned().unwrap_or_else(|| json!({}));
                        StreamBlock::ToolUse {
                            id,
                            name,
                            json: String::new(),
                            initial,
                        }
                    }
                    Some("thinking") => {
                        let t = cb
                            .get("thinking")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        if !t.is_empty() {
                            emit(StreamEvent::ThinkingDelta(t.clone()));
                        }
                        let sig = cb
                            .get("signature")
                            .and_then(Value::as_str)
                            .map(str::to_string);
                        StreamBlock::Raw {
                            value: cb,
                            thinking: Some(t),
                            signature: sig,
                        }
                    }
                    _ => StreamBlock::Raw {
                        value: cb,
                        thinking: None,
                        signature: None,
                    },
                };
                self.blocks.insert(index, block);
            }
            "content_block_delta" => {
                let delta = &v["delta"];
                let block = self.blocks.get_mut(&index);
                match (delta.get("type").and_then(Value::as_str), block) {
                    (Some("text_delta"), Some(StreamBlock::Text(buf))) => {
                        let t = delta.get("text").and_then(Value::as_str).unwrap_or("");
                        buf.push_str(t);
                        if !t.is_empty() {
                            emit(StreamEvent::TextDelta(t.to_string()));
                        }
                    }
                    (Some("thinking_delta"), Some(StreamBlock::Raw { thinking, .. })) => {
                        let t = delta.get("thinking").and_then(Value::as_str).unwrap_or("");
                        thinking.get_or_insert_with(String::new).push_str(t);
                        if !t.is_empty() {
                            emit(StreamEvent::ThinkingDelta(t.to_string()));
                        }
                    }
                    (Some("signature_delta"), Some(StreamBlock::Raw { signature, .. })) => {
                        let s = delta.get("signature").and_then(Value::as_str).unwrap_or("");
                        signature.get_or_insert_with(String::new).push_str(s);
                    }
                    (Some("input_json_delta"), Some(StreamBlock::ToolUse { json, .. })) => {
                        json.push_str(
                            delta
                                .get("partial_json")
                                .and_then(Value::as_str)
                                .unwrap_or(""),
                        );
                    }
                    (Some(ty), None) => {
                        tracing::debug!(
                            index,
                            delta = ty,
                            "anthropic: delta for unknown block ignored"
                        );
                    }
                    _ => {} // citations_delta and future delta types
                }
            }
            "message_delta" => {
                if let Some(s) = v.pointer("/delta/stop_reason").and_then(Value::as_str) {
                    self.stop_reason = Some(s.to_string());
                }
                if let Some(u) = v.get("usage") {
                    apply_usage(&mut self.usage, u);
                }
            }
            "message_stop" => self.done = true,
            "error" => {
                let e = &v["error"];
                return Err(error_from_api_type(
                    e.get("type").and_then(Value::as_str).unwrap_or("api_error"),
                    e.get("message").and_then(Value::as_str).unwrap_or(""),
                ));
            }
            _ => {} // ping, content_block_stop, unknown events
        }
        Ok(())
    }

    pub(crate) fn finish(self) -> Result<LlmResponse, LlmError> {
        if !self.done && self.stop_reason.is_none() {
            return Err(LlmError::Transport(
                "stream ended before message_stop".into(),
            ));
        }
        let mut content = Vec::with_capacity(self.blocks.len());
        for (_, b) in self.blocks {
            match b {
                StreamBlock::Text(t) if t.is_empty() => {}
                StreamBlock::Text(t) => content.push(ContentBlock::Text { text: t }),
                StreamBlock::ToolUse {
                    id,
                    name,
                    json,
                    initial,
                } => content.push(ContentBlock::ToolUse {
                    id,
                    name,
                    input: parse_tool_json(&json, initial),
                }),
                StreamBlock::Raw {
                    mut value,
                    thinking,
                    signature,
                } => {
                    if let Some(t) = thinking {
                        value["thinking"] = json!(t);
                    }
                    if let Some(s) = signature {
                        value["signature"] = json!(s);
                    }
                    content.push(ContentBlock::Opaque {
                        provider: "anthropic".into(),
                        raw: value,
                    });
                }
            }
        }
        let stop = map_stop_reason(self.stop_reason.as_deref());
        Ok(finish_response(content, stop, self.usage, self.model))
    }
}

/// Strictly parse accumulated `input_json_delta` fragments.
///
/// Empty → the block's initial input (normally `{}`); a JSON object → itself; anything else
/// (invalid JSON, or valid JSON that is not an object) → `{"INVALID_JSON": "<raw>"}`.
pub fn parse_tool_json(buf: &str, initial: Value) -> Value {
    if buf.trim().is_empty() {
        return if initial.is_object() {
            initial
        } else {
            json!({})
        };
    }
    match serde_json::from_str::<Value>(buf) {
        Ok(v @ Value::Object(_)) => v,
        _ => invalid_json_input(buf),
    }
}

/// Consume an SSE byte stream into a response.
pub(crate) async fn read_sse<S, B, E>(
    stream: S,
    model: &str,
    sink: Option<StreamSink<'_>>,
) -> Result<LlmResponse, LlmError>
where
    S: futures::Stream<Item = Result<B, E>>,
    B: AsRef<[u8]>,
    E: std::fmt::Display,
{
    use eventsource_stream::Eventsource;
    let mut events = std::pin::pin!(stream.eventsource());
    let mut state = StreamState::new(model);
    while let Some(ev) = events.next().await {
        let ev = ev.map_err(|e| LlmError::Transport(format!("SSE stream error: {e}")))?;
        if ev.data.trim().is_empty() {
            continue;
        }
        state.handle(&ev.data, sink)?;
        if state.done {
            break;
        }
    }
    state.finish()
}

#[cfg(test)]
mod tests;
