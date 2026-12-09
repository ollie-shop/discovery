//! Mock provider for tests and offline demos.
//!
//! * [`MockProvider::scripted`] — a queue of canned responses, returned in order.
//! * [`MockProvider::with_rule`] — a programmable function `&LlmRequest -> LlmResponse`
//!   (build "smart" mocks that react to tool results, the system prompt, …).
//! * [`MockProvider::from_json_file`] — `mock/<path.json>`: a script on disk.
//! * [`MockProvider::echo`] — `mock/echo`: replies with the last user text.
//!
//! Every request is recorded ([`MockProvider::requests`]) so tests can assert on what the
//! runtime sent. Text blocks are emitted as a single [`StreamEvent::TextDelta`] and tool
//! calls as [`StreamEvent::ToolUseStart`] when a sink is given.
//!
//! ## JSON script format
//!
//! Either an array or `{"responses": [...]}`. Each entry is a full [`LlmResponse`] JSON
//! object, a bare string (text reply), or the shorthand
//! `{"text": "...", "tool_calls": [{"name": "...", "input": {...}, "id": "optional"}],
//! "stop_reason": "end_turn"}` (stop reason defaults to `tool_use` when there are tool calls).

use std::collections::VecDeque;
use std::path::Path;
use std::sync::Mutex;

use async_trait::async_trait;
use discovery_core::Usage;
use serde_json::Value;

use crate::types::{
    ContentBlock, LlmError, LlmProvider, LlmRequest, LlmResponse, ProviderCapabilities, StopReason,
    StreamEvent, StreamSink,
};

type Rule = Box<dyn Fn(&LlmRequest) -> LlmResponse + Send + Sync>;

enum Mode {
    Scripted(Mutex<VecDeque<LlmResponse>>),
    Rule(Rule),
}

/// Scripted / programmable provider. See the module docs.
pub struct MockProvider {
    id: String,
    mode: Mode,
    requests: Mutex<Vec<LlmRequest>>,
}

impl std::fmt::Debug for MockProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MockProvider")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl MockProvider {
    /// Return `responses` in order; once exhausted, `complete` fails with `LlmError::Config`.
    pub fn scripted(responses: Vec<LlmResponse>) -> Self {
        MockProvider {
            id: "mock".into(),
            mode: Mode::Scripted(Mutex::new(responses.into())),
            requests: Mutex::default(),
        }
    }

    /// Compute every response with `rule`.
    pub fn with_rule<F>(rule: F) -> Self
    where
        F: Fn(&LlmRequest) -> LlmResponse + Send + Sync + 'static,
    {
        MockProvider {
            id: "mock".into(),
            mode: Mode::Rule(Box::new(rule)),
            requests: Mutex::default(),
        }
    }

    /// Reply with the last user message's text (or `"(no input)"`), never calling tools.
    pub fn echo() -> Self {
        Self::with_rule(|req| {
            let last = req
                .messages
                .iter()
                .rev()
                .find(|m| m.role == crate::Role::User)
                .map(|m| m.text())
                .unwrap_or_default();
            LlmResponse::text(if last.trim().is_empty() {
                "(no input)".to_string()
            } else {
                last
            })
        })
    }

    /// Load a JSON script (see module docs) from `path`.
    pub fn from_json_file(path: &Path) -> Result<Self, LlmError> {
        let text = std::fs::read_to_string(path).map_err(|e| {
            LlmError::Config(format!("cannot read mock script {}: {e}", path.display()))
        })?;
        Self::from_json_str(&text).map_err(|e| match e {
            LlmError::Config(m) => LlmError::Config(format!("{}: {m}", path.display())),
            other => other,
        })
    }

    /// Parse a JSON script (see module docs).
    pub fn from_json_str(text: &str) -> Result<Self, LlmError> {
        let v: Value = serde_json::from_str(text)
            .map_err(|e| LlmError::Config(format!("invalid mock script JSON: {e}")))?;
        let items = match v {
            Value::Array(items) => items,
            Value::Object(mut map) => match map.remove("responses") {
                Some(Value::Array(items)) => items,
                _ => {
                    return Err(LlmError::Config(
                        "mock script object needs a `responses` array".into(),
                    ));
                }
            },
            _ => {
                return Err(LlmError::Config(
                    "mock script must be an array or {\"responses\": [...]}".into(),
                ));
            }
        };
        let mut next_call = 1usize;
        let responses = items
            .into_iter()
            .enumerate()
            .map(|(i, item)| {
                parse_entry(item, &mut next_call)
                    .map_err(|m| LlmError::Config(format!("response #{}: {m}", i + 1)))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self::scripted(responses))
    }

    /// Change the provider id reported by [`LlmProvider::id`] (default `mock`).
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = id.into();
        self
    }

    /// Requests received so far, oldest first.
    pub fn requests(&self) -> Vec<LlmRequest> {
        lock(&self.requests).clone()
    }

    /// Scripted responses not yet consumed (always 0 for rule-based mocks).
    pub fn remaining(&self) -> usize {
        match &self.mode {
            Mode::Scripted(q) => lock(q).len(),
            Mode::Rule(_) => 0,
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match m.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    }
}

