//! [`DataWorkspace`]: the DuckDB database holding the canonical model.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, anyhow, bail};
use chrono::{NaiveDateTime, TimeZone, Utc};
use discovery_core::report::{DataCoverage, DataLevel, TableCoverage};
use duckdb::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::guard::{self, StatementKind};
use crate::pii;
use crate::schema::{self, TableDef};
use crate::value::{as_f64, as_str, to_json};

/// Input file format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileFormat {
    Csv,
    Json,
    Ndjson,
    Parquet,
}

impl FileFormat {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "csv" | "tsv" => FileFormat::Csv,
            "json" => FileFormat::Json,
            "ndjson" | "jsonl" | "jsonlines" => FileFormat::Ndjson,
            "parquet" | "pq" => FileFormat::Parquet,
            _ => return None,
        })
    }

    /// Infer from the extension (`.csv`, `.csv.gz`, `.json`, `.ndjson`/`.jsonl`, `.parquet`).
    pub fn from_path(p: &Path) -> Option<Self> {
        let name = p.file_name()?.to_string_lossy().to_ascii_lowercase();
        let name = name.trim_end_matches(".gz").trim_end_matches(".zst");
        let ext = name.rsplit('.').next()?;
        Self::parse(ext)
    }
}

/// What one ingestion did.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IngestReport {
    pub table: String,
    pub source_id: String,
    pub rows: u64,
    /// Canonical columns that received data.
    pub mapped: Vec<String>,
    /// Source columns stored under `props`.
    pub props_columns: Vec<String>,
    /// Source columns dropped by the PII scrubber.
    pub dropped_columns: Vec<String>,
    pub warnings: Vec<String>,
}

/// How derived features are built by [`DataWorkspace::finalize`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeatureSpec {
    /// Ordered funnel step keys (`events.step` values) used for `max_step_index` /
    /// `reached_step`. Empty = detect (known commerce steps first, else by reach).
    #[serde(default, deserialize_with = "null_as_default")]
    pub step_order: Vec<String>,
    /// Ticket band edges on `cart_value`. `None` = nice-rounded quantiles (p25/p50/p75/p90).
    #[serde(default)]
    pub ticket_bands: Option<Vec<f64>>,
    /// Inactivity gap used to sessionize events without `session_id`.
    #[serde(default = "default_gap", deserialize_with = "null_as_gap")]
    pub session_gap_minutes: u32,
    /// Conversion statuses that count as converted (`sessions.converted`, `revenue`,
    /// `session_features` and `from_conversions` funnel steps). Empty = every status except
    /// `cancelled`. A conversion without a status always counts.
    #[serde(default, deserialize_with = "null_as_default")]
    pub converted_statuses: Vec<String>,
}

fn default_gap() -> u32 {
    30
}

fn null_as_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

fn null_as_gap<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    Ok(Option::<u32>::deserialize(d)?.unwrap_or(30))
}

impl Default for FeatureSpec {
    fn default() -> Self {
        FeatureSpec {
            step_order: vec![],
            ticket_bands: None,
            session_gap_minutes: 30,
            converted_statuses: vec![],
        }
    }
}

/// Result of a read-only query.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct QueryResult {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
    /// More rows existed than the cap.
    pub truncated: bool,
    pub row_count: usize,
}

impl QueryResult {
    /// Index of a column by name.
    pub fn col(&self, name: &str) -> Option<usize> {
        self.columns.iter().position(|c| c == name)
    }

    /// Cell as f64 (row, column name).
    pub fn f64_at(&self, row: usize, col: &str) -> Option<f64> {
        let c = self.col(col)?;
        self.rows.get(row).and_then(|r| r.get(c)).and_then(as_f64)
    }

    /// Cell as string (row, column name).
    pub fn str_at(&self, row: usize, col: &str) -> String {
        self.col(col)
            .and_then(|c| self.rows.get(row).and_then(|r| r.get(c)))
            .map(as_str)
            .unwrap_or_default()
    }

    /// Rows as JSON objects.
    pub fn to_objects(&self, max: usize) -> Vec<Value> {
        self.rows
            .iter()
            .take(max)
            .map(|r| {
                let mut m = serde_json::Map::new();
                for (c, v) in self.columns.iter().zip(r) {
                    m.insert(c.clone(), v.clone());
                }
                Value::Object(m)
            })
            .collect()
    }

    /// Compact aligned text table (cells truncated to 40 chars).
    pub fn to_text(&self) -> String {
        render_table(
            &self.columns,
            &self
                .rows
                .iter()
                .map(|r| r.iter().map(fmt_cell).collect())
                .collect::<Vec<_>>(),
        ) + &if self.truncated {
            format!("({} rows shown, truncated)\n", self.row_count)
        } else {
            format!("({} rows)\n", self.row_count)
        }
    }
}

