//! The `data_*` agent tools (category `data`, all read-only).

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::Utc;
use discovery_core::defs::{DimensionDef, FunnelDef, FunnelStep, ShopperProfile, TaxonomyDef};
use discovery_core::model::{Evidence, EvidenceConfidence, EvidenceKind, Segment};
use discovery_core::tool::{Tool, ToolCtx, ToolError, ToolOutput, ToolSpec, parse_input};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::funnel::{self, run_funnel, run_funnel_by};
use crate::guard::{self, GuardError};
use crate::scan;
use crate::segment::{self, TreeOptions, cohort_stats, segments_text};
use crate::stats;
use crate::value::as_f64;
use crate::workspace::{DataWorkspace, render_table, sql_str};

/// What the data tools know about the profile.
#[derive(Debug, Clone, Default)]
pub struct DataToolsConfig {
    pub dimensions: Vec<DimensionDef>,
    pub taxonomies: Vec<TaxonomyDef>,
    pub funnels: Vec<FunnelDef>,
    /// Display currency for money values (e.g. `USD`).
    pub currency: Option<String>,
}

struct Shared {
    ws: Arc<DataWorkspace>,
    cfg: DataToolsConfig,
}

type Handler = fn(&Shared, &ToolCtx, Value) -> Result<ToolOutput, ToolError>;

struct DataTool {
    name: &'static str,
    description: &'static str,
    schema: Value,
    shared: Arc<Shared>,
    handler: Handler,
}

#[async_trait]
impl Tool for DataTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: self.name.to_string(),
            description: self.description.to_string(),
            input_schema: self.schema.clone(),
            read_only: true,
            category: "data".into(),
        }
    }

    async fn call(&self, ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
        if ctx.run.is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        let shared = self.shared.clone();
        let ctx = ctx.clone();
        let h = self.handler;
        tokio::task::spawn_blocking(move || h(&shared, &ctx, input))
            .await
            .map_err(|e| ToolError::failed(format!("data tool task failed: {e}")))?
    }
}

fn fail(e: anyhow::Error) -> ToolError {
    if let Some(g) = e.downcast_ref::<GuardError>() {
        return ToolError::Denied(g.to_string());
    }
    let msg = format!("{e:#}");
    let msg: String = msg.chars().take(1200).collect();
    ToolError::Failed(msg)
}

fn guard_expr(e: &str) -> Result<(), ToolError> {
    guard::check_expr(e).map_err(|g| ToolError::Denied(g.to_string()))
}

