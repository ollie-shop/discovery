//! The agent loop.
//!
//! system + task → LLM → tool calls (read-only batches in parallel, others in order) → one
//! user message with every result → repeat until `finish`, max turns, budget, refusal,
//! cancellation, or a second consecutive plain-text turn. The conversation is strictly
//! append-only: earlier messages are never edited or removed.

use std::sync::Arc;
use std::time::Instant;

use discovery_core::event::{AgentInfo, AgentStatus};
use discovery_core::{
    RunEvent, Tool, ToolContent, ToolCtx, ToolError, ToolOutput, ToolRegistry, Usage,
};
use discovery_llm::{
    ContentBlock, LlmError, LlmRequest, LlmResponse, Message, Role, StopReason, StreamEvent,
    ToolDef, ToolResultContent,
};
use serde_json::{Value, json};

use crate::board::{FinishInput, finish_tool};
use crate::runtime::{AgentOutcome, AgentRuntime, AgentSpec, OutcomeStatus};
use crate::transcript::Transcript;
use crate::util::{char_boundary, slug, truncate};

const WARN_THRESHOLDS: [f64; 3] = [0.70, 0.85, 0.95];
const NUDGE: &str = "You replied without calling a tool. Use your tools to make progress, or call `finish` \
(summary + open_items) if you are done. Plain-text replies do not record anything.";
const NUDGE_MAX_TOKENS: &str = "Your reply was cut off at the max_tokens limit. Keep replies short: record \
findings with tools, or call `finish` if you are done.";

struct Call {
    id: String,
    name: String,
    input: Value,
}

struct Executed {
    result: Result<ToolOutput, ToolError>,
    duration_ms: u64,
}