/// Format a JSON cell for text tables.
pub(crate) fn fmt_cell(v: &Value) -> String {
    match v {
        Value::Null => "∅".into(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(f) = n.as_f64() {
                fmt_float(f)
            } else {
                n.to_string()
            }
        }
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

pub(crate) fn fmt_float(f: f64) -> String {
    if f.is_nan() {
        return "NaN".into();
    }
    let s = if f.abs() >= 1000.0 {
        format!("{f:.1}")
    } else {
        format!("{f:.4}")
    };
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

/// Render rows of strings as an aligned text table.
pub(crate) fn render_table(columns: &[String], rows: &[Vec<String>]) -> String {
    const MAX: usize = 40;
    let clip = |s: &str| -> String {
        let s = s.replace('\n', " ");
        if s.chars().count() > MAX {
            format!("{}…", s.chars().take(MAX - 1).collect::<String>())
        } else {
            s
        }
    };
    let header: Vec<String> = columns.iter().map(|c| clip(c)).collect();
    let body: Vec<Vec<String>> = rows
        .iter()
        .map(|r| r.iter().map(|c| clip(c)).collect())
        .collect();
    let mut widths: Vec<usize> = header.iter().map(|h| h.chars().count()).collect();
    for r in &body {
        for (i, c) in r.iter().enumerate() {
            if i < widths.len() {
                widths[i] = widths[i].max(c.chars().count());
            }
        }
    }
    let line = |cells: &[String]| -> String {
        let parts: Vec<String> = cells
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let w = widths.get(i).copied().unwrap_or(0);
                let pad = w.saturating_sub(c.chars().count());
                let numeric = c.parse::<f64>().is_ok() || c.ends_with('%');
                if numeric {
                    format!("{}{c}", " ".repeat(pad))
                } else {
                    format!("{c}{}", " ".repeat(pad))
                }
            })
            .collect();
        parts.join(" | ").trim_end().to_string()
    };
    let mut out = String::new();
    out.push_str(&line(&header));
    out.push('\n');
    out.push_str(
        &widths
            .iter()
            .map(|w| "-".repeat(*w))
            .collect::<Vec<_>>()
            .join("-+-"),
    );
    out.push('\n');
    for r in &body {
        out.push_str(&line(r));
        out.push('\n');
    }
    out
}

#[derive(Debug, Default)]
struct WsState {
    step_order: Vec<String>,
    ticket_edges: Vec<f64>,
    converted_statuses: Vec<String>,
    finalized: bool,
    warnings: Vec<String>,
}

/// The DuckDB workspace. `Send + Sync` (a mutex guards the connection).
pub struct DataWorkspace {
    conn: Mutex<Connection>,
    path: Option<PathBuf>,
    state: Mutex<WsState>,
}

pub(crate) fn sql_str(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

pub(crate) fn ident(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

impl DataWorkspace {
    /// Open (or create) a file-backed workspace.
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        let conn = Connection::open(path)
            .with_context(|| format!("opening DuckDB at {}", path.display()))?;
        Self::init(conn, Some(path.to_path_buf()))
    }

    /// An in-memory workspace (tests, `--data` imports without a run dir).
    pub fn in_memory() -> anyhow::Result<Self> {
        Self::init(Connection::open_in_memory()?, None)
    }

    fn init(conn: Connection, path: Option<PathBuf>) -> anyhow::Result<Self> {
        let mut ddl = String::new();
        for t in schema::TABLES {
            ddl.push_str(&t.ddl());
            ddl.push_str(";\n");
        }
        ddl.push_str(&schema::SESSION_LABELS.ddl());
        ddl.push_str(";\n");
        ddl.push_str(schema::SOURCES_DDL);
        ddl.push_str(";\n");
        conn.execute_batch(&ddl)
            .context("creating canonical tables")?;
        // A reopened workspace keeps the `session_features` view and the settings its last
        // `finalize` built it with (step order, ticket bands, converted statuses).
        let state = saved_state(&conn).unwrap_or_default();
        if !state.finalized {
            conn.execute_batch(&schema::session_features_sql(
                &[],
                &[],
                &schema::converted_predicate(&[], "c."),
            ))
            .context("creating session_features")?;
        }
        Ok(DataWorkspace {
            conn: Mutex::new(conn),
            path,
            state: Mutex::new(state),
        })
    }

    /// Database file path (None for in-memory).
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub(crate) fn with_conn<T>(
        &self,
        f: impl FnOnce(&Connection) -> anyhow::Result<T>,
    ) -> anyhow::Result<T> {
        let conn = self
            .conn
            .lock()
            .map_err(|_| anyhow!("workspace lock poisoned"))?;
        f(&conn)
    }

    /// Execute internal (trusted) SQL.
    pub(crate) fn exec(&self, sql: &str) -> anyhow::Result<()> {
        self.with_conn(|c| {
            c.execute_batch(sql)
                .with_context(|| format!("executing: {}", short(sql)))
        })
    }

    /// Run internal (trusted) SQL and collect rows (no guard; `cap` rows max).
    pub(crate) fn rows(&self, sql: &str, cap: usize) -> anyhow::Result<QueryResult> {
        self.with_conn(|c| run_query(c, sql, cap))
    }

    pub(crate) fn scalar_f64(&self, sql: &str) -> anyhow::Result<Option<f64>> {
        let r = self.rows(sql, 1)?;
        Ok(r.rows.first().and_then(|row| row.first()).and_then(as_f64))
    }

    pub(crate) fn count(&self, table: &str) -> anyhow::Result<u64> {
        Ok(self
            .scalar_f64(&format!("SELECT count(*) FROM {}", ident(table)))?
            .unwrap_or(0.0) as u64)
    }

    pub(crate) fn warn(&self, w: impl Into<String>) {
        if let Ok(mut s) = self.state.lock() {
            s.warnings.push(w.into());
        }
    }

    /// Step order used by `session_features` (set by [`Self::finalize`]).
    pub fn step_order(&self) -> Vec<String> {
        self.state
            .lock()
            .map(|s| s.step_order.clone())
            .unwrap_or_default()
    }

    /// Ticket band edges used by `session_features`.
    pub fn ticket_edges(&self) -> Vec<f64> {
        self.state
            .lock()
            .map(|s| s.ticket_edges.clone())
            .unwrap_or_default()
    }

    /// Statuses that count as converted (set by [`Self::finalize`]; empty = all but `cancelled`).
    pub fn converted_statuses(&self) -> Vec<String> {
        self.state
            .lock()
            .map(|s| s.converted_statuses.clone())
            .unwrap_or_default()
    }

    /// The "counts as converted" predicate over `{prefix}status` (see
    /// [`schema::converted_predicate`]).
    pub(crate) fn converted_predicate(&self, prefix: &str) -> String {
        schema::converted_predicate(&self.converted_statuses(), prefix)
    }

    pub fn is_finalized(&self) -> bool {
        self.state.lock().map(|s| s.finalized).unwrap_or(false)
    }

    /// Ingest a file into a canonical table. `columns` maps `canonical = "source SQL expr"`;
    /// unmapped source columns whose name equals a canonical column are taken as-is, the rest
    /// go to `props` (after PII scrubbing).
    pub fn ingest_file(
        &self,
        table: &str,
        path: &Path,
        format: FileFormat,
        columns: &BTreeMap<String, String>,
        source_id: &str,
    ) -> anyhow::Result<IngestReport> {
        let def = schema::table(table).ok_or_else(|| {
            anyhow!(
                "unknown canonical table `{table}` (expected one of: {})",
                schema::TABLES
                    .iter()
                    .map(|t| t.name)
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })?;
        if !path.exists() {
            bail!("file not found: {}", path.display());
        }
        let problems = schema::mapping_problems(def, columns);
        if !problems.is_empty() {
            bail!("{}", problems.join(" "));
        }
        for (k, expr) in columns {
            guard::check_expr(expr).map_err(|e| anyhow!("mapping for `{k}`: {e}"))?;
        }
        let p = sql_str(&path.to_string_lossy());
        let reader = match format {
            FileFormat::Csv => {
                format!("read_csv({p}, header = true, auto_detect = true, sample_size = -1)")
            }
            FileFormat::Json => format!("read_json({p}, format = 'auto', sample_size = -1)"),
            FileFormat::Ndjson => {
                format!("read_json({p}, format = 'newline_delimited', sample_size = -1)")
            }
            FileFormat::Parquet => format!("read_parquet({p})"),
        };
        self.with_conn(|c| {
            let res = ingest_staged(c, def, &reader, columns, source_id);
            let _ = c.execute_batch("DROP TABLE IF EXISTS _stage; DROP TABLE IF EXISTS _mapped;");
            res
        })
        .with_context(|| format!("ingesting {} into {table}", path.display()))
    }

    /// Ingest JSON rows (objects) into a canonical table.
    pub fn ingest_rows(
        &self,
        table: &str,
        rows: &[Value],
        source_id: &str,
    ) -> anyhow::Result<IngestReport> {
        self.ingest_rows_mapped(table, rows, &BTreeMap::new(), source_id)
    }

    /// Ingest JSON rows with a column mapping (see [`Self::ingest_file`]).
    pub fn ingest_rows_mapped(
        &self,
        table: &str,
        rows: &[Value],
        columns: &BTreeMap<String, String>,
        source_id: &str,
    ) -> anyhow::Result<IngestReport> {
        if schema::table(table).is_none() {
            bail!("unknown canonical table `{table}`");
        }
        let mut dropped = BTreeSet::new();
        let mut buf = Vec::with_capacity(rows.len() * 128);
        let mut n = 0usize;
        for r in rows {
            let Value::Object(map) = r else { continue };
            let mut obj = serde_json::Map::new();
            for (k, v) in map {
                let keep_canonical = schema::table(table).is_some_and(|d| d.has_column(k));
                if !keep_canonical && pii::is_pii_column(table, k) {
                    dropped.insert(k.clone());
                    continue;
                }
                let mut v = v.clone();
                pii::scrub_json(&mut v, table);
                obj.insert(k.clone(), v);
            }
            serde_json::to_writer(&mut buf, &Value::Object(obj))?;
            buf.push(b'\n');
            n += 1;
        }
        if n == 0 {
            return Ok(IngestReport {
                table: table.into(),
                source_id: source_id.into(),
                warnings: vec!["no rows".into()],
                ..Default::default()
            });
        }
        let tmp =
            std::env::temp_dir().join(format!("discovery-rows-{}.ndjson", uuid::Uuid::new_v4()));
        {
            let mut f = std::fs::File::create(&tmp)
                .with_context(|| format!("creating {}", tmp.display()))?;
            f.write_all(&buf)?;
        }
        let res = self.ingest_file(table, &tmp, FileFormat::Ndjson, columns, source_id);
        let _ = std::fs::remove_file(&tmp);
        let mut rep = res?;
        rep.dropped_columns.extend(dropped);
        rep.dropped_columns.sort();
        rep.dropped_columns.dedup();
        Ok(rep)
    }

    /// Normalize values, derive sessions from events when missing, fill conversion flags and
    /// (re)build the `session_features` view.
    pub fn finalize(&self, spec: &FeatureSpec) -> anyhow::Result<()> {
        self.exec(NORMALIZE_SQL)?;
        // sessionize events without session_id
        let orphan = self.scalar_f64(
            "SELECT count(*) FROM events WHERE session_id IS NULL AND visitor_id IS NOT NULL",
        )?;
        if orphan.unwrap_or(0.0) > 0.0 {
            let gap = spec.session_gap_minutes.max(1);
            self.exec(&format!(
                r#"CREATE OR REPLACE TEMP TABLE _sess AS
SELECT * EXCLUDE (session_id, _gap, _n), visitor_id || ':' || CAST(_n AS VARCHAR) AS session_id FROM (
  SELECT *, sum(_gap) OVER (PARTITION BY visitor_id ORDER BY ts ROWS UNBOUNDED PRECEDING) AS _n FROM (
    SELECT *, CASE WHEN lag(ts) OVER w IS NULL OR ts - lag(ts) OVER w > INTERVAL {gap} MINUTE THEN 1 ELSE 0 END AS _gap
    FROM events WHERE session_id IS NULL AND visitor_id IS NOT NULL
    WINDOW w AS (PARTITION BY visitor_id ORDER BY ts)));
DELETE FROM events WHERE session_id IS NULL AND visitor_id IS NOT NULL;
INSERT INTO events BY NAME SELECT * FROM _sess;
DROP TABLE _sess;"#
            ))?;
        }
        if self.count("sessions")? == 0 && self.count("events")? > 0 {
            self.exec(DERIVE_SESSIONS_SQL)?;
            let n = self.count("sessions")?;
            self.exec(&format!(
                "INSERT INTO _sources VALUES ('sessions', 'derived:events', {n}, current_timestamp::TIMESTAMP)"
            ))?;
            self.warn(format!("sessions derived from events ({n} sessions)"));
        }
        // conversion flags: start from what the session source supplied, so finalizing again
        // (another status list, a reopened workspace) never builds on values derived before
        self.exec(&format!(
            r#"CREATE TABLE IF NOT EXISTS {SESSION_FLAGS_TABLE} (session_id VARCHAR, converted BOOLEAN, revenue DOUBLE);
INSERT INTO {SESSION_FLAGS_TABLE}
SELECT session_id, any_value(converted), any_value(revenue) FROM sessions
WHERE session_id IS NOT NULL AND session_id NOT IN (SELECT session_id FROM {SESSION_FLAGS_TABLE})
GROUP BY session_id;
UPDATE sessions SET converted = f.converted, revenue = f.revenue
FROM {SESSION_FLAGS_TABLE} f WHERE f.session_id = sessions.session_id;"#
        ))?;
        let converted_statuses: Vec<String> = spec
            .converted_statuses
            .iter()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        let converted = schema::converted_predicate(&converted_statuses, "");
        if self.count("conversions")? > 0 {
            self.exec(&format!(
                r#"UPDATE sessions SET converted = session_id IN (SELECT session_id FROM conversions WHERE session_id IS NOT NULL AND {converted})
WHERE converted IS NULL;
UPDATE sessions SET revenue = r.v FROM (SELECT session_id, sum(value) AS v FROM conversions WHERE {converted} GROUP BY session_id) r
WHERE sessions.revenue IS NULL AND r.session_id = sessions.session_id;"#,
            ))?;
            if !converted_statuses.is_empty() {
                // An explicit status list is a claim about orders: for every session that has
                // conversion rows they decide `converted` and `revenue`, even over values the
                // session source supplied (PostHog derives both from purchase events).
                self.exec(&format!(
                    r#"UPDATE sessions SET converted = q.ok, revenue = q.v
FROM (SELECT session_id, bool_or({converted}) AS ok, sum(value) FILTER (WHERE {converted}) AS v
      FROM conversions WHERE session_id IS NOT NULL GROUP BY session_id) q
WHERE q.session_id = sessions.session_id;"#,
                ))?;
            }
        } else if self.count("events")? > 0 {
            self.exec(&format!(
                "UPDATE sessions SET converted = session_id IN (SELECT session_id FROM events WHERE lower(name) IN ({})) WHERE converted IS NULL",
                PURCHASE_EVENTS.iter().map(|e| sql_str(e)).collect::<Vec<_>>().join(", ")
            ))?;
        }
        // step order
        let step_order = if !spec.step_order.is_empty() {
            spec.step_order.clone()
        } else {
            detect_step_order(self)?
        };
        // ticket bands
        let converted_c = schema::converted_predicate(&converted_statuses, "c.");
        self.exec(&schema::session_features_sql(
            &step_order,
            &[],
            &converted_c,
        ))?;
        let edges = match &spec.ticket_bands {
            Some(e) => {
                let mut e = e.clone();
                e.retain(|x| x.is_finite());
                e.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                e.dedup();
                e
            }
            None => derive_edges(self)?,
        };
        self.exec(&schema::session_features_sql(
            &step_order,
            &edges,
            &converted_c,
        ))?;
        self.with_conn(|c| {
            save_features(
                c,
                &SavedFeatures {
                    step_order: step_order.clone(),
                    ticket_edges: edges.clone(),
                    converted_statuses: converted_statuses.clone(),
                },
            )
        })?;
        let mut st = self
            .state
            .lock()
            .map_err(|_| anyhow!("workspace lock poisoned"))?;
        st.step_order = step_order;
        st.ticket_edges = edges;
        st.converted_statuses = converted_statuses;
        st.finalized = true;
        Ok(())
    }

    /// What data exists: rows/columns/time range per table and the overall [`DataLevel`].
    pub fn coverage(&self) -> anyhow::Result<DataCoverage> {
        let sources = self.rows(
            "SELECT table_name, source_id FROM _sources GROUP BY ALL ORDER BY ALL",
            10_000,
        )?;
        let mut tables = BTreeMap::new();
        let mut counts = BTreeMap::new();
        for def in schema::TABLES {
            let rows = self.count(def.name)?;
            counts.insert(def.name, rows);
            if rows == 0 {
                continue;
            }
            let cols_sql: Vec<String> = def
                .columns
                .iter()
                .map(|(c, _)| format!("count({})", ident(c)))
                .collect();
            let r = self.rows(
                &format!("SELECT {} FROM {}", cols_sql.join(", "), def.name),
                1,
            )?;
            let columns: Vec<String> = def
                .columns
                .iter()
                .enumerate()
                .filter(|(i, _)| {
                    r.rows
                        .first()
                        .and_then(|row| row.get(*i))
                        .and_then(as_f64)
                        .unwrap_or(0.0)
                        > 0.0
                })
                .map(|(_, (c, _))| c.to_string())
                .collect();
            let (min_ts, max_ts) = match def.ts_column {
                Some(ts) => {
                    let r = self.rows(
                        &format!(
                            "SELECT CAST(min({0}) AS VARCHAR), CAST(max({0}) AS VARCHAR) FROM {1}",
                            ident(ts),
                            def.name
                        ),
                        1,
                    )?;
                    let get = |i: usize| {
                        r.rows
                            .first()
                            .and_then(|row| row.get(i))
                            .map(as_str)
                            .and_then(|s| parse_ts(&s))
                    };
                    (get(0), get(1))
                }
                None => (None, None),
            };
            let srcs: Vec<String> = (0..sources.rows.len())
                .filter(|i| sources.str_at(*i, "table_name") == def.name)
                .map(|i| sources.str_at(i, "source_id"))
                .collect();
            tables.insert(
                def.name.to_string(),
                TableCoverage {
                    rows,
                    columns,
                    min_ts,
                    max_ts,
                    sources: srcs,
                },
            );
        }
        let c = |t: &str| counts.get(t).copied().unwrap_or(0);
        let behavioral = c("sessions") > 0 || c("events") > 0;
        let level = if behavioral {
            if c("conversions") > 0 {
                if c("experiments") > 0 || c("exposures") > 0 || c("feedback") > 0 {
                    DataLevel::Full
                } else {
                    DataLevel::Commerce
                }
            } else {
                DataLevel::Behavioral
            }
        } else if c("metrics") > 0 || c("breakdowns") > 0 || c("conversions") > 0 {
            DataLevel::Aggregates
        } else {
            DataLevel::None
        };
        let mut warnings = self
            .state
            .lock()
            .map(|s| s.warnings.clone())
            .unwrap_or_default();
        if c("events") > 0 {
            let no_sess = self
                .scalar_f64("SELECT count(*) FROM events WHERE session_id IS NULL")?
                .unwrap_or(0.0);
            if no_sess > 0.0 {
                warnings.push(format!("{no_sess:.0} events without session_id"));
            }
            let steps = self
                .scalar_f64("SELECT count(*) FROM events WHERE step IS NOT NULL")?
                .unwrap_or(0.0);
            if steps == 0.0 {
                warnings.push(
                    "events.step is empty: funnels need explicit event names or path regexes"
                        .into(),
                );
            }
        }
        if c("conversions") > 0 && c("sessions") > 0 {
            let orphan = self
                .scalar_f64(
                    "SELECT count(*) FROM conversions WHERE session_id IS NULL OR session_id NOT IN (SELECT session_id FROM sessions WHERE session_id IS NOT NULL)",
                )?
                .unwrap_or(0.0);
            if orphan > 0.0 {
                warnings.push(format!("{orphan:.0} conversions not linked to a session"));
            }
        }
        if behavioral && !self.is_finalized() {
            warnings.push("workspace not finalized: session_features may be incomplete".into());
        }
        Ok(DataCoverage {
            level,
            tables,
            warnings,
        })
    }

    /// Run a read-only query (SELECT/WITH/DESCRIBE/SHOW/SUMMARIZE/PRAGMA table_info), capped
    /// at `limit` rows (max 10 000).
    pub fn query(&self, sql: &str, limit: usize) -> anyhow::Result<QueryResult> {
        let (kind, sql) = guard::check_query(sql)?;
        let limit = limit.clamp(1, 10_000);
        let wrapped = match kind {
            StatementKind::Select => format!("SELECT * FROM (\n{sql}\n) AS _q LIMIT {}", limit + 1),
            StatementKind::Meta => sql,
        };
        let mut res = self.with_conn(|c| run_query(c, &wrapped, limit + 1))?;
        if res.rows.len() > limit {
            res.rows.truncate(limit);
            res.truncated = true;
        }
        res.row_count = res.rows.len();
        Ok(res)
    }
}

fn short(sql: &str) -> String {
    let s: String = sql.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > 160 {
        format!("{}…", s.chars().take(160).collect::<String>())
    } else {
        s
    }
}

fn parse_ts(s: &str) -> Option<chrono::DateTime<Utc>> {
    let s = s.trim();
    let fmts = ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%d %H:%M:%S"];
    for f in fmts {
        if let Ok(n) = NaiveDateTime::parse_from_str(s, f) {
            return Some(Utc.from_utc_datetime(&n));
        }
    }
    None
}

/// Settings of the last [`DataWorkspace::finalize`], saved next to the view it built.
#[derive(Debug, Default, Serialize, Deserialize)]
struct SavedFeatures {
    step_order: Vec<String>,
    ticket_edges: Vec<f64>,
    converted_statuses: Vec<String>,
}

const FEATURES_TABLE: &str = "_features";
/// `sessions.converted` / `revenue` as the session source supplied them, before `finalize`
/// derived anything.
const SESSION_FLAGS_TABLE: &str = "_session_flags";

fn save_features(c: &Connection, f: &SavedFeatures) -> anyhow::Result<()> {
    let json = serde_json::to_string(f)?;
    c.execute_batch(&format!(
        "CREATE OR REPLACE TABLE {FEATURES_TABLE} (spec VARCHAR); INSERT INTO {FEATURES_TABLE} VALUES ({});",
        sql_str(&json)
    ))
    .context("saving the session_features settings")
}

/// The state of a workspace that was finalized before, if both its settings and its view are
/// there. `None` for a new workspace.
fn saved_state(c: &Connection) -> Option<WsState> {
    let has = |sql: &str| {
        run_query(c, sql, 1)
            .ok()
            .and_then(|r| r.rows.first().and_then(|row| row.first()).and_then(as_f64))
            .unwrap_or(0.0)
            > 0.0
    };
    if !has(&format!(
        "SELECT count(*) FROM duckdb_tables() WHERE table_name = '{FEATURES_TABLE}'"
    )) || !has("SELECT count(*) FROM duckdb_views() WHERE view_name = 'session_features'")
    {
        return None;
    }
    let r = run_query(c, &format!("SELECT spec FROM {FEATURES_TABLE}"), 1).ok()?;
    let spec = r.rows.first()?.first()?.as_str()?.to_string();
    let f: SavedFeatures = serde_json::from_str(&spec).ok()?;
    Some(WsState {
        step_order: f.step_order,
        ticket_edges: f.ticket_edges,
        converted_statuses: f.converted_statuses,
        finalized: true,
        warnings: vec![],
    })
}

pub(crate) fn run_query(c: &Connection, sql: &str, cap: usize) -> anyhow::Result<QueryResult> {
    let mut stmt = c.prepare(sql).map_err(|e| anyhow!("{e}"))?;
    let mut out = Vec::new();
    let mut truncated = false;
    {
        let mut rows = stmt.query([]).map_err(|e| anyhow!("{e}"))?;
        while let Some(row) = rows.next().map_err(|e| anyhow!("{e}"))? {
            if out.len() >= cap {
                truncated = true;
                break;
            }
            let n = row.as_ref().column_count();
            let mut vals = Vec::with_capacity(n);
            for i in 0..n {
                vals.push(row.get_ref(i).map(to_json).unwrap_or(Value::Null));
            }
            out.push(vals);
        }
    }
    let columns = stmt.column_names();
    let row_count = out.len();
    Ok(QueryResult {
        columns,
        rows: out,
        truncated,
        row_count,
    })
}

const PURCHASE_EVENTS: &[&str] = &[
    "purchase",
    "order_completed",
    "order_placed",
    "checkout_completed",
    "transaction",
    "orderplaced",
];

fn ingest_staged(
    c: &Connection,
    def: &TableDef,
    reader: &str,
    columns: &BTreeMap<String, String>,
    source_id: &str,
) -> anyhow::Result<IngestReport> {
    c.execute_batch(&format!(
        "CREATE OR REPLACE TEMP TABLE _stage AS SELECT * FROM {reader}"
    ))
    .map_err(|e| anyhow!("reading source: {e}"))?;
    let stage_cols = describe(c, "_stage")?;
    let mut warnings = Vec::new();
    let mut mapped_exprs: Vec<(String, String)> = Vec::new(); // canonical -> expr
    let mut used: BTreeSet<String> = BTreeSet::new();
    // identifiers referenced by mapping expressions
    let referenced: BTreeSet<String> = columns
        .values()
        .flat_map(|e| {
            stage_cols
                .iter()
                .filter(|(n, _)| expr_mentions(e, n))
                .map(|(n, _)| n.clone())
                .collect::<Vec<_>>()
        })
        .collect();
    for (cname, _) in def.columns {
        if Some(*cname) == def.props_column {
            continue;
        }
        if let Some(expr) = columns.get(*cname) {
            mapped_exprs.push((cname.to_string(), format!("({expr})")));
        } else if let Some((sname, _)) = stage_cols
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(cname))
        {
            mapped_exprs.push((cname.to_string(), ident(sname)));
            used.insert(sname.clone());
        }
    }
    // props: explicit mapping, existing props/properties column, plus extra columns
    let mut props_parts = Vec::new();
    let mut props_columns = Vec::new();
    let mut dropped = Vec::new();
    if let Some(pc) = def.props_column {
        if let Some(expr) = columns.get(pc) {
            props_parts.push(format!("({expr})"));
        } else if let Some((sname, _)) = stage_cols
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(pc) || n.eq_ignore_ascii_case("properties"))
        {
            props_parts.push(ident(sname));
            used.insert(sname.clone());
        }
    }
    let mut extra_pairs = Vec::new();
    for (sname, _) in &stage_cols {
        if used.contains(sname) || referenced.contains(sname) {
            continue;
        }
        if def.has_column(&sname.to_ascii_lowercase()) {
            continue;
        }
        if pii::is_pii_column(def.name, sname) {
            dropped.push(sname.clone());
            continue;
        }
        if def.props_column.is_some() {
            extra_pairs.push(format!("{}, {}", sql_str(sname), ident(sname)));
            props_columns.push(sname.clone());
        } else {
            warnings.push(format!("column `{sname}` ignored (table has no props)"));
        }
    }
    let props_expr = if def.props_column.is_some() {
        let base = props_parts.first().map(|p| {
            format!("CASE WHEN {p} IS NULL THEN NULL ELSE CAST(TRY_CAST({p} AS JSON) AS JSON) END")
        });
        let extra = if extra_pairs.is_empty() {
            None
        } else {
            // json_object takes at most ~100 args per call in practice; chunk and merge
            let chunks: Vec<String> = extra_pairs
                .chunks(40)
                .map(|ch| format!("json_object({})", ch.join(", ")))
                .collect();
            Some(
                chunks
                    .into_iter()
                    .reduce(|a, b| format!("json_merge_patch({a}, {b})"))
                    .unwrap_or_default(),
            )
        };
        match (base, extra) {
            (Some(b), Some(e)) => Some(format!(
                "json_merge_patch(coalesce({b}, '{{}}'::JSON), {e})"
            )),
            (Some(b), None) => Some(b),
            (None, Some(e)) => Some(e),
            (None, None) => None,
        }
    } else {
        None
    };
    let mut select = Vec::new();
    for (c_name, expr) in &mapped_exprs {
        select.push(format!("{expr} AS {}", ident(c_name)));
    }
    if let (Some(pc), Some(pe)) = (def.props_column, &props_expr) {
        select.push(format!("{pe} AS {}", ident(pc)));
    }
    if select.is_empty() {
        bail!(
            "no column of the source matches `{}` and no mapping was given",
            def.name
        );
    }
    c.execute_batch(&format!(
        "CREATE OR REPLACE TEMP TABLE _mapped AS SELECT {} FROM _stage",
        select.join(", ")
    ))
    .map_err(|e| anyhow!("applying column mapping: {e}"))?;
    let mapped_types: BTreeMap<String, String> = describe(c, "_mapped")?.into_iter().collect();
    let mut insert_cols = Vec::new();
    let mut casts = Vec::new();
    for (col, target) in def.columns {
        let Some(src_type) = mapped_types.get(*col) else {
            continue;
        };
        insert_cols.push(ident(col));
        casts.push(cast_expr(&ident(col), src_type, target, col));
    }
    let n = c
        .execute(
            &format!(
                "INSERT INTO {} ({}) SELECT {} FROM _mapped",
                def.name,
                insert_cols.join(", "),
                casts.join(", ")
            ),
            [],
        )
        .map_err(|e| anyhow!("inserting rows: {e}"))? as u64;
    c.execute(
        "INSERT INTO _sources VALUES (?, ?, ?, current_timestamp::TIMESTAMP)",
        duckdb::params![def.name, source_id, n as i64],
    )?;
    if !dropped.is_empty() {
        warnings.push(format!("PII columns dropped: {}", dropped.join(", ")));
    }
    Ok(IngestReport {
        table: def.name.to_string(),
        source_id: source_id.to_string(),
        rows: n,
        mapped: mapped_exprs.into_iter().map(|(c, _)| c).collect(),
        props_columns,
        dropped_columns: dropped,
        warnings,
    })
}

fn describe(c: &Connection, table: &str) -> anyhow::Result<Vec<(String, String)>> {
    let r = run_query(c, &format!("DESCRIBE {table}"), 100_000)?;
    Ok((0..r.rows.len())
        .map(|i| (r.str_at(i, "column_name"), r.str_at(i, "column_type")))
        .collect())
}

fn expr_mentions(expr: &str, col: &str) -> bool {
    let lower = expr.to_ascii_lowercase();
    let col_l = col.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut start = 0;
    while let Some(pos) = lower[start..].find(&col_l) {
        let i = start + pos;
        let before = if i == 0 { None } else { Some(bytes[i - 1]) };
        let after = bytes.get(i + col_l.len()).copied();
        let is_word =
            |b: Option<u8>| b.is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'$');
        if !is_word(before) && !is_word(after) {
            return true;
        }
        start = i + col_l.len().max(1);
    }
    false
}

