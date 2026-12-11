//! `posthog` source: HogQL Query API (`POST {host}/api/projects/{project_id}/query/`).
//!
//! Builds `events` from the `events` table (only allowlisted properties are selected —
//! PostHog payloads can contain PII; `distinct_id` is never selected, `person_id` is used)
//! and `sessions` by aggregating `$session_id` server-side. Pages start after the previous page's
//! last row (keyset): PostHog refuses `OFFSET` on queries made with a personal API key.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use anyhow::{anyhow, bail};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{SourceContext, SourceOutcome, http_json, parse_cfg};
use crate::template;
use crate::workspace::DataWorkspace;

// Defaults let a bare `{ type = "posthog" }` work: credentials come from the environment
// (expanded when the source is used, never at load) and the events are filtered to the
// target's hosts.
fn default_host() -> String {
    "${POSTHOG_HOST:-https://us.posthog.com}".into()
}
fn default_project_id() -> String {
    "${POSTHOG_PROJECT_ID}".into()
}
fn default_api_key() -> String {
    "${POSTHOG_PERSONAL_API_KEY}".into()
}
/// Event properties fetched when the source lists none: device, page, traffic source and common
/// checkout properties. Everything else (URLs with query strings, emails, free text) never
/// leaves PostHog.
fn default_properties() -> Vec<String> {
    [
        "$device_type",
        "$browser",
        "$os",
        "$host",
        "$pathname",
        "$referring_domain",
        "$session_id",
        "$initial_utm_source",
        "$initial_utm_medium",
        "$initial_utm_campaign",
        "step",
        "previous_step",
        "shipping_type",
        "payment_method",
        "cart_value",
        "cart_total",
        "items_count",
        "max_item_price",
        "value",
        "currency",
        "coupon",
        "error_code",
        "error_kind",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}
fn default_tables() -> Vec<String> {
    vec!["events".into(), "sessions".into()]
}
fn default_max_rows() -> usize {
    100_000
}
fn default_page() -> usize {
    10_000
}
fn default_conv() -> Vec<String> {
    vec!["purchase".into()]
}
fn default_timeout() -> u64 {
    120
}

#[derive(Debug, Deserialize)]
struct PosthogCfg {
    #[serde(default = "default_host")]
    host: String,
    #[serde(default = "default_project_id")]
    project_id: String,
    #[serde(default = "default_api_key")]
    api_key: String,
    /// HogQL predicate. Missing: the target's hosts. Empty: the whole project.
    #[serde(default)]
    filter: Option<String>,
    #[serde(default = "default_tables")]
    tables: Vec<String>,
    #[serde(default)]
    event_allowlist: Vec<String>,
    #[serde(default = "default_properties")]
    property_allowlist: Vec<String>,
    #[serde(default = "default_max_rows")]
    max_rows: usize,
    #[serde(default = "default_page")]
    page_size: usize,
    /// Event property holding the funnel step (e.g. `checkout_step`).
    #[serde(default)]
    step_property: Option<String>,
    #[serde(default = "default_conv")]
    conversion_events: Vec<String>,
    /// Property with the order value on conversion events (e.g. `value`).
    #[serde(default)]
    revenue_property: Option<String>,
    #[serde(default = "default_timeout")]
    timeout_secs: u64,
}

static PROP_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_$.:\- ]{1,128}$").expect("regex"));
static SIMPLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z_$][A-Za-z0-9_$]*$").expect("regex"));

