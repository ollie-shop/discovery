//! Builtin prototype capability: `write_prototype_file` writes CSS / JS / HTML sketches / recipes
//! under `prototypes/<H-id>/` and attaches them to the hypothesis.

use discovery_core::model::{PrototypeKind, PrototypeRef};
use discovery_core::{ToolCtx, ToolError, ToolOutput};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::board::{SyncTool, Typed};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WritePrototypeFileInput {
    /// Hypothesis id, e.g. `H-001`.
    pub hypothesis_id: String,
    /// File name (no directories), e.g. `change.css`, `inject.js`, `sketch.html`, `recipe.md`.
    pub filename: String,
    /// `css`, `js`, `html_sketch`, `recipe`, `spec`, `draft_manifest`, `component`, `patch`.
    pub kind: PrototypeKind,
    /// Full file content.
    pub content: String,
}

pub struct WritePrototypeFileTool;

/// The builtin `write_prototype_file` tool (category `prototype`).
pub fn write_prototype_file_tool() -> std::sync::Arc<dyn discovery_core::Tool> {
    std::sync::Arc::new(Typed::new(WritePrototypeFileTool))
}

const MAX_CONTENT: usize = 200_000;

impl SyncTool for WritePrototypeFileTool {
    type Input = WritePrototypeFileInput;
    fn enum_fields(&self) -> &'static [&'static str] {
        &["kind"]
    }
    fn name(&self) -> &'static str {
        "write_prototype_file"
    }
    fn description(&self) -> String {
        "Write one prototype file for a hypothesis under prototypes/<H-id>/ (CSS override, JS snippet, static \
         HTML sketch of the changed screen, step-by-step recipe for an implementing agent, spec, draft \
         manifest). The file is attached to the hypothesis. Call once per file."
            .into()
    }
    fn category(&self) -> &'static str {
        "prototype"
    }
    fn run(&self, ctx: &ToolCtx, i: WritePrototypeFileInput) -> Result<ToolOutput, ToolError> {
        let bb = &ctx.run.blackboard;
        if bb.hypothesis(&i.hypothesis_id).is_none() {
            return Err(ToolError::invalid(format!(
                "unknown hypothesis `{}`",
                i.hypothesis_id
            )));
        }
        let name = i.filename.trim();
        let valid = !name.is_empty()
            && name.len() <= 80
            && !name.starts_with('.')
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
        if !valid {
            return Err(ToolError::invalid(
                "`filename` must be a plain file name (letters, digits, `.`, `-`, `_`; no directories), e.g. `change.css`",
            ));
        }
        if i.content.trim().is_empty() {
            return Err(ToolError::invalid("`content` is empty"));
        }
        if i.content.len() > MAX_CONTENT {
            return Err(ToolError::invalid(format!(
                "`content` is too large (> {MAX_CONTENT} bytes); split it"
            )));
        }
        let hid = crate::util::slug(&i.hypothesis_id).to_ascii_uppercase();
        let dir = ctx.run.paths.prototypes_dir().join(&hid);
        let path = dir.join(name);
        std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(&path, &i.content))
            .map_err(|e| ToolError::failed(format!("could not write {}: {e}", path.display())))?;
        let rel = ctx.run.paths.relative(&path);
        let kind = i.kind.clone();
        let recipe = if matches!(kind, PrototypeKind::Recipe | PrototypeKind::Spec) {
            crate::util::truncate(&i.content, 4000)
        } else {
            String::new()
        };
        let rel2 = rel.clone();
        bb.update_hypothesis(&i.hypothesis_id, move |h| {
            let p = h.prototype.get_or_insert_with(|| PrototypeRef {
                kind: kind.clone(),
                files: vec![],
                recipe: String::new(),
                provider: "builtin-web".into(),
            });
            if !p.files.contains(&rel2) {
                p.files.push(rel2);
            }
            if !recipe.is_empty() && p.recipe.is_empty() {
                p.recipe = recipe;
            }
        });
        Ok(ToolOutput::text(format!(
            "Wrote `{rel}` and attached it to {}.",
            i.hypothesis_id
        ))
        .with_summary(rel))
    }
}