/// Run one agent to completion. Never panics on provider/tool errors: they become the outcome.
pub async fn run_agent(spec: AgentSpec, rt: &AgentRuntime) -> AgentOutcome {
    let agent_id = spec
        .id
        .clone()
        .unwrap_or_else(|| rt.usage.next_agent_id(&spec.role));
    let mut tools = spec.tools.clone();
    if tools.get("finish").is_none() {
        tools.register(finish_tool());
    }
    let events = rt.run.events.clone();
    events.emit(RunEvent::AgentSpawned {
        agent: AgentInfo {
            id: agent_id.clone(),
            parent: spec.parent.clone(),
            role: spec.role.clone(),
            name: spec.name.clone(),
            phase: spec.phase,
            task: truncate(&spec.task, 600),
            model: rt.display_model(),
        },
    });
    let status = |s: AgentStatus, detail: &str| {
        events.emit(RunEvent::AgentStatus {
            agent_id: agent_id.clone(),
            status: s,
            detail: detail.to_string(),
        });
    };
    status(AgentStatus::Running, "");

    let transcript = Transcript::new(rt.run.paths.transcripts_dir(), &agent_id);
    transcript.write(
        "start",
        json!({
            "agent_id": agent_id, "role": spec.role, "name": spec.name, "phase": spec.phase,
            "model": rt.display_model(), "max_turns": spec.max_turns, "tools": tools.names(),
            "system": spec.system,
        }),
    );

    let tool_defs: Vec<ToolDef> = tools
        .specs()
        .into_iter()
        .map(|s| ToolDef {
            name: s.name,
            description: s.description,
            input_schema: s.input_schema,
        })
        .collect();
    let allow_images = rt.llm.capabilities().images;
    let ctx = ToolCtx {
        run: rt.run.clone(),
        agent_id: agent_id.clone(),
        phase: spec.phase,
    };

    let mut messages: Vec<Message> = vec![Message::user_text(spec.task.clone())];
    transcript.message(0, &messages[0]);

    let mut st = LoopState {
        images_used: 0,
        turn_warned: 0,
        budget_warned: 0,
    };
    let mut usage = Usage::default();
    let mut turns: u32 = 0;
    let mut plain_text_turns = 0u32;
    let mut last_text = String::new();

    let finish = |status_: OutcomeStatus,
                  summary: String,
                  open_items: Vec<String>,
                  error: Option<String>,
                  fatal: bool,
                  turns: u32,
                  usage: Usage| {
        let agent_status = match status_ {
            OutcomeStatus::Cancelled => AgentStatus::Cancelled,
            OutcomeStatus::Refused | OutcomeStatus::Failed => AgentStatus::Failed,
            _ => AgentStatus::Done,
        };
        let detail = error.clone().unwrap_or_else(|| truncate(&summary, 200));
        status(agent_status, &detail);
        let outcome = AgentOutcome {
            agent_id: agent_id.clone(),
            role: spec.role.clone(),
            name: spec.name.clone(),
            status: status_,
            summary,
            open_items,
            turns,
            usage,
            error,
            fatal,
        };
        transcript.write("outcome", json!({ "outcome": outcome }));
        outcome
    };

    loop {
        if rt.run.is_cancelled() {
            return finish(
                OutcomeStatus::Cancelled,
                last_text,
                vec![],
                Some("cancelled".into()),
                false,
                turns,
                usage,
            );
        }
        if rt.budget_exhausted() {
            return finish(
                OutcomeStatus::Budget,
                last_text,
                vec![],
                Some("run budget exhausted".into()),
                false,
                turns,
                usage,
            );
        }
        if turns >= spec.max_turns {
            return finish(
                OutcomeStatus::MaxTurns,
                last_text,
                vec![],
                None,
                false,
                turns,
                usage,
            );
        }

        status(AgentStatus::Thinking, "");
        let req = LlmRequest {
            model: rt.request_model(),
            system: spec.system.clone(),
            messages: messages.clone(),
            tools: tool_defs.clone(),
            max_tokens: rt.max_tokens,
            effort: spec.effort,
            agent_id: agent_id.clone(),
        };
        let resp = match complete_with_retry(rt, req, &agent_id).await {
            Ok(r) => r,
            Err(LlmError::Cancelled) => {
                return finish(
                    OutcomeStatus::Cancelled,
                    last_text,
                    vec![],
                    Some("cancelled".into()),
                    false,
                    turns,
                    usage,
                );
            }
            Err(e) => {
                let fatal = matches!(e, LlmError::Auth(_) | LlmError::Config(_));
                events.warn(format!("{agent_id}: LLM call failed: {e}"));
                return finish(
                    OutcomeStatus::Failed,
                    last_text,
                    vec![],
                    Some(e.to_string()),
                    fatal,
                    turns,
                    usage,
                );
            }
        };
        turns += 1;
        if let Some(raw) = &resp.raw {
            transcript.write("llm_raw", json!({ "turn": turns, "raw": raw }));
        }

        let mut call_usage = resp.usage.clone();
        if call_usage.llm_calls == 0 {
            call_usage.llm_calls = 1;
        }
        usage.add(&call_usage);
        rt.usage.add(&agent_id, &call_usage);
        events.emit(RunEvent::Usage {
            agent_id: agent_id.clone(),
            usage: call_usage,
        });

        let mut content = resp.content.clone();
        if content.is_empty() {
            content.push(ContentBlock::text("(empty response)"));
        }
        let assistant = Message {
            role: Role::Assistant,
            content,
        };
        transcript.message(turns, &assistant);
        let text = assistant.text();
        if !text.trim().is_empty() {
            events.emit(RunEvent::AgentMessage {
                agent_id: agent_id.clone(),
                text: text.clone(),
            });
            last_text = text;
        }
        let calls: Vec<Call> = assistant
            .tool_uses()
            .into_iter()
            .map(|(id, name, input)| Call {
                id: id.to_string(),
                name: name.to_string(),
                input: input.clone(),
            })
            .collect();
        messages.push(assistant);

        if resp.stop_reason == StopReason::Refusal {
            return finish(
                OutcomeStatus::Refused,
                last_text,
                vec![],
                Some("the provider refused this turn; its tool calls were not executed".into()),
                false,
                turns,
                usage,
            );
        }

        let warnings = st.warnings(turns, spec.max_turns, rt);

        if calls.is_empty() {
            plain_text_turns += 1;
            if plain_text_turns >= 2 {
                return finish(
                    OutcomeStatus::EndedWithoutFinish,
                    last_text,
                    vec![],
                    None,
                    false,
                    turns,
                    usage,
                );
            }
            let nudge = if resp.stop_reason == StopReason::MaxTokens {
                NUDGE_MAX_TOKENS
            } else {
                NUDGE
            };
            let mut blocks = vec![ContentBlock::text(nudge)];
            blocks.extend(warnings.into_iter().map(ContentBlock::text));
            let msg = Message {
                role: Role::User,
                content: blocks,
            };
            transcript.message(turns, &msg);
            messages.push(msg);
            continue;
        }
        plain_text_turns = 0;

        status(
            AgentStatus::Acting,
            &calls
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        );
        for c in &calls {
            events.emit(RunEvent::ToolCallStarted {
                agent_id: agent_id.clone(),
                call_id: c.id.clone(),
                tool: c.name.clone(),
                input: event_input(&c.input),
            });
        }

        let executed: Vec<Executed> = if resp.stop_reason == StopReason::MaxTokens {
            calls
                .iter()
                .map(|_| Executed {
                    result: Err(ToolError::InvalidInput(format!(
                        "your response hit the max_tokens limit ({}) while writing tool calls, so this call was \
                         not executed (its input may be incomplete). Retry with a smaller input: split large \
                         content into several calls and keep text short.",
                        rt.max_tokens
                    ))),
                    duration_ms: 0,
                })
                .collect()
        } else {
            execute_calls(&tools, &ctx, &calls).await
        };

        let mut blocks: Vec<ContentBlock> = Vec::with_capacity(calls.len() + warnings.len());
        let mut finished: Option<FinishInput> = None;
        for (call, ex) in calls.iter().zip(executed) {
            let ok = ex.result.is_ok();
            let (content, summary) = match ex.result {
                Ok(out) => {
                    let summary = out.summary.clone();
                    (
                        st.convert_output(rt, &agent_id, &call.id, out, allow_images),
                        summary,
                    )
                }
                Err(e) => {
                    let msg = format!("Error: {e}");
                    (
                        vec![ToolResultContent::Text { text: msg.clone() }],
                        truncate(&msg, 160),
                    )
                }
            };
            if ok && call.name == "finish" {
                finished = Some(serde_json::from_value(call.input.clone()).unwrap_or_default());
            }
            events.emit(RunEvent::ToolCallFinished {
                agent_id: agent_id.clone(),
                call_id: call.id.clone(),
                tool: call.name.clone(),
                ok,
                summary,
                duration_ms: ex.duration_ms,
            });
            blocks.push(ContentBlock::ToolResult {
                tool_use_id: call.id.clone(),
                content,
                is_error: !ok,
            });
        }
        blocks.extend(warnings.into_iter().map(ContentBlock::text));
        let msg = Message {
            role: Role::User,
            content: blocks,
        };
        transcript.message(turns, &msg);
        messages.push(msg);

        if let Some(f) = finished {
            let summary = if f.summary.trim().is_empty() {
                last_text
            } else {
                f.summary
            };
            return finish(
                OutcomeStatus::Finished,
                summary,
                f.open_items,
                None,
                false,
                turns,
                usage,
            );
        }
    }
}