fn is_numeric_type(t: &str) -> bool {
    let t = t.to_ascii_uppercase();
    [
        "TINYINT",
        "SMALLINT",
        "INTEGER",
        "BIGINT",
        "HUGEINT",
        "UTINYINT",
        "USMALLINT",
        "UINTEGER",
        "UBIGINT",
        "FLOAT",
        "DOUBLE",
        "DECIMAL",
    ]
    .iter()
    .any(|p| t.starts_with(p))
}

/// Epoch number to TIMESTAMP, with the unit read from the magnitude: seconds below 1e11,
/// milliseconds below 1e14, microseconds (GA4) below 1e17, nanoseconds above. Each range starts
/// in 1973.
fn epoch_ts(x: &str) -> String {
    format!(
        "(CASE WHEN abs({x}) >= 100000000000000000 THEN make_timestamp(CAST({x} / 1000 AS BIGINT)) \
         WHEN abs({x}) >= 100000000000000 THEN make_timestamp(CAST({x} AS BIGINT)) \
         WHEN abs({x}) >= 100000000000 THEN make_timestamp(CAST({x} * 1000 AS BIGINT)) \
         ELSE make_timestamp(CAST({x} * 1000000 AS BIGINT)) END)"
    )
}

fn cast_expr(col: &str, src: &str, target: &str, name: &str) -> String {
    let src_u = src.to_ascii_uppercase();
    match target {
        "TIMESTAMP" => {
            if is_numeric_type(&src_u) {
                format!(
                    "CASE WHEN {col} IS NULL THEN NULL ELSE {} END",
                    epoch_ts(col)
                )
            } else if src_u.starts_with("TIMESTAMP") || src_u == "DATE" {
                format!("CAST({col} AS TIMESTAMP)")
            } else {
                let v = format!("CAST({col} AS VARCHAR)");
                let d = format!("TRY_CAST({v} AS DOUBLE)");
                format!(
                    "coalesce(TRY_CAST({v} AS TIMESTAMP), TRY_CAST(TRY_CAST({v} AS TIMESTAMPTZ) AS TIMESTAMP), \
                     CASE WHEN regexp_full_match({v}, '[0-9]{{9,19}}(\\.[0-9]+)?') THEN {} END)",
                    epoch_ts(&d)
                )
            }
        }
        "BOOLEAN" => {
            if src_u == "BOOLEAN" {
                col.to_string()
            } else if is_numeric_type(&src_u) {
                format!("({col} <> 0)")
            } else {
                format!(
                    "CASE lower(trim(CAST({col} AS VARCHAR))) WHEN 'true' THEN true WHEN 't' THEN true WHEN '1' THEN true WHEN 'yes' THEN true WHEN 'y' THEN true WHEN 'false' THEN false WHEN 'f' THEN false WHEN '0' THEN false WHEN 'no' THEN false WHEN 'n' THEN false ELSE NULL END"
                )
            }
        }
        "JSON" => {
            let j = if src_u == "JSON" {
                col.to_string()
            } else if src_u == "VARCHAR" {
                format!(
                    "CASE WHEN json_valid({col}) THEN CAST({col} AS JSON) ELSE to_json({col}) END"
                )
            } else {
                format!("to_json({col})")
            };
            format!(
                "CAST({} AS JSON)",
                pii::sql_mask_free_text(&format!("CAST({j} AS VARCHAR)"))
            )
        }
        "VARCHAR" => {
            let v = format!("CAST({col} AS VARCHAR)");
            if schema::FREE_TEXT_COLUMNS.contains(&name) {
                pii::sql_mask_free_text(&v)
            } else {
                pii::sql_mask_email(&v)
            }
        }
        other => format!("TRY_CAST({col} AS {other})"),
    }
}

