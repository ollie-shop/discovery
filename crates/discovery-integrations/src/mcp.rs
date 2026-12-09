//! MCP client manager.
//!
//! Profiles declare MCP servers ([`McpServerConfig`]); [`McpManager::start`] launches them
//! concurrently (stdio child processes, or streamable HTTP when `url` is set), each with its
//! own startup timeout. A server that fails to start becomes a warning, never a fatal error.
//! [`McpManager::core_tools`] adapts a server's tools into `discovery_core::Tool`s named
//! `<server>__<tool>`, preserving the MCP description and input schema.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, anyhow, bail};
use async_trait::async_trait;
use discovery_core::tool::first_line;
use discovery_core::{Tool, ToolContent, ToolCtx, ToolError, ToolOutput, ToolSpec};
use rmcp::model::{CallToolRequestParams, CallToolResult, ContentBlock, ResourceContents};
use rmcp::service::RunningService;
use rmcp::{Peer, RoleClient, ServiceExt};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, BufReader};

use crate::template::expand_env;

fn default_timeout() -> u64 {
    60
}

/// One MCP server declared by a profile (or built in, like the Playwright browser backend).
///
/// `command`, `args`, `env` values, `url` and `headers` values support `${VAR}` and
/// `${VAR:-default}` expansion at start time, so secrets stay in the environment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpServerConfig {
    /// Short identifier, used as tool-name prefix (`<name>__<tool>`).
    pub name: String,
    /// Executable for the stdio transport (ignored when `url` is set).
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<PathBuf>,
    /// Glob patterns (`*`, `?`) over tool names to expose to agents. Empty = all tools.
    #[serde(default)]
    pub expose: Vec<String>,
    /// Agent roles allowed to use this server's tools (interpreted by the CLI/engine).
    #[serde(default)]
    pub roles: Vec<String>,
    /// Startup timeout, also used as the per-call timeout.
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
    /// Streamable HTTP endpoint. When set, the server is reached over HTTP instead of stdio.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Extra HTTP headers for the streamable HTTP transport (`Authorization` supported).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
}

impl McpServerConfig {
    /// A stdio server config with defaults.
    pub fn stdio(name: impl Into<String>, command: impl Into<String>, args: Vec<String>) -> Self {
        McpServerConfig {
            name: name.into(),
            command: command.into(),
            args,
            env: BTreeMap::new(),
            cwd: None,
            expose: vec![],
            roles: vec![],
            timeout_secs: default_timeout(),
            url: None,
            headers: BTreeMap::new(),
        }
    }

    /// Whether `tool` passes the `expose` globs. Patterns match the raw tool name; patterns
    /// containing `__` match the prefixed name (`<server>__<tool>`) instead.
    pub fn exposes(&self, tool: &str) -> bool {
        self.expose.is_empty()
            || self.expose.iter().any(|p| {
                if p.contains("__") {
                    glob_match(p, &format!("{}__{}", self.name, tool))
                } else {
                    glob_match(p, tool)
                }
            })
    }
}

/// Tool metadata as listed by a server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpToolInfo {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub description: String,
    pub input_schema: Value,
    /// From the server's `readOnlyHint` annotation (a hint, not a guarantee).
    pub read_only: bool,
}

/// A tool call result converted into harness content.
#[derive(Debug, Clone, PartialEq)]
pub struct McpCallResult {
    pub content: Vec<ToolContent>,
    pub structured: Option<Value>,
    pub is_error: bool,
}

