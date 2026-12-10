mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::*;
use discovery_agent::{AgentSpec, OutcomeStatus, run_agent};
use discovery_core::{Phase, RunEvent, ToolError, ToolOutput};
use discovery_llm::{ContentBlock, LlmError, Role, StopReason, ToolResultContent};
use serde_json::json;

fn spec(tools: discovery_core::ToolRegistry) -> AgentSpec {
    AgentSpec::new(
        "tester",
        "Tester",
        Phase::Recon,
        "system prompt",
        "do the task",
        tools,
    )
}

/// Tool results of the last user message of a request.
fn last_results(req: &discovery_llm::LlmRequest) -> Vec<(String, bool, String)> {
    let last = req.messages.last().unwrap();
    assert_eq!(last.role, Role::User);
    last.content
        .iter()
        .filter_map(|b| match b {
            ContentBlock::ToolResult {
                tool_use_id,
                content,
                is_error,
            } => {
                let text = content
                    .iter()
                    .map(|c| match c {
                        ToolResultContent::Text { text } => text.clone(),
                        ToolResultContent::Image { .. } => "<image>".into(),
                    })
                    .collect::<Vec<_>>()
                    .join("|");
                Some((tool_use_id.clone(), *is_error, text))
            }
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn finish_ends_the_agent_and_writes_transcript() {
    let dir = tempfile::tempdir().unwrap();
    let run = run_context(dir.path());
    let mut rx = run.events.subscribe();
    let llm = Scripted::new(vec![finish("all done")]);
    let rt = runtime(llm.clone(), run.clone());
    let out = run_agent(spec(Default::default()), &rt).await;
    assert_eq!(out.status, OutcomeStatus::Finished);
    assert_eq!(out.summary, "all done");
    assert_eq!(out.open_items, vec!["next".to_string()]);
    assert_eq!(out.turns, 1);
    assert_eq!(out.agent_id, "tester-1");
    assert_eq!(rt.usage.total().llm_calls, 1);
    // finish is auto-added to the tool list.
    assert!(llm.requests()[0].tools.iter().any(|t| t.name == "finish"));
    assert_eq!(
        llm.requests()[0].model,
        "test-model",
        "provider prefix stripped"
    );
    let transcript = run.paths.transcripts_dir().join("tester-1.jsonl");
    let lines = std::fs::read_to_string(transcript).unwrap();
    assert!(
        lines.lines().count() >= 4,
        "start, task, assistant, results, outcome"
    );
    let mut kinds = vec![];
    while let Ok(env) = rx.try_recv() {
        kinds.push(match env.event {
            RunEvent::AgentSpawned { .. } => "spawned",
            RunEvent::ToolCallStarted { .. } => "started",
            RunEvent::ToolCallFinished { .. } => "finished",
            RunEvent::Usage { .. } => "usage",
            _ => "other",
        });
    }
    for k in ["spawned", "started", "finished", "usage"] {
        assert!(kinds.contains(&k), "missing {k} event");
    }
}

#[tokio::test]
async fn provider_metadata_goes_to_the_transcript() {
    let dir = tempfile::tempdir().unwrap();
    let run = run_context(dir.path());
    let mut stopped = resp(vec![ContentBlock::text("stopped")], StopReason::Refusal);
    if let Ok(r) = stopped.as_mut() {
        r.raw = Some(json!({"cli_result": {"safety_stops": 1, "num_turns": 2}, "wall_ms": 40}));
    }
    let rt = runtime(Scripted::new(vec![stopped]), run.clone());
    let out = run_agent(spec(Default::default()), &rt).await;
    assert_eq!(out.status, OutcomeStatus::Refused);
    let lines =
        std::fs::read_to_string(run.paths.transcripts_dir().join("tester-1.jsonl")).unwrap();
    let raw: Vec<serde_json::Value> = lines
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v["kind"] == "llm_raw")
        .collect();
    assert_eq!(raw.len(), 1, "one line per call: {lines}");
    assert_eq!(raw[0]["turn"], 1);
    assert_eq!(raw[0]["raw"]["cli_result"]["safety_stops"], 1);
}

#[tokio::test]
async fn plain_text_gets_one_nudge_then_ends() {
    let dir = tempfile::tempdir().unwrap();
    let llm = Scripted::new(vec![text("thinking out loud"), text("still talking")]);
    let rt = runtime(llm.clone(), run_context(dir.path()));
    let out = run_agent(spec(Default::default()), &rt).await;
    assert_eq!(out.status, OutcomeStatus::EndedWithoutFinish);
    assert_eq!(out.summary, "still talking");
    let reqs = llm.requests();
    assert_eq!(reqs.len(), 2);
    assert!(
        reqs[1]
            .messages
            .last()
            .unwrap()
            .text()
            .contains("without calling a tool")
    );
}

#[tokio::test]
async fn nudge_then_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let llm = Scripted::new(vec![text("hmm"), finish("ok")]);
    let rt = runtime(llm, run_context(dir.path()));
    let out = run_agent(spec(Default::default()), &rt).await;
    assert_eq!(out.status, OutcomeStatus::Finished);
}

#[tokio::test]
async fn refusal_stops_without_running_tools() {
    let dir = tempfile::tempdir().unwrap();
    let tool = Arc::new(FnTool::new("act", "test", false, |_, _| {
        Ok(ToolOutput::text("acted"))
    }));
    let counter = tool.calls.clone();
    let llm = Scripted::new(vec![resp(
        vec![tool_use("t1", "act", json!({}))],
        StopReason::Refusal,
    )]);
    let rt = runtime(llm, run_context(dir.path()));
    let out = run_agent(spec(registry(vec![tool])), &rt).await;
    assert_eq!(out.status, OutcomeStatus::Refused);
    assert_eq!(counter.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn tool_errors_and_unknown_tools_become_error_results() {
    let dir = tempfile::tempdir().unwrap();
    let fail = Arc::new(FnTool::new("fail", "test", false, |_, _| {
        Err(ToolError::failed("boom"))
    }));
    let llm = Scripted::new(vec![
        calls(vec![
            tool_use("a", "fail", json!({})),
            tool_use("b", "nope", json!({})),
        ]),
        finish("done"),
    ]);
    let rt = runtime(llm.clone(), run_context(dir.path()));
    let out = run_agent(spec(registry(vec![fail])), &rt).await;
    assert_eq!(out.status, OutcomeStatus::Finished);
    let results = last_results(&llm.requests()[1]);
    assert_eq!(results.len(), 2, "all results in ONE user message");
    assert_eq!(results[0].0, "a");
    assert!(results[0].1 && results[0].2.contains("boom"));
    assert_eq!(results[1].0, "b");
    assert!(results[1].1 && results[1].2.contains("unknown tool `nope`"));
}

#[tokio::test]
async fn read_only_tools_run_in_parallel_others_sequentially() {
    let dir = tempfile::tempdir().unwrap();
    let (active, max) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let r1 = FnTool::new("read1", "test", true, |_, _| Ok(ToolOutput::text("r1")))
        .with_delay(150)
        .shared_concurrency(active.clone(), max.clone());
    let r2 = FnTool::new("read2", "test", true, |_, _| Ok(ToolOutput::text("r2")))
        .with_delay(150)
        .shared_concurrency(active.clone(), max.clone());
    let (wactive, wmax) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let w1 = FnTool::new("write1", "test", false, |_, _| Ok(ToolOutput::text("w1")))
        .with_delay(50)
        .shared_concurrency(wactive.clone(), wmax.clone());
    let w2 = FnTool::new("write2", "test", false, |_, _| Ok(ToolOutput::text("w2")))
        .with_delay(50)
        .shared_concurrency(wactive, wmax.clone());
    let llm = Scripted::new(vec![
        calls(vec![
            tool_use("1", "read1", json!({})),
            tool_use("2", "read2", json!({})),
            tool_use("3", "write1", json!({})),
            tool_use("4", "write2", json!({})),
        ]),
        finish("done"),
    ]);
    let rt = runtime(llm.clone(), run_context(dir.path()));
    let tools = registry(vec![Arc::new(r1), Arc::new(r2), Arc::new(w1), Arc::new(w2)]);
    let out = run_agent(spec(tools), &rt).await;
    assert_eq!(out.status, OutcomeStatus::Finished);
    assert_eq!(max.load(Ordering::SeqCst), 2, "read-only tools overlapped");
    assert_eq!(
        wmax.load(Ordering::SeqCst),
        1,
        "write tools ran one at a time"
    );
    let ids: Vec<String> = last_results(&llm.requests()[1])
        .into_iter()
        .map(|r| r.0)
        .collect();
    assert_eq!(ids, vec!["1", "2", "3", "4"], "results keep the call order");
}

#[tokio::test]
async fn oversized_output_is_truncated_and_spilled() {
    let dir = tempfile::tempdir().unwrap();
    let run = run_context(dir.path());
    let big = Arc::new(FnTool::new("big", "test", true, |_, _| {
        Ok(ToolOutput::text("x".repeat(20_000)))
    }));
    let llm = Scripted::new(vec![
        calls(vec![tool_use("call/1", "big", json!({}))]),
        finish("done"),
    ]);
    let rt = runtime(llm.clone(), run.clone());
    run_agent(spec(registry(vec![big])), &rt).await;
    let results = last_results(&llm.requests()[1]);
    let text = &results[0].2;
    assert!(text.len() < 13_000);
    assert!(text.contains("output truncated: 20000 chars"));
    assert!(text.contains("transcripts/tester-1/call-1.txt"));
    let saved = std::fs::read_to_string(
        run.paths
            .transcripts_dir()
            .join("tester-1")
            .join("call-1.txt"),
    )
    .unwrap();
    assert_eq!(saved.len(), 20_000);
}

#[tokio::test]
async fn max_tokens_with_tool_use_returns_retry_error() {
    let dir = tempfile::tempdir().unwrap();
    let tool = Arc::new(FnTool::new("act", "test", false, |_, _| {
        Ok(ToolOutput::text("acted"))
    }));
    let counter = tool.calls.clone();
    let llm = Scripted::new(vec![
        resp(
            vec![tool_use("t1", "act", json!({"partial": true}))],
            StopReason::MaxTokens,
        ),
        finish("done"),
    ]);
    let rt = runtime(llm.clone(), run_context(dir.path()));
    let out = run_agent(spec(registry(vec![tool])), &rt).await;
    assert_eq!(out.status, OutcomeStatus::Finished);
    assert_eq!(counter.load(Ordering::SeqCst), 0);
    let results = last_results(&llm.requests()[1]);
    assert!(results[0].1 && results[0].2.contains("max_tokens"));
}

#[tokio::test]
async fn conversation_is_append_only_and_warns_near_turn_limit() {
    let dir = tempfile::tempdir().unwrap();
    let tool = Arc::new(FnTool::new("act", "test", false, |_, _| {
        Ok(ToolOutput::text("acted"))
    }));
    let script = (0..6)
        .map(|i| calls(vec![tool_use(&format!("t{i}"), "act", json!({}))]))
        .collect();
    let llm = Scripted::new(script);
    let rt = runtime(llm.clone(), run_context(dir.path()));
    let out = run_agent(spec(registry(vec![tool])).with_max_turns(4), &rt).await;
    assert_eq!(out.status, OutcomeStatus::MaxTurns);
    let reqs = llm.requests();
    assert_eq!(reqs.len(), 4);
    for w in reqs.windows(2) {
        let (a, b) = (&w[0].messages, &w[1].messages);
        assert!(b.len() > a.len());
        assert_eq!(&b[..a.len()], &a[..], "earlier messages must never change");
    }
    let warned: Vec<String> = reqs
        .iter()
        .map(|r| r.messages.last().unwrap().text())
        .filter(|t| t.contains("Turn budget"))
        .collect();
    assert!(!warned.is_empty(), "turn warnings appended");
    assert!(warned.iter().any(|t| t.contains("3 of 4")));
}

#[tokio::test]
async fn image_budget_caps_images_in_history() {
    let dir = tempfile::tempdir().unwrap();
    let shot = Arc::new(FnTool::new("shot", "browser", false, |_, _| {
        Ok(ToolOutput::text("E-001").with_image("image/png", PNG_1X1))
    }));
    let llm = Scripted::new(vec![
        calls(vec![tool_use("a", "shot", json!({}))]),
        calls(vec![tool_use("b", "shot", json!({}))]),
        finish("done"),
    ]);
    let mut rt = runtime(llm.clone(), run_context(dir.path()));
    rt.max_images = 1;
    run_agent(spec(registry(vec![shot])), &rt).await;
    let reqs = llm.requests();
    assert!(last_results(&reqs[1])[0].2.contains("<image>"));
    let second = &last_results(&reqs[2])[0].2;
    assert!(!second.contains("<image>") && second.contains("image omitted"));
}

#[tokio::test]
async fn a_provider_without_images_is_told_it_cannot_view_them() {
    let dir = tempfile::tempdir().unwrap();
    let shot = Arc::new(FnTool::new("shot", "browser", false, |_, _| {
        Ok(ToolOutput::text("Saved screenshot as evidence E-001").with_image("image/png", PNG_1X1))
    }));
    let mut blind = Arc::into_inner(Scripted::new(vec![
        calls(vec![tool_use("a", "shot", json!({}))]),
        finish("done"),
    ]))
    .unwrap();
    blind.images = false;
    let llm = Arc::new(blind);
    let rt = runtime(llm.clone(), run_context(dir.path()));
    run_agent(spec(registry(vec![shot])), &rt).await;
    // From the first screenshot: no image, and nothing that reads like a budget to wait out.
    let first = &last_results(&llm.requests()[1])[0].2;
    assert!(!first.contains("<image>"), "{first}");
    assert!(!first.contains("budget"), "{first}");
    assert!(first.contains("cannot view images"), "{first}");
    assert!(first.contains("browser_snapshot") && first.contains("browser_measure"));
    assert!(first.contains("E-001"), "the evidence id stays: {first}");
}

#[tokio::test]
async fn retryable_errors_are_retried() {
    let dir = tempfile::tempdir().unwrap();
    let llm = Scripted::new(vec![
        Err(LlmError::RateLimited("slow down".into())),
        finish("ok"),
    ]);
    let rt = runtime(llm.clone(), run_context(dir.path()));
    let out = run_agent(spec(Default::default()), &rt).await;
    assert_eq!(out.status, OutcomeStatus::Finished);
    assert_eq!(llm.requests().len(), 2);
}

#[tokio::test]
async fn auth_errors_fail_fatally() {
    let dir = tempfile::tempdir().unwrap();
    let llm = Scripted::new(vec![Err(LlmError::Auth("bad key".into()))]);
    let rt = runtime(llm, run_context(dir.path()));
    let out = run_agent(spec(Default::default()), &rt).await;
    assert_eq!(out.status, OutcomeStatus::Failed);
    assert!(out.fatal);
}

#[tokio::test]
async fn cancellation_stops_the_agent() {
    let dir = tempfile::tempdir().unwrap();
    let run = run_context(dir.path());
    run.cancel.cancel();
    let llm = Scripted::new(vec![finish("never")]);
    let rt = runtime(llm.clone(), run);
    let out = run_agent(spec(Default::default()), &rt).await;
    assert_eq!(out.status, OutcomeStatus::Cancelled);
    assert!(llm.requests().is_empty());
}

#[tokio::test]
async fn budget_exhaustion_stops_the_agent() {
    let dir = tempfile::tempdir().unwrap();
    let tool = Arc::new(FnTool::new("act", "test", false, |_, _| {
        Ok(ToolOutput::text("acted"))
    }));
    let script = (0..5)
        .map(|i| calls(vec![tool_use(&format!("t{i}"), "act", json!({}))]))
        .collect();
    let llm = Scripted::new(script);
    // Each call costs $0.01 → with $0.025: 40% (no warning), 80% (warning), 120% (stop).
    let rt = runtime(llm.clone(), run_context(dir.path())).with_budget(Some(0.025));
    let out = run_agent(spec(registry(vec![tool])), &rt).await;
    assert_eq!(out.status, OutcomeStatus::Budget);
    assert_eq!(llm.requests().len(), 3);
    assert!(
        !llm.requests()[1]
            .messages
            .last()
            .unwrap()
            .text()
            .contains("Run budget")
    );
    assert!(
        llm.requests()[2]
            .messages
            .last()
            .unwrap()
            .text()
            .contains("Run budget")
    );
}