fn int(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn pct(x: f64) -> String {
    format!("{:.2}%", x * 100.0)
}

fn money(shared: &Shared, x: f64) -> String {
    match &shared.cfg.currency {
        Some(c) => format!("{x:.2} {c}"),
        None => format!("{x:.2}"),
    }
}

fn data_window(ws: &DataWorkspace) -> Option<String> {
    let r = ws
        .rows(
            "SELECT CAST(CAST(min(started_at) AS DATE) AS VARCHAR) AS a, CAST(CAST(max(started_at) AS DATE) AS VARCHAR) AS b FROM sessions",
            1,
        )
        .ok()?;
    let (a, b) = (r.str_at(0, "a"), r.str_at(0, "b"));
    if a.is_empty() {
        None
    } else {
        Some(format!("{a}..{b}"))
    }
}

fn window_days(ws: &DataWorkspace) -> f64 {
    ws.scalar_f64("SELECT greatest(count(DISTINCT CAST(started_at AS DATE)), 1) FROM sessions")
        .ok()
        .flatten()
        .unwrap_or(1.0)
}

/// Workspace days between the first and last session a `filter` keeps, so a date filter scales to
/// its own span and a segment filter to the whole window.
fn filtered_window_days(ws: &DataWorkspace, filter: &str) -> f64 {
    ws.scalar_f64(&format!(
        "WITH f AS (SELECT min(day) AS a, max(day) AS b FROM session_features WHERE coalesce(({filter}), false))
         SELECT greatest(count(DISTINCT CAST(s.started_at AS DATE)), 1) FROM sessions s, f
         WHERE CAST(s.started_at AS DATE) BETWEEN f.a AND f.b"
    ))
    .ok()
    .flatten()
    .unwrap_or_else(|| window_days(ws))
}

fn require_sessions(ws: &DataWorkspace) -> Result<(), ToolError> {
    let n = ws.count("sessions").map_err(fail)?;
    if n == 0 {
        return Err(ToolError::Unavailable(
            "no session-level data (sessions/events are empty); use data_catalog / data_timeseries on aggregates".into(),
        ));
    }
    Ok(())
}

fn obj(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
}

/// Build the data tools over a finalized workspace.
pub fn data_tools(ws: Arc<DataWorkspace>, cfg: DataToolsConfig) -> Vec<Arc<dyn Tool>> {
    let shared = Arc::new(Shared { ws, cfg });
    let t = |name: &'static str,
             description: &'static str,
             schema: Value,
             handler: Handler|
     -> Arc<dyn Tool> {
        Arc::new(DataTool {
            name,
            description,
            schema,
            shared: shared.clone(),
            handler,
        })
    };
    let filter_desc = "SQL boolean predicate over session_features, e.g. \"device = 'mobile' AND visitor_type = 'returning'\"";
    vec![
        t(
            "data_catalog",
            "Call FIRST in the data phase (and whenever unsure what exists): lists canonical tables with row counts, \
             populated columns and time ranges, the data level, the session_features columns, detected funnel steps, \
             ticket bands and the profile's configured dimensions/funnels/taxonomies.",
            obj(json!({}), &[]),
            catalog,
        ),
        t(
            "data_query",
            "Call to answer a specific quantitative question no other data tool answers (custom cuts, joins, error \
             messages, distributions). Read-only DuckDB SQL (SELECT/WITH/DESCRIBE/SHOW/SUMMARIZE) over the canonical \
             tables and session_features; at most 500 rows. Set record_as_evidence=true with a one-sentence summary \
             (numbers with units) when the result backs an observation or hypothesis.",
            obj(
                json!({
                    "sql": {"type": "string", "description": "One read-only statement."},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 500, "description": "Row cap (default 100)."},
                    "record_as_evidence": {"type": "boolean", "description": "Record an sql_query Evidence on the board."},
                    "summary": {"type": "string", "description": "What the result proves (required with record_as_evidence)."}
                }),
                &["sql"],
            ),
            query,
        ),
        t(
            "data_funnel",
            "Call to locate WHERE units drop: per-step counts, step conversion, drop-off and cumulative conversion for \
             a configured funnel (id) or inline steps, optionally for one segment (segment_filter), broken down by a \
             dimension (breakdown), or compared to a reference cohort (compare_to) with a log split that attributes \
             the conversion gap to steps.",
            obj(
                json!({
                    "funnel": {"type": "string", "description": "Configured funnel id (default: the profile's primary funnel, else the first configured, else detected steps)."},
                    "steps": {"type": "array", "items": {"type": "object"}, "description": "Inline steps: {key, label, events[], steps[], path_regex, from_conversions}."},
                    "unit": {"type": "string", "enum": ["session", "visitor"]},
                    "segment_filter": {"type": "string", "description": filter_desc},
                    "breakdown": {"type": "string", "description": "Dimension key (device, browser, …) or SQL expression over session_features."},
                    "compare_to": {"type": "string", "description": "Reference cohort predicate for a funnel log split (e.g. \"device = 'desktop'\")."}
                }),
                &[],
            ),
            funnel_tool,
        ),
        t(
            "data_event_scan",
            "Call to find WHAT goes with shoppers stalling at a step: for the sessions that reached each funnel step, \
             the pass rate to a later step with and without every event name and error code, Benjamini–Hochberg \
             corrected (confirmed / candidate), merged when two names hit the same sessions, with lost passes and \
             lost conversions; failure-like events that do not lower passing are listed as cleared. It already ran \
             once at the start of the data phase; call it again for one group (`by`) or segment (`filter`).",
            obj(
                json!({
                    "funnel": {"type": "string", "description": "Configured funnel id (default: the profile's primary funnel, else detected steps)."},
                    "by": {"type": "string", "description": "Scan each group of this dimension apart (device, browser, … or SQL over session_features)."},
                    "filter": {"type": "string", "description": filter_desc},
                    "min_sessions": {"type": "integer", "minimum": 5, "description": "Minimum sessions with and without an event to test it (default 30)."},
                    "fdr": {"type": "number", "description": "False discovery rate for `confirmed` (default 0.10)."},
                    "top": {"type": "integer", "minimum": 1, "maximum": 60, "description": "Rows per list (default 20)."},
                    "offset": {"type": "integer", "minimum": 0, "description": "Skip this many rows of each list, to read past `top` (default 0)."}
                }),
                &[],
            ),
            event_scan_tool,
        ),
        t(
            "data_segment_tree",
            "Call early in the data phase to find WHO under-performs: walks fixed dimension levels (device → visitor \
             type → browser …) and explores children whose KPI deviates from their siblings (|z| ≥ nav_z), plus free \
             dimensions as one-level splits. Returns sessions, share, conversion, Δ vs overall, z and revenue share.",
            obj(
                json!({
                    "levels": {"type": "array", "items": {}, "description": "Dimension keys or {key, expr} objects walked in order (default: profile dimensions)."},
                    "kpi": {"type": "string", "description": "conversion_rate (default), revenue_per_session, aov, reach:<step>, pass:<step>, rate:<sql>."},
                    "nav_z": {"type": "number", "description": "Explore children at |z| ≥ nav_z (default 1.0)."},
                    "min_sessions": {"type": "integer", "description": "Minimum units to explore a node (default 100)."},
                    "max_depth": {"type": "integer"},
                    "filter": {"type": "string", "description": filter_desc},
                    "include_free": {"type": "boolean"},
                    "record": {"type": "boolean", "description": "Upsert the segments on the board."},
                    "top": {"type": "integer", "description": "Rows to display (default 60)."}
                }),
                &[],
            ),
            segment_tree_tool,
        ),
        t(
            "data_segments",
            "Call to size rule-based segments (personas, flow types) from the profile taxonomy or inline rules: \
             sessions, share, conversion, Δ vs overall and z vs everyone else. Rules are SQL predicates over \
             session_features and may use p50(col)/p90(col)/p95(col). Labels sessions in session_labels.",
            obj(
                json!({
                    "ids": {"type": "array", "items": {"type": "string"}, "description": "Subset of configured taxonomy ids."},
                    "rules": {"type": "array", "items": {"type": "object"}, "description": "Inline TaxonomyDef objects {id, taxonomy, label, rule}."},
                    "record": {"type": "boolean"}
                }),
                &[],
            ),
            segments_tool,
        ),
        t(
            "data_clusters",
            "Call when dimensions and taxonomies do not explain the gap, to discover data-driven groups: deterministic \
             k-means over standardized session features (cart value, items, depth, errors, device, returning…), each \
             cluster labelled by its most distinguishing features, with size and conversion.",
            obj(
                json!({
                    "k": {"type": "integer", "minimum": 2, "maximum": 12, "description": "Clusters (default 5)."},
                    "seed": {"type": "integer"},
                    "record": {"type": "boolean"}
                }),
                &[],
            ),
            clusters_tool,
        ),
        t(
            "data_compare",
            "Call to test whether two cohorts really differ (a suspected segment vs the rest, Safari vs other browsers, \
             coupon vs no coupon): rates with Wilson CIs, lift with CI, difference in points, z, p, AOV and the \
             conversions cohort A misses at cohort B's rate (per window and per month).",
            obj(
                json!({
                    "a": {"type": "string", "description": "Cohort A predicate over session_features."},
                    "b": {"type": "string", "description": "Cohort B predicate (default: NOT A)."},
                    "label_a": {"type": "string"},
                    "label_b": {"type": "string"},
                    "kpi": {"type": "string", "description": "conversion_rate (default), reach:<step>, pass:<step>."},
                    "outcome": {"type": "string", "description": "Custom success predicate (overrides kpi)."},
                    "alpha": {"type": "number"},
                    "record_as_evidence": {"type": "boolean"},
                    "summary": {"type": "string"}
                }),
                &["a"],
            ),
            compare_tool,
        ),
        t(
            "data_sample_size",
            "Call when writing a validation plan: units per arm and days needed to detect a relative lift (mde) at \
             alpha 0.05 / power 0.8, from a given baseline and daily traffic or measured on a cohort; also shows the \
             lift detectable in 2/4/8 weeks.",
            obj(
                json!({
                    "baseline": {"type": "number", "description": "Baseline rate 0..1 (default: measured on cohort)."},
                    "cohort": {"type": "string", "description": "Eligible audience predicate (measures baseline and daily traffic)."},
                    "kpi": {"type": "string"},
                    "mde": {"type": "number", "description": "Relative lift to detect (default 0.10 = +10%)."},
                    "daily_traffic": {"type": "number", "description": "Eligible units per day (default: measured)."},
                    "arms": {"type": "integer"},
                    "alpha": {"type": "number"},
                    "power": {"type": "number"},
                    "traffic_share": {"type": "number", "description": "Share of eligible traffic in the test (default 1)."}
                }),
                &[],
            ),
            sample_size_tool,
        ),
        t(
            "data_timeseries",
            "Call to check stability, trends and dated breaks (deploys, campaigns, outages) before trusting a number, \
             and to replicate a finding in a second window: a metric by day or week, optionally for one segment.",
            obj(
                json!({
                    "metric": {"type": "string", "description": "sessions, conversions, conversion_rate, revenue, aov, errors, events:<name>, error:<code>, or a metrics-table metric."},
                    "filter": {"type": "string", "description": filter_desc},
                    "granularity": {"type": "string", "enum": ["day", "week"]}
                }),
                &["metric"],
            ),
            timeseries_tool,
        ),
        t(
            "data_shopper_profiles",
            "Call before the taste phase to pick synthetic shoppers that mirror real traffic: the most common \
             combinations of device, visitor type, cart band, payment, coupon and shipping, each with its traffic \
             share and conversion, returned as ShopperProfile JSON for the tasters.",
            obj(
                json!({
                    "n": {"type": "integer", "minimum": 1, "maximum": 12, "description": "Profiles (default 6)."},
                    "filter": {"type": "string", "description": filter_desc}
                }),
                &[],
            ),
            shopper_profiles_tool,
        ),
    ]
}

// ------------------------------------------------------------------------------- catalog

