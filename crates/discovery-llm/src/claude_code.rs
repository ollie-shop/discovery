//! `claude-code` provider: runs the locally installed Claude Code CLI headless
//! (`claude -p --output-format json`), so anyone with a Claude Code login can run discovery
//! without an API key.
//!
//! Each agent (`request.agent_id`) keeps one CLI process for its whole conversation
//! ([`session`]): it runs with `--input-format stream-json --output-format stream-json
//! --verbose`, the first call sends the conversation so far and every later call only the new
//! user turn, so the model keeps its earlier replies and the prompt cache instead of re-reading a
//! pasted transcript. When the history does not continue the session (or after an error, a
//! timeout, a refusal or a cancelled call) the process is closed and the next call starts a new
//! one. Calls without an agent id, with `DISCOVERY_CLAUDE_CODE_SESSIONS=0`, or made while every
//! session is busy run one process per call instead.
//!
//! Either way:
//! * the system prompt (+ the [`text_tools`] protocol section for `request.tools`) is written
//!   to a file passed with `--system-prompt-file`;
//! * the conversation is serialized with [`text_tools::render_transcript`] (a new turn with
//!   [`text_tools::render_message`]) and piped on **stdin** (never argv);
//! * the process runs in a fresh temporary directory (no project `CLAUDE.md` is picked up)
//!   with `--tools ""` (no built-in tools), `--strict-mcp-config` (no MCP servers),
//!   `--disable-slash-commands`, `--no-session-persistence`, `--max-turns 1` and
//!   `--setting-sources ""` (override with `DISCOVERY_CLAUDE_CODE_SETTING_SOURCES`, e.g.
//!   `user` if your auth depends on user settings such as `apiKeyHelper`).
//!   `--bare` is deliberately **not** used: it disables OAuth/keychain auth.
//! * The `result` text is parsed with the text tool protocol into `Text` / `ToolUse` blocks.
//! * A safety stop (`safety_stops > 0`, or a reply that opens by saying a safety classifier
//!   stopped it when the CLI does not report the count) is a [`StopReason::Refusal`]: the CLI
//!   already continued once after the stop, so the reply is not retried and its tool calls are
//!   dropped.
//! * [`LlmResponse::raw`] keeps a list of known fields of the CLI result and the names of the
//!   others (never the reply text, session ids, the login's expiry or denied tool calls), the
//!   wall-clock time of the call and `claude --version`.
//!
//! Images cannot be passed (`images: false`): the agent loop tells the model so instead of
//! sending them (ADR 0019), and any that still arrive are rendered as `[image omitted]`. Timeout: `timeout_secs`
//! from [`LlmConfig`] (`DISCOVERY_CLAUDE_CODE_TIMEOUT`, default 900s). Binary:
//! `DISCOVERY_CLAUDE_BIN` (default `claude` on `PATH`).

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use discovery_core::Usage;
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::sync::OnceCell;

use crate::config::LlmConfig;
use crate::http_util::truncate;
use crate::pricing;
use crate::text_tools;
use crate::types::{
    ContentBlock, LlmError, LlmProvider, LlmRequest, LlmResponse, ProviderCapabilities, StopReason,
    StreamSink,
};

mod session;

/// Claude Code CLI provider. See the module docs.
#[derive(Debug, Clone)]
pub struct ClaudeCodeProvider {
    bin: PathBuf,
    timeout: Duration,
    setting_sources: String,
    /// `claude --version`, read once (shared by clones); `None` when it could not be read.
    version: Arc<OnceCell<Option<String>>>,
    reuse_sessions: bool,
    sessions: session::Sessions,
}