impl McpCallResult {
    /// Concatenated text content (images omitted). Falls back to the structured JSON.
    pub fn text(&self) -> String {
        let text = self
            .content
            .iter()
            .filter_map(|c| match c {
                ToolContent::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        if let (true, Some(s)) = (text.is_empty(), &self.structured) {
            return serde_json::to_string_pretty(s).unwrap_or_default();
        }
        text
    }

    /// Base64 images contained in the result: `(media_type, data)`.
    pub fn images(&self) -> Vec<(String, String)> {
        self.content
            .iter()
            .filter_map(|c| match c {
                ToolContent::Image { media_type, data } => Some((media_type.clone(), data.clone())),
                _ => None,
            })
            .collect()
    }

    /// Convert into a `ToolOutput` (structured content is appended as JSON when there is no text).
    pub fn into_output(self) -> ToolOutput {
        let mut content = self.content;
        let has_text = content
            .iter()
            .any(|c| matches!(c, ToolContent::Text { .. }));
        if !has_text {
            let text = match &self.structured {
                Some(s) => serde_json::to_string_pretty(s).unwrap_or_default(),
                None if content.is_empty() => "(no content)".to_string(),
                None => String::new(),
            };
            if !text.is_empty() {
                content.insert(0, ToolContent::Text { text });
            }
        }
        let first_text = content
            .iter()
            .find_map(|c| match c {
                ToolContent::Text { text } => Some(first_line(text, 120)),
                _ => None,
            })
            .unwrap_or_default();
        let images = content
            .iter()
            .filter(|c| matches!(c, ToolContent::Image { .. }))
            .count();
        let summary = match (first_text.is_empty(), images) {
            (false, 0) => first_text,
            (false, n) => format!("{first_text} (+{n} image)"),
            (true, n) => format!("{n} image(s)"),
        };
        ToolOutput { content, summary }
    }
}

struct Server {
    config: McpServerConfig,
    peer: Peer<RoleClient>,
    service: tokio::sync::Mutex<Option<RunningService<RoleClient, ()>>>,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
}

struct Inner {
    servers: BTreeMap<String, Arc<Server>>,
    warnings: Vec<String>,
}

/// Running MCP servers. Cheap to clone (Arc inside).
#[derive(Clone)]
pub struct McpManager {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for McpManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpManager")
            .field("servers", &self.servers())
            .field("warnings", &self.inner.warnings)
            .finish()
    }
}

impl McpManager {
    /// A manager with no servers.
    pub fn empty() -> Self {
        McpManager {
            inner: Arc::new(Inner {
                servers: BTreeMap::new(),
                warnings: vec![],
            }),
        }
    }

    /// Start all servers concurrently. Failures (spawn errors, handshake errors, timeouts,
    /// duplicate names) become [`warnings`](Self::warnings); this only fails on nothing.
    pub async fn start(configs: &[McpServerConfig]) -> anyhow::Result<Self> {
        let mut warnings = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        let mut unique = Vec::new();
        for c in configs {
            if !seen.insert(c.name.clone()) {
                warnings.push(format!(
                    "mcp server `{}` declared twice; keeping the first",
                    c.name
                ));
                continue;
            }
            unique.push(c.clone());
        }
        let results = futures::future::join_all(unique.iter().map(start_server)).await;
        let mut servers = BTreeMap::new();
        for (cfg, res) in unique.into_iter().zip(results) {
            match res {
                Ok(server) => {
                    servers.insert(cfg.name.clone(), Arc::new(server));
                }
                Err(e) => {
                    let msg = format!("mcp server `{}` failed to start: {e:#}", cfg.name);
                    tracing::warn!("{msg}");
                    warnings.push(msg);
                }
            }
        }
        Ok(McpManager {
            inner: Arc::new(Inner { servers, warnings }),
        })
    }

    /// Start exactly one server; unlike [`start`](Self::start), failure is an error.
    pub async fn connect(config: &McpServerConfig) -> anyhow::Result<Self> {
        let server = start_server(config)
            .await
            .with_context(|| format!("mcp server `{}`", config.name))?;
        let mut servers = BTreeMap::new();
        servers.insert(config.name.clone(), Arc::new(server));
        Ok(McpManager {
            inner: Arc::new(Inner {
                servers,
                warnings: vec![],
            }),
        })
    }

    /// Names of the servers that started.
    pub fn servers(&self) -> Vec<String> {
        self.inner.servers.keys().cloned().collect()
    }

    pub fn is_running(&self, server: &str) -> bool {
        self.inner.servers.contains_key(server)
    }

    /// Startup warnings (servers that failed to start).
    pub fn warnings(&self) -> Vec<String> {
        self.inner.warnings.clone()
    }

    pub fn config(&self, server: &str) -> Option<McpServerConfig> {
        self.inner.servers.get(server).map(|s| s.config.clone())
    }

