//! Data-source adapters. Each source is a JSON object with a `type`:
//! `files`, `posthog`, `plausible`, `command`, `mcp`, `http`. Common keys: `id` (defaults to
//! the type), `enabled` (default true). String values are minijinja templates
//! (`{{ target.ids.store_id }}`, `{{ range.start }}`) and may reference `${ENV}` /
//! `${ENV:-default}` (expanded at use time, never logged). Failures become
//! [`SourceOutcome::error`] warnings, never panics.

mod command;
mod files;
mod http;
mod mcp;
mod plausible;
mod posthog;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

use anyhow::{anyhow, bail};
use async_trait::async_trait;
use chrono::{Duration, NaiveDate, Utc};
use discovery_core::target::TargetContext;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::workspace::{DataWorkspace, FileFormat, IngestReport, Mapping};

/// Calls a tool on an MCP server. The CLI adapts its MCP manager to this trait; the result
/// is the tool's structured content (or its text content parsed as JSON when possible).
#[async_trait]
pub trait McpCaller: Send + Sync {
    async fn call_tool(&self, server: &str, tool: &str, args: Value) -> anyhow::Result<Value>;
}

/// Inclusive date range (`start..=end`, UTC days).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DateRange {
    pub start: NaiveDate,
    pub end: NaiveDate,
}

impl DateRange {
    pub fn new(start: NaiveDate, end: NaiveDate) -> Self {
        if start <= end {
            DateRange { start, end }
        } else {
            DateRange {
                start: end,
                end: start,
            }
        }
    }

    /// The last `days` full days ending yesterday (UTC).
    pub fn last_days(days: u32) -> Self {
        let end = Utc::now().date_naive() - Duration::days(1);
        DateRange {
            start: end - Duration::days(days.max(1) as i64 - 1),
            end,
        }
    }

    /// A window in the forms [`DateRange::parse_ending`] takes, or a single day (`2026-10-01`). A
    /// relative window is that many full days ending yesterday (UTC): `7d` is the 7 days before
    /// today.
    pub fn parse(s: &str) -> anyhow::Result<Self> {
        Self::parse_full_days(s, Utc::now().date_naive())
    }

    fn parse_full_days(s: &str, today: NaiveDate) -> anyhow::Result<Self> {
        match Window::parse(s)? {
            Window::Dates(r) => Ok(r),
            Window::Day(d) => Ok(Self::new(d, d)),
            Window::Days(n) => {
                let end = today - Duration::days(1);
                let start = end
                    .checked_sub_signed(Duration::days(i64::from(n.max(1)) - 1))
                    .ok_or_else(|| anyhow!("range '{}' is too large", s.trim()))?;
                Ok(Self { start, end })
            }
        }
    }

    /// A profile's or a run's data window, ending `today`: a relative window (`30d`, `12w`, `6m`,
    /// `1y`, `12h` or a bare number of days) runs from that many days before `today` to `today`;
    /// a date window (`2026-10-01..2026-10-31`) is those dates. Months are 30 days, years 365,
    /// and hours round up to whole days. A single day is refused, as profile validation refuses
    /// it: write `2026-10-01..2026-10-01`.
    pub fn parse_ending(s: &str, today: NaiveDate) -> anyhow::Result<Self> {
        match Window::parse(s)? {
            Window::Dates(r) => Ok(r),
            Window::Day(d) => {
                bail!("a data window needs two dates: write '{d}..{d}' for that single day")
            }
            Window::Days(n) => {
                let start = today
                    .checked_sub_signed(Duration::days(i64::from(n.max(1))))
                    .ok_or_else(|| anyhow!("range '{}' is too large", s.trim()))?;
                Ok(Self::new(start, today))
            }
        }
    }

    pub fn days(&self) -> i64 {
        (self.end - self.start).num_days() + 1
    }

    /// Exclusive end timestamp (`end + 1 day`, 00:00:00).
    pub fn end_exclusive(&self) -> NaiveDate {
        self.end + Duration::days(1)
    }

    /// Template view: `range.start`, `range.end`, `range.start_ts`, `range.end_ts`
    /// (exclusive), `range.days`.
    pub fn to_value(&self) -> Value {
        json!({
            "start": self.start.to_string(),
            "end": self.end.to_string(),
            "start_ts": format!("{}T00:00:00Z", self.start),
            "end_ts": format!("{}T00:00:00Z", self.end_exclusive()),
            "days": self.days(),
        })
    }
}