fn parse_entry(item: Value, next_call: &mut usize) -> Result<LlmResponse, String> {
    if let Value::String(s) = item {
        return Ok(LlmResponse::text(s));
    }
    let Value::Object(map) = &item else {
        return Err("expected an object or a string".into());
    };
    if map.contains_key("content") {
        let mut r: LlmResponse = serde_json::from_value(item).map_err(|e| e.to_string())?;
        if r.usage.llm_calls == 0 {
            r.usage.llm_calls = 1;
        }
        return Ok(r);
    }
    let mut content = Vec::new();
    if let Some(t) = map.get("text").and_then(Value::as_str)
        && !t.is_empty()
    {
        content.push(ContentBlock::text(t));
    }
    if let Some(calls) = map.get("tool_calls") {
        let calls = calls.as_array().ok_or("`tool_calls` must be an array")?;
        for c in calls {
            let name = c
                .get("name")
                .and_then(Value::as_str)
                .ok_or("tool call without `name`")?;
            let id = match c.get("id").and_then(Value::as_str) {
                Some(id) => id.to_string(),
                None => format!("mock_call_{next_call}"),
            };
            *next_call += 1;
            let input = c
                .get("input")
                .cloned()
                .unwrap_or_else(|| Value::Object(Default::default()));
            content.push(ContentBlock::ToolUse {
                id,
                name: name.to_string(),
                input,
            });
        }
    }
    let has_tools = content
        .iter()
        .any(|b| matches!(b, ContentBlock::ToolUse { .. }));
    let stop_reason = match map.get("stop_reason") {
        Some(v) => {
            serde_json::from_value(v.clone()).map_err(|e| format!("bad stop_reason: {e}"))?
        }
        None if has_tools => StopReason::ToolUse,
        None => StopReason::EndTurn,
    };
    let model = map
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or("mock")
        .to_string();
    Ok(LlmResponse {
        content,
        stop_reason,
        usage: Usage {
            llm_calls: 1,
            ..Usage::default()
        },
        model,
        raw: None,
    })
}

