#![allow(dead_code)]

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use chrono::Utc;
use discovery_agent::{AgentRuntime, RetryPolicy};
use discovery_core::model::{Evidence, EvidenceConfidence, EvidenceKind};
use discovery_core::{
    Blackboard, EventBus, RunContext, RunPaths, TargetContext, Tool, ToolCtx, ToolError,
    ToolOutput, ToolRegistry, ToolSpec, Toolset, ToolsetFactory, ToolsetSession, Usage,
};
use discovery_llm::{
    ContentBlock, LlmError, LlmProvider, LlmRequest, LlmResponse, ProviderCapabilities, StopReason,
    StreamSink,
};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

pub fn run_context(dir: &std::path::Path) -> RunContext {
    let events = EventBus::new(65_536);
    let paths = RunPaths::new(dir.join("run"));
    paths.create_all().unwrap();
    RunContext {
        run_id: "test-run".into(),
        paths,
        target: TargetContext::from_input("https://shop.example.com/cart"),
        profile: "generic".into(),
        events: events.clone(),
        blackboard: Arc::new(Blackboard::new(events)),
        cancel: CancellationToken::new(),
        settings: Arc::new(json!({})),
    }
}

pub fn runtime(llm: Arc<dyn LlmProvider>, run: RunContext) -> AgentRuntime {
    let mut rt = AgentRuntime::new(llm, "scripted/test-model", run);
    rt.retry = RetryPolicy {
        max_retries: 2,
        base_delay: Duration::from_millis(1),
        max_delay: Duration::from_millis(5),
    };
    rt
}

// ------------------------------------------------------------------ scripted provider

pub struct Scripted {
    pub queue: Mutex<VecDeque<Result<LlmResponse, LlmError>>>,
    pub requests: Mutex<Vec<LlmRequest>>,
    pub images: bool,
}

impl Scripted {
    pub fn new(script: Vec<Result<LlmResponse, LlmError>>) -> Arc<Self> {
        Arc::new(Scripted {
            queue: Mutex::new(script.into()),
            requests: Mutex::default(),
            images: true,
        })
    }
    pub fn requests(&self) -> Vec<LlmRequest> {
        self.requests.lock().unwrap().clone()
    }
}

pub fn resp(content: Vec<ContentBlock>, stop: StopReason) -> Result<LlmResponse, LlmError> {
    Ok(LlmResponse {
        content,
        stop_reason: stop,
        usage: Usage {
            llm_calls: 1,
            input_tokens: 100,
            output_tokens: 10,
            cost_usd: Some(0.01),
            ..Default::default()
        },
        model: "test-model".into(),
        raw: None,
    })
}

pub fn tool_use(id: &str, name: &str, input: Value) -> ContentBlock {
    ContentBlock::ToolUse {
        id: id.into(),
        name: name.into(),
        input,
    }
}

pub fn calls(uses: Vec<ContentBlock>) -> Result<LlmResponse, LlmError> {
    resp(uses, StopReason::ToolUse)
}

pub fn text(t: &str) -> Result<LlmResponse, LlmError> {
    resp(vec![ContentBlock::text(t)], StopReason::EndTurn)
}

pub fn finish(summary: &str) -> Result<LlmResponse, LlmError> {
    calls(vec![tool_use(
        "fin",
        "finish",
        json!({"summary": summary, "open_items": ["next"]}),
    )])
}

#[async_trait]
impl LlmProvider for Scripted {
    fn id(&self) -> &str {
        "scripted"
    }
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            native_tools: true,
            images: self.images,
            streaming: false,
        }
    }
    async fn complete(
        &self,
        req: LlmRequest,
        _on: Option<StreamSink<'_>>,
    ) -> Result<LlmResponse, LlmError> {
        self.requests.lock().unwrap().push(req);
        self.queue
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| finish("script exhausted"))
    }
}

// ------------------------------------------------------------------ fake tools

pub type Behavior = Arc<dyn Fn(&ToolCtx, Value) -> Result<ToolOutput, ToolError> + Send + Sync>;

pub struct FnTool {
    pub spec: ToolSpec,
    pub calls: Arc<AtomicUsize>,
    pub active: Arc<AtomicUsize>,
    pub max_active: Arc<AtomicUsize>,
    pub delay: Duration,
    pub behavior: Behavior,
}

