//! `mcp` source: call a tool on a profile MCP server through [`super::McpCaller`]. The
//! tool may return rows (array), `{rows: […]}`, `{columns, rows}` or `{path, format}`.
//!
//! ```json
//! {"type": "mcp", "id": "lake", "server": "warehouse", "tool": "query",
//!  "args": {"sql": "SELECT day AS ts, 'orders' AS metric, n AS value FROM daily WHERE store = '{{ target.ids.store_id }}'"},
//!  "table": "metrics"}
//! ```

use anyhow::anyhow;
use serde::Deserialize;
use serde_json::Value;

use super::{SourceContext, SourceOutcome, extract_rows, ingest_payload, mapping_of, parse_cfg};
use crate::template;
use crate::workspace::{DataWorkspace, FileFormat};

#[derive(Debug, Deserialize)]
struct McpCfg {
    server: String,
    tool: String,
    #[serde(default)]
    args: Value,
    table: String,
    #[serde(default)]
    rows_pointer: Option<String>,
    #[serde(default)]
    format: Option<String>,
}

pub(super) async fn ingest(
    id: &str,
    cfg: &Value,
    ctx: &SourceContext<'_>,
    ws: &DataWorkspace,
    out: &mut SourceOutcome,
) -> anyhow::Result<()> {
    let c: McpCfg = parse_cfg(cfg, "mcp")?;
    let mapping = mapping_of(cfg)?;
    let caller = ctx
        .mcp
        .ok_or_else(|| anyhow!("no MCP servers available for source `{id}`"))?;
    let tctx = ctx.template_ctx(id, "mcp");
    let args = if c.args.is_null() {
        Value::Object(Default::default())
    } else {
        template::resolve_value(&c.args, &tctx)?
    };
    let resp = caller
        .call_tool(&c.server, &c.tool, args)
        .await
        .map_err(|e| anyhow!("{}::{} failed: {e}", c.server, c.tool))?;
    let payload = extract_rows(&resp, c.rows_pointer.as_deref())?;
    let fmt = c.format.as_deref().and_then(FileFormat::parse);
    ingest_payload(ws, &c.table, payload, fmt, &mapping, id, out)
}