fn q(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn prop(name: &str) -> anyhow::Result<String> {
    if !PROP_NAME.is_match(name) {
        bail!("invalid property name `{name}`");
    }
    Ok(if SIMPLE.is_match(name) {
        format!("properties.{name}")
    } else {
        format!("properties[{}]", q(name))
    })
}

/// The default filter: events from the target's hosts only.
fn host_filter(hosts: &[String]) -> anyhow::Result<String> {
    if hosts.is_empty() {
        bail!(
            "posthog source has no `filter` and the target has no host to filter on: set `filter`, \
             or `filter = \"\"` to read the whole project"
        );
    }
    let hosts: Vec<String> = hosts.iter().map(|h| q(h)).collect();
    Ok(format!("properties.$host IN ({})", hosts.join(", ")))
}

type Row = serde_json::Map<String, Value>;

/// Starts the next events page after `last`. Events sort on `(timestamp, uuid)`, so events that
/// share a timestamp are neither skipped nor repeated at a page boundary.
fn after_event(last: &Row) -> Option<String> {
    let ts = q(last.get("ts")?.as_str()?);
    let id = q(last.get("event_id")?.as_str()?);
    Some(format!(
        " AND (timestamp > toDateTime({ts}) OR (timestamp = toDateTime({ts}) AND toString(uuid) > {id}))"
    ))
}

/// Starts the next sessions page after `last` (one row per session, sorted on `session_id`).
fn after_session(last: &Row) -> Option<String> {
    let id = q(last.get("session_id")?.as_str()?);
    Some(format!(" AND toString(properties.$session_id) > {id}"))
}

fn alias(name: &str) -> String {
    let a: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    format!("p__{a}")
}

pub(super) async fn ingest(
    id: &str,
    cfg: &Value,
    ctx: &SourceContext<'_>,
    ws: &DataWorkspace,
    out: &mut SourceOutcome,
) -> anyhow::Result<()> {
    let c: PosthogCfg = parse_cfg(cfg, "posthog")?;
    let tctx = ctx.template_ctx(id, "posthog");
    let host = template::resolve(&c.host, &tctx)?;
    let project = template::resolve(&c.project_id, &tctx)?;
    let key = template::resolve(&c.api_key, &tctx)?;
    if key.trim().is_empty() {
        bail!("posthog api_key is empty");
    }
    let filter = match &c.filter {
        Some(f) => Some(template::render(f, &tctx)?).filter(|f| !f.trim().is_empty()),
        None => Some(host_filter(&ctx.target.hosts)?),
    };
    let url = format!(
        "{}/api/projects/{}/query/",
        host.trim_end_matches('/'),
        project.trim()
    );
    let mut headers = BTreeMap::new();
    headers.insert("Authorization".to_string(), format!("Bearer {key}"));
    let time = format!(
        "timestamp >= toDateTime({}) AND timestamp < toDateTime({})",
        q(&format!("{} 00:00:00", ctx.range.start)),
        q(&format!("{} 00:00:00", ctx.range.end_exclusive()))
    );
    let filter_sql = filter
        .as_ref()
        .map(|f| format!(" AND ({f})"))
        .unwrap_or_default();
    let page = c.page_size.clamp(100, 50_000);
    // `query_base` ends inside its WHERE clause, so the keyset predicate goes before `tail`.
    let fetch = |query_base: String, tail: &'static str, after: fn(&Row) -> Option<String>| {
        let url = url.clone();
        let headers = headers.clone();
        let max_rows = c.max_rows;
        let timeout = c.timeout_secs;
        async move {
            let mut rows: Vec<Value> = Vec::new();
            let mut keyset = String::new();
            loop {
                let limit = page.min(max_rows.saturating_sub(rows.len()));
                if limit == 0 {
                    break;
                }
                let page_start = rows.len();
                let body = json!({"query": {"kind": "HogQLQuery", "query": format!("{query_base}{keyset}{tail} LIMIT {limit}")}});
                let resp = http_json("POST", &url, &headers, Some(&body), timeout).await?;
                let cols: Vec<String> = resp
                    .get("columns")
                    .and_then(Value::as_array)
                    .ok_or_else(|| anyhow!("unexpected PostHog response (no columns)"))?
                    .iter()
                    .map(|v| v.as_str().unwrap_or("").to_string())
                    .collect();
                let results = resp
                    .get("results")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let n = results.len();
                for r in results {
                    let Value::Array(vals) = r else { continue };
                    let mut obj = serde_json::Map::new();
                    let mut props = serde_json::Map::new();
                    for (c, v) in cols.iter().zip(vals) {
                        if let Some(p) = c.strip_prefix("p__") {
                            if !v.is_null() {
                                props.insert(p.to_string(), v);
                            }
                        } else {
                            obj.insert(c.clone(), v);
                        }
                    }
                    if !props.is_empty() {
                        obj.insert("props".into(), Value::Object(props));
                    }
                    rows.push(Value::Object(obj));
                }
                let has_more = resp
                    .get("hasMore")
                    .and_then(Value::as_bool)
                    .unwrap_or(n == limit);
                if n < limit || !has_more {
                    break;
                }
                keyset = rows[page_start..]
                    .last()
                    .and_then(Value::as_object)
                    .and_then(after)
                    .ok_or_else(|| anyhow!("PostHog page has no row to continue from"))?;
            }
            anyhow::Ok(rows)
        }
    };
    let wants = |t: &str| c.tables.iter().any(|x| x == t);
    if wants("events") {
        let step = match &c.step_property {
            Some(p) => format!("toString({})", prop(p)?),
            None => "NULL".into(),
        };
        let mut select = vec![
            "toString(uuid) AS event_id".to_string(),
            "toString(properties.$session_id) AS session_id".into(),
            "toString(person_id) AS visitor_id".into(),
            "timestamp AS ts".into(),
            "event AS name".into(),
            format!("{step} AS step"),
            "properties.$pathname AS path".into(),
            "properties.$device_type AS p__device".into(),
            "properties.$browser AS p__browser".into(),
            "properties.$os AS p__os".into(),
            "properties.$geoip_country_code AS p__country".into(),
        ];
        for p in &c.property_allowlist {
            select.push(format!("{} AS {}", prop(p)?, alias(p)));
        }
        let ev_filter = if c.event_allowlist.is_empty() {
            String::new()
        } else {
            format!(
                " AND event IN ({})",
                c.event_allowlist
                    .iter()
                    .map(|e| q(e))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        let query = format!(
            "SELECT {} FROM events WHERE {time}{ev_filter}{filter_sql}",
            select.join(", ")
        );
        let rows = fetch(query, " ORDER BY timestamp, event_id", after_event).await?;
        if rows.len() >= c.max_rows {
            out.warnings
                .push(format!("events capped at max_rows={}", c.max_rows));
        }
        let rep = ws.ingest_rows("events", &rows, id)?;
        out.add(&rep);
    }
    if wants("sessions") {
        let conv = c
            .conversion_events
            .iter()
            .map(|e| q(e))
            .collect::<Vec<_>>()
            .join(", ");
        let revenue = match &c.revenue_property {
            Some(p) => format!("sumIf(toFloat({}), event IN ({conv}))", prop(p)?),
            None => "NULL".into(),
        };
        let query = format!(
            "SELECT toString(properties.$session_id) AS session_id, toString(any(person_id)) AS visitor_id, \
             min(timestamp) AS started_at, max(timestamp) AS ended_at, \
             any(properties.$device_type) AS device, any(properties.$os) AS os, any(properties.$browser) AS browser, \
             any(properties.$geoip_country_code) AS country, any(properties.$geoip_subdivision_1_code) AS region, \
             argMin(properties.$referring_domain, timestamp) AS referrer, \
             argMin(properties.utm_source, timestamp) AS utm_source, argMin(properties.utm_medium, timestamp) AS utm_medium, \
             argMin(properties.utm_campaign, timestamp) AS utm_campaign, \
             argMin(properties.$pathname, timestamp) AS landing_path, argMax(properties.$pathname, timestamp) AS exit_path, \
             countIf(event = '$pageview') AS pageviews, count() AS events, \
             countIf(event IN ({conv})) > 0 AS converted, {revenue} AS revenue \
             FROM events WHERE {time} AND properties.$session_id IS NOT NULL{filter_sql}"
        );
        let tail = " GROUP BY session_id ORDER BY session_id";
        let rows = fetch(query, tail, after_session).await?;
        let rep = ws.ingest_rows("sessions", &rows, id)?;
        out.add(&rep);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_config_reads_credentials_from_the_environment() {
        let c: PosthogCfg = parse_cfg(&json!({"type": "posthog"}), "posthog").unwrap();
        assert_eq!(c.host, "${POSTHOG_HOST:-https://us.posthog.com}");
        assert_eq!(c.project_id, "${POSTHOG_PROJECT_ID}");
        assert_eq!(c.api_key, "${POSTHOG_PERSONAL_API_KEY}");
        assert!(c.filter.is_none());
        assert_eq!(c.property_allowlist, default_properties());
        // A source's own list replaces the default.
        let c: PosthogCfg = parse_cfg(&json!({"property_allowlist": ["plan"]}), "posthog").unwrap();
        assert_eq!(c.property_allowlist, vec!["plan".to_string()]);
    }
}