fn catalog(s: &Shared, _ctx: &ToolCtx, _input: Value) -> Result<ToolOutput, ToolError> {
    let cov = s.ws.coverage().map_err(fail)?;
    let mut out = String::new();
    let window = data_window(&s.ws).unwrap_or_else(|| "no session window".into());
    out.push_str(&format!("data level: {:?} · window: {window}\n\n", cov.level).to_lowercase());
    let cols: Vec<String> = [
        "table",
        "rows",
        "from",
        "to",
        "sources",
        "populated columns",
    ]
    .iter()
    .map(|x| x.to_string())
    .collect();
    let rows: Vec<Vec<String>> = cov
        .tables
        .iter()
        .map(|(t, c)| {
            vec![
                t.clone(),
                int(c.rows),
                c.min_ts
                    .map(|d| d.format("%Y-%m-%d").to_string())
                    .unwrap_or_default(),
                c.max_ts
                    .map(|d| d.format("%Y-%m-%d").to_string())
                    .unwrap_or_default(),
                c.sources.join(","),
                c.columns.join(", "),
            ]
        })
        .collect();
    if rows.is_empty() {
        out.push_str("no data ingested (all canonical tables are empty)\n");
    } else {
        // the populated-columns cell is long: render without clipping it
        let short: Vec<Vec<String>> = rows.iter().map(|r| r[..5].to_vec()).collect();
        out.push_str(&render_table(&cols[..5], &short));
        out.push_str("\ncolumns with data:\n");
        for r in &rows {
            out.push_str(&format!("  {}: {}\n", r[0], r[5]));
        }
    }
    if cov.tables.contains_key("sessions") {
        out.push_str(
            "\nsession_features (one row per session): session columns + day, hour, dow, duration_s, cart_value, \
             items_count, has_coupon, shipping_type, payment_method, max_item_price, max_step_index, reached_step, \
             errors_count, error_kinds, error_codes[], event_names[], converted, conversions, revenue, ticket_band\n",
        );
        let steps = s.ws.step_order();
        if !steps.is_empty() {
            out.push_str(&format!(
                "step order (max_step_index 1..{}): {}\n",
                steps.len(),
                steps.join(" > ")
            ));
        }
        let edges = s.ws.ticket_edges();
        if !edges.is_empty() {
            out.push_str(&format!(
                "ticket bands on cart_value: {}\n",
                edges
                    .iter()
                    .map(|e| format!("{e}"))
                    .collect::<Vec<_>>()
                    .join(" | ")
            ));
        }
    }
    let dims: Vec<String> = s
        .cfg
        .dimensions
        .iter()
        .map(|d| format!("{}{}", d.key, if d.fixed { "*" } else { "" }))
        .collect();
    out.push_str(&format!(
        "\nconfigured: dimensions [{}] (* fixed) · funnels [{}] · taxonomies [{}]{}\n",
        if dims.is_empty() {
            "defaults".into()
        } else {
            dims.join(", ")
        },
        s.cfg
            .funnels
            .iter()
            .map(|f| f.id.clone())
            .collect::<Vec<_>>()
            .join(", "),
        s.cfg
            .taxonomies
            .iter()
            .map(|t| t.segment_id())
            .collect::<Vec<_>>()
            .join(", "),
        s.cfg
            .currency
            .as_ref()
            .map(|c| format!(" · currency {c}"))
            .unwrap_or_default()
    ));
    if !cov.warnings.is_empty() {
        out.push_str("\nwarnings:\n");
        for w in &cov.warnings {
            out.push_str(&format!("  - {w}\n"));
        }
    }
    let summary = format!(
        "level {:?}, {} tables with data",
        cov.level,
        cov.tables.len()
    )
    .to_lowercase();
    Ok(ToolOutput::text(out).with_summary(summary))
}

// ------------------------------------------------------------------------------- query

#[derive(Deserialize)]
struct QueryIn {
    sql: String,
    #[serde(default)]
    limit: Option<usize>,
    #[serde(default)]
    record_as_evidence: bool,
    #[serde(default)]
    summary: Option<String>,
}

fn record_evidence(
    s: &Shared,
    ctx: &ToolCtx,
    kind: EvidenceKind,
    summary: String,
    query: Option<String>,
    data: Value,
) -> String {
    let mut path = None;
    let dir = ctx.run.paths.evidence_dir();
    if std::fs::create_dir_all(&dir).is_ok() {
        let p = dir.join(format!(
            "data-{}.json",
            &uuid::Uuid::new_v4().simple().to_string()[..8]
        ));
        if let Ok(bytes) = serde_json::to_vec_pretty(&json!({"query": query, "data": data}))
            && std::fs::write(&p, bytes).is_ok()
        {
            path = Some(ctx.run.paths.relative(&p));
        }
    }
    let excerpt = match &data {
        Value::Array(a) if a.len() > 20 => Value::Array(a[..20].to_vec()),
        other => other.clone(),
    };
    ctx.run.blackboard.add_evidence(Evidence {
        id: String::new(),
        kind,
        summary,
        source: "duckdb".into(),
        confidence: EvidenceConfidence::VerifiedFirsthand,
        window: data_window(&s.ws),
        replicated_in: None,
        path,
        query,
        data: Some(excerpt),
        url: None,
        created_by: ctx.agent_id.clone(),
        created_at: Utc::now(),
    })
}

fn query(s: &Shared, ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
    let q: QueryIn = parse_input(input)?;
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    if q.record_as_evidence && q.summary.as_deref().unwrap_or("").trim().is_empty() {
        return Err(ToolError::invalid(
            "record_as_evidence requires a `summary`",
        ));
    }
    let res = s.ws.query(&q.sql, limit).map_err(fail)?;
    let mut text = res.to_text();
    let mut summary = format!(
        "{} rows{}",
        res.row_count,
        if res.truncated { " (truncated)" } else { "" }
    );
    if q.record_as_evidence {
        let id = record_evidence(
            s,
            ctx,
            EvidenceKind::SqlQuery,
            q.summary.clone().unwrap_or_default(),
            Some(q.sql.clone()),
            Value::Array(res.to_objects(limit)),
        );
        text.push_str(&format!("recorded as evidence {id}\n"));
        summary = format!("{summary} → {id}");
    }
    Ok(ToolOutput::text(text).with_summary(summary))
}

// ------------------------------------------------------------------------------- funnel

#[derive(Deserialize)]
struct FunnelIn {
    #[serde(default)]
    funnel: Option<String>,
    #[serde(default)]
    steps: Option<Vec<FunnelStepIn>>,
    #[serde(default)]
    unit: Option<String>,
    #[serde(default)]
    segment_filter: Option<String>,
    #[serde(default)]
    breakdown: Option<String>,
    #[serde(default)]
    compare_to: Option<String>,
}

#[derive(Deserialize)]
struct FunnelStepIn {
    key: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    events: Vec<String>,
    #[serde(default)]
    steps: Vec<String>,
    #[serde(default)]
    path_regex: Option<String>,
    #[serde(default)]
    from_conversions: bool,
}

fn dimension_expr(s: &Shared, key_or_expr: &str) -> String {
    let dims = if s.cfg.dimensions.is_empty() {
        segment::default_dimensions()
    } else {
        s.cfg.dimensions.clone()
    };
    dims.iter()
        .find(|d| d.key == key_or_expr)
        .map(|d| d.expr.clone())
        .unwrap_or_else(|| key_or_expr.to_string())
}