struct LoopState {
    images_used: usize,
    turn_warned: usize,
    budget_warned: usize,
}

impl LoopState {
    /// Warnings for newly crossed 70/85/95% thresholds of turns and budget.
    fn warnings(&mut self, turns: u32, max_turns: u32, rt: &AgentRuntime) -> Vec<String> {
        let mut out = Vec::new();
        let frac = if max_turns == 0 {
            1.0
        } else {
            turns as f64 / max_turns as f64
        };
        let crossed = WARN_THRESHOLDS.iter().filter(|t| frac >= **t).count();
        if crossed > self.turn_warned {
            self.turn_warned = crossed;
            let left = max_turns.saturating_sub(turns);
            let advice = if crossed >= 3 {
                "Call `finish` now (summary + open_items); anything not recorded on the board is lost."
            } else {
                "Prioritize: record your most important findings on the board and plan to call `finish` soon."
            };
            out.push(format!(
                "⚠ Turn budget: {turns} of {max_turns} turns used ({:.0}%), {left} left. {advice}",
                frac * 100.0
            ));
        }
        if let Some(budget) = rt.budget_usd {
            let bfrac = rt.budget_fraction();
            let crossed = WARN_THRESHOLDS.iter().filter(|t| bfrac >= **t).count();
            if crossed > self.budget_warned {
                self.budget_warned = crossed;
                out.push(format!(
                    "⚠ Run budget: {:.0}% of ${budget:.2} spent. Record what matters and call `finish` soon.",
                    bfrac * 100.0
                ));
            }
        }
        out
    }