#[async_trait]
impl LlmProvider for MockProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            native_tools: true,
            images: true,
            streaming: true,
        }
    }

    async fn complete(
        &self,
        request: LlmRequest,
        on_event: Option<StreamSink<'_>>,
    ) -> Result<LlmResponse, LlmError> {
        let response = match &self.mode {
            Mode::Scripted(q) => lock(q).pop_front(),
            Mode::Rule(rule) => Some(rule(&request)),
        };
        lock(&self.requests).push(request);
        let response = response.ok_or_else(|| LlmError::Config("mock script exhausted".into()))?;
        if let Some(sink) = on_event {
            for b in &response.content {
                match b {
                    ContentBlock::Text { text } => sink(StreamEvent::TextDelta(text.clone())),
                    ContentBlock::ToolUse { id, name, .. } => sink(StreamEvent::ToolUseStart {
                        id: id.clone(),
                        name: name.clone(),
                    }),
                    _ => {}
                }
            }
        }
        Ok(response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Message;
    use serde_json::json;

    fn req(text: &str) -> LlmRequest {
        LlmRequest {
            model: "m".into(),
            system: String::new(),
            messages: vec![Message::user_text(text)],
            tools: vec![],
            max_tokens: 100,
            effort: None,
            agent_id: String::new(),
        }
    }

    #[tokio::test]
    async fn scripted_queue() {
        let m = MockProvider::scripted(vec![LlmResponse::text("one"), LlmResponse::text("two")]);
        assert_eq!(
            m.complete(req("a"), None).await.unwrap().message().text(),
            "one"
        );
        let events = Mutex::new(Vec::new());
        let sink = |e: StreamEvent| events.lock().unwrap().push(e);
        assert_eq!(
            m.complete(req("b"), Some(&sink))
                .await
                .unwrap()
                .message()
                .text(),
            "two"
        );
        assert_eq!(
            events.lock().unwrap().as_slice(),
            &[StreamEvent::TextDelta("two".into())]
        );
        assert!(matches!(
            m.complete(req("c"), None).await,
            Err(LlmError::Config(_))
        ));
        assert_eq!(m.requests().len(), 3);
        assert_eq!(m.remaining(), 0);
    }

    #[tokio::test]
    async fn rule_based() {
        let m = MockProvider::with_rule(|r| {
            if r.messages.len() == 1 {
                LlmResponse::tool_use("t1", "lookup", json!({"q": 1}))
            } else {
                LlmResponse::text("done")
            }
        });
        let r = m.complete(req("x"), None).await.unwrap();
        assert_eq!(r.stop_reason, StopReason::ToolUse);
        assert_eq!(r.message().tool_uses()[0].1, "lookup");
        assert_eq!(
            MockProvider::echo()
                .complete(req("ping"), None)
                .await
                .unwrap()
                .message()
                .text(),
            "ping"
        );
    }

    #[tokio::test]
    async fn json_script() {
        let script = json!({"responses": [
            "plain text",
            {"text": "calling", "tool_calls": [{"name": "data_query", "input": {"sql": "select 1"}}]},
            {"content": [{"type": "text", "text": "full"}], "stop_reason": "end_turn",
             "usage": {"llm_calls": 0, "input_tokens": 5, "output_tokens": 1, "cache_read_tokens": 0, "cache_write_tokens": 0},
             "model": "x"},
            {"text": "refused", "stop_reason": "refusal"}
        ]});
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.json");
        std::fs::write(&path, script.to_string()).unwrap();
        let m = MockProvider::from_json_file(&path).unwrap();
        assert_eq!(m.remaining(), 4);
        assert_eq!(
            m.complete(req("1"), None).await.unwrap().message().text(),
            "plain text"
        );
        let r = m.complete(req("2"), None).await.unwrap();
        assert_eq!(r.stop_reason, StopReason::ToolUse);
        assert_eq!(
            r.message().tool_uses()[0],
            ("mock_call_1", "data_query", &json!({"sql": "select 1"}))
        );
        let r = m.complete(req("3"), None).await.unwrap();
        assert_eq!(
            (r.usage.llm_calls, r.usage.input_tokens, r.model.as_str()),
            (1, 5, "x")
        );
        assert_eq!(
            m.complete(req("4"), None).await.unwrap().stop_reason,
            StopReason::Refusal
        );

        assert!(MockProvider::from_json_str("{}").is_err());
        assert!(MockProvider::from_json_str("[{\"tool_calls\": [{}]}]").is_err());
        assert!(MockProvider::from_json_file(Path::new("/definitely/missing.json")).is_err());
    }
}