/// A configured funnel by id, else the profile's primary (listed first), else the detected steps.
fn pick_funnel(s: &Shared, id: Option<&str>) -> Result<FunnelDef, ToolError> {
    if let Some(id) = id {
        return s
            .cfg
            .funnels
            .iter()
            .find(|x| x.id == id)
            .cloned()
            .ok_or_else(|| {
                ToolError::invalid(format!(
                    "unknown funnel `{id}` (configured: {})",
                    s.cfg
                        .funnels
                        .iter()
                        .map(|x| x.id.clone())
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
            });
    }
    if let Some(first) = s.cfg.funnels.first() {
        return Ok(first.clone());
    }
    funnel::default_funnel(&s.ws).map_err(fail)?.ok_or_else(|| {
        ToolError::Unavailable(
            "no funnel configured and events.step is empty; pass inline `steps`".into(),
        )
    })
}

fn funnel_tool(s: &Shared, _ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
    require_sessions(&s.ws)?;
    let f: FunnelIn = parse_input(input)?;
    let mut def = if let Some(steps) = f.steps {
        if steps.is_empty() {
            return Err(ToolError::invalid("`steps` is empty"));
        }
        FunnelDef {
            id: "inline".into(),
            label: "Inline funnel".into(),
            unit: "session".into(),
            steps: steps
                .into_iter()
                .map(|x| FunnelStep {
                    label: x.label.unwrap_or_else(|| x.key.clone()),
                    key: x.key,
                    events: x.events,
                    steps: x.steps,
                    path_regex: x.path_regex,
                    from_conversions: x.from_conversions,
                })
                .collect(),
        }
    } else {
        pick_funnel(s, f.funnel.as_deref())?
    };
    if let Some(u) = &f.unit {
        def.unit = u.clone();
    }
    if let Some(flt) = &f.segment_filter {
        guard_expr(flt)?;
    }
    let filter = f.segment_filter.as_deref();
    if let Some(b) = &f.breakdown {
        let expr = dimension_expr(s, b);
        guard_expr(&expr)?;
        let r = run_funnel_by(&s.ws, &def, filter, &expr, 10).map_err(fail)?;
        let summary = format!("funnel {} by {b}: {} groups", def.id, r.groups.len());
        return Ok(ToolOutput::text(r.to_text()).with_summary(summary));
    }
    let r = run_funnel(&s.ws, &def, filter).map_err(fail)?;
    let mut text = r.to_text();
    let worst = r
        .steps
        .iter()
        .filter(|x| x.step_conversion.is_some())
        .max_by_key(|x| x.drop_off_count)
        .map(|x| {
            format!(
                "; biggest loss before {} ({} {}s)",
                x.key,
                int(x.drop_off_count),
                def.unit
            )
        })
        .unwrap_or_default();
    if let Some(reference) = &f.compare_to {
        guard_expr(reference)?;
        let base = run_funnel(&s.ws, &def, Some(reference)).map_err(fail)?;
        let a: Vec<(String, u64, u64)> = r
            .steps
            .windows(2)
            .map(|w| (format!("{}→{}", w[0].key, w[1].key), w[0].count, w[1].count))
            .collect();
        let b: Vec<(u64, u64)> = base
            .steps
            .windows(2)
            .map(|w| (w[0].count, w[1].count))
            .collect();
        text.push_str(&format!("\nreference ({reference}):\n{}", base.to_text()));
        match stats::funnel_log_split(&a, &b) {
            Some(split) => {
                let cols: Vec<String> =
                    ["transition", "log ratio", "share of gap", "z", "lost units"]
                        .iter()
                        .map(|x| x.to_string())
                        .collect();
                let rows: Vec<Vec<String>> = split
                    .steps
                    .iter()
                    .map(|st| {
                        vec![
                            st.label.clone(),
                            format!("{:+.3}", st.log_ratio),
                            format!("{:.0}%", st.share * 100.0),
                            format!("{:.2}", st.z),
                            st.lost
                                .map(|l| format!("{l:.0}"))
                                .unwrap_or_else(|| "–".into()),
                        ]
                    })
                    .collect();
                text.push_str(&format!(
                    "\nlog split vs reference: total ln-gap {:+.3}; segment misses {:.0} {}s at the reference rate (window)\n{}",
                    split.total_log,
                    split.node_lost,
                    def.unit,
                    render_table(&cols, &rows)
                ));
            }
            None => text.push_str("\nlog split unavailable (empty steps in one cohort)\n"),
        }
    }
    let summary = format!(
        "funnel {}: {} → {} ({}){worst}",
        def.id,
        r.steps.first().map(|x| int(x.count)).unwrap_or_default(),
        r.steps.last().map(|x| int(x.count)).unwrap_or_default(),
        r.overall_conversion.map(pct).unwrap_or_default()
    );
    Ok(ToolOutput::text(text).with_summary(summary))
}

// ------------------------------------------------------------------------------- event scan

#[derive(Deserialize)]
struct ScanIn {
    funnel: Option<String>,
    by: Option<String>,
    filter: Option<String>,
    min_sessions: Option<u64>,
    fdr: Option<f64>,
    top: Option<usize>,
    offset: Option<usize>,
}

fn event_scan_tool(s: &Shared, _ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
    require_sessions(&s.ws)?;
    let f: ScanIn = parse_input(input)?;
    let def = pick_funnel(s, f.funnel.as_deref())?;
    let group_expr = f.by.as_deref().map(|b| dimension_expr(s, b));
    for e in group_expr.iter().chain(f.filter.iter()) {
        guard_expr(e)?;
    }
    let fdr = f.fdr.unwrap_or(0.10);
    if !(0.0..=0.5).contains(&fdr) || fdr == 0.0 {
        return Err(ToolError::invalid("`fdr` must be in (0, 0.5]"));
    }
    let opts = scan::ScanOptions {
        group_expr,
        filter: f.filter,
        min_sessions: f.min_sessions.unwrap_or(30).max(5),
        fdr,
    };
    let r = scan::run(&s.ws, &def, &opts).map_err(fail)?;
    let days = match &opts.filter {
        Some(flt) => filtered_window_days(&s.ws, flt),
        None => window_days(&s.ws),
    };
    let text = r.to_text(
        days,
        f.top.unwrap_or(20).clamp(1, 60),
        f.offset.unwrap_or(0),
    );
    Ok(ToolOutput::text(text).with_summary(r.summary()))
}

// ------------------------------------------------------------------------------- segments

#[derive(Deserialize)]
struct TreeIn {
    #[serde(default)]
    levels: Option<Vec<Value>>,
    #[serde(default)]
    kpi: Option<String>,
    #[serde(default)]
    nav_z: Option<f64>,
    #[serde(default)]
    min_sessions: Option<u64>,
    #[serde(default)]
    max_depth: Option<usize>,
    #[serde(default)]
    filter: Option<String>,
    #[serde(default)]
    include_free: Option<bool>,
    #[serde(default)]
    record: bool,
    #[serde(default)]
    top: Option<usize>,
}

fn record_segments(ctx: &ToolCtx, segs: &[Segment]) {
    for seg in segs {
        ctx.run.blackboard.upsert_segment(seg.clone());
    }
}

fn segment_tree_tool(s: &Shared, ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
    require_sessions(&s.ws)?;
    let t: TreeIn = parse_input(input)?;
    let known = if s.cfg.dimensions.is_empty() {
        segment::default_dimensions()
    } else {
        s.cfg.dimensions.clone()
    };
    let (dims, default_free) = match &t.levels {
        Some(levels) if !levels.is_empty() => {
            let mut dims = Vec::new();
            for (i, l) in levels.iter().enumerate() {
                let mut d = match l {
                    Value::String(k) => {
                        known
                            .iter()
                            .find(|d| &d.key == k)
                            .cloned()
                            .unwrap_or(DimensionDef {
                                key: k.clone(),
                                label: k.clone(),
                                expr: k.clone(),
                                fixed: true,
                                order: 0,
                                top_n: None,
                            })
                    }
                    Value::Object(o) => {
                        let key = o
                            .get("key")
                            .and_then(Value::as_str)
                            .ok_or_else(|| ToolError::invalid("level object needs `key`"))?;
                        let expr = o.get("expr").and_then(Value::as_str).unwrap_or(key);
                        DimensionDef {
                            key: key.into(),
                            label: o.get("label").and_then(Value::as_str).unwrap_or(key).into(),
                            expr: expr.into(),
                            fixed: true,
                            order: 0,
                            top_n: o.get("top_n").and_then(Value::as_u64).map(|n| n as u32),
                        }
                    }
                    _ => {
                        return Err(ToolError::invalid(
                            "levels must be strings or {key, expr} objects",
                        ));
                    }
                };
                guard_expr(&d.expr)?;
                d.fixed = true;
                d.order = i as u32;
                dims.push(d);
            }
            (dims, false)
        }
        _ => (known, true),
    };
    if let Some(f) = &t.filter {
        guard_expr(f)?;
    }
    let opts = TreeOptions {
        kpi: t.kpi.clone().unwrap_or_else(|| "conversion_rate".into()),
        nav_z: t.nav_z.unwrap_or(1.0),
        min_sessions: t.min_sessions.unwrap_or(100),
        max_depth: t.max_depth.unwrap_or(3),
        filter: t.filter.clone(),
        include_free: t.include_free.unwrap_or(default_free),
    };
    let segs = segment::segment_tree_with(&s.ws, &dims, &opts).map_err(fail)?;
    if t.record {
        record_segments(ctx, &segs);
    }
    let top = t.top.unwrap_or(60).max(1);
    let mut text = format!(
        "segment tree · kpi {} · explore |z| ≥ {} · z = vs siblings (fixed levels) / vs rest (free levels)\n",
        opts.kpi, opts.nav_z
    );
    text.push_str(&segments_text(&segs[..segs.len().min(top)], &opts.kpi));
    if segs.len() > top {
        text.push_str(&format!(
            "… {} more segments (raise `top` or narrow `levels`)\n",
            segs.len() - top
        ));
    }
    let leads: Vec<String> = segs
        .iter()
        .filter(|x| {
            x.z_score.unwrap_or(0.0) <= -2.0 && x.size.as_ref().is_some_and(|z| z.share >= 0.02)
        })
        .take(5)
        .map(|x| format!("{} (z {:.1})", x.id, x.z_score.unwrap_or(0.0)))
        .collect();
    if !leads.is_empty() {
        text.push_str(&format!(
            "leads (z ≤ −2, share ≥ 2%): {}\n",
            leads.join(", ")
        ));
    }
    Ok(ToolOutput::text(text).with_summary(format!(
        "{} segments{}",
        segs.len(),
        if t.record { " recorded" } else { "" }
    )))
}

#[derive(Deserialize)]
struct SegmentsIn {
    #[serde(default)]
    ids: Vec<String>,
    #[serde(default)]
    rules: Vec<TaxonomyDef>,
    #[serde(default)]
    record: bool,
}

fn segments_tool(s: &Shared, ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
    require_sessions(&s.ws)?;
    let i: SegmentsIn = parse_input(input)?;
    let mut defs: Vec<TaxonomyDef> = s
        .cfg
        .taxonomies
        .iter()
        .filter(|d| i.ids.is_empty() || i.ids.iter().any(|x| x == &d.id || x == &d.segment_id()))
        .cloned()
        .collect();
    if !i.rules.is_empty() && i.ids.is_empty() && s.cfg.taxonomies.len() == defs.len() {
        defs.clear();
    }
    defs.extend(i.rules);
    if defs.is_empty() {
        return Err(ToolError::invalid(
            "no taxonomy rules configured or given (pass `rules`)",
        ));
    }
    let segs = segment::taxonomy_segments(&s.ws, &defs).map_err(fail)?;
    if i.record {
        record_segments(ctx, &segs);
    }
    let mut text = String::from("taxonomy segments · z of conversion vs everyone else\n");
    text.push_str(&segments_text(&segs, "conversion_rate"));
    let heuristic: Vec<String> = segs
        .iter()
        .filter(|x| x.size.is_none())
        .map(|x| x.id.clone())
        .collect();
    if !heuristic.is_empty() {
        text.push_str(&format!(
            "heuristic only (no data rule): {}\n",
            heuristic.join(", ")
        ));
    }
    text.push_str("membership: session_id IN (SELECT session_id FROM session_labels WHERE segment_id = '<id>')\n");
    Ok(ToolOutput::text(text).with_summary(format!("{} taxonomy segments", segs.len())))
}

#[derive(Deserialize)]
struct ClustersIn {
    #[serde(default)]
    k: Option<usize>,
    #[serde(default)]
    seed: Option<u64>,
    #[serde(default)]
    record: bool,
}

fn clusters_tool(s: &Shared, ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
    require_sessions(&s.ws)?;
    let i: ClustersIn = parse_input(input)?;
    let k = i.k.unwrap_or(5);
    let seed = i.seed.unwrap_or(42);
    let segs = segment::clusters(&s.ws, k, seed).map_err(fail)?;
    if i.record {
        record_segments(ctx, &segs);
    }
    let mut text =
        format!("k-means clusters (k={k}, seed={seed}) · z of conversion vs other clusters\n");
    text.push_str(&segments_text(&segs, "conversion_rate"));
    for seg in &segs {
        text.push_str(&format!("{}: {}\n", seg.id, seg.label));
    }
    text.push_str("membership: session_id IN (SELECT session_id FROM session_labels WHERE segment_id = 'cluster:N')\n");
    Ok(ToolOutput::text(text).with_summary(format!("{} clusters", segs.len())))
}

// ------------------------------------------------------------------------------- compare

#[derive(Deserialize)]
struct CompareIn {
    a: String,
    #[serde(default)]
    b: Option<String>,
    #[serde(default)]
    label_a: Option<String>,
    #[serde(default)]
    label_b: Option<String>,
    #[serde(default)]
    kpi: Option<String>,
    #[serde(default)]
    outcome: Option<String>,
    #[serde(default)]
    alpha: Option<f64>,
    #[serde(default)]
    record_as_evidence: bool,
    #[serde(default)]
    summary: Option<String>,
}

/// (eligibility predicate, success predicate) for a KPI.
fn kpi_predicates(ws: &DataWorkspace, kpi: &str) -> Result<(String, String), ToolError> {
    let idx = |st: &str| -> Result<usize, ToolError> {
        ws.step_order()
            .iter()
            .position(|x| x == st)
            .map(|i| i + 1)
            .ok_or_else(|| {
                ToolError::invalid(format!(
                    "unknown step `{st}` (known: {})",
                    ws.step_order().join(", ")
                ))
            })
    };
    Ok(match kpi {
        "" | "conversion_rate" => ("TRUE".into(), "converted".into()),
        k if k.starts_with("reach:") => (
            "TRUE".into(),
            format!("max_step_index >= {}", idx(&k[6..])?),
        ),
        k if k.starts_with("pass:") => {
            let i = idx(&k[5..])?;
            (
                format!("max_step_index >= {i}"),
                format!("(max_step_index > {i} OR converted)"),
            )
        }
        other => {
            return Err(ToolError::invalid(format!(
                "unsupported kpi `{other}` for compare (use outcome for custom)"
            )));
        }
    })
}

fn compare_tool(s: &Shared, ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
    require_sessions(&s.ws)?;
    let c: CompareIn = parse_input(input)?;
    guard_expr(&c.a)?;
    let b =
        c.b.clone()
            .unwrap_or_else(|| format!("NOT coalesce(({}), false)", c.a));
    guard_expr(&b)?;
    let (eligible, success) = match &c.outcome {
        Some(o) => {
            guard_expr(o)?;
            ("TRUE".to_string(), o.clone())
        }
        None => kpi_predicates(&s.ws, c.kpi.as_deref().unwrap_or(""))?,
    };
    let alpha = c.alpha.unwrap_or(0.05).clamp(0.0001, 0.5);
    let sa =
        cohort_stats(&s.ws, &format!("({}) AND {eligible}", c.a), Some(&success)).map_err(fail)?;
    let sb = cohort_stats(
        &s.ws,
        &format!("({b}) AND {eligible}", b = b),
        Some(&success),
    )
    .map_err(fail)?;
    if sa.units == 0 || sb.units == 0 {
        return Err(ToolError::invalid(format!(
            "empty cohort (A: {} units, B: {} units)",
            sa.units, sb.units
        )));
    }
    let la = c.label_a.clone().unwrap_or_else(|| "A".into());
    let lb = c.label_b.clone().unwrap_or_else(|| "B".into());
    let t = stats::two_proportion_z(sa.successes, sa.units, sb.successes, sb.units);
    let ci_a = stats::wilson_ci(sa.successes, sa.units, alpha);
    let ci_b = stats::wilson_ci(sb.successes, sb.units, alpha);
    let r = stats::ratio_ci(sa.successes, sa.units, sb.successes, sb.units, alpha);
    let conf = format!("{:.0}%", (1.0 - alpha) * 100.0);
    let cols: Vec<String> = [
        "cohort",
        "units",
        "successes",
        "rate",
        &format!("{conf} CI"),
        "aov",
    ]
    .iter()
    .map(|x| x.to_string())
    .collect();
    let aov = |st: &segment::CohortStats| {
        if st.conversions > 0 {
            money(s, st.revenue / st.conversions as f64)
        } else {
            "–".into()
        }
    };
    let rows = vec![
        vec![
            la.clone(),
            int(sa.units),
            int(sa.successes),
            pct(t.rate_a),
            format!("{}..{}", pct(ci_a.0), pct(ci_a.1)),
            aov(&sa),
        ],
        vec![
            lb.clone(),
            int(sb.units),
            int(sb.successes),
            pct(t.rate_b),
            format!("{}..{}", pct(ci_b.0), pct(ci_b.1)),
            aov(&sb),
        ],
    ];
    let mut text = format!(
        "A = {}\nB = {b}\nsuccess = {success}{}\n",
        c.a,
        if eligible == "TRUE" {
            String::new()
        } else {
            format!(" (among {eligible})")
        }
    );
    text.push_str(&render_table(&cols, &rows));
    let lift = match (r.lift, r.low, r.high) {
        (Some(l), Some(lo), Some(hi)) => format!(
            "{:+.1}% ({conf} CI {:+.1}% .. {:+.1}%)",
            l * 100.0,
            (lo - 1.0) * 100.0,
            (hi - 1.0) * 100.0
        ),
        (Some(l), _, _) => format!("{:+.1}%", l * 100.0),
        _ => "n/a (B has no successes)".into(),
    };
    let p = if t.p < 0.0001 {
        "p < 0.0001".to_string()
    } else {
        format!("p = {:.4}", t.p)
    };
    text.push_str(&format!(
        "lift {la} vs {lb}: {lift} · diff {:+.2} pp · z {:.2} · {p}\n",
        t.diff * 100.0,
        t.z
    ));
    let missing = (t.rate_b - t.rate_a) * sa.units as f64;
    let days = window_days(&s.ws);
    if missing > 0.0 {
        text.push_str(&format!(
            "{la} would have {:.0} more successes at {lb}'s rate over the window ({days:.0} days) ≈ {:.0}/month (ceiling: assumes {lb} is a fair reference)\n",
            missing,
            stats::per_month(missing, days)
        ));
    }
    let verdict = if t.p < alpha {
        "significant"
    } else {
        "not significant"
    };
    let mut summary = format!(
        "{la} {} vs {lb} {} (z {:.2}, {verdict})",
        pct(t.rate_a),
        pct(t.rate_b),
        t.z
    );
    if c.record_as_evidence {
        let text_summary = c
            .summary
            .clone()
            .filter(|x| !x.trim().is_empty())
            .unwrap_or_else(|| summary.clone());
        let id = record_evidence(
            s,
            ctx,
            EvidenceKind::Metric,
            text_summary,
            Some(format!("compare A: {} | B: {b} | success: {success}", c.a)),
            json!({"a": {"units": sa.units, "successes": sa.successes, "rate": t.rate_a},
                   "b": {"units": sb.units, "successes": sb.successes, "rate": t.rate_b},
                   "z": t.z, "p": t.p, "lift": r.lift, "lift_low": r.low.map(|x| x - 1.0), "lift_high": r.high.map(|x| x - 1.0)}),
        );
        text.push_str(&format!("recorded as evidence {id}\n"));
        summary = format!("{summary} → {id}");
    }
    Ok(ToolOutput::text(text).with_summary(summary))
}

// ------------------------------------------------------------------------------- sample size

#[derive(Deserialize)]
struct SampleIn {
    #[serde(default)]
    baseline: Option<f64>,
    #[serde(default)]
    cohort: Option<String>,
    #[serde(default)]
    kpi: Option<String>,
    #[serde(default)]
    mde: Option<f64>,
    #[serde(default)]
    daily_traffic: Option<f64>,
    #[serde(default)]
    arms: Option<u32>,
    #[serde(default)]
    alpha: Option<f64>,
    #[serde(default)]
    power: Option<f64>,
    #[serde(default)]
    traffic_share: Option<f64>,
}

fn sample_size_tool(s: &Shared, _ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
    let i: SampleIn = parse_input(input)?;
    let alpha = i.alpha.unwrap_or(0.05);
    let power = i.power.unwrap_or(0.8);
    let mde = i.mde.unwrap_or(0.10);
    let arms = i.arms.unwrap_or(2).max(2);
    let share = i.traffic_share.unwrap_or(1.0);
    let mut notes = Vec::new();
    let (mut baseline, mut daily) = (i.baseline, i.daily_traffic);
    if baseline.is_none() || daily.is_none() {
        if s.ws.count("sessions").map_err(fail)? > 0 {
            let cohort = i.cohort.clone().unwrap_or_else(|| "TRUE".into());
            guard_expr(&cohort)?;
            let (eligible, success) = kpi_predicates(&s.ws, i.kpi.as_deref().unwrap_or(""))?;
            let st = cohort_stats(&s.ws, &format!("({cohort}) AND {eligible}"), Some(&success))
                .map_err(fail)?;
            if st.units == 0 {
                return Err(ToolError::invalid("cohort is empty"));
            }
            if baseline.is_none() {
                baseline = Some(st.successes as f64 / st.units as f64);
                notes.push(format!(
                    "baseline measured on cohort: {} / {} = {}",
                    int(st.successes),
                    int(st.units),
                    pct(baseline.unwrap_or(0.0))
                ));
            }
            if daily.is_none() {
                let days = window_days(&s.ws);
                daily = Some(st.units as f64 / days);
                notes.push(format!(
                    "daily traffic measured: {} units / {days:.0} days",
                    int(st.units)
                ));
            }
        } else if baseline.is_none() {
            return Err(ToolError::invalid(
                "no session data: pass `baseline` (and `daily_traffic`)",
            ));
        }
    }
    let baseline = baseline.unwrap_or(0.0);
    if !(0.0..1.0).contains(&baseline) || baseline == 0.0 {
        return Err(ToolError::invalid("baseline must be in (0, 1)"));
    }
    let n = stats::required_sample_per_arm(baseline, mde, alpha, power)
        .ok_or_else(|| ToolError::invalid("cannot compute sample size for this baseline/mde"))?;
    let mut text = format!(
        "baseline {} · mde {:+.1}% relative ({} → {}) · alpha {alpha} · power {power} · {arms} arms\n",
        pct(baseline),
        mde * 100.0,
        pct(baseline),
        pct(baseline * (1.0 + mde))
    );
    text.push_str(&format!(
        "required: {} units per arm ({} total)\n",
        int(n),
        int(n * arms as u64)
    ));
    let mut summary = format!("{} per arm", int(n));
    if let Some(d) = daily {
        if let Some(days) = stats::days_to_significance(n, arms, d, share) {
            text.push_str(&format!(
                "at {:.0} eligible units/day × {:.0}% in test: {days:.0} days ({:.1} weeks)\n",
                d,
                share * 100.0,
                days / 7.0
            ));
            summary = format!("{summary}, {days:.0} days");
        }
        let cols: Vec<String> = ["duration", "units/arm", "detectable lift"]
            .iter()
            .map(|x| x.to_string())
            .collect();
        let rows: Vec<Vec<String>> = [14.0, 28.0, 56.0]
            .iter()
            .map(|days: &f64| {
                let per_arm = (d * share * days / arms as f64).floor() as u64;
                vec![
                    format!("{days:.0} days"),
                    int(per_arm),
                    stats::mde_for_sample(baseline, per_arm, alpha, power)
                        .map(|m| format!("{:+.1}%", m * 100.0))
                        .unwrap_or_else(|| "not detectable".into()),
                ]
            })
            .collect();
        text.push_str(&render_table(&cols, &rows));
    }
    for n in notes {
        text.push_str(&format!("note: {n}\n"));
    }
    Ok(ToolOutput::text(text).with_summary(summary))
}

// ------------------------------------------------------------------------------- timeseries

#[derive(Deserialize)]
struct SeriesIn {
    metric: String,
    #[serde(default)]
    filter: Option<String>,
    #[serde(default)]
    granularity: Option<String>,
}

fn timeseries_tool(s: &Shared, _ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
    let i: SeriesIn = parse_input(input)?;
    let gran = match i.granularity.as_deref().unwrap_or("day") {
        "week" => "week",
        _ => "day",
    };
    let filter = match &i.filter {
        Some(f) => {
            guard_expr(f)?;
            format!("coalesce(({f}), false)")
        }
        None => "TRUE".into(),
    };
    let period = format!("CAST(date_trunc('{gran}', started_at) AS DATE)");
    let m = i.metric.trim();
    let sql = match m {
        "sessions" => format!(
            "SELECT {period} AS period, count(*) AS value, count(*) AS n FROM session_features WHERE {filter} GROUP BY 1 ORDER BY 1"
        ),
        "conversions" => format!(
            "SELECT {period} AS period, sum(conversions) AS value, count(*) AS n FROM session_features WHERE {filter} GROUP BY 1 ORDER BY 1"
        ),
        "conversion_rate" => format!(
            "SELECT {period} AS period, avg(CAST(converted AS DOUBLE)) AS value, count(*) AS n FROM session_features WHERE {filter} GROUP BY 1 ORDER BY 1"
        ),
        "revenue" => format!(
            "SELECT {period} AS period, sum(revenue) AS value, count(*) AS n FROM session_features WHERE {filter} GROUP BY 1 ORDER BY 1"
        ),
        "aov" => format!(
            "SELECT {period} AS period, sum(revenue) / nullif(sum(conversions), 0) AS value, sum(conversions) AS n FROM session_features WHERE {filter} GROUP BY 1 ORDER BY 1"
        ),
        "errors" => format!(
            "SELECT CAST(date_trunc('{gran}', e.ts) AS DATE) AS period, count(*) AS value, count(DISTINCT e.session_id) AS n FROM errors e \
             WHERE e.session_id IN (SELECT session_id FROM session_features WHERE {filter}) OR ({no_filter} AND e.session_id IS NULL) GROUP BY 1 ORDER BY 1",
            no_filter = if i.filter.is_none() { "TRUE" } else { "FALSE" }
        ),
        x if x.starts_with("events:") => format!(
            "SELECT CAST(date_trunc('{gran}', e.ts) AS DATE) AS period, count(*) AS value, count(DISTINCT e.session_id) AS n FROM events e \
             WHERE e.name = {} AND e.session_id IN (SELECT session_id FROM session_features WHERE {filter}) GROUP BY 1 ORDER BY 1",
            sql_str(&x[7..])
        ),
        x if x.starts_with("error:") => format!(
            "SELECT CAST(date_trunc('{gran}', e.ts) AS DATE) AS period, count(*) AS value, count(DISTINCT e.session_id) AS n FROM errors e \
             WHERE e.code = {} AND (e.session_id IS NULL OR e.session_id IN (SELECT session_id FROM session_features WHERE {filter})) GROUP BY 1 ORDER BY 1",
            sql_str(&x[6..])
        ),
        other => {
            let agg =
                if other.contains("rate") || other.contains("duration") || other.contains("avg") {
                    "avg"
                } else {
                    "sum"
                };
            format!(
                "SELECT CAST(date_trunc('{gran}', ts) AS DATE) AS period, {agg}(value) AS value, count(*) AS n FROM metrics \
                 WHERE metric = {} AND (dims IS NULL OR CAST(dims AS VARCHAR) IN ('{{}}', 'null')) GROUP BY 1 ORDER BY 1",
                sql_str(other)
            )
        }
    };
    let session_metric = [
        "sessions",
        "conversions",
        "conversion_rate",
        "revenue",
        "aov",
    ]
    .contains(&m)
        || m.starts_with("events:");
    if session_metric {
        require_sessions(&s.ws)?;
    }
    let r = s.ws.rows(&sql, 1000).map_err(fail)?;
    if r.rows.is_empty() {
        return Err(ToolError::invalid(format!(
            "no data for metric `{m}` (see data_catalog for available metrics)"
        )));
    }
    let vals: Vec<f64> = r
        .rows
        .iter()
        .map(|row| row.get(1).and_then(as_f64).unwrap_or(0.0))
        .collect();
    let is_rate = m == "conversion_rate" || m.contains("rate");
    let fmtv = |v: f64| {
        if is_rate && v <= 1.0 {
            pct(v)
        } else {
            crate::workspace::fmt_float(v)
        }
    };
    let cols: Vec<String> = ["period", m, "n"].iter().map(|x| x.to_string()).collect();
    let rows: Vec<Vec<String>> = r
        .rows
        .iter()
        .map(|row| {
            vec![
                crate::value::as_str(&row[0]),
                fmtv(row.get(1).and_then(as_f64).unwrap_or(0.0)),
                crate::value::as_str(&row[2]),
            ]
        })
        .collect();
    let mean = vals.iter().sum::<f64>() / vals.len() as f64;
    let (min, max) = vals
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
            (a.min(*v), b.max(*v))
        });
    let mut text = format!(
        "{m} by {gran}{}\n",
        i.filter
            .as_ref()
            .map(|f| format!(" (filter: {f})"))
            .unwrap_or_default()
    );
    text.push_str(&render_table(&cols, &rows));
    text.push_str(&format!(
        "mean {} · min {} · max {}",
        fmtv(mean),
        fmtv(min),
        fmtv(max)
    ));
    let k = if gran == "day" { 7 } else { 2 };
    if vals.len() >= 2 * k {
        let last: f64 = vals[vals.len() - k..].iter().sum::<f64>() / k as f64;
        let prev: f64 = vals[vals.len() - 2 * k..vals.len() - k].iter().sum::<f64>() / k as f64;
        if prev != 0.0 {
            text.push_str(&format!(
                " · last {k} {gran}s vs previous {k}: {:+.1}%",
                (last / prev - 1.0) * 100.0
            ));
        }
    }
    text.push('\n');
    Ok(ToolOutput::text(text).with_summary(format!(
        "{m}: {} {gran}s, mean {}",
        vals.len(),
        fmtv(mean)
    )))
}