    /// Last stderr lines of a stdio server (diagnostics; may contain server logs).
    pub fn stderr_tail(&self, server: &str) -> Vec<String> {
        self.inner
            .servers
            .get(server)
            .map(|s| {
                s.stderr_tail
                    .lock()
                    .map(|t| t.iter().cloned().collect())
                    .unwrap_or_default()
            })
            .unwrap_or_default()
    }

    fn server(&self, name: &str) -> anyhow::Result<&Arc<Server>> {
        self.inner
            .servers
            .get(name)
            .ok_or_else(|| anyhow!("mcp server `{name}` is not running"))
    }

    /// All tools of a server (every page), unfiltered.
    pub async fn list_tools(&self, server: &str) -> anyhow::Result<Vec<McpToolInfo>> {
        let s = self.server(server)?;
        let tools = tokio::time::timeout(
            Duration::from_secs(s.config.timeout_secs.max(1)),
            s.peer.list_all_tools(),
        )
        .await
        .map_err(|_| anyhow!("tools/list timed out"))?
        .map_err(|e| anyhow!("tools/list failed: {e}"))?;
        Ok(tools
            .into_iter()
            .map(|t| McpToolInfo {
                name: t.name.to_string(),
                title: t.title.clone(),
                description: t.description.as_deref().unwrap_or_default().to_string(),
                input_schema: Value::Object((*t.input_schema).clone()),
                read_only: t
                    .annotations
                    .as_ref()
                    .and_then(|a| a.read_only_hint)
                    .unwrap_or(false),
            })
            .collect())
    }

    /// Call a tool. `args` must be a JSON object (or null for no arguments).
    pub async fn call(
        &self,
        server: &str,
        tool: &str,
        args: Value,
    ) -> anyhow::Result<McpCallResult> {
        let timeout = self.server(server)?.config.timeout_secs;
        self.call_with_timeout(server, tool, args, Duration::from_secs(timeout.max(1)))
            .await
    }

    /// Like [`call`](Self::call) with an explicit timeout.
    pub async fn call_with_timeout(
        &self,
        server: &str,
        tool: &str,
        args: Value,
        timeout: Duration,
    ) -> anyhow::Result<McpCallResult> {
        let s = self.server(server)?;
        let mut params = CallToolRequestParams::new(tool.to_string());
        match args {
            Value::Object(map) => params = params.with_arguments(map),
            Value::Null => {}
            other => bail!(
                "tool arguments must be a JSON object, got {}",
                type_name(&other)
            ),
        }
        let result = tokio::time::timeout(timeout, s.peer.call_tool(params))
            .await
            .map_err(|_| anyhow!("`{tool}` timed out after {}s", timeout.as_secs()))?
            .map_err(|e| anyhow!("`{tool}` failed: {e}"))?;
        Ok(convert_result(result))
    }

    /// Adapt a server's tools into harness tools named `<server>__<tool>`, filtered by the
    /// server's `expose` globs. Description and input schema are preserved.
    pub async fn core_tools(
        &self,
        server: &str,
        category: &str,
    ) -> anyhow::Result<Vec<Arc<dyn Tool>>> {
        let cfg = self.server(server)?.config.clone();
        let tools = self.list_tools(server).await?;
        Ok(tools
            .into_iter()
            .filter(|t| cfg.exposes(&t.name))
            .map(|t| {
                let mut schema = t.input_schema.clone();
                if let Value::Object(map) = &mut schema {
                    map.entry("type")
                        .or_insert_with(|| Value::String("object".into()));
                }
                let description = if !t.description.trim().is_empty() {
                    t.description.clone()
                } else if let Some(title) = &t.title {
                    title.clone()
                } else {
                    format!("Tool `{}` from MCP server `{}`.", t.name, server)
                };
                Arc::new(McpTool {
                    manager: self.clone(),
                    server: server.to_string(),
                    tool: t.name.clone(),
                    spec: ToolSpec {
                        name: tool_name(server, &t.name),
                        description,
                        input_schema: schema,
                        read_only: t.read_only,
                        category: category.to_string(),
                    },
                }) as Arc<dyn Tool>
            })
            .collect())
    }