const NORMALIZE_SQL: &str = r#"
UPDATE sessions SET device = CASE
    WHEN lower(device) IN ('mobile', 'smartphone', 'phone', 'mobile web', 'mobile_web', 'celular') THEN 'mobile'
    WHEN lower(device) IN ('desktop', 'pc', 'computer', 'laptop', 'web') THEN 'desktop'
    WHEN lower(device) IN ('tablet', 'ipad') THEN 'tablet'
    ELSE 'other' END
WHERE device IS NOT NULL AND device NOT IN ('mobile', 'desktop', 'tablet', 'other');
UPDATE sessions SET visitor_type = CASE
    WHEN lower(visitor_type) IN ('new', 'new visitor', 'new_visitor', 'first', 'first_visit', 'novo') THEN 'new'
    WHEN lower(visitor_type) IN ('returning', 'returning visitor', 'returning_visitor', 'repeat', 'recorrente') THEN 'returning'
    ELSE NULL END
WHERE visitor_type IS NOT NULL AND visitor_type NOT IN ('new', 'returning');
UPDATE sessions SET user_type = CASE
    WHEN lower(user_type) IN ('guest', 'anonymous', 'anon') THEN 'guest'
    WHEN lower(user_type) IN ('identified', 'known') THEN 'identified'
    WHEN lower(user_type) IN ('logged_in', 'logged-in', 'loggedin', 'logged in', 'authenticated', 'member') THEN 'logged_in'
    ELSE NULL END
