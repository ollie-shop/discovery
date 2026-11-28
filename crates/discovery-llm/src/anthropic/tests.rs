use std::sync::Mutex;

use serde_json::json;

use super::*;
use crate::test_server::{Canned, serve};
use crate::text_tools::INVALID_JSON_KEY;
use crate::types::{Effort, ToolDef};

fn sse(events: &[Value]) -> String {
    events
        .iter()
        .map(|e| {
            format!(
                "event: {}\ndata: {}\n\n",
                e["type"].as_str().unwrap_or("x"),
                e
            )
        })
        .collect()
}

fn start(model: &str) -> Value {
    json!({"type":"message_start","message":{"id":"msg_1","type":"message","role":"assistant","model":model,"content":[],
        "stop_reason":null,"usage":{"input_tokens":12,"output_tokens":1,"cache_read_input_tokens":100,"cache_creation_input_tokens":50}}})
}

fn stop(reason: &str, out: u64) -> [Value; 2] {
    [
        json!({"type":"message_delta","delta":{"stop_reason":reason,"stop_sequence":null},"usage":{"output_tokens":out}}),
        json!({"type":"message_stop"}),
    ]
}

/// Feed `text` in small chunks (split mid-line) through the SSE reader.
async fn run(text: &str, chunk: usize) -> (Result<LlmResponse, LlmError>, Vec<StreamEvent>) {
    let chunks: Vec<Result<Vec<u8>, std::io::Error>> = text
        .as_bytes()
        .chunks(chunk)
        .map(|c| Ok(c.to_vec()))
        .collect();
    let events = Mutex::new(Vec::new());
    let sink = |e: StreamEvent| events.lock().unwrap().push(e);
    let r = read_sse(
        futures::stream::iter(chunks),
        "claude-opus-5-5",
        Some(&sink),
    )
    .await;
    (r, events.into_inner().unwrap())
}

fn text_fixture() -> String {
    let mut ev = vec![
        start("claude-opus-5-5"),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
        json!({"type":"ping"}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hello"}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":", wörld"}}),
        json!({"type":"content_block_stop","index":0}),
    ];
    ev.extend(stop("end_turn", 7));
    sse(&ev)
}

#[tokio::test]
async fn sse_text() {
    for chunk in [1, 7, 4096] {
        let (r, events) = run(&text_fixture(), chunk).await;
        let r = r.unwrap();
        assert_eq!(r.content, vec![ContentBlock::text("Hello, wörld")]);
        assert_eq!(r.stop_reason, StopReason::EndTurn);
        assert_eq!(r.model, "claude-opus-5-5");
        assert_eq!(
            (
                r.usage.llm_calls,
                r.usage.input_tokens,
                r.usage.output_tokens,
                r.usage.cache_read_tokens,
                r.usage.cache_write_tokens
            ),
            (1, 12, 7, 100, 50)
        );
        let cost = r.usage.cost_usd.unwrap();
        let expected = (12.0 * 4.0 + 7.0 * 20.0 + 100.0 * 0.2 + 50.0 * 5.0) / 1e6;
        assert!((cost - expected).abs() < 1e-12);
        let text: String = events
            .iter()
            .filter_map(|e| match e {
                StreamEvent::TextDelta(t) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, "Hello, wörld");
    }
}

#[tokio::test]
async fn sse_thinking_with_signature() {
    let mut ev = vec![
        start("claude-opus-5-5"),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"Let me "}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"think."}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"EqQBCgIYAhIM"}}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"content_block_start","index":1,"content_block":{"type":"redacted_thinking","data":"ENCRYPTED"}}),
        json!({"type":"content_block_stop","index":1}),
        json!({"type":"content_block_start","index":2,"content_block":{"type":"text","text":""}}),
        json!({"type":"content_block_delta","index":2,"delta":{"type":"text_delta","text":"42"}}),
        json!({"type":"content_block_stop","index":2}),
    ];
    ev.extend(stop("end_turn", 30));
    let (r, events) = run(&sse(&ev), 13).await;
    let r = r.unwrap();
    assert_eq!(r.content.len(), 3);
    assert_eq!(
        r.content[0],
        ContentBlock::Opaque {
            provider: "anthropic".into(),
            raw: json!({"type":"thinking","thinking":"Let me think.","signature":"EqQBCgIYAhIM"})
        }
    );
    assert_eq!(
        r.content[1],
        ContentBlock::Opaque {
            provider: "anthropic".into(),
            raw: json!({"type":"redacted_thinking","data":"ENCRYPTED"})
        }
    );
    assert_eq!(r.content[2], ContentBlock::text("42"));
    assert!(events.contains(&StreamEvent::ThinkingDelta("Let me ".into())));
}