    /// Gracefully stop every server (close stdin → wait → SIGTERM → kill).
    pub async fn shutdown(&self) {
        let futs = self.inner.servers.values().map(|s| async move {
            let svc = s.service.lock().await.take();
            if let Some(svc) = svc {
                match tokio::time::timeout(Duration::from_secs(10), svc.cancel()).await {
                    Ok(_) => tracing::debug!(server = %s.config.name, "mcp server stopped"),
                    Err(_) => {
                        tracing::warn!(server = %s.config.name, "mcp server did not stop in time")
                    }
                }
            }
        });
        futures::future::join_all(futs).await;
    }
}

/// `<server>__<tool>`, restricted to `[A-Za-z0-9_-]` and 64 chars (provider limits).
pub fn tool_name(server: &str, tool: &str) -> String {
    let raw = format!("{server}__{tool}");
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect()
}

struct McpTool {
    manager: McpManager,
    server: String,
    tool: String,
    spec: ToolSpec,
}

#[async_trait]
impl Tool for McpTool {
    fn spec(&self) -> ToolSpec {
        self.spec.clone()
    }

    async fn call(&self, ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
        let input = if input.is_null() {
            Value::Object(Default::default())
        } else {
            input
        };
        if !input.is_object() {
            return Err(ToolError::invalid("input must be a JSON object"));
        }
        let res = tokio::select! {
            r = self.manager.call(&self.server, &self.tool, input) => r,
            _ = ctx.run.cancel.cancelled() => return Err(ToolError::Cancelled),
        }
        .map_err(|e| ToolError::Failed(format!("{e:#}")))?;
        if res.is_error {
            let text = res.text();
            return Err(ToolError::Failed(if text.trim().is_empty() {
                format!("`{}` reported an error", self.tool)
            } else {
                text
            }));
        }
        Ok(res.into_output())
    }
}

/// Convert MCP content into harness content.
pub fn convert_result(result: CallToolResult) -> McpCallResult {
    let content = result.content.iter().map(convert_block).collect();
    McpCallResult {
        content,
        structured: result.structured_content,
        is_error: result.is_error.unwrap_or(false),
    }
}

fn convert_block(block: &ContentBlock) -> ToolContent {
    match block {
        ContentBlock::Text(t) => ToolContent::Text {
            text: t.text.clone(),
        },
        ContentBlock::Image(i) => ToolContent::Image {
            media_type: i.mime_type.clone(),
            data: i.data.clone(),
        },
        ContentBlock::Audio(a) => ToolContent::Text {
            text: format!(
                "[audio content omitted: {} ({} base64 chars)]",
                a.mime_type,
                a.data.len()
            ),
        },
        ContentBlock::Resource(r) => match &r.resource {
            ResourceContents::TextResourceContents { uri, text, .. } => ToolContent::Text {
                text: format!("[resource {uri}]\n{text}"),
            },
            ResourceContents::BlobResourceContents {
                uri,
                mime_type,
                blob,
                ..
            } => match mime_type.as_deref() {
                Some(m) if m.starts_with("image/") => ToolContent::Image {
                    media_type: m.to_string(),
                    data: blob.clone(),
                },
                m => ToolContent::Text {
                    text: format!(
                        "[binary resource {uri} omitted: {} ({} base64 chars)]",
                        m.unwrap_or("application/octet-stream"),
                        blob.len()
                    ),
                },
            },
            _ => ToolContent::Text {
                text: "[unsupported resource content omitted]".into(),
            },
        },
        ContentBlock::ResourceLink(l) => ToolContent::Text {
            text: format!(
                "[resource link] {} <{}>{}",
                l.name,
                l.uri,
                l.description
                    .as_deref()
                    .map(|d| format!(" — {d}"))
                    .unwrap_or_default()
            ),
        },
        _ => ToolContent::Text {
            text: "[unsupported content omitted]".into(),
        },
    }
}

fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// Minimal glob: `*` (any run, including empty) and `?` (one char).
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (None::<usize>, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

async fn start_server(cfg: &McpServerConfig) -> anyhow::Result<Server> {
    let timeout = Duration::from_secs(cfg.timeout_secs.max(1));
    match tokio::time::timeout(timeout, start_server_inner(cfg)).await {
        Ok(r) => r,
        Err(_) => bail!("startup timed out after {}s", timeout.as_secs()),
    }
}

async fn start_server_inner(cfg: &McpServerConfig) -> anyhow::Result<Server> {
    let tail = Arc::new(Mutex::new(VecDeque::with_capacity(32)));
    let service = if let Some(url) = &cfg.url {
        start_http(cfg, url).await?
    } else {
        start_stdio(cfg, tail.clone()).await?
    };
    let peer = service.peer().clone();
    Ok(Server {
        config: cfg.clone(),
        peer,
        service: tokio::sync::Mutex::new(Some(service)),
        stderr_tail: tail,
    })
}

async fn start_stdio(
    cfg: &McpServerConfig,
    tail: Arc<Mutex<VecDeque<String>>>,
) -> anyhow::Result<RunningService<RoleClient, ()>> {
    if cfg.command.trim().is_empty() {
        bail!("no `command` (and no `url`) configured");
    }
    let command = expand_env(&cfg.command)?;
    let program =
        which::which(&command).with_context(|| format!("`{command}` not found on PATH"))?;
    let mut cmd = tokio::process::Command::new(program);
    for a in &cfg.args {
        cmd.arg(expand_env(a)?);
    }
    for (k, v) in &cfg.env {
        cmd.env(k, expand_env(v).with_context(|| format!("env `{k}`"))?);
    }
    if let Some(dir) = &cfg.cwd {
        cmd.current_dir(dir);
    }

    #[cfg(unix)]
    let wrapped = {
        let mut w = process_wrap::tokio::CommandWrap::from(cmd);
        // New process group: shutdown signals reach `npx` *and* the node/browser it spawns.
        w.wrap(process_wrap::tokio::ProcessGroup::leader());
        w
    };
    #[cfg(not(unix))]
    let wrapped = cmd;

    let (transport, stderr) = rmcp::transport::TokioChildProcess::builder(wrapped)
        .stderr(Stdio::piped())
        .spawn()
        .context("spawning server process")?;

    if let Some(stderr) = stderr {
        let name = cfg.name.clone();
        let tail = tail.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                tracing::debug!(server = %name, "{line}");
                if let Ok(mut t) = tail.lock() {
                    if t.len() >= 30 {
                        t.pop_front();
                    }
                    t.push_back(line);
                }
            }
        });
    }

    match ().serve(transport).await {
        Ok(svc) => Ok(svc),
        Err(e) => {
            // Give the stderr reader a moment so the error carries the server's last words.
            tokio::time::sleep(Duration::from_millis(100)).await;
            let last: Vec<String> = tail
                .lock()
                .map(|t| t.iter().rev().take(5).rev().cloned().collect())
                .unwrap_or_default();
            if last.is_empty() {
                Err(anyhow!("handshake failed: {e}"))
            } else {
                Err(anyhow!(
                    "handshake failed: {e}; stderr: {}",
                    last.join(" | ")
                ))
            }
        }
    }
}