/// The syntax of a data window, before it is anchored to a day.
enum Window {
    /// A number of days back.
    Days(u32),
    /// Fixed dates: `a..b`.
    Dates(DateRange),
    /// A single day, which only [`DateRange::parse`] takes.
    Day(NaiveDate),
}

impl Window {
    fn parse(s: &str) -> anyhow::Result<Self> {
        let s = s.trim().to_ascii_lowercase();
        if let Some((a, b)) = s.split_once("..") {
            let date = |d: &str| {
                d.trim().parse::<NaiveDate>().map_err(|_| {
                    anyhow!(
                        "invalid date '{}' in range '{s}' (use YYYY-MM-DD..YYYY-MM-DD)",
                        d.trim()
                    )
                })
            };
            return Ok(Window::Dates(DateRange::new(date(a)?, date(b)?)));
        }
        if let Ok(d) = s.parse::<NaiveDate>() {
            return Ok(Window::Day(d));
        }
        let (num, unit) = s.split_at(s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len()));
        let n: u32 = num
            .parse()
            .map_err(|_| anyhow!("invalid range '{s}' (use e.g. 30d or 2026-01-01..2026-02-01)"))?;
        let days = match unit {
            "" | "d" => Some(n),
            "w" => n.checked_mul(7),
            "m" => n.checked_mul(30),
            "y" => n.checked_mul(365),
            "h" => Some(n.div_ceil(24)),
            _ => bail!(
                "invalid range unit in '{s}' (use d, w, m, y or h, or YYYY-MM-DD..YYYY-MM-DD)"
            ),
        };
        days.map(Window::Days)
            .ok_or_else(|| anyhow!("range '{s}' is too large"))
    }
}

/// Everything adapters need.
pub struct SourceContext<'a> {
    pub target: &'a TargetContext,
    pub range: DateRange,
    pub mcp: Option<&'a dyn McpCaller>,
    /// Where command/http outputs are cached (created on demand).
    pub cache_dir: PathBuf,
    /// Free-form settings; `base_dir` resolves relative file paths.
    pub settings: Value,
}

impl SourceContext<'_> {
    pub(crate) fn template_ctx(&self, id: &str, kind: &str) -> Value {
        json!({
            "target": self.target,
            "range": self.range.to_value(),
            "settings": self.settings,
            "cache_dir": self.cache_dir.to_string_lossy(),
            "source": {"id": id, "type": kind},
        })
    }

    pub(crate) fn resolve_path(&self, p: &str) -> PathBuf {
        let path = PathBuf::from(p);
        if path.is_absolute() {
            return path;
        }
        match self.settings.get("base_dir").and_then(Value::as_str) {
            Some(base) => PathBuf::from(base).join(path),
            None => path,
        }
    }
}

/// Connectors that work with no settings beyond `type`: credentials come from the environment
/// and the site from the target. `--source <name>` adds one to any profile.
pub const BUILTIN_CONNECTORS: &[&str] = &["posthog", "plausible"];

/// What happened to one source.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SourceOutcome {
    pub id: String,
    pub kind: String,
    /// Rows ingested per canonical table.
    pub tables: BTreeMap<String, u64>,
    pub warnings: Vec<String>,
    /// Set when the source failed (the run continues).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub duration_ms: u64,
    /// Each ingestion this source made, in order: rows, mapped, props and dropped columns and
    /// time range per table load.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reports: Vec<IngestReport>,
}

impl SourceOutcome {
    pub fn ok(&self) -> bool {
        self.error.is_none()
    }

    pub fn rows(&self) -> u64 {
        self.tables.values().sum()
    }

    pub(crate) fn add(&mut self, rep: &IngestReport) {
        *self.tables.entry(rep.table.clone()).or_default() += rep.rows;
        self.warnings
            .extend(rep.warnings.iter().map(|w| format!("{}: {w}", rep.table)));
        self.reports.push(rep.clone());
    }

    /// One line for logs / TUI (no secrets).
    pub fn summary(&self) -> String {
        let tables: Vec<String> = self
            .tables
            .iter()
            .map(|(t, n)| format!("{t}={n}"))
            .collect();
        match &self.error {
            Some(e) => format!("{} ({}) failed: {e}", self.id, self.kind),
            None => format!(
                "{} ({}): {} in {} ms",
                self.id,
                self.kind,
                tables.join(", "),
                self.duration_ms
            ),
        }
    }
}