WHERE user_type IS NOT NULL AND user_type NOT IN ('guest', 'identified', 'logged_in');
UPDATE events SET category = CASE
    WHEN lower(name) IN ('$pageview', 'pageview', 'page_view', 'checkout_step_viewed', 'screen_view') THEN 'pageview'
    WHEN lower(name) LIKE '%error%' OR lower(name) LIKE '%exception%' THEN 'error'
    WHEN lower(name) IN ('view_cart', 'add_to_cart', 'remove_from_cart', 'begin_checkout', 'add_shipping_info', 'add_payment_info', 'purchase', 'refund') THEN 'commerce'
    WHEN lower(name) LIKE '%submit%' OR lower(name) LIKE '%form%' THEN 'form'
    WHEN lower(name) IN ('$autocapture', 'click', '$rageclick', '$dead_click') THEN 'interaction'
    ELSE 'custom' END
WHERE category IS NULL OR category NOT IN ('pageview', 'interaction', 'form', 'commerce', 'error', 'custom');
UPDATE conversions SET status = CASE
    WHEN lower(status) IN ('paid', 'complete', 'completed', 'approved', 'invoiced', 'success', 'succeeded') THEN 'paid'
    WHEN lower(status) IN ('cancelled', 'canceled', 'refunded', 'failed', 'voided') THEN 'cancelled'
    ELSE 'pending' END
