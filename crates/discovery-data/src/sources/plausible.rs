//! `plausible` source: Stats API v2 (`POST {host}/api/v2/query`) → `metrics` (daily
//! timeseries) and `breakdowns` (metric × dimension for the whole range).

use std::collections::BTreeMap;

use anyhow::{anyhow, bail};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{SourceContext, SourceOutcome, http_json, parse_cfg};
use crate::template;
use crate::value::as_f64;
use crate::workspace::DataWorkspace;

// Defaults let a bare `{ type = "plausible" }` work: the site is the target's host and the key
// comes from the environment (expanded when the source is used, never at load).
fn default_host() -> String {
    "https://plausible.io".into()
}
fn default_api_key() -> String {
    "${PLAUSIBLE_API_KEY}".into()
}
fn default_metrics() -> Vec<String> {
    [
        "visitors",
        "visits",
        "pageviews",
        "bounce_rate",
        "visit_duration",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}
fn default_dims() -> Vec<String> {
    [
        "visit:device",
        "visit:browser",
        "visit:source",
        "visit:country",
        "event:page",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}
fn default_true() -> bool {
    true
}
fn default_interval() -> String {
    "time:day".into()
}
fn default_limit() -> usize {
    100
}
fn default_timeout() -> u64 {
    60
}

#[derive(Debug, Deserialize)]
struct PlausibleCfg {
    #[serde(default = "default_host")]
    host: String,
    /// Missing: the target's first host.
    #[serde(default)]
    site_id: Option<String>,
    #[serde(default = "default_api_key")]
    api_key: String,
    #[serde(default = "default_metrics")]
    metrics: Vec<String>,
    #[serde(default = "default_dims")]
    dimensions: Vec<String>,
    #[serde(default = "default_true")]
    timeseries: bool,
    #[serde(default = "default_interval")]
    interval: String,
    #[serde(default)]
    filters: Option<Value>,
    #[serde(default = "default_limit")]
    breakdown_limit: usize,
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
    let c: PlausibleCfg = parse_cfg(cfg, "plausible")?;
    let tctx = ctx.template_ctx(id, "plausible");
    let host = template::resolve(&c.host, &tctx)?;
    let site = match &c.site_id {
        Some(s) => template::resolve(s, &tctx)?,
        None => ctx.target.hosts.first().cloned().ok_or_else(|| {
            anyhow!("plausible source has no `site_id` and the target has no host: set `site_id`")
        })?,
    };
    let key = template::resolve(&c.api_key, &tctx)?;
    if key.trim().is_empty() {
        bail!("plausible api_key is empty");
    }
    let url = format!("{}/api/v2/query", host.trim_end_matches('/'));
    let mut headers = BTreeMap::new();
    headers.insert("Authorization".to_string(), format!("Bearer {key}"));
    let range = json!([ctx.range.start.to_string(), ctx.range.end.to_string()]);
    let filters = match &c.filters {
        Some(f) => Some(template::render_value(f, &tctx)?),
        None => None,
    };
    let base = |dims: Value| {
        let mut b =
            json!({"site_id": site, "metrics": c.metrics, "date_range": range, "dimensions": dims});
        if let Some(f) = &filters {
            b["filters"] = f.clone();
        }
        b
    };
    let granularity = c.interval.trim_start_matches("time:").to_string();
    if c.timeseries {
        let resp = http_json(
            "POST",
            &url,
            &headers,
            Some(&base(json!([c.interval]))),
            c.timeout_secs,
        )
        .await?;
        let mut rows = Vec::new();
        for r in resp
            .get("results")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
        {
            let day = r
                .get("dimensions")
                .and_then(|d| d.get(0))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let vals = r
                .get("metrics")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            for (m, v) in c.metrics.iter().zip(vals) {
                if let Some(x) = as_f64(&v) {
                    rows.push(json!({"ts": day, "metric": m, "value": x, "granularity": granularity, "dims": {}, "source": id}));
                }
            }
        }
        let rep = ws.ingest_rows("metrics", &rows, id)?;
        out.add(&rep);
    }
    let mut rows = Vec::new();
    for dim in &c.dimensions {
        let mut body = base(json!([dim]));
        body["pagination"] = json!({"limit": c.breakdown_limit});
        let resp = match http_json("POST", &url, &headers, Some(&body), c.timeout_secs).await {
            Ok(r) => r,
            Err(e) => {
                out.warnings.push(format!("breakdown {dim} failed: {e}"));
                continue;
            }
        };
        for r in resp
            .get("results")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
        {
            let dv = r
                .get("dimensions")
                .and_then(|d| d.get(0))
                .map(crate::value::as_str)
                .unwrap_or_default();
            let vals = r
                .get("metrics")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            for (m, v) in c.metrics.iter().zip(vals) {
                if let Some(x) = as_f64(&v) {
                    rows.push(json!({
                        "period_start": ctx.range.start.to_string(),
                        "period_end": ctx.range.end.to_string(),
                        "metric": m, "dimension": dim, "dimension_value": dv, "value": x, "source": id
                    }));
                }
            }
        }
    }
    if !rows.is_empty() {
        let rep = ws.ingest_rows("breakdowns", &rows, id)?;
        out.add(&rep);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_config_reads_the_key_from_the_environment() {
        let c: PlausibleCfg = parse_cfg(&json!({"type": "plausible"}), "plausible").unwrap();
        assert_eq!(c.api_key, "${PLAUSIBLE_API_KEY}");
        assert!(c.site_id.is_none());
    }
}