/// Parse `columns` mapping from a config object.
pub(crate) fn columns_of(cfg: &Value) -> BTreeMap<String, String> {
    cfg.get("columns")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect()
        })
        .unwrap_or_default()
}

/// Parse the full mapping: `columns`, `unmapped` (`"props"`, the default, or `"drop"`) and
/// `distinct_on` (a canonical column).
pub(crate) fn mapping_of(cfg: &Value) -> anyhow::Result<Mapping> {
    let drop_unmapped = match cfg.get("unmapped") {
        None | Some(Value::Null) => false,
        Some(Value::String(s)) if s == "props" => false,
        Some(Value::String(s)) if s == "drop" => true,
        Some(other) => bail!("`unmapped` must be \"props\" or \"drop\", not {other}"),
    };
    let distinct_on = match cfg.get("distinct_on") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Some(other) => bail!("`distinct_on` must be a canonical column name, not {other}"),
    };
    Ok(Mapping {
        columns: columns_of(cfg),
        drop_unmapped,
        distinct_on,
    })
}

pub(crate) fn parse_cfg<T: serde::de::DeserializeOwned>(
    cfg: &Value,
    kind: &str,
) -> anyhow::Result<T> {
    serde_json::from_value(cfg.clone()).map_err(|e| anyhow!("invalid `{kind}` source config: {e}"))
}

/// Ingest every source in order. Never fails: errors are reported per source.
pub async fn ingest_all(
    sources: &[Value],
    ctx: &SourceContext<'_>,
    ws: &DataWorkspace,
) -> Vec<SourceOutcome> {
    let mut out = Vec::new();
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for (i, cfg) in sources.iter().enumerate() {
        let kind = cfg
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut id = cfg
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| {
                if kind.is_empty() {
                    format!("source-{i}")
                } else {
                    kind.clone()
                }
            });
        let n = seen.entry(id.clone()).or_default();
        *n += 1;
        if *n > 1 {
            id = format!("{id}-{n}");
        }
        let mut outcome = SourceOutcome {
            id: id.clone(),
            kind: kind.clone(),
            ..Default::default()
        };
        if cfg.get("enabled").and_then(Value::as_bool) == Some(false) {
            outcome.warnings.push("disabled".into());
            out.push(outcome);
            continue;
        }
        let started = Instant::now();
        let res = ingest_one(&kind, &id, cfg, ctx, ws, &mut outcome).await;
        outcome.duration_ms = started.elapsed().as_millis() as u64;
        if let Err(e) = res {
            let msg = format!("{e:#}");
            // `ws.warn` reaches the run's event stream (the `!` line); a tracing warning would
            // print the same failure again as a raw log line.
            tracing::debug!(source = %id, kind = %kind, "data source failed: {msg}");
            ws.warn(format!("source {id} ({kind}) failed: {msg}"));
            outcome.error = Some(msg);
        } else {
            tracing::info!(source = %id, "{}", outcome.summary());
        }
        out.push(outcome);
    }
    out
}

async fn ingest_one(
    kind: &str,
    id: &str,
    cfg: &Value,
    ctx: &SourceContext<'_>,
    ws: &DataWorkspace,
    out: &mut SourceOutcome,
) -> anyhow::Result<()> {
    match kind {
        "files" => files::ingest(id, cfg, ctx, ws, out),
        "posthog" => posthog::ingest(id, cfg, ctx, ws, out).await,
        "plausible" => plausible::ingest(id, cfg, ctx, ws, out).await,
        "command" => command::ingest(id, cfg, ctx, ws, out).await,
        "mcp" => mcp::ingest(id, cfg, ctx, ws, out).await,
        "http" => http::ingest(id, cfg, ctx, ws, out).await,
        "" => bail!("source without `type`"),
        other => bail!(
            "unknown source type `{other}` (expected files, posthog, plausible, command, mcp, http)"
        ),
    }
}

/// Rows extracted from an arbitrary JSON payload.
pub(crate) enum Payload {
    Rows(Vec<Value>),
    File {
        path: PathBuf,
        format: Option<FileFormat>,
    },
}