WHERE status IS NOT NULL AND status NOT IN ('paid', 'pending', 'cancelled');
UPDATE conversions SET type = lower(type) WHERE type IS NOT NULL AND type <> lower(type);
UPDATE conversions SET shipping_type = CASE
    WHEN lower(shipping_type) IN ('pickup', 'pick_up', 'pick-up', 'store_pickup', 'pickup-in-point', 'retirada') THEN 'pickup'
    WHEN lower(shipping_type) IN ('mixed', 'both') THEN 'mixed'
    ELSE 'delivery' END
WHERE shipping_type IS NOT NULL AND shipping_type NOT IN ('delivery', 'pickup', 'mixed');
UPDATE errors SET kind = lower(kind) WHERE kind IS NOT NULL AND kind <> lower(kind);
"#;

const DERIVE_SESSIONS_SQL: &str = r#"
INSERT INTO sessions (session_id, visitor_id, started_at, ended_at, device, os, browser, country, region, referrer,
                      utm_source, utm_medium, utm_campaign, channel, landing_path, exit_path, visitor_type, user_type,
                      pageviews, events)
SELECT session_id,
       any_value(visitor_id),
       min(ts), max(ts),
       any_value(json_extract_string(props, '$.device')),
       any_value(json_extract_string(props, '$.os')),
       any_value(json_extract_string(props, '$.browser')),
       any_value(json_extract_string(props, '$.country')),
       any_value(json_extract_string(props, '$.region')),
       any_value(json_extract_string(props, '$.referrer')),
       any_value(json_extract_string(props, '$.utm_source')),
       any_value(json_extract_string(props, '$.utm_medium')),
       any_value(json_extract_string(props, '$.utm_campaign')),
       any_value(json_extract_string(props, '$.channel')),
       arg_min(path, ts), arg_max(path, ts),
       any_value(json_extract_string(props, '$.visitor_type')),
       any_value(json_extract_string(props, '$.user_type')),
       count(*) FILTER (WHERE category = 'pageview'),
       count(*)