    /// Tool output → tool_result content: oversized text spilled to a file, images within budget.
    fn convert_output(
        &mut self,
        rt: &AgentRuntime,
        agent_id: &str,
        call_id: &str,
        out: ToolOutput,
        allow_images: bool,
    ) -> Vec<ToolResultContent> {
        let text = out.text_content();
        let mut content = Vec::new();
        let max = rt.max_tool_output_chars;
        if text.chars().count() > max {
            let dir = rt.run.paths.transcripts_dir().join(agent_id);
            let file = dir.join(format!("{}.txt", slug(call_id)));
            let saved = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&file, &text));
            let rel = rt.run.paths.relative(&file);
            let keep = max.saturating_sub(400).max(200);
            let head = &text[..char_boundary(&text, keep)];
            let note = match saved {
                Ok(()) => format!(
                    "\n\n[output truncated: {} chars total, showing the first {keep}. Full output saved to `{rel}`.]",
                    text.chars().count()
                ),
                Err(e) => format!(
                    "\n\n[output truncated: {} chars total (could not save full output: {e}).]",
                    text.chars().count()
                ),
            };
            content.push(ToolResultContent::Text {
                text: format!("{head}{note}"),
            });
        } else if !text.is_empty() {
            content.push(ToolResultContent::Text { text });
        }
        for c in out.content {
            if let ToolContent::Image { media_type, data } = c {
                if !allow_images {
                    content.push(ToolResultContent::Text {
                        text: IMAGE_NOT_VIEWABLE.into(),
                    });
                } else if self.images_used < rt.max_images {
                    self.images_used += 1;
                    content.push(ToolResultContent::Image { media_type, data });
                } else {
                    content.push(ToolResultContent::Text {
                        text: "[image omitted: image budget for this conversation reached; refer to the evidence id instead]"
                            .into(),
                    });
                }
            }
        }
        if content.is_empty() {
            content.push(ToolResultContent::Text {
                text: if out.summary.is_empty() {
                    "ok".into()
                } else {
                    out.summary
                },
            });
        }
        content
    }
}

/// Stands in for a tool's image when the provider cannot pass images (ADR 0021). It must not read
/// like a limit that runs out, or the model keeps taking screenshots to look at.
const IMAGE_NOT_VIEWABLE: &str = "[image not shown: this model cannot view images. A screenshot is still saved as \
     evidence (its id is above) for the report's readers; judge the page with browser_snapshot (text and \
     structure) and browser_measure (sizes and positions) instead.]";

/// Execute calls: consecutive read-only calls run concurrently, others one at a time, `finish`
/// last. Results are returned in the original order.
async fn execute_calls(tools: &ToolRegistry, ctx: &ToolCtx, calls: &[Call]) -> Vec<Executed> {
    let mut results: Vec<Option<Executed>> = (0..calls.len()).map(|_| None).collect();
    let order: Vec<usize> = (0..calls.len())
        .filter(|i| calls[*i].name != "finish")
        .chain((0..calls.len()).filter(|i| calls[*i].name == "finish"))
        .collect();
    let mut i = 0;
    while i < order.len() {
        let idx = order[i];
        let read_only = tools
            .get(&calls[idx].name)
            .map(|t| t.spec().read_only)
            .unwrap_or(false);
        if read_only {
            let mut batch = vec![idx];
            while i + batch.len() < order.len() {
                let next = order[i + batch.len()];
                if tools
                    .get(&calls[next].name)
                    .map(|t| t.spec().read_only)
                    .unwrap_or(false)
                {
                    batch.push(next);
                } else {
                    break;
                }
            }
            let futs = batch.iter().map(|&j| execute_one(tools, ctx, &calls[j]));
            let outs = futures::future::join_all(futs).await;
            for (j, ex) in batch.iter().zip(outs) {
                results[*j] = Some(ex);
            }
            i += batch.len();
        } else {
            results[idx] = Some(execute_one(tools, ctx, &calls[idx]).await);
            i += 1;
        }
    }
    results
        .into_iter()
        .map(|r| {
            r.unwrap_or(Executed {
                result: Err(ToolError::failed("not executed")),
                duration_ms: 0,
            })
        })
        .collect()
}