impl FnTool {
    pub fn new(
        name: &str,
        category: &str,
        read_only: bool,
        behavior: impl Fn(&ToolCtx, Value) -> Result<ToolOutput, ToolError> + Send + Sync + 'static,
    ) -> Self {
        FnTool {
            spec: ToolSpec {
                name: name.into(),
                description: format!("test tool {name}"),
                input_schema: json!({"type": "object"}),
                read_only,
                category: category.into(),
            },
            calls: Arc::default(),
            active: Arc::default(),
            max_active: Arc::default(),
            delay: Duration::ZERO,
            behavior: Arc::new(behavior),
        }
    }
    pub fn with_delay(mut self, ms: u64) -> Self {
        self.delay = Duration::from_millis(ms);
        self
    }
    pub fn shared_concurrency(mut self, active: Arc<AtomicUsize>, max: Arc<AtomicUsize>) -> Self {
        self.active = active;
        self.max_active = max;
        self
    }
}

#[async_trait]
impl Tool for FnTool {
    fn spec(&self) -> ToolSpec {
        self.spec.clone()
    }
    async fn call(&self, ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let now = self.active.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_active.fetch_max(now, Ordering::SeqCst);
        if !self.delay.is_zero() {
            tokio::time::sleep(self.delay).await;
        }
        self.active.fetch_sub(1, Ordering::SeqCst);
        (self.behavior)(ctx, input)
    }
}

pub fn registry(tools: Vec<Arc<dyn Tool>>) -> ToolRegistry {
    let mut r = ToolRegistry::new();
    r.extend(tools);
    r
}

// ------------------------------------------------------------------ fake data + browser

/// What the fake `data_event_scan` returns.
pub const FAKE_EVENT_SCAN: &str = "event scan · confirmed | shipping | error:FAKE_SCAN_ROW";

pub fn fake_data_tools() -> ToolRegistry {
    registry(vec![
        Arc::new(FnTool::new("data_catalog", "data", true, |_, _| {
            Ok(ToolOutput::json(
                &json!({"tables": {"sessions": 60000, "events": 410000, "conversions": 1500}}),
            ))
        })),
        Arc::new(FnTool::new("data_funnel", "data", true, |_, _| {
            Ok(ToolOutput::json(
                &json!({"steps": [{"key": "cart", "sessions": 60000}, {"key": "purchase", "sessions": 1500}]}),
            ))
        })),
        Arc::new(FnTool::new("data_event_scan", "data", true, |_, _| {
            Ok(ToolOutput::text(FAKE_EVENT_SCAN))
        })),
    ])
}

/// A 1×1 transparent PNG.
pub const PNG_1X1: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";

struct Session {
    closed: Arc<AtomicUsize>,
}

#[async_trait]
impl ToolsetSession for Session {
    async fn close(&self) {
        self.closed.fetch_add(1, Ordering::SeqCst);
    }
}

#[derive(Default)]
pub struct FakeBrowser {
    pub created: Arc<AtomicUsize>,
    pub closed: Arc<AtomicUsize>,
}

#[async_trait]
impl ToolsetFactory for FakeBrowser {
    fn describe(&self) -> String {
        "fake browser".into()
    }
    async fn create(&self, _run: &RunContext, _label: &str) -> Result<Toolset, ToolError> {
        self.created.fetch_add(1, Ordering::SeqCst);
        let ok = |msg: &'static str| move |_: &ToolCtx, _: Value| Ok(ToolOutput::text(msg));
        let tools = registry(vec![
            Arc::new(FnTool::new(
                "browser_navigate",
                "browser",
                false,
                ok("Navigated. Title: Example shop"),
            )),
            Arc::new(FnTool::new(
                "browser_set_device",
                "browser",
                false,
                ok("Device set."),
            )),
            Arc::new(FnTool::new(
                "browser_snapshot",
                "browser",
                true,
                ok("- heading \"Cart\"\n- button \"Checkout\" [ref=e3]"),
            )),
            Arc::new(FnTool::new(
                "browser_screenshot",
                "browser",
                false,
                |ctx: &ToolCtx, _| {
                    let id = ctx.run.blackboard.add_evidence(Evidence {
                        id: String::new(),
                        kind: EvidenceKind::Screenshot,
                        summary: "Screenshot of the current page".into(),
                        source: "browser".into(),
                        confidence: EvidenceConfidence::VerifiedFirsthand,
                        window: None,
                        replicated_in: None,
                        path: Some("evidence/shot.png".into()),
                        query: None,
                        data: None,
                        url: Some("https://shop.example.com/cart".into()),
                        created_by: ctx.agent_id.clone(),
                        created_at: Utc::now(),
                    });
                    Ok(
                        ToolOutput::text(format!("Screenshot saved as evidence {id}"))
                            .with_image("image/png", PNG_1X1),
                    )
                },
            )),
            Arc::new(FnTool::new(
                "draft_apply",
                "draft",
                false,
                ok("Draft applied."),
            )),
        ]);
        Ok(Toolset {
            tools,
            session: Some(Arc::new(Session {
                closed: self.closed.clone(),
            })),
        })
    }
}