#[tokio::test]
async fn sse_tool_use_and_invalid_json() {
    let mut ev = vec![
        start("claude-opus-5-5"),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Checking."}}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_1","name":"data_query","input":{}}}),
        json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":""}}),
        json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"sql\": \"sel"}}),
        json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"ect 1\", \"limit\": 5}"}}),
        json!({"type":"content_block_stop","index":1}),
        json!({"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"toolu_2","name":"draft_apply","input":{}}}),
        json!({"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"css\": \"a{color:red}"}}),
        json!({"type":"content_block_stop","index":2}),
        json!({"type":"content_block_start","index":3,"content_block":{"type":"tool_use","id":"toolu_3","name":"read_board","input":{}}}),
        json!({"type":"content_block_stop","index":3}),
    ];
    ev.extend(stop("tool_use", 40));
    let (r, events) = run(&sse(&ev), 5).await;
    let r = r.unwrap();
    assert_eq!(r.stop_reason, StopReason::ToolUse);
    let uses = r
        .message()
        .tool_uses()
        .into_iter()
        .map(|(i, n, v)| (i.to_string(), n.to_string(), v.clone()))
        .collect::<Vec<_>>();
    assert_eq!(
        uses[0],
        (
            "toolu_1".into(),
            "data_query".into(),
            json!({"sql": "select 1", "limit": 5})
        )
    );
    assert_eq!(uses[1].1, "draft_apply");
    assert_eq!(
        uses[1].2[INVALID_JSON_KEY],
        json!("{\"css\": \"a{color:red}")
    );
    assert_eq!(uses[2].2, json!({}));
    assert!(events.contains(&StreamEvent::ToolUseStart {
        id: "toolu_1".into(),
        name: "data_query".into()
    }));
}

#[tokio::test]
async fn sse_refusal_drops_tool_calls() {
    let mut ev = vec![
        start("claude-opus-5-5"),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":"I'll run"}}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_9","name":"x","input":{}}}),
        json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{}"}}),
        json!({"type":"content_block_stop","index":1}),
    ];
    ev.extend(stop("refusal", 3));
    let (r, _) = run(&sse(&ev), 64).await;
    let r = r.unwrap();
    assert_eq!(r.stop_reason, StopReason::Refusal);
    assert!(r.message().tool_uses().is_empty());
    assert_eq!(r.message().text(), "I'll run");
}

#[tokio::test]
async fn sse_error_event() {
    let ev = vec![
        start("claude-opus-5-5"),
        json!({"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}),
    ];
    let (r, _) = run(&sse(&ev), 64).await;
    let e = r.unwrap_err();
    assert!(matches!(e, LlmError::Unavailable(_)), "{e:?}");
    assert!(e.is_retryable());

    let ev = vec![json!({"type":"error","error":{"type":"invalid_request_error","message":"bad"}})];
    assert!(matches!(
        run(&sse(&ev), 64).await.0,
        Err(LlmError::BadRequest(_))
    ));
}

#[tokio::test]
async fn sse_truncated_stream_is_transport_error() {
    let ev = vec![
        start("claude-opus-5-5"),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":"partial"}}),
    ];
    let (r, _) = run(&sse(&ev), 64).await;
    assert!(matches!(r, Err(LlmError::Transport(_))));
}

#[tokio::test]
async fn sse_mid_output_fallback() {
    let mut ev = vec![
        start("claude-opus-5"),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"declined","signature":"s1"}}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"content_block_start","index":1,"content_block":{"type":"text","text":"Partial "}}),
        json!({"type":"content_block_stop","index":1}),
        json!({"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"toolu_a","name":"x","input":{}}}),
        json!({"type":"content_block_stop","index":2}),
        json!({"type":"content_block_start","index":3,"content_block":{"type":"fallback","from":{"model":"claude-opus-5-5"},"to":{"model":"claude-opus-5"}}}),
        json!({"type":"content_block_stop","index":3}),
        json!({"type":"content_block_start","index":4,"content_block":{"type":"thinking","thinking":"ok","signature":"s2"}}),
        json!({"type":"content_block_stop","index":4}),
        json!({"type":"content_block_start","index":5,"content_block":{"type":"text","text":"answer"}}),
        json!({"type":"content_block_stop","index":5}),
    ];
    ev.extend(stop("end_turn", 9));
    let (r, _) = run(&sse(&ev), 64).await;
    let r = r.unwrap();
    assert_eq!(r.model, "claude-opus-5");
    let kinds: Vec<String> = r
        .content
        .iter()
        .map(|b| match b {
            ContentBlock::Text { text } => format!("text:{text}"),
            ContentBlock::Opaque { raw, .. } => raw["type"].as_str().unwrap().to_string(),
            ContentBlock::ToolUse { .. } => "tool_use".into(),
            _ => "other".into(),
        })
        .collect();
    assert_eq!(
        kinds,
        vec!["text:Partial ", "fallback", "thinking", "text:answer"]
    );
}