async fn start_http(
    cfg: &McpServerConfig,
    url: &str,
) -> anyhow::Result<RunningService<RoleClient, ()>> {
    use reqwest::header::{HeaderName, HeaderValue};
    use rmcp::transport::StreamableHttpClientTransport;
    use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;

    let mut config = StreamableHttpClientTransportConfig::with_uri(expand_env(url)?);
    let mut custom = std::collections::HashMap::new();
    for (k, v) in &cfg.headers {
        let value = expand_env(v).with_context(|| format!("header `{k}`"))?;
        if k.eq_ignore_ascii_case("authorization") {
            let token = value.strip_prefix("Bearer ").unwrap_or(&value).to_string();
            config = config.auth_header(token);
            continue;
        }
        let name = HeaderName::from_bytes(k.as_bytes())
            .with_context(|| format!("invalid header name `{k}`"))?;
        let value = HeaderValue::from_str(&value)
            .with_context(|| format!("invalid value for header `{k}`"))?;
        custom.insert(name, value);
    }
    if !custom.is_empty() {
        config = config.custom_headers(custom);
    }
    let transport = StreamableHttpClientTransport::from_config(config);
    ().serve(transport)
        .await
        .map_err(|e| anyhow!("handshake failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        assert!(glob_match("*", "anything"));
        assert!(glob_match("browser_*", "browser_click"));
        assert!(!glob_match("browser_*", "data_query"));
        assert!(glob_match("get_?", "get_x"));
        assert!(!glob_match("get_?", "get_xy"));
        assert!(glob_match("*_query*", "run_query_now"));
        assert!(glob_match("", ""));
        assert!(!glob_match("", "x"));
    }

    #[test]
    fn expose_filters_and_names() {
        let mut cfg = McpServerConfig::stdio("posthog", "x", vec![]);
        assert!(cfg.exposes("anything"));
        cfg.expose = vec!["query_*".into(), "posthog__insight_get".into()];
        assert!(cfg.exposes("query_run"));
        assert!(cfg.exposes("insight_get"));
        assert!(!cfg.exposes("delete_everything"));
        assert_eq!(tool_name("my.server", "do thing"), "my_server__do_thing");
        assert_eq!(tool_name("s", &"x".repeat(100)).len(), 64);
    }

    #[test]
    fn config_deserializes_with_defaults() {
        let cfg: McpServerConfig =
            serde_json::from_value(serde_json::json!({"name": "a", "command": "npx"})).unwrap();
        assert_eq!(cfg.timeout_secs, 60);
        assert!(cfg.expose.is_empty() && cfg.url.is_none());
    }

    #[test]
    fn converts_content_blocks() {
        let res: CallToolResult = serde_json::from_value(serde_json::json!({
            "content": [
                {"type": "text", "text": "hello"},
                {"type": "image", "data": "aGk=", "mimeType": "image/png"},
                {"type": "resource", "resource": {"uri": "file:///a.txt", "text": "body"}},
                {"type": "resource", "resource": {"uri": "file:///b.bin", "blob": "AAA=", "mimeType": "application/pdf"}},
                {"type": "resource_link", "uri": "file:///c", "name": "c"}
            ],
            "isError": false
        }))
        .unwrap();
        let out = convert_result(res);
        assert!(!out.is_error);
        assert_eq!(out.content.len(), 5);
        assert_eq!(
            out.images(),
            vec![("image/png".to_string(), "aGk=".to_string())]
        );
        let text = out.text();
        assert!(text.contains("hello") && text.contains("[resource file:///a.txt]\nbody"));
        assert!(text.contains("binary resource file:///b.bin omitted"));
        assert!(text.contains("[resource link] c <file:///c>"));
        let output = out.into_output();
        assert_eq!(output.summary, "hello (+1 image)");
    }

    #[test]
    fn structured_only_results_render_as_json() {
        let res: CallToolResult =
            serde_json::from_value(serde_json::json!({"structuredContent": {"a": 1}})).unwrap();
        let out = convert_result(res);
        assert!(out.text().contains("\"a\": 1"));
        assert!(out.into_output().text_content().contains("\"a\": 1"));
    }

    #[tokio::test]
    async fn failed_servers_become_warnings() {
        let bad = McpServerConfig::stdio("bad", "definitely-not-a-real-binary-xyz", vec![]);
        // A process that never answers the handshake. Windows has no `sleep`; there the test also
        // waits for the process to exit, so keep it short.
        #[cfg(not(windows))]
        let mut slow = McpServerConfig::stdio("slow", "sleep", vec!["30".into()]);
        #[cfg(windows)]
        let mut slow = McpServerConfig::stdio(
            "slow",
            "powershell",
            vec![
                "-NoProfile".into(),
                "-Command".into(),
                "Start-Sleep 5".into(),
            ],
        );
        slow.timeout_secs = 1;
        let mgr = McpManager::start(&[bad.clone(), slow, bad]).await.unwrap();
        assert!(mgr.servers().is_empty());
        let w = mgr.warnings();
        assert_eq!(w.len(), 3, "{w:?}");
        assert!(w.iter().any(|m| m.contains("declared twice")));
        assert!(w.iter().any(|m| m.contains("timed out")));
        assert!(mgr.call("bad", "x", Value::Null).await.is_err());
        assert!(
            McpManager::connect(&McpServerConfig::stdio(
                "bad",
                "definitely-not-a-real-binary-xyz",
                vec![]
            ))
            .await
            .is_err()
        );
        mgr.shutdown().await;
    }
}