impl ClaudeCodeProvider {
    /// Build from `cfg` (`timeout_secs`), `DISCOVERY_CLAUDE_BIN`,
    /// `DISCOVERY_CLAUDE_CODE_SETTING_SOURCES` and `DISCOVERY_CLAUDE_CODE_SESSIONS`.
    pub fn new(cfg: &LlmConfig) -> Self {
        let env = |k: &str| std::env::var(k).ok().map(|v| v.trim().to_string());
        ClaudeCodeProvider {
            bin: env("DISCOVERY_CLAUDE_BIN")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| "claude".into()),
            timeout: Duration::from_secs(cfg.timeout_secs.max(1)),
            setting_sources: env("DISCOVERY_CLAUDE_CODE_SETTING_SOURCES").unwrap_or_default(),
            version: Arc::default(),
            reuse_sessions: env("DISCOVERY_CLAUDE_CODE_SESSIONS").as_deref() != Some("0"),
            sessions: session::Sessions::default(),
        }
    }

    /// Keep one CLI process per agent (`true`, the default) or start one per call.
    pub fn with_sessions(mut self, on: bool) -> Self {
        self.reuse_sessions = on;
        self
    }

    fn spawn_error(&self, e: std::io::Error) -> LlmError {
        if e.kind() == std::io::ErrorKind::NotFound {
            LlmError::Config(format!(
                "Claude Code CLI `{}` not found: install it (https://claude.com/claude-code) or set DISCOVERY_CLAUDE_BIN",
                self.bin.display()
            ))
        } else {
            LlmError::Transport(format!("cannot start `{}`: {e}", self.bin.display()))
        }
    }

    /// Use a specific `claude` binary.
    pub fn with_binary(mut self, bin: impl Into<PathBuf>) -> Self {
        self.bin = bin.into();
        self.version = Arc::default();
        self
    }

    /// The CLI's `--version` line, read on the first call and kept for the run.
    async fn cli_version(&self) -> Option<String> {
        self.version
            .get_or_init(|| async {
                let run = tokio::process::Command::new(&self.bin)
                    .arg("--version")
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .kill_on_drop(true)
                    .output();
                match tokio::time::timeout(self.timeout.min(Duration::from_secs(20)), run).await {
                    Ok(Ok(o)) if o.status.success() => {
                        let v = String::from_utf8_lossy(&o.stdout).trim().to_string();
                        (!v.is_empty()).then_some(v)
                    }
                    _ => None,
                }
            })
            .await
            .clone()
    }

    /// Override the per-call timeout.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// System prompt sent to the CLI: `request.system` + the text tool protocol section.
    pub fn build_system_prompt(req: &LlmRequest) -> String {
        let tools = text_tools::render_tools_prompt(&req.tools);
        match (req.system.trim().is_empty(), tools.is_empty()) {
            (_, true) => req.system.clone(),
            (true, false) => tools,
            (false, false) => format!("{}\n\n{}", req.system.trim_end(), tools),
        }
    }

    /// CLI arguments (everything except the prompt, which goes on stdin).
    pub fn build_args(&self, req: &LlmRequest, system_file: &Path) -> Vec<String> {
        let mut args: Vec<String> = [
            "-p",
            "--output-format",
            "json",
            "--model",
            req.model.as_str(),
            "--max-turns",
            "1",
            "--tools",
            "",
            "--no-session-persistence",
            "--strict-mcp-config",
            "--disable-slash-commands",
            "--setting-sources",
            self.setting_sources.as_str(),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        args.push("--system-prompt-file".into());
        args.push(system_file.display().to_string());
        if let Some(e) = req.effort {
            args.push("--effort".into());
            args.push(e.as_str().into());
        }
        args
    }
}