/// Normalize a tool/API response into rows: an array of objects, `{rows: […]}`,
/// `{columns: […], rows|results: [[…]]}`, `{path, format}`, MCP `content[].text` JSON, or a
/// JSON string. `pointer` (RFC 6901) selects a sub-document first.
pub(crate) fn extract_rows(v: &Value, pointer: Option<&str>) -> anyhow::Result<Payload> {
    let v = match pointer {
        Some(p) if !p.is_empty() => v
            .pointer(p)
            .ok_or_else(|| anyhow!("rows_pointer `{p}` not found in response"))?,
        _ => v,
    };
    match v {
        Value::Array(items) => Ok(Payload::Rows(arrays_to_objects(items, None))),
        Value::String(s) => {
            let parsed: Value =
                serde_json::from_str(s).map_err(|_| anyhow!("response is text, not JSON rows"))?;
            extract_rows(&parsed, None)
        }
        Value::Object(o) => {
            if let Some(path) = o.get("path").and_then(Value::as_str) {
                let format = o
                    .get("format")
                    .and_then(Value::as_str)
                    .and_then(FileFormat::parse);
                return Ok(Payload::File {
                    path: PathBuf::from(path),
                    format,
                });
            }
            let columns = o.get("columns").and_then(Value::as_array).map(|c| {
                c.iter()
                    .map(|x| match x {
                        Value::String(s) => s.clone(),
                        Value::Object(m) => m
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        other => other.to_string(),
                    })
                    .collect::<Vec<_>>()
            });
            for key in ["rows", "results", "data", "items", "records"] {
                if let Some(Value::Array(items)) = o.get(key) {
                    return Ok(Payload::Rows(arrays_to_objects(items, columns.as_deref())));
                }
            }
            for key in ["structuredContent", "structured", "result"] {
                if let Some(inner) = o.get(key)
                    && !inner.is_null()
                {
                    return extract_rows(inner, None);
                }
            }
            if let Some(Value::Array(content)) = o.get("content") {
                for c in content {
                    if let Some(text) = c.get("text").and_then(Value::as_str)
                        && let Ok(parsed) = serde_json::from_str::<Value>(text)
                    {
                        return extract_rows(&parsed, None);
                    }
                }
                bail!("tool returned text content that is not JSON");
            }
            bail!(
                "could not find rows in response (keys: {})",
                o.keys().cloned().collect::<Vec<_>>().join(", ")
            )
        }
        _ => bail!("response has no rows"),
    }
}

fn arrays_to_objects(items: &[Value], columns: Option<&[String]>) -> Vec<Value> {
    items
        .iter()
        .filter_map(|it| match (it, columns) {
            (Value::Object(_), _) => Some(it.clone()),
            (Value::Array(vals), Some(cols)) => {
                let mut m = serde_json::Map::new();
                for (c, v) in cols.iter().zip(vals) {
                    m.insert(c.clone(), v.clone());
                }
                Some(Value::Object(m))
            }
            _ => None,
        })
        .collect()
}

/// Ingest a [`Payload`] into `table`.
pub(crate) fn ingest_payload(
    ws: &DataWorkspace,
    table: &str,
    payload: Payload,
    fallback_format: Option<FileFormat>,
    mapping: &Mapping,
    id: &str,
    out: &mut SourceOutcome,
) -> anyhow::Result<()> {
    let rep = match payload {
        Payload::Rows(rows) => ws.ingest_rows_with(table, &rows, mapping, id)?,
        Payload::File { path, format } => {
            let format = format
                .or(fallback_format)
                .or_else(|| FileFormat::from_path(&path))
                .ok_or_else(|| anyhow!("cannot infer format of {}", path.display()))?;
            ws.ingest_file_with(table, &path, format, mapping, id)?
        }
    };
    out.add(&rep);
    Ok(())
}

