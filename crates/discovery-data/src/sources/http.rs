//! `http` source: GET/POST a JSON API; `rows_pointer` (RFC 6901) selects the rows.
//!
//! ```json
//! {"type": "http", "id": "kpis", "url": "https://api.example.com/daily?from={{ range.start }}",
//!  "headers": {"Authorization": "Bearer ${EXAMPLE_TOKEN}"}, "rows_pointer": "/data",
//!  "table": "metrics", "columns": {"ts": "day", "metric": "'orders'", "value": "orders"}}
//! ```

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use super::{
    SourceContext, SourceOutcome, extract_rows, http_json, ingest_payload, mapping_of, parse_cfg,
};
use crate::template;
use crate::workspace::DataWorkspace;

fn default_method() -> String {
    "GET".into()
}
fn default_timeout() -> u64 {
    60
}

#[derive(Debug, Deserialize)]
struct HttpCfg {
    url: String,
    #[serde(default = "default_method")]
    method: String,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    body: Option<Value>,
    #[serde(default)]
    rows_pointer: Option<String>,
    table: String,
    #[serde(default = "default_timeout")]
    timeout_secs: u64,
}

pub(super) async fn ingest(
    id: &str,
    cfg: &Value,
    ctx: &SourceContext<'_>,
    ws: &DataWorkspace,
    out: &mut SourceOutcome,
) -> anyhow::Result<()> {
    let c: HttpCfg = parse_cfg(cfg, "http")?;
    let mapping = mapping_of(cfg)?;
    let tctx = ctx.template_ctx(id, "http");
    let url = template::resolve(&c.url, &tctx)?;
    let mut headers = BTreeMap::new();
    for (k, v) in &c.headers {
        headers.insert(k.clone(), template::resolve(v, &tctx)?);
    }
    let body = match &c.body {
        Some(b) => Some(template::resolve_value(b, &tctx)?),
        None => None,
    };
    let resp = http_json(&c.method, &url, &headers, body.as_ref(), c.timeout_secs).await?;
    let payload = extract_rows(&resp, c.rows_pointer.as_deref())?;
    ingest_payload(ws, &c.table, payload, None, &mapping, id, out)
}