#[async_trait]
impl LlmProvider for ClaudeCodeProvider {
    fn id(&self) -> &str {
        "claude-code"
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            native_tools: false,
            images: false,
            streaming: false,
        }
    }

    async fn complete(
        &self,
        request: LlmRequest,
        _on_event: Option<StreamSink<'_>>,
    ) -> Result<LlmResponse, LlmError> {
        if request.messages.is_empty() {
            return Err(LlmError::BadRequest(
                "claude-code: request has no messages".into(),
            ));
        }
        if self.reuse_sessions
            && !request.agent_id.is_empty()
            && let Some(res) = self.complete_in_session(&request).await
        {
            return res;
        }
        let dir = tempfile::Builder::new()
            .prefix("discovery-claude-code-")
            .tempdir()
            .map_err(|e| LlmError::Config(format!("cannot create temp dir: {e}")))?;
        let system_file = dir.path().join("system-prompt.md");
        tokio::fs::write(&system_file, Self::build_system_prompt(&request))
            .await
            .map_err(|e| LlmError::Config(format!("cannot write system prompt file: {e}")))?;
        let prompt = text_tools::render_transcript(&request.messages);

        let started = Instant::now();
        let mut child = tokio::process::Command::new(&self.bin)
            .args(self.build_args(&request, &system_file))
            .current_dir(dir.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| self.spawn_error(e))?;
        let stdin = child.stdin.take();
        let write = async move {
            if let Some(mut s) = stdin {
                // A write error means the CLI exited early; its output explains why.
                let _ = s.write_all(prompt.as_bytes()).await;
                let _ = s.shutdown().await;
            }
        };
        let run = async {
            let output = tokio::join!(write, child.wait_with_output()).1;
            (output, started.elapsed())
        };
        // The version lookup runs beside the call, and its own limit is never longer than the
        // call's, so the first call still ends within one timeout.
        let (cli_version, finished) =
            tokio::join!(self.cli_version(), tokio::time::timeout(self.timeout, run));
        let (output, elapsed) = match finished {
            Ok((Ok(o), elapsed)) => (o, elapsed),
            Ok((Err(e), _)) => {
                return Err(LlmError::Transport(format!("claude CLI failed: {e}")));
            }
            Err(_) => {
                return Err(LlmError::Unavailable(format!(
                    "claude CLI timed out after {}s",
                    self.timeout.as_secs()
                )));
            }
        };
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let next_id = text_tools::count_tool_uses(&request.messages) + 1;
        let mut resp = parse_cli_output(
            &stdout,
            &stderr,
            output.status.success(),
            &request.model,
            next_id,
        )?;
        add_call_details(&mut resp, elapsed, cli_version);
        Ok(resp)
    }
}

/// Find the `{"type":"result",...}` object in CLI stdout (whole output or last JSON line).
fn find_result(stdout: &str) -> Option<Value> {
    let is_result = |v: &Value| {
        v.get("type").and_then(Value::as_str) == Some("result") || v.get("result").is_some()
    };
    if let Ok(v) = serde_json::from_str::<Value>(stdout.trim())
        && is_result(&v)
    {
        return Some(v);
    }
    stdout
        .lines()
        .rev()
        .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
        .find(is_result)
}

fn looks_like_auth_failure(s: &str) -> bool {
    let s = s.to_ascii_lowercase();
    [
        "not logged in",
        "/login",
        "invalid api key",
        "authentication",
        "oauth token",
        "unauthorized",
        "credit balance",
    ]
    .iter()
    .any(|p| s.contains(p))
}

fn classify_error(status: Option<u64>, text: &str) -> LlmError {
    let msg = format!("claude CLI: {}", truncate(text.trim(), 600));
    match status {
        Some(401 | 403) => return LlmError::Auth(msg),
        Some(429) => return LlmError::RateLimited(msg),
        Some(500..=599) => return LlmError::Unavailable(msg),
        Some(400..=499) => return LlmError::BadRequest(msg),
        _ => {}
    }
    let lower = text.to_ascii_lowercase();
    if looks_like_auth_failure(text) {
        LlmError::Auth(msg)
    } else if ["rate limit", "usage limit", "429"]
        .iter()
        .any(|p| lower.contains(p))
    {
        LlmError::RateLimited(msg)
    } else if [
        "overloaded",
        "connection",
        "timed out",
        "timeout",
        "network",
        "econn",
    ]
    .iter()
    .any(|p| lower.contains(p))
    {
        LlmError::Unavailable(msg)
    } else {
        LlmError::BadRequest(msg)
    }
}

/// What the model writes after the CLI's own note on a safety stop ("Tell the person that an
/// automated safety check stopped the response"). Lowercase.
const SAFETY_STOP_TEXT: &str = "safety classifier stopped";