// ------------------------------------------------------------------------------- shoppers

#[derive(Deserialize)]
struct ShoppersIn {
    #[serde(default)]
    n: Option<usize>,
    #[serde(default)]
    filter: Option<String>,
}

fn shopper_profiles_tool(
    s: &Shared,
    _ctx: &ToolCtx,
    input: Value,
) -> Result<ToolOutput, ToolError> {
    require_sessions(&s.ws)?;
    let i: ShoppersIn = parse_input(input)?;
    let n = i.n.unwrap_or(6).clamp(1, 12);
    let filter = match &i.filter {
        Some(f) => {
            guard_expr(f)?;
            format!("coalesce(({f}), false)")
        }
        None => "TRUE".into(),
    };
    let sql = format!(
        "WITH base AS (SELECT coalesce(device, 'unknown') AS device, coalesce(visitor_type, 'unknown') AS visitor_type,
                coalesce(ticket_band, 'unknown') AS ticket_band, coalesce(payment_method, 'unknown') AS payment_method,
                has_coupon, coalesce(shipping_type, 'unknown') AS shipping_type, cart_value, converted
           FROM session_features WHERE {filter})
         SELECT device, visitor_type, ticket_band, payment_method, has_coupon, shipping_type, count(*) AS sessions,
                count(*) / (SELECT count(*) FROM base) AS share, avg(CAST(converted AS DOUBLE)) AS conversion_rate,
                median(cart_value) AS median_cart
         FROM base GROUP BY ALL ORDER BY sessions DESC, device, visitor_type, ticket_band, payment_method LIMIT {n}"
    );
    let r = s.ws.rows(&sql, n).map_err(fail)?;
    let mut profiles = Vec::new();
    for row in 0..r.rows.len() {
        let device = r.str_at(row, "device");
        let visitor = r.str_at(row, "visitor_type");
        let band = r.str_at(row, "ticket_band");
        let pay = r.str_at(row, "payment_method");
        let coupon = r.str_at(row, "has_coupon") == "true";
        let ship = r.str_at(row, "shipping_type");
        let share = r.f64_at(row, "share").unwrap_or(0.0);
        let conv = r.f64_at(row, "conversion_rate").unwrap_or(0.0);
        let cart = r.f64_at(row, "median_cart");
        let mut traits = Vec::new();
        traits.push(
            if visitor == "returning" {
                "loyal"
            } else {
                "first_timer"
            }
            .to_string(),
        );
        if coupon {
            traits.push("price_sensitive".into());
        }
        if band.contains(">=") {
            traits.push("detail_checker".into());
            traits.push("distrustful".into());
        }
        if device == "mobile" {
            traits.push("hurried".into());
        }
        let cart_txt = cart
            .map(|c| format!("a cart of about {}", money(s, c)))
            .unwrap_or_else(|| "a typical cart".into());
        let mission = format!(
            "complete checkout for {cart_txt}{}{}{}",
            if pay != "unknown" {
                format!(", paying with {}", pay.replace('_', " "))
            } else {
                String::new()
            },
            if coupon { ", applying a coupon" } else { "" },
            if ship == "pickup" {
                ", picking up in store"
            } else if ship == "delivery" {
                ", with home delivery"
            } else {
                ""
            }
        );
        let mut context = BTreeMap::new();
        context.insert("cart_band".to_string(), band.clone());
        context.insert("payment".to_string(), pay.clone());
        context.insert("coupon".to_string(), coupon.to_string());
        context.insert("visitor_type".to_string(), visitor.clone());
        context.insert("shipping".to_string(), ship.clone());
        context.insert(
            "observed_conversion".to_string(),
            format!("{:.1}%", conv * 100.0),
        );
        let mut segments = vec![
            format!("device:{device}"),
            format!("visitor_type:{visitor}"),
        ];
        if band != "unknown" {
            segments.push(format!("ticket_band:{band}"));
        }
        if coupon {
            segments.push("has_coupon:coupon".into());
        }
        profiles.push(ShopperProfile {
            id: format!("shopper-{}", row + 1),
            label: format!(
                "{device} · {visitor} · {band} · {pay}{}",
                if coupon { " · coupon" } else { "" }
            ),
            device: if ["mobile", "desktop", "tablet"].contains(&device.as_str()) {
                device.clone()
            } else {
                "desktop".into()
            },
            traits,
            segments,
            mission,
            context,
            share: Some((share * 10_000.0).round() / 10_000.0),
        });
    }
    let cols: Vec<String> = ["id", "profile", "share", "conv"]
        .iter()
        .map(|x| x.to_string())
        .collect();
    let rows: Vec<Vec<String>> = profiles
        .iter()
        .map(|p| {
            vec![
                p.id.clone(),
                p.label.clone(),
                format!("{:.1}%", p.share.unwrap_or(0.0) * 100.0),
                p.context
                    .get("observed_conversion")
                    .cloned()
                    .unwrap_or_default(),
            ]
        })
        .collect();
    let covered: f64 = profiles.iter().filter_map(|p| p.share).sum();
    let mut text = format!(
        "{} shopper profiles covering {:.1}% of sessions\n",
        profiles.len(),
        covered * 100.0
    );
    text.push_str(&render_table(&cols, &rows));
    text.push_str("profiles (ShopperProfile JSON):\n");
    text.push_str(&serde_json::to_string(&profiles).unwrap_or_default());
    text.push('\n');
    Ok(ToolOutput::text(text).with_summary(format!(
        "{} profiles, {:.0}% of traffic",
        profiles.len(),
        covered * 100.0
    )))
}