FROM events WHERE session_id IS NOT NULL GROUP BY session_id;
"#;

fn detect_step_order(ws: &DataWorkspace) -> anyhow::Result<Vec<String>> {
    let r = ws.rows(
        "SELECT step, count(DISTINCT session_id) AS n, min(ts) AS first_ts FROM events WHERE step IS NOT NULL AND step <> '' GROUP BY step ORDER BY n DESC, first_ts",
        200,
    )?;
    let steps: Vec<String> = (0..r.rows.len()).map(|i| r.str_at(i, "step")).collect();
    if steps.is_empty() {
        return Ok(vec![]);
    }
    // known commerce steps keep their canonical order; others follow by reach
    let known: Vec<String> = schema::DEFAULT_STEP_ORDER
        .iter()
        .filter(|s| steps.iter().any(|x| x == *s))
        .map(|s| s.to_string())
        .collect();
    if known.len() >= 2 {
        let mut out = known.clone();
        out.extend(steps.into_iter().filter(|s| !known.contains(s)));
        return Ok(out);
    }
    Ok(steps)
}

fn derive_edges(ws: &DataWorkspace) -> anyhow::Result<Vec<f64>> {
    let r = ws.rows(
        "SELECT quantile_cont(cart_value, [0.25, 0.5, 0.75, 0.9]) AS q FROM session_features WHERE cart_value > 0",
        1,
    )?;
    let mut edges: Vec<f64> = match r.rows.first().and_then(|row| row.first()) {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(as_f64)
            .map(schema::nice_round)
            .filter(|x| *x > 0.0)
            .collect(),
        _ => vec![],
    };
    edges.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    edges.dedup();
    Ok(edges)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_spec_tolerates_nulls() {
        let s: FeatureSpec = serde_json::from_value(
            serde_json::json!({"step_order": null, "session_gap_minutes": null}),
        )
        .unwrap();
        assert_eq!(s, FeatureSpec::default());
    }

    #[test]
    fn mention_detection() {
        assert!(expr_mentions("md5(email)", "email"));
        assert!(!expr_mentions("md5(email_hash)", "email"));
        assert!(expr_mentions("properties.$host", "properties"));
    }

    #[test]
    fn table_render() {
        let r = QueryResult {
            columns: vec!["a".into(), "b".into()],
            rows: vec![vec![Value::from("x"), Value::from(1.5)]],
            truncated: false,
            row_count: 1,
        };
        let t = r.to_text();
        assert!(t.contains("a | "));
        assert!(t.contains("1.5"));
    }
}