/// How far into the reply [`SAFETY_STOP_TEXT`] may start (in bytes) to count: the model opens
/// its answer to the note with it ("A safety classifier stopped my previous reply…"), while a
/// reply that only quotes the phrase, from a page for example, has it further in.
const SAFETY_STOP_WINDOW: usize = 32;

/// Did a safety stop happen during this call? When the API refuses, the CLI withholds the reply,
/// continues once with a note, and returns the model's answer to that note as a normal `end_turn`
/// result. It counts the stop in `safety_stops`; a CLI that does not report the count is judged
/// by how the model's answer opens.
fn safety_stopped(v: &Value, result: &str) -> bool {
    match v.get("safety_stops").and_then(Value::as_u64) {
        Some(n) => n > 0,
        None => result
            .trim_start()
            .to_lowercase()
            .find(SAFETY_STOP_TEXT)
            .is_some_and(|at| at <= SAFETY_STOP_WINDOW),
    }
}

/// Parse the CLI's `--output-format json` output into a response.
pub fn parse_cli_output(
    stdout: &str,
    stderr: &str,
    exit_ok: bool,
    request_model: &str,
    next_id: usize,
) -> Result<LlmResponse, LlmError> {
    let Some(v) = find_result(stdout) else {
        let detail = if stderr.trim().is_empty() {
            stdout
        } else {
            stderr
        };
        if exit_ok {
            return Err(LlmError::Parse(format!(
                "claude CLI printed no JSON result: {}",
                truncate(detail.trim(), 400)
            )));
        }
        return Err(classify_error(
            None,
            if detail.trim().is_empty() {
                "exited with an error and no output"
            } else {
                detail
            },
        ));
    };
    let result = v.get("result").and_then(Value::as_str).unwrap_or("");
    if v.get("is_error").and_then(Value::as_bool).unwrap_or(false) || !exit_ok {
        let status = v.get("api_error_status").and_then(Value::as_u64);
        let text = if result.trim().is_empty() {
            stderr
        } else {
            result
        };
        return Err(classify_error(status, text));
    }

    let mut content = text_tools::parse_tool_calls(result, next_id);
    let has_tools = content
        .iter()
        .any(|b| matches!(b, ContentBlock::ToolUse { .. }));
    let stop = match v.get("stop_reason").and_then(Value::as_str) {
        Some("refusal") => StopReason::Refusal,
        _ if safety_stopped(&v, result) => StopReason::Refusal,
        _ if has_tools => StopReason::ToolUse,
        Some("max_tokens") => StopReason::MaxTokens,
        _ => StopReason::EndTurn,
    };
    if stop == StopReason::Refusal {
        content.retain(|b| !matches!(b, ContentBlock::ToolUse { .. }));
    }

    let u = v.get("usage").cloned().unwrap_or(Value::Null);
    let n = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
    let mut usage = Usage {
        llm_calls: 1,
        input_tokens: n("input_tokens"),
        output_tokens: n("output_tokens"),
        cache_read_tokens: n("cache_read_input_tokens"),
        cache_write_tokens: n("cache_creation_input_tokens"),
        cost_usd: None,
    };
    let model = v
        .get("modelUsage")
        .and_then(Value::as_object)
        .and_then(|m| m.keys().next().cloned())
        .unwrap_or_else(|| request_model.to_string());
    usage.cost_usd = v
        .get("total_cost_usd")
        .and_then(Value::as_f64)
        .or_else(|| pricing::estimate_cost(&model, &usage));
    Ok(LlmResponse {
        content,
        stop_reason: stop,
        usage,
        model,
        raw: Some(cli_metadata(&v)),
    })
}

/// Fields of the CLI result kept in the transcript: how the call ended, its timing and its usage.
/// Anything else (the reply text, session ids, the login's expiry, denied tool calls, and any
/// field a later CLI adds) is dropped.
const KEPT_CLI_FIELDS: [&str; 13] = [
    "type",
    "subtype",
    "is_error",
    "stop_reason",
    "terminal_reason",
    "num_turns",
    "safety_stops",
    "duration_ms",
    "duration_api_ms",
    "ttft_ms",
    "total_cost_usd",
    "usage",
    "modelUsage",
];