async fn execute_one(tools: &ToolRegistry, ctx: &ToolCtx, call: &Call) -> Executed {
    let start = Instant::now();
    let result = match tools.get(&call.name) {
        None => Err(ToolError::InvalidInput(format!(
            "unknown tool `{}`. Available tools: {}",
            call.name,
            tools.names().join(", ")
        ))),
        Some(_) if call.input.get("INVALID_JSON").is_some() => {
            Err(ToolError::InvalidInput(format!(
                "your arguments for `{}` were not valid JSON, so the tool did not run. Resend the call \
             with one complete JSON object (check closing braces/brackets and escape quotes and \
             newlines inside strings). Received: {}",
                call.name,
                discovery_core::tool::first_line(
                    call.input["INVALID_JSON"].as_str().unwrap_or_default(),
                    160
                )
            )))
        }
        Some(tool) => run_tool(tool, ctx, call.input.clone()).await,
    };
    Executed {
        result,
        duration_ms: start.elapsed().as_millis() as u64,
    }
}

async fn run_tool(
    tool: Arc<dyn Tool>,
    ctx: &ToolCtx,
    input: Value,
) -> Result<ToolOutput, ToolError> {
    if ctx.run.is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    // Some providers send `null` or a JSON string for empty / stringified inputs.
    let input = match input {
        Value::Null => json!({}),
        Value::String(s) => serde_json::from_str::<Value>(&s).unwrap_or(Value::String(s)),
        v => v,
    };
    tokio::select! {
        r = tool.call(ctx, input) => r,
        _ = ctx.run.cancel.cancelled() => Err(ToolError::Cancelled),
    }
}

async fn complete_with_retry(
    rt: &AgentRuntime,
    req: LlmRequest,
    agent_id: &str,
) -> Result<LlmResponse, LlmError> {
    let events = rt.run.events.clone();
    let aid = agent_id.to_string();
    let stream = rt.stream_deltas;
    let sink = move |ev: StreamEvent| {
        if let (true, StreamEvent::TextDelta(text)) = (stream, ev) {
            events.emit(RunEvent::LlmDelta {
                agent_id: aid.clone(),
                text,
            });
        }
    };
    let mut attempt = 0u32;
    loop {
        let res = tokio::select! {
            r = rt.llm.complete(req.clone(), Some(&sink)) => r,
            _ = rt.run.cancel.cancelled() => return Err(LlmError::Cancelled),
        };
        match res {
            Ok(r) => return Ok(r),
            Err(e) if e.is_retryable() && attempt < rt.retry.max_retries => {
                let delay = rt.retry.delay(attempt);
                rt.run.events.warn(format!(
                    "{agent_id}: LLM error ({e}); retry {}/{} in {:.1}s",
                    attempt + 1,
                    rt.retry.max_retries,
                    delay.as_secs_f64()
                ));
                attempt += 1;
                tokio::select! {
                    _ = tokio::time::sleep(delay) => {}
                    _ = rt.run.cancel.cancelled() => return Err(LlmError::Cancelled),
                }
            }
            Err(e) => return Err(e),
        }
    }
}

/// Large inputs (e.g. file contents) are shortened in events; the transcript keeps them.
fn event_input(input: &Value) -> Value {
    let s = input.to_string();
    if s.len() > 4000 {
        json!({ "_truncated": truncate(&s, 4000) })
    } else {
        input.clone()
    }
}