/// Shared HTTP JSON request (errors never include the URL, which may carry keys).
pub(crate) async fn http_json(
    method: &str,
    url: &str,
    headers: &BTreeMap<String, String>,
    body: Option<&Value>,
    timeout_secs: u64,
) -> anyhow::Result<Value> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(timeout_secs.max(1)))
        .user_agent(concat!("discovery-data/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| anyhow!("http client: {}", e.without_url()))?;
    let m = reqwest::Method::from_bytes(method.to_ascii_uppercase().as_bytes())
        .map_err(|_| anyhow!("invalid HTTP method `{method}`"))?;
    let mut req = client.request(m, url);
    for (k, v) in headers {
        req = req.header(k, v);
    }
    if let Some(b) = body {
        req = req.json(b);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| anyhow!("request failed: {}", e.without_url()))?;
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| anyhow!("reading response: {}", e.without_url()))?;
    if !status.is_success() {
        let snippet: String = crate::pii::mask_text(&text).chars().take(300).collect();
        bail!("HTTP {status}: {snippet}");
    }
    serde_json::from_str(&text).map_err(|e| anyhow!("response is not JSON: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        let r = DateRange::parse("2026-10-01..2026-10-30").unwrap();
        assert_eq!(r.days(), 30);
        assert_eq!(r.to_value()["end_ts"], "2026-10-31T00:00:00Z");
        assert_eq!(DateRange::parse("7d").unwrap().days(), 7);
    }

    #[test]
    fn parse_keeps_full_days_ending_yesterday_and_single_days() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        let yesterday = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
        let r = DateRange::parse_full_days("7d", today).unwrap();
        assert_eq!(
            (r.start, r.end, r.days()),
            (today - Duration::days(7), yesterday, 7)
        );
        assert_eq!(DateRange::parse_full_days("2w", today).unwrap().days(), 14);
        let day = NaiveDate::from_ymd_opt(2026, 10, 1).unwrap();
        assert_eq!(
            DateRange::parse_full_days("2026-10-01", today).unwrap(),
            DateRange::new(day, day)
        );
        let e = DateRange::parse_full_days("99999999y", today).unwrap_err();
        assert_eq!(format!("{e:#}"), "range '99999999y' is too large");
    }

    #[test]
    fn every_documented_range_form_parses() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        let back = |s: &str| {
            let r = DateRange::parse_ending(s, today).unwrap();
            assert_eq!(r.end, today, "{s}");
            (r.end - r.start).num_days()
        };
        assert_eq!(back("30d"), 30);
        assert_eq!(back("12w"), 84);
        assert_eq!(back("6m"), 180);
        assert_eq!(back("1y"), 365);
        assert_eq!(back("12h"), 1);
        assert_eq!(back("48h"), 2);
        assert_eq!(back("14"), 14);
        assert_eq!(back("0d"), 1);
        // A single day is refused here, as profile validation refuses it; `parse` takes it.
        let e = DateRange::parse_ending("2026-10-01", today).unwrap_err();
        assert_eq!(
            format!("{e:#}"),
            "a data window needs two dates: write '2026-10-01..2026-10-01' for that single day"
        );

        // A date window is those dates, not a window ending today.
        let r = DateRange::parse_ending(" 2026-01-01 .. 2026-02-01 ", today).unwrap();
        assert_eq!(r.start, NaiveDate::from_ymd_opt(2026, 1, 1).unwrap());
        assert_eq!(r.end, NaiveDate::from_ymd_opt(2026, 2, 1).unwrap());

        let err = |s: &str| format!("{:#}", DateRange::parse_ending(s, today).unwrap_err());
        assert!(err("3x").starts_with("invalid range unit in '3x'"));
        assert!(err("abc").starts_with("invalid range 'abc'"));
        assert!(err("2026-13-01..2026-02-01").starts_with("invalid date '2026-13-01'"));
        // Too large to count back from today: an error, not an overflow panic.
        assert_eq!(err("99999999y"), "range '99999999y' is too large");
        assert_eq!(err("4000000000d"), "range '4000000000d' is too large");
    }

    #[test]
    fn extracts_rows() {
        let v = json!({"columns": ["a", "b"], "results": [[1, 2], [3, 4]]});
        let Payload::Rows(rows) = extract_rows(&v, None).unwrap() else {
            panic!()
        };
        assert_eq!(rows[1], json!({"a": 3, "b": 4}));
        let v = json!({"content": [{"type": "text", "text": "{\"rows\": [{\"x\": 1}]}"}]});
        let Payload::Rows(rows) = extract_rows(&v, None).unwrap() else {
            panic!()
        };
        assert_eq!(rows, vec![json!({"x": 1})]);
        let v = json!({"data": {"items": [{"y": 2}]}});
        let Payload::Rows(rows) = extract_rows(&v, Some("/data/items")).unwrap() else {
            panic!()
        };
        assert_eq!(rows, vec![json!({"y": 2})]);
        assert!(matches!(
            extract_rows(&json!({"path": "/tmp/x.parquet"}), None).unwrap(),
            Payload::File { .. }
        ));
    }
}