#[test]
fn non_streaming_json() {
    let v = json!({
        "id":"msg_1","type":"message","role":"assistant","model":"claude-sonnet-5-5",
        "content":[
            {"type":"thinking","thinking":"","signature":"sig"},
            {"type":"text","text":"Calling."},
            {"type":"tool_use","id":"toolu_1","name":"lookup","input":{"q":"x"}}
        ],
        "stop_reason":"tool_use",
        "usage":{"input_tokens":10,"output_tokens":20,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}
    });
    let r = parse_message_json(&v, "fallback-model").unwrap();
    assert_eq!(r.model, "claude-sonnet-5-5");
    assert_eq!(r.stop_reason, StopReason::ToolUse);
    assert_eq!(r.content.len(), 3);
    assert!(
        matches!(&r.content[0], ContentBlock::Opaque { provider, .. } if provider == "anthropic")
    );
    assert_eq!(
        r.message().tool_uses()[0],
        ("toolu_1", "lookup", &json!({"q":"x"}))
    );
    assert!((r.usage.cost_usd.unwrap() - (10.0 * 2.0 + 20.0 * 10.0) / 1e6).abs() < 1e-12);

    let refusal = json!({"type":"message","model":"claude-opus-5-5","content":[],"stop_reason":"refusal",
        "stop_details":{"category":"cyber"},"usage":{"input_tokens":5,"output_tokens":0}});
    let r = parse_message_json(&refusal, "m").unwrap();
    assert_eq!((r.stop_reason, r.content.len()), (StopReason::Refusal, 0));

    let pause = json!({"type":"message","content":[],"stop_reason":"pause_turn","usage":{}});
    assert_eq!(
        parse_message_json(&pause, "m").unwrap().stop_reason,
        StopReason::Other("pause_turn".into())
    );

    let err = json!({"type":"error","error":{"type":"rate_limit_error","message":"slow down"}});
    assert!(matches!(
        parse_message_json(&err, "m"),
        Err(LlmError::RateLimited(_))
    ));
    assert!(matches!(
        parse_message_json(&json!({"x":1}), "m"),
        Err(LlmError::Parse(_))
    ));
}

#[test]
fn tool_json_parsing() {
    assert_eq!(parse_tool_json("", json!({})), json!({}));
    assert_eq!(parse_tool_json("  ", json!({"a":1})), json!({"a":1}));
    assert_eq!(parse_tool_json("{\"a\":1}", json!({})), json!({"a":1}));
    assert_eq!(
        parse_tool_json("[1]", json!({})),
        json!({INVALID_JSON_KEY: "[1]"})
    );
    assert_eq!(
        parse_tool_json("{\"a\":1} x", json!({})),
        json!({INVALID_JSON_KEY: "{\"a\":1} x"})
    );
}

fn cfg() -> LlmConfig {
    LlmConfig {
        api_key: Some("test-key".into()),
        ..LlmConfig::default()
    }
}

fn provider(options: AnthropicOptions) -> AnthropicProvider {
    AnthropicProvider::with_options(&cfg(), options).unwrap()
}