/// `cli_result`: the [`KEPT_CLI_FIELDS`] of the CLI result. `cli_unknown_keys`: the names, never
/// the values, of the fields left out, so a field a new CLI adds (as `safety_stops` once was)
/// shows up in transcripts without its content.
fn cli_metadata(v: &Value) -> Value {
    let mut kept = serde_json::Map::new();
    let mut unknown: Vec<&str> = Vec::new();
    if let Some(o) = v.as_object() {
        for (k, x) in o {
            if KEPT_CLI_FIELDS.contains(&k.as_str()) {
                kept.insert(k.clone(), x.clone());
            } else {
                unknown.push(k);
            }
        }
    }
    unknown.sort_unstable();
    json!({ "cli_result": kept, "cli_unknown_keys": unknown })
}

/// Add what is measured on this side to a response's CLI metadata: the call's wall-clock time
/// (the CLI's `duration_ms` can leave time out) and `claude --version`.
fn add_call_details(resp: &mut LlmResponse, elapsed: Duration, cli_version: Option<String>) {
    if let Some(Value::Object(raw)) = resp.raw.as_mut() {
        let wall_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
        raw.insert("wall_ms".into(), json!(wall_ms));
        raw.insert("cli_version".into(), json!(cli_version));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Message, Role, ToolDef, ToolResultContent};
    use serde_json::json;

    const OK: &str = r#"{"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","result":"I will look.\n<tool_call>{\"name\": \"data_query\", \"input\": {\"sql\": \"select 1\"}}</tool_call>","total_cost_usd":0.0012,"usage":{"input_tokens":2,"cache_creation_input_tokens":658,"cache_read_input_tokens":10,"output_tokens":5},"modelUsage":{"claude-haiku-5-5":{"inputTokens":2}},"session_id":"x"}"#;

    fn req() -> LlmRequest {
        LlmRequest {
            model: "claude-haiku-5-5".into(),
            system: "You are terse.".into(),
            messages: vec![Message::user_text("hi")],
            tools: vec![ToolDef {
                name: "data_query".into(),
                description: "SQL".into(),
                input_schema: json!({"type":"object"}),
            }],
            max_tokens: 0,
            effort: Some(crate::Effort::Low),
            agent_id: String::new(),
        }
    }

    #[test]
    fn parses_success_with_tool_call() {
        let r = parse_cli_output(OK, "", true, "fallback", 4).unwrap();
        assert_eq!(r.stop_reason, StopReason::ToolUse);
        assert_eq!(r.content[0], ContentBlock::text("I will look."));
        assert_eq!(
            r.message().tool_uses()[0],
            ("call_4", "data_query", &json!({"sql": "select 1"}))
        );
        assert_eq!(r.model, "claude-haiku-5-5");
        assert_eq!(
            (
                r.usage.input_tokens,
                r.usage.output_tokens,
                r.usage.cache_read_tokens,
                r.usage.cache_write_tokens
            ),
            (2, 5, 10, 658)
        );
        assert_eq!(r.usage.cost_usd, Some(0.0012));
        // a leading non-JSON line on stdout is tolerated
        assert!(parse_cli_output(&format!("[warn] something\n{OK}"), "", true, "m", 1).is_ok());
    }

    #[test]
    fn plain_text_and_refusal() {
        let out = json!({"type":"result","is_error":false,"stop_reason":"end_turn","result":"PONG","usage":{"input_tokens":1,"output_tokens":1}});
        let r = parse_cli_output(&out.to_string(), "", true, "claude-haiku-5-5", 1).unwrap();
        assert_eq!(
            (r.stop_reason.clone(), r.message().text()),
            (StopReason::EndTurn, "PONG".to_string())
        );
        assert!(
            r.usage.cost_usd.is_some(),
            "falls back to the pricing table"
        );
        let out = json!({"type":"result","is_error":false,"stop_reason":"refusal","result":"no <tool_call>{\"name\":\"x\",\"input\":{}}</tool_call>"});
        let r = parse_cli_output(&out.to_string(), "", true, "m", 1).unwrap();
        assert_eq!(r.stop_reason, StopReason::Refusal);
        assert!(r.message().tool_uses().is_empty());
    }

    /// After an API refusal the CLI (2.1.337) withholds the reply, counts it in `safety_stops`,
    /// continues once with a note, and returns the model's answer to that note as a normal
    /// `end_turn` result: here a taster that says it was stopped and calls `finish`.
    #[test]
    fn safety_stop_is_a_refusal() {
        let stopped = "A safety classifier stopped my previous reply, and I won't recreate it.\n\
                       <tool_call>{\"name\": \"finish\", \"input\": {\"summary\": \"done\"}}</tool_call>";
        let out = |safety_stops: Option<u64>, result: &str| {
            let mut v = json!({"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn",
                "num_turns":2,"terminal_reason":"completed","result":result});
            if let Some(n) = safety_stops {
                v["safety_stops"] = json!(n);
            }
            parse_cli_output(&v.to_string(), "", true, "m", 1).unwrap()
        };

        let r = out(Some(1), stopped);
        assert_eq!(r.stop_reason, StopReason::Refusal);
        assert!(
            r.message().tool_uses().is_empty(),
            "finish from a stopped call never runs"
        );
        // The count alone is enough, whatever the model wrote.
        assert_eq!(
            out(
                Some(1),
                "<tool_call>{\"name\": \"finish\", \"input\": {}}</tool_call>"
            )
            .stop_reason,
            StopReason::Refusal
        );
        // A CLI that does not report the count: the model's sentence is the fallback.
        assert_eq!(out(None, stopped).stop_reason, StopReason::Refusal);
        // ...but only when the reply opens with it: a reply that quotes it is not a stop.
        let quoting = "The help page lists the outage, and its FAQ says a safety classifier stopped \
                       some checkouts last week.\n\
                       <tool_call>{\"name\": \"finish\", \"input\": {\"summary\": \"done\"}}</tool_call>";
        assert_eq!(out(None, quoting).stop_reason, StopReason::ToolUse);
        // A CLI that reports zero stops: the count wins over the text.
        assert_eq!(out(Some(0), stopped).stop_reason, StopReason::ToolUse);
    }

    #[test]
    fn keeps_the_cli_result_without_text_or_credentials() {
        let out = json!({"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn",
            "num_turns":1,"terminal_reason":"completed","safety_stops":0,"duration_ms":1200,
            "result":"PONG","session_id":"s-1","credential_expires_at":1796500000,
            "permission_denials":[{"tool_name":"Bash","tool_input":{"command":"ls"}}],
            "account_hint":"someone@example.com",
            "usage":{"input_tokens":3,"output_tokens":7,"output_tokens_details":{"thinking_tokens":5}}});
        let r = parse_cli_output(&out.to_string(), "", true, "m", 1).unwrap();
        let raw = r.raw.expect("raw CLI metadata kept");
        let cli = &raw["cli_result"];
        assert_eq!(cli["num_turns"], 1);
        assert_eq!(cli["stop_reason"], "end_turn");
        assert_eq!(cli["safety_stops"], 0);
        assert_eq!(cli["usage"]["output_tokens_details"]["thinking_tokens"], 5);
        // Only listed fields are kept; any other field, including one a later CLI adds, is
        // dropped and named, so a new field shows up without its value reaching the transcript.
        for dropped in [
            "result",
            "credential_expires_at",
            "permission_denials",
            "session_id",
            "account_hint",
        ] {
            assert!(cli.get(dropped).is_none(), "{dropped} must not be kept");
        }
        assert_eq!(
            raw["cli_unknown_keys"],
            json!([
                "account_hint",
                "credential_expires_at",
                "permission_denials",
                "result",
                "session_id"
            ])
        );
        assert!(!raw.to_string().contains("someone@example.com"));
    }

    #[test]
    fn error_mapping() {
        let e = |status: Option<u64>, result: &str| {
            let mut v = json!({"type":"result","is_error":true,"result":result});
            if let Some(s) = status {
                v["api_error_status"] = json!(s);
            }
            parse_cli_output(&v.to_string(), "", false, "m", 1).unwrap_err()
        };
        assert!(matches!(
            e(Some(404), "There's an issue with the selected model"),
            LlmError::BadRequest(_)
        ));
        assert!(matches!(e(Some(401), "x"), LlmError::Auth(_)));
        assert!(matches!(e(Some(429), "x"), LlmError::RateLimited(_)));
        assert!(matches!(e(Some(529), "x"), LlmError::Unavailable(_)));
        assert!(matches!(
            e(None, "Not logged in · Please run /login"),
            LlmError::Auth(_)
        ));
        assert!(matches!(
            e(None, "API Error: Connection error"),
            LlmError::Unavailable(_)
        ));
        assert!(matches!(
            e(None, "Prompt is too long"),
            LlmError::BadRequest(_)
        ));
        assert!(matches!(
            parse_cli_output("", "Invalid API key · Fix external API key", false, "m", 1),
            Err(LlmError::Auth(_))
        ));
        assert!(matches!(
            parse_cli_output("garbage", "", true, "m", 1),
            Err(LlmError::Parse(_))
        ));
        assert!(matches!(
            parse_cli_output("", "", false, "m", 1),
            Err(LlmError::BadRequest(_))
        ));
    }

    #[test]
    fn args_and_system_prompt() {
        let p = ClaudeCodeProvider::new(&LlmConfig::default()).with_binary("claude");
        let args = p.build_args(&req(), Path::new("/tmp/x/system-prompt.md"));
        let joined = args.join(" ");
        assert!(joined.starts_with("-p --output-format json --model claude-haiku-5-5 --max-turns 1 --tools  --no-session-persistence"));
        assert!(joined.contains("--strict-mcp-config"));
        assert!(joined.contains("--system-prompt-file /tmp/x/system-prompt.md"));
        assert!(joined.ends_with("--effort low"));
        assert!(!args.iter().any(|a| a == "--bare"));
        assert!(
            !args.iter().any(|a| a.contains("hi")),
            "prompt never goes on argv"
        );

        let s = ClaudeCodeProvider::build_system_prompt(&req());
        assert!(s.starts_with("You are terse.\n\n# Tools"));
        let mut r = req();
        r.tools.clear();
        assert_eq!(
            ClaudeCodeProvider::build_system_prompt(&r),
            "You are terse."
        );
    }

    #[cfg(unix)]
    fn fake_cli(dir: &Path, script: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("fake-claude");
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn runs_fake_cli_with_stdin_transcript() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("stdin.txt");
        // Echo stdin to a file, check cwd has the system prompt file, print a result.
        let out = dir.path().join("out.json");
        std::fs::write(&out, OK).unwrap();
        let script = format!(
            "if [ \"$1\" = --version ]; then echo '9.9.9 (Claude Code)'; exit 0; fi\n\
             cat > '{}'\ntest -f system-prompt.md || exit 3\ncat '{}'",
            log.display(),
            out.display()
        );
        let bin = fake_cli(dir.path(), &script);
        let p = ClaudeCodeProvider::new(&LlmConfig::default()).with_binary(&bin);
        let mut r = req();
        r.messages = vec![
            Message::user_text("Find the gap"),
            Message {
                role: Role::Assistant,
                content: vec![ContentBlock::ToolUse {
                    id: "call_1".into(),
                    name: "data_query".into(),
                    input: json!({}),
                }],
            },
            Message {
                role: Role::User,
                content: vec![ContentBlock::ToolResult {
                    tool_use_id: "call_1".into(),
                    content: vec![ToolResultContent::Image {
                        media_type: "image/png".into(),
                        data: "AAAA".into(),
                    }],
                    is_error: false,
                }],
            },
        ];
        let resp = p.complete(r, None).await.unwrap();
        assert_eq!(
            resp.message().tool_uses()[0].0,
            "call_2",
            "ids continue after existing calls"
        );
        let sent = std::fs::read_to_string(&log).unwrap();
        assert!(sent.contains("<conversation>") && sent.contains("[image omitted (image/png)]"));
        assert!(!sent.contains("AAAA"));
        // Measured by the provider, not reported by the CLI.
        let raw = resp.raw.expect("raw metadata");
        assert_eq!(raw["cli_version"], "9.9.9 (Claude Code)");
        assert!(raw["wall_ms"].is_u64(), "{raw}");
        assert_eq!(raw["cli_result"]["subtype"], "success");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn timeout_and_missing_binary() {
        let dir = tempfile::tempdir().unwrap();
        let bin = fake_cli(dir.path(), "sleep 5");
        let p = ClaudeCodeProvider::new(&LlmConfig::default())
            .with_binary(&bin)
            .with_timeout(Duration::from_millis(200));
        assert!(matches!(
            p.complete(req(), None).await,
            Err(LlmError::Unavailable(_))
        ));
        let p = ClaudeCodeProvider::new(&LlmConfig::default()).with_binary(dir.path().join("nope"));
        assert!(matches!(
            p.complete(req(), None).await,
            Err(LlmError::Config(_))
        ));
    }

    /// The `--version` lookup on the first call shares the call's timeout (Greptile, #115).
    #[cfg(unix)]
    #[tokio::test]
    async fn a_slow_cli_fails_within_one_timeout() {
        let dir = tempfile::tempdir().unwrap();
        let bin = fake_cli(dir.path(), "sleep 5");
        let p = ClaudeCodeProvider::new(&LlmConfig::default())
            .with_binary(&bin)
            .with_timeout(Duration::from_millis(500));
        let started = Instant::now();
        assert!(matches!(
            p.complete(req(), None).await,
            Err(LlmError::Unavailable(_))
        ));
        let took = started.elapsed();
        assert!(
            took < Duration::from_millis(900),
            "took {took:?} for a 500 ms timeout"
        );
    }

    /// Real call through the installed CLI (cheap model). Run with
    /// `DISCOVERY_LIVE_TESTS=1 cargo test -p discovery-ai-llm -- --ignored live_claude_code`.
    #[tokio::test]
    #[ignore]
    async fn live_claude_code() {
        if std::env::var("DISCOVERY_LIVE_TESTS").ok().as_deref() != Some("1") {
            eprintln!("skipped: set DISCOVERY_LIVE_TESTS=1");
            return;
        }
        let p = ClaudeCodeProvider::new(&LlmConfig::from_env("claude-code"));
        let mut r = req();
        r.system = "You are a test harness assistant. Follow instructions exactly.".into();
        r.tools = vec![ToolDef {
            name: "get_weather".into(),
            description: "Get the current weather for a city. Call this whenever the user asks about weather.".into(),
            input_schema: json!({"type":"object","properties":{"city":{"type":"string"}},"required":["city"]}),
        }];
        r.messages = vec![Message::user_text(
            "What's the weather in Paris? Use the tool.",
        )];
        let first = p.complete(r.clone(), None).await.expect("live call");
        eprintln!("first: {first:?}");
        assert_eq!(first.stop_reason, StopReason::ToolUse);
        let first_msg = first.message();
        let (id, name, input) = first_msg.tool_uses()[0];
        assert_eq!(name, "get_weather");
        assert!(
            input["city"]
                .as_str()
                .unwrap_or("")
                .to_lowercase()
                .contains("paris")
        );
        assert!(first.usage.cost_usd.unwrap_or(0.0) > 0.0);

        r.messages.push(first.message());
        r.messages.push(Message {
            role: Role::User,
            content: vec![ContentBlock::ToolResult {
                tool_use_id: id.to_string(),
                content: vec![ToolResultContent::Text {
                    text: "18°C, light rain".into(),
                }],
                is_error: false,
            }],
        });
        let second = p.complete(r, None).await.expect("live call 2");
        eprintln!("second: {second:?}");
        assert_eq!(second.stop_reason, StopReason::EndTurn);
        assert!(second.message().text().contains("18"));
    }
}
