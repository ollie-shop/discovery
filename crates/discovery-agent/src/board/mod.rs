//! Board tools: typed writes to the run's [`discovery_core::Blackboard`].
//!
//! Every tool validates its input and returns model-friendly errors (`ToolError::InvalidInput`)
//! so the agent can fix the call. Successful writes return the assigned id plus warnings
//! (soft rule violations that do not block the write).

mod hypothesis;
mod record;
mod view;

use std::sync::{Arc, Mutex, OnceLock};

use async_trait::async_trait;
use discovery_core::blackboard::BoardState;
use discovery_core::defs::ShopperProfile;
use discovery_core::{Tool, ToolCtx, ToolError, ToolOutput, ToolRegistry, ToolSpec};
use schemars::JsonSchema;
use serde::Deserialize;
use serde::de::DeserializeOwned;

pub use hypothesis::{JudgeHypothesis, ProposeHypothesis, UpdateHypothesis, validate_hypothesis};
pub use record::{
    RecordCheck, RecordCoverage, RecordEvidence, RecordGap, RecordKpi, RecordObservation,
    RecordSegment, RecordShopper,
};
pub use view::{AddNote, ReadBoard, board_summary, hypothesis_line};

use crate::schema::input_schema;

/// Limits enforced by board tools.
#[derive(Debug, Clone, Copy)]
pub struct BoardConfig {
    /// Max observations one taster may record (default 5).
    pub taster_findings_cap: u32,
    /// Max highlighted findings in summaries (default 3).
    pub highlight_cap: u32,
    /// Whether the model can view screenshots (the provider's `images` capability). Decides
    /// an observation's `basis`; `false` by default, so nothing is marked `visual` unchecked.
    pub model_sees_images: bool,
}

impl Default for BoardConfig {
    fn default() -> Self {
        BoardConfig {
            taster_findings_cap: 5,
            highlight_cap: 3,
            model_sees_images: false,
        }
    }
}

/// Board tools plus engine-local state (synthetic shoppers recorded for the taste phase).
#[derive(Clone, Default)]
pub struct BoardToolkit {
    pub config: BoardConfig,
    shoppers: Arc<Mutex<Vec<ShopperProfile>>>,
}

impl BoardToolkit {
    pub fn new(config: BoardConfig) -> Self {
        BoardToolkit {
            config,
            shoppers: Arc::default(),
        }
    }

    /// All board tools (category `board`), including `finish`.
    pub fn tools(&self) -> Vec<Arc<dyn Tool>> {
        let cfg = self.config;
        vec![
            Arc::new(Typed::new(RecordKpi)),
            Arc::new(Typed::new(RecordCheck)),
            Arc::new(Typed::new(RecordSegment)),
            Arc::new(Typed::new(RecordGap)),
            Arc::new(Typed::new(RecordEvidence)),
            Arc::new(Typed::new(RecordObservation {
                cap: cfg.taster_findings_cap,
                model_sees_images: cfg.model_sees_images,
            })),
            Arc::new(Typed::new(RecordCoverage)),
            Arc::new(Typed::new(RecordShopper {
                shoppers: self.shoppers.clone(),
            })),
            Arc::new(Typed::new(ProposeHypothesis)),
            Arc::new(Typed::new(UpdateHypothesis)),
            Arc::new(Typed::new(JudgeHypothesis)),
            Arc::new(Typed::new(ReadBoard {
                shoppers: self.shoppers.clone(),
            })),
            Arc::new(Typed::new(AddNote)),
            finish_tool(),
        ]
    }

    pub fn registry(&self) -> ToolRegistry {
        let mut r = ToolRegistry::new();
        r.extend(self.tools());
        r
    }

    /// Shoppers recorded with `record_shopper` so far.
    pub fn shoppers(&self) -> Vec<ShopperProfile> {
        self.shoppers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

/// Board tools with default limits and a private shopper list.
pub fn board_tools() -> Vec<Arc<dyn Tool>> {
    BoardToolkit::default().tools()
}

pub fn board_tools_with(config: BoardConfig) -> Vec<Arc<dyn Tool>> {
    BoardToolkit::new(config).tools()
}

// ------------------------------------------------------------------ typed tool plumbing

/// A synchronous, typed tool (board writes are in-memory).
pub(crate) trait SyncTool: Send + Sync + 'static {
    type Input: DeserializeOwned + JsonSchema;
    fn name(&self) -> &'static str;
    fn description(&self) -> String;
    fn read_only(&self) -> bool {
        false
    }
    fn category(&self) -> &'static str {
        "board"
    }
    /// Closed-set fields (dotted paths, `[]` for arrays) normalized before parsing:
    /// `"S"` → `"s"`, `"Needs Revision"` → `"needs_revision"`, `"?"` → `"unknown"`.
    fn enum_fields(&self) -> &'static [&'static str] {
        &[]
    }
    fn run(&self, ctx: &ToolCtx, input: Self::Input) -> Result<ToolOutput, ToolError>;
}

fn norm_enum(v: &mut serde_json::Value) {
    if let serde_json::Value::String(s) = v {
        let t = s.trim();
        *s = if t == "?" {
            "unknown".into()
        } else {
            t.to_ascii_lowercase().replace([' ', '-'], "_")
        };
    }
}