fn request(model: &str) -> LlmRequest {
    LlmRequest {
        model: model.into(),
        system: "You are a discovery analyst.".into(),
        messages: vec![
            Message::user_text("Find the gap."),
            Message {
                role: Role::Assistant,
                content: vec![
                    ContentBlock::Opaque {
                        provider: "anthropic".into(),
                        raw: json!({"type":"thinking","thinking":"t","signature":"s"}),
                    },
                    ContentBlock::Opaque {
                        provider: "openai".into(),
                        raw: json!({"type":"reasoning"}),
                    },
                    ContentBlock::Opaque {
                        provider: "anthropic".into(),
                        raw: json!({"type":"fallback","from":{"model":"a"},"to":{"model":"b"}}),
                    },
                    ContentBlock::text(""),
                    ContentBlock::ToolUse {
                        id: "toolu_1".into(),
                        name: "browser_screenshot".into(),
                        input: json!({}),
                    },
                ],
            },
            Message {
                role: Role::User,
                content: vec![
                    ContentBlock::text("Note: keep going."),
                    ContentBlock::ToolResult {
                        tool_use_id: "toolu_1".into(),
                        content: vec![
                            ToolResultContent::Text {
                                text: "E-001".into(),
                            },
                            ToolResultContent::Image {
                                media_type: "image/png".into(),
                                data: "iVBOR".into(),
                            },
                        ],
                        is_error: false,
                    },
                    ContentBlock::Image {
                        media_type: "image/jpeg".into(),
                        data: "/9j/".into(),
                    },
                ],
            },
        ],
        tools: vec![ToolDef {
            name: "browser_screenshot".into(),
            description: "Take a screenshot.".into(),
            input_schema: json!({"type":"object","properties":{}}),
        }],
        max_tokens: 0,
        effort: Some(Effort::High),
        agent_id: "a1".into(),
    }
}

