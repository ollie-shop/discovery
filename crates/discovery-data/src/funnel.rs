//! Funnels: [`FunnelDef`] → per-step counts, step conversion, drop-off and cumulative
//! conversion, optionally restricted to a segment and broken down by a dimension.
//!
//! Step matching: a step that sets several of `events` / `steps` / `path_regex` requires
//! ALL of them (AND across fields, OR within a list); with none set it matches
//! `events.step = key`.
//!
//! A unit (session or visitor) counts at step *i* when it counted at step *i−1* and has a
//! matching hit at or after the time it counted there (ordered funnel). Steps read from
//! `conversions` (`from_conversions`) only require membership in the previous step.

use std::collections::BTreeMap;

use anyhow::bail;
use discovery_core::defs::{FunnelDef, FunnelStep};
use serde::{Deserialize, Serialize};

use crate::guard;
use crate::value::{as_f64, as_str};
use crate::workspace::{DataWorkspace, render_table, sql_str};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FunnelStepResult {
    pub key: String,
    pub label: String,
    /// Units that reached this step.
    pub count: u64,
    /// count / previous step count (None for the first step).
    pub step_conversion: Option<f64>,
    /// 1 − step_conversion.
    pub drop_off: Option<f64>,
    /// Units lost between the previous step and this one.
    pub drop_off_count: u64,
    /// count / first step count.
    pub cumulative: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FunnelResult {
    pub id: String,
    pub label: String,
    /// `session` or `visitor`.
    pub unit: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<String>,
    pub steps: Vec<FunnelStepResult>,
    /// last / first.
    pub overall_conversion: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FunnelGroup {
    pub value: String,
    pub result: FunnelResult,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FunnelBreakdown {
    pub overall: FunnelResult,
    /// SQL expression over `session_features` used to group.
    pub dimension: String,
    pub groups: Vec<FunnelGroup>,
}

fn pct(x: Option<f64>) -> String {
    x.map(|v| format!("{:.1}%", v * 100.0))
        .unwrap_or_else(|| "–".into())
}

impl FunnelResult {
    /// Aligned text table.
    pub fn to_text(&self) -> String {
        let cols: Vec<String> = [
            "step",
            self.unit.as_str(),
            "step conv",
            "drop-off",
            "lost",
            "cumulative",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let rows: Vec<Vec<String>> = self
            .steps
            .iter()
            .map(|s| {
                vec![
                    s.key.clone(),
                    s.count.to_string(),
                    pct(s.step_conversion),
                    pct(s.drop_off),
                    s.drop_off_count.to_string(),
                    pct(Some(s.cumulative)),
                ]
            })
            .collect();
        let mut out = format!(
            "funnel `{}` ({}s{}) — overall {}\n",
            self.id,
            self.unit,
            self.filter
                .as_ref()
                .map(|f| format!(", filter: {f}"))
                .unwrap_or_default(),
            pct(self.overall_conversion)
        );
        out.push_str(&render_table(&cols, &rows));
        out
    }
}

impl FunnelBreakdown {
    /// One row per group: first-step count, step conversion per later step, overall.
    pub fn to_text(&self) -> String {
        let mut cols = vec!["group".to_string()];
        if let Some(first) = self.overall.steps.first() {
            cols.push(format!("n@{}", first.key));
        }
        for s in self.overall.steps.iter().skip(1) {
            cols.push(format!("→{}", s.key));
        }
        cols.push("overall".into());
        let row = |name: &str, r: &FunnelResult| -> Vec<String> {
            let mut v = vec![name.to_string()];
            v.push(
                r.steps
                    .first()
                    .map(|s| s.count.to_string())
                    .unwrap_or_default(),
            );
            for s in r.steps.iter().skip(1) {
                v.push(pct(s.step_conversion));
            }
            v.push(pct(r.overall_conversion));
            v
        };
        let mut rows = vec![row("ALL", &self.overall)];
        rows.extend(self.groups.iter().map(|g| row(&g.value, &g.result)));
        format!(
            "funnel `{}` by {} ({}s; →step = step conversion from previous step)\n{}",
            self.overall.id,
            self.dimension,
            self.overall.unit,
            render_table(&cols, &rows)
        )
    }
}

fn step_predicate(step: &FunnelStep) -> anyhow::Result<String> {
    let mut parts = Vec::new();
    if !step.events.is_empty() {
        parts.push(format!(
            "e.name IN ({})",
            step.events
                .iter()
                .map(|s| sql_str(s))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !step.steps.is_empty() {
        parts.push(format!(
            "e.step IN ({})",
            step.steps
                .iter()
                .map(|s| sql_str(s))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if let Some(re) = &step.path_regex {
        regex::Regex::new(re)
            .map_err(|e| anyhow::anyhow!("invalid path_regex for step {}: {e}", step.key))?;
        parts.push(format!(
            "regexp_matches(coalesce(e.path, ''), {})",
            sql_str(re)
        ));
    }
    if parts.is_empty() {
        parts.push(format!("e.step = {}", sql_str(&step.key)));
    }
    // AND across fields, OR within each list
    Ok(format!("({})", parts.join(" AND ")))
}

/// `converted` is the "counts as converted" predicate over `c.status` (`from_conversions` steps).
fn funnel_sql(
    def: &FunnelDef,
    filter: Option<&str>,
    dim: Option<&str>,
    converted: &str,
) -> anyhow::Result<String> {
    if def.steps.is_empty() {
        bail!("funnel `{}` has no steps", def.id);
    }
    let unit_col = if def.unit == "visitor" {
        "coalesce(visitor_id, session_id)"
    } else {
        "session_id"
    };
    let dim_expr = dim
        .map(|d| format!("coalesce(CAST(({d}) AS VARCHAR), 'unknown')"))
        .unwrap_or_else(|| "'ALL'".into());
    let where_clause = filter
        .map(|f| format!("WHERE coalesce(({f}), false)"))
        .unwrap_or_default();
    let mut ctes = vec![format!(
        "units AS (SELECT session_id AS sid, {unit_col} AS unit, {dim_expr} AS dim FROM session_features {where_clause})"
    )];
    for (i, step) in def.steps.iter().enumerate() {
        let n = i + 1;
        let hits = if step.from_conversions {
            format!(
                "h{n} AS (SELECT u.unit, u.dim, coalesce(c.ts, TIMESTAMP '1970-01-01') AS ts FROM conversions c JOIN units u ON c.session_id = u.sid WHERE {converted})"
            )
        } else {
            format!(
                "h{n} AS (SELECT u.unit, u.dim, coalesce(e.ts, TIMESTAMP '1970-01-01') AS ts FROM events e JOIN units u ON e.session_id = u.sid WHERE {})",
                step_predicate(step)?
            )
        };
        ctes.push(hits);
        let reached = if n == 1 {
            "c1 AS (SELECT unit, any_value(dim) AS dim, min(ts) AS t FROM h1 GROUP BY unit)"
                .to_string()
        } else if step.from_conversions {
            format!(
                "c{n} AS (SELECT h.unit, any_value(p.dim) AS dim, greatest(min(h.ts), any_value(p.t)) AS t FROM h{n} h JOIN c{prev} p ON h.unit = p.unit GROUP BY h.unit)",
                prev = n - 1
            )
        } else {
            format!(
                "c{n} AS (SELECT h.unit, any_value(p.dim) AS dim, min(h.ts) AS t FROM h{n} h JOIN c{prev} p ON h.unit = p.unit AND h.ts >= p.t GROUP BY h.unit)",
                prev = n - 1
            )
        };
        ctes.push(reached);
    }
    let unions: Vec<String> = (1..=def.steps.len())
        .map(|n| format!("SELECT {n} AS step, dim, count(*) AS n FROM c{n} GROUP BY dim"))
        .collect();
    Ok(format!(
        "WITH {}\n{}",
        ctes.join(",\n"),
        unions.join("\nUNION ALL\n")
    ))
}

fn build_result(def: &FunnelDef, counts: &[u64], filter: Option<&str>) -> FunnelResult {
    let first = counts.first().copied().unwrap_or(0);
    let mut steps = Vec::new();
    for (i, step) in def.steps.iter().enumerate() {
        let count = counts.get(i).copied().unwrap_or(0);
        let prev = if i == 0 {
            None
        } else {
            counts.get(i - 1).copied()
        };
        let step_conversion = prev.map(|p| if p > 0 { count as f64 / p as f64 } else { 0.0 });
        steps.push(FunnelStepResult {
            key: step.key.clone(),
            label: step.label.clone(),
            count,
            step_conversion,
            drop_off: step_conversion.map(|c| 1.0 - c),
            drop_off_count: prev.map(|p| p.saturating_sub(count)).unwrap_or(0),
            cumulative: if first > 0 {
                count as f64 / first as f64
            } else {
                0.0
            },
        });
    }
    let overall = if first > 0 {
        Some(counts.last().copied().unwrap_or(0) as f64 / first as f64)
    } else {
        None
    };
    FunnelResult {
        id: def.id.clone(),
        label: def.label.clone(),
        unit: def.unit.clone(),
        filter: filter.map(str::to_string),
        steps,
        overall_conversion: overall,
    }
}

/// Run a funnel, optionally restricted by a SQL predicate over `session_features`.
pub fn run_funnel(
    ws: &DataWorkspace,
    def: &FunnelDef,
    segment_filter: Option<&str>,
) -> anyhow::Result<FunnelResult> {
    if let Some(f) = segment_filter {
        guard::check_expr(f)?;
    }
    let sql = funnel_sql(def, segment_filter, None, &ws.converted_predicate("c."))?;
    let r = ws.rows(&sql, 10_000)?;
    let mut counts = vec![0u64; def.steps.len()];
    for row in &r.rows {
        let step = row.first().and_then(as_f64).unwrap_or(0.0) as usize;
        let n = row.get(2).and_then(as_f64).unwrap_or(0.0) as u64;
        if step >= 1 && step <= counts.len() {
            counts[step - 1] += n;
        }
    }
    Ok(build_result(def, &counts, segment_filter))
}

/// Run a funnel broken down by `dimension` (SQL expression over `session_features`).
/// Groups are ordered by first-step size; at most `max_groups` (rest folded into `other`).
pub fn run_funnel_by(
    ws: &DataWorkspace,
    def: &FunnelDef,
    segment_filter: Option<&str>,
    dimension: &str,
    max_groups: usize,
) -> anyhow::Result<FunnelBreakdown> {
    if let Some(f) = segment_filter {
        guard::check_expr(f)?;
    }
    guard::check_expr(dimension)?;
    let sql = funnel_sql(
        def,
        segment_filter,
        Some(dimension),
        &ws.converted_predicate("c."),
    )?;
    let r = ws.rows(&sql, 100_000)?;
    let mut by: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    for row in &r.rows {
        let step = row.first().and_then(as_f64).unwrap_or(0.0) as usize;
        let dim = row.get(1).map(as_str).unwrap_or_default();
        let n = row.get(2).and_then(as_f64).unwrap_or(0.0) as u64;
        let e = by.entry(dim).or_insert_with(|| vec![0; def.steps.len()]);
        if step >= 1 && step <= e.len() {
            e[step - 1] += n;
        }
    }
    let mut total = vec![0u64; def.steps.len()];
    for v in by.values() {
        for (i, n) in v.iter().enumerate() {
            total[i] += n;
        }
    }
    let mut groups: Vec<(String, Vec<u64>)> = by.into_iter().collect();
    groups.sort_by(|a, b| b.1.first().cmp(&a.1.first()).then(a.0.cmp(&b.0)));
    let max_groups = max_groups.max(1);
    if groups.len() > max_groups {
        let rest = groups.split_off(max_groups - 1);
        let mut other = vec![0u64; def.steps.len()];
        for (_, v) in rest {
            for (i, n) in v.iter().enumerate() {
                other[i] += n;
            }
        }
        groups.push(("other".into(), other));
    }
    Ok(FunnelBreakdown {
        overall: build_result(def, &total, segment_filter),
        dimension: dimension.to_string(),
        groups: groups
            .into_iter()
            .map(|(value, counts)| FunnelGroup {
                result: build_result(def, &counts, segment_filter),
                value,
            })
            .collect(),
    })
}

/// A funnel over the detected step order (`events.step`), ending in conversions when the
/// workspace has them and the last step is not already a confirmation step.
pub fn default_funnel(ws: &DataWorkspace) -> anyhow::Result<Option<FunnelDef>> {
    let steps = ws.step_order();
    if steps.is_empty() {
        return Ok(None);
    }
    let mut fs: Vec<FunnelStep> = steps
        .iter()
        .map(|s| FunnelStep {
            key: s.clone(),
            label: s.clone(),
            events: vec![],
            steps: vec![s.clone()],
            path_regex: None,
            from_conversions: false,
        })
        .collect();
    let last_is_confirmation = steps.last().is_some_and(|s| {
        let s = s.to_ascii_lowercase();
        s.contains("confirm")
            || s.contains("orderplaced")
            || s.contains("thank")
            || s.contains("success")
    });
    if !last_is_confirmation && ws.count("conversions")? > 0 {
        fs.push(FunnelStep {
            key: "conversion".into(),
            label: "conversion".into(),
            events: vec![],
            steps: vec![],
            path_regex: None,
            from_conversions: true,
        });
    }
    Ok(Some(FunnelDef {
        id: "steps".into(),
        label: "Detected step funnel".into(),
        unit: "session".into(),
        steps: fs,
    }))
}