/// Apply [`norm_enum`] at a dotted path (`a.b`, `items[].kind`).
pub(crate) fn normalize_path(v: &mut serde_json::Value, path: &str) {
    let (head, rest) = match path.split_once('.') {
        Some((h, r)) => (h, Some(r)),
        None => (path, None),
    };
    let (key, is_array) = match head.strip_suffix("[]") {
        Some(k) => (k, true),
        None => (head, false),
    };
    let Some(child) = v.get_mut(key) else { return };
    let mut apply = |x: &mut serde_json::Value| match rest {
        Some(r) => normalize_path(x, r),
        None => norm_enum(x),
    };
    if is_array {
        if let Some(items) = child.as_array_mut() {
            items.iter_mut().for_each(&mut apply);
        }
    } else {
        apply(child);
    }
}

pub(crate) struct Typed<T: SyncTool> {
    inner: T,
    spec: OnceLock<ToolSpec>,
}

impl<T: SyncTool> Typed<T> {
    pub fn new(inner: T) -> Self {
        Typed {
            inner,
            spec: OnceLock::new(),
        }
    }
}

#[async_trait]
impl<T: SyncTool> Tool for Typed<T> {
    fn spec(&self) -> ToolSpec {
        self.spec
            .get_or_init(|| ToolSpec {
                name: self.inner.name().to_string(),
                description: self.inner.description(),
                input_schema: input_schema::<T::Input>(),
                read_only: self.inner.read_only(),
                category: self.inner.category().to_string(),
            })
            .clone()
    }

    async fn call(
        &self,
        ctx: &ToolCtx,
        mut input: serde_json::Value,
    ) -> Result<ToolOutput, ToolError> {
        for path in self.inner.enum_fields() {
            normalize_path(&mut input, path);
        }
        let parsed: T::Input = serde_json::from_value(input).map_err(|e| {
            ToolError::InvalidInput(format!(
                "{e}. Check the input schema of `{}` and retry.",
                self.inner.name()
            ))
        })?;
        self.inner.run(ctx, parsed)
    }
}

// ------------------------------------------------------------------ finish

/// Input of the `finish` tool.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct FinishInput {
    /// What you did and found, in 3–8 sentences. Numbers with units. Reference board ids
    /// (E-…, O-…, H-…) instead of repeating content.
    #[serde(default)]
    pub summary: String,
    /// Unresolved candidates, checks you could not run, and what the next agent or human should
    /// look at.
    #[serde(default)]
    pub open_items: Vec<String>,
}

pub(crate) struct Finish;

impl SyncTool for Finish {
    type Input = FinishInput;
    fn name(&self) -> &'static str {
        "finish"
    }
    fn description(&self) -> String {
        "End your work. Call it once, after everything important is recorded on the board with the record_* \
         / propose_* tools (anything only written in chat is lost). Input: a short summary and open_items."
            .into()
    }
    fn run(&self, ctx: &ToolCtx, input: FinishInput) -> Result<ToolOutput, ToolError> {
        if input.summary.trim().is_empty() {
            return Err(ToolError::invalid(
                "`summary` is required: say what you did and found, with numbers and ids",
            ));
        }
        let mut note = format!(
            "[finish] {}",
            crate::util::truncate(input.summary.trim(), 1500)
        );
        if !input.open_items.is_empty() {
            note.push_str("\nOpen items: ");
            note.push_str(&input.open_items.join("; "));
        }
        ctx.run.blackboard.add_note(&ctx.agent_id, note);
        Ok(ToolOutput::text("Finished. Your summary was saved.").with_summary("finished"))
    }
}

/// The `finish` tool (added automatically to every agent that lacks one).
pub fn finish_tool() -> Arc<dyn Tool> {
    Arc::new(Typed::new(Finish))
}

// ------------------------------------------------------------------ shared validation helpers

/// Every referenced id must exist on the board (segments, evidence, observations, hypotheses).
pub(crate) fn check_refs(state: &BoardState, ids: &[String], what: &str) -> Result<(), ToolError> {
    let missing: Vec<&String> = ids.iter().filter(|id| !exists(state, id)).collect();
    if missing.is_empty() {
        return Ok(());
    }
    let ev: Vec<&str> = state.evidence.iter().map(|e| e.id.as_str()).collect();
    let obs: Vec<&str> = state.observations.iter().map(|o| o.id.as_str()).collect();
    Err(ToolError::InvalidInput(format!(
        "unknown {what} id(s): {}. Existing evidence: [{}]; observations: [{}]. Record the evidence first \
         (record_evidence / record_observation) and cite the returned id.",
        missing
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join(", "),
        crate::util::truncate(&ev.join(", "), 400),
        crate::util::truncate(&obs.join(", "), 400),
    )))
}

pub(crate) fn exists(state: &BoardState, id: &str) -> bool {
    state.evidence.iter().any(|x| x.id == id)
        || state.observations.iter().any(|x| x.id == id)
        || state.hypotheses.iter().any(|x| x.id == id)
        || state.segments.iter().any(|x| x.id == id)
}

/// Warnings for segment ids that are not on the board.
pub(crate) fn segment_warnings(state: &BoardState, segments: &[String]) -> Vec<String> {
    segments
        .iter()
        .filter(|s| !state.segments.iter().any(|x| &x.id == *s))
        .map(|s| format!("segment `{s}` is not on the board; record it with record_segment so it can be sized"))
        .collect()
}

pub(crate) fn require(field: &str, value: &str) -> Result<(), ToolError> {
    if value.trim().is_empty() {
        Err(ToolError::InvalidInput(format!(
            "`{field}` must not be empty"
        )))
    } else {
        Ok(())
    }
}

pub(crate) fn output(head: String, warnings: &[String], summary: String) -> ToolOutput {
    let mut text = head;
    if !warnings.is_empty() {
        text.push_str("\nWarnings:");
        for w in warnings {
            text.push_str("\n- ");
            text.push_str(w);
        }
    }
    ToolOutput::text(text).with_summary(summary)
}