#[test]
fn body_streaming_with_tools() {
    let p = provider(AnthropicOptions::default());
    let b = p.build_body(&request("claude-opus-5-5"));
    for forbidden in ["temperature", "top_p", "top_k"] {
        assert!(b.get(forbidden).is_none(), "{forbidden} must never be sent");
    }
    assert_eq!(b["model"], "claude-opus-5-5");
    assert_eq!(b["max_tokens"], DEFAULT_MAX_TOKENS);
    assert_eq!(b["stream"], true);
    assert_eq!(
        b["thinking"],
        json!({"type":"adaptive","display":"summarized"})
    );
    assert!(b["thinking"].get("budget_tokens").is_none());
    assert_eq!(b["output_config"], json!({"effort":"high"}));
    assert_eq!(b["cache_control"], json!({"type":"ephemeral"}));
    assert_eq!(
        b["system"],
        json!([{"type":"text","text":"You are a discovery analyst.","cache_control":{"type":"ephemeral"}}])
    );
    assert_eq!(b["tool_choice"], json!({"type":"auto"}));
    assert_eq!(b["tools"][0]["eager_input_streaming"], true);
    assert_eq!(
        b["tools"][0]["input_schema"],
        json!({"type":"object","properties":{}})
    );
    assert_eq!(b["fallbacks"], "default");

    let msgs = b["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 3);
    // assistant: anthropic thinking + fallback replayed verbatim, openai opaque + empty text dropped
    let a = msgs[1]["content"].as_array().unwrap();
    assert_eq!(a.len(), 3);
    assert_eq!(
        a[0],
        json!({"type":"thinking","thinking":"t","signature":"s"})
    );
    assert_eq!(a[1]["type"], "fallback");
    assert_eq!(
        a[2],
        json!({"type":"tool_use","id":"toolu_1","name":"browser_screenshot","input":{}})
    );
    // user: tool_result first, image inside the tool result, then text + image
    let u = msgs[2]["content"].as_array().unwrap();
    assert_eq!(u[0]["type"], "tool_result");
    assert_eq!(
        u[0]["content"][1],
        json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":"iVBOR"}})
    );
    assert!(u[0].get("is_error").is_none());
    assert_eq!(u[1], json!({"type":"text","text":"Note: keep going."}));
    assert_eq!(u[2]["source"]["media_type"], "image/jpeg");
}

#[test]
fn body_variants() {
    let opts = AnthropicOptions {
        stream: false,
        fallbacks: true,
        thinking_display: None,
        default_max_tokens: 1000,
    };
    let p = provider(opts);
    let mut req = request("claude-haiku-5-5");
    req.effort = None;
    let b = p.build_body(&req);
    assert!(b.get("stream").is_none());
    assert!(
        b["tools"][0].get("eager_input_streaming").is_none(),
        "only when streaming"
    );
    assert!(
        b.get("fallbacks").is_none(),
        "haiku has no server-side fallback"
    );
    assert!(b.get("output_config").is_none());
    assert_eq!(b["thinking"], json!({"type":"adaptive"}));
    assert_eq!(b["max_tokens"], 1000);
    // the fallback opaque block is dropped when the request does not use fallbacks
    let a = b["messages"][1]["content"].as_array().unwrap();
    assert!(a.iter().all(|x| x["type"] != "fallback"));

    // older model: no adaptive thinking field at all
    let b = p.build_body(&request("claude-haiku-4-5"));
    assert!(b.get("thinking").is_none());

    // disabled fallbacks
    let p = provider(AnthropicOptions {
        fallbacks: false,
        ..AnthropicOptions::default()
    });
    assert!(
        p.build_body(&request("claude-opus-5-5"))
            .get("fallbacks")
            .is_none()
    );
    let mut no_tools = request("claude-opus-5-5");
    no_tools.tools.clear();
    no_tools.system.clear();
    let b = p.build_body(&no_tools);
    assert!(
        b.get("tools").is_none() && b.get("tool_choice").is_none() && b.get("system").is_none()
    );
}

#[test]
fn options_from_env() {
    let o = AnthropicOptions::from_lookup(|k| match k {
        "DISCOVERY_ANTHROPIC_FALLBACKS" => Some("0".into()),
        "DISCOVERY_ANTHROPIC_THINKING_DISPLAY" => Some("omitted".into()),
        _ => None,
    });
    assert!(!o.fallbacks && o.stream);
    assert_eq!(o.thinking_display.as_deref(), Some("omitted"));
    let o = AnthropicOptions::from_lookup(|k| {
        (k == "DISCOVERY_ANTHROPIC_THINKING_DISPLAY").then(|| "none".to_string())
    });
    assert_eq!(o.thinking_display, None);
    assert_eq!(
        AnthropicOptions::from_lookup(|_| None),
        AnthropicOptions::default()
    );
}

#[test]
fn headers() {
    let p = provider(AnthropicOptions::default());
    let h = p.headers("claude-opus-5-5").unwrap();
    assert_eq!(h["anthropic-version"], ANTHROPIC_VERSION);
    assert_eq!(h["x-api-key"], "test-key");
    assert_eq!(h["anthropic-beta"], FALLBACK_BETA);
    assert!(
        p.headers("claude-haiku-5-5")
            .unwrap()
            .get("anthropic-beta")
            .is_none()
    );

    let mut c = LlmConfig {
        auth_token: Some("oauth-tok".into()),
        ..LlmConfig::default()
    };
    c.extra_headers
        .insert("anthropic-beta".into(), "foo-1, oauth-2025-04-20".into());
    c.extra_headers.insert("x-trace".into(), "1".into());
    let p = AnthropicProvider::with_options(&c, AnthropicOptions::default()).unwrap();
    let h = p.headers("claude-opus-5-5").unwrap();
    assert_eq!(h["authorization"], "Bearer oauth-tok");
    assert!(h.get("x-api-key").is_none());
    assert_eq!(
        h["anthropic-beta"],
        "oauth-2025-04-20,server-side-fallback-2026-07-01,foo-1"
    );
    assert_eq!(h["x-trace"], "1");
    assert!(format!("{p:?}").contains("Bearer(***)"));
    assert!(!format!("{p:?}").contains("oauth-tok"));

    assert!(matches!(
        AnthropicProvider::with_options(&LlmConfig::default(), AnthropicOptions::default()),
        Err(LlmError::Config(_))
    ));
}

fn fast_retry() -> RetryPolicy {
    RetryPolicy {
        base: Duration::from_millis(1),
        max_backoff: Duration::from_millis(5),
        ..RetryPolicy::new(3)
    }
}

#[tokio::test]
async fn e2e_streaming_with_retry() {
    let (base, log) = serve(vec![
        Canned::json(
            529,
            r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#,
        )
        .header("retry-after", "0"),
        Canned::json(
            500,
            r#"{"type":"error","error":{"type":"api_error","message":"boom"}}"#,
        ),
        Canned::sse(&text_fixture()),
    ])
    .await;
    let c = LlmConfig {
        base_url: Some(base),
        ..cfg()
    };
    let p = AnthropicProvider::with_options(&c, AnthropicOptions::default())
        .unwrap()
        .with_retry_policy(fast_retry());
    let events = Mutex::new(Vec::new());
    let sink = |e: StreamEvent| events.lock().unwrap().push(e);
    let r = p
        .complete(request("claude-opus-5-5"), Some(&sink))
        .await
        .unwrap();
    assert_eq!(r.message().text(), "Hello, wörld");
    assert!(!events.lock().unwrap().is_empty());
    let log = log.lock().unwrap();
    assert_eq!(log.len(), 3);
    let req = &log[2];
    assert_eq!(req.request_line, "POST /v1/messages HTTP/1.1");
    assert_eq!(req.header("x-api-key"), Some("test-key"));
    assert_eq!(req.header("anthropic-version"), Some(ANTHROPIC_VERSION));
    assert_eq!(req.header("anthropic-beta"), Some(FALLBACK_BETA));
    let body = req.json();
    assert_eq!(body["stream"], true);
    assert!(body.get("temperature").is_none());
}

#[tokio::test]
async fn e2e_non_retryable_and_exhausted() {
    let (base, log) = serve(vec![Canned::json(
        400,
        r#"{"type":"error","error":{"type":"invalid_request_error","message":"nope"}}"#,
    )])
    .await;
    let c = LlmConfig {
        base_url: Some(format!("{base}/v1/")),
        ..cfg()
    };
    let p = AnthropicProvider::with_options(&c, AnthropicOptions::default())
        .unwrap()
        .with_retry_policy(fast_retry());
    let e = p
        .complete(request("claude-opus-5-5"), None)
        .await
        .unwrap_err();
    assert!(
        matches!(&e, LlmError::BadRequest(m) if m.contains("nope")),
        "{e:?}"
    );
    assert_eq!(log.lock().unwrap().len(), 1);
    assert_eq!(
        log.lock().unwrap()[0].request_line,
        "POST /v1/messages HTTP/1.1"
    );

    let (base, log) = serve(vec![Canned::json(429, "{}"), Canned::json(429, "{}")]).await;
    let c = LlmConfig {
        base_url: Some(base),
        max_retries: 1,
        ..cfg()
    };
    let p = AnthropicProvider::with_options(&c, AnthropicOptions::default())
        .unwrap()
        .with_retry_policy(RetryPolicy {
            max_retries: 1,
            ..fast_retry()
        });
    assert!(matches!(
        p.complete(request("claude-opus-5-5"), None).await,
        Err(LlmError::RateLimited(_))
    ));
    assert_eq!(log.lock().unwrap().len(), 2);

    let (base, _) = serve(vec![Canned::json(
        401,
        r#"{"type":"error","error":{"type":"authentication_error","message":"bad key"}}"#,
    )])
    .await;
    let c = LlmConfig {
        base_url: Some(base),
        ..cfg()
    };
    let p = AnthropicProvider::with_options(&c, AnthropicOptions::default()).unwrap();
    assert!(matches!(
        p.complete(request("claude-opus-5-5"), None).await,
        Err(LlmError::Auth(_))
    ));
}

#[tokio::test]
async fn e2e_non_streaming() {
    let body = json!({"type":"message","model":"claude-opus-5-5","content":[{"type":"text","text":"ok"}],
        "stop_reason":"end_turn","usage":{"input_tokens":3,"output_tokens":1}});
    let (base, log) = serve(vec![Canned::json(200, &body.to_string())]).await;
    let c = LlmConfig {
        base_url: Some(base),
        ..cfg()
    };
    let p = AnthropicProvider::with_options(
        &c,
        AnthropicOptions {
            stream: false,
            ..AnthropicOptions::default()
        },
    )
    .unwrap();
    let r = p.complete(request("claude-opus-5-5"), None).await.unwrap();
    assert_eq!(r.message().text(), "ok");
    assert!(log.lock().unwrap()[0].json().get("stream").is_none());
}

#[tokio::test]
async fn connection_refused_is_retryable_transport() {
    // Bind then drop to get a port nobody listens on.
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let c = LlmConfig {
        base_url: Some(format!("http://127.0.0.1:{port}")),
        ..cfg()
    };
    let p = AnthropicProvider::with_options(&c, AnthropicOptions::default())
        .unwrap()
        .with_retry_policy(RetryPolicy {
            max_retries: 1,
            ..fast_retry()
        });
    let e = p
        .complete(request("claude-opus-5-5"), None)
        .await
        .unwrap_err();
    assert!(matches!(e, LlmError::Transport(_)), "{e:?}");
}
