//! Segmentation over `session_features`:
//!
//! * [`segment_tree`] — fixed dimension levels walked in order (device → visitor type →
//!   browser …), children explored at |z| ≥ `nav_z` vs their siblings; free dimensions as
//!   one-level splits.
//! * [`taxonomy_segments`] — named SQL rules (personas, flows) with `p50(col)`/`p90(col)`/
//!   `p95(col)` macros; writes `session_labels`.
//! * [`clusters`] — deterministic k-means++ over standardized numeric features; clusters are
//!   labelled by their most distinguishing features; writes `session_labels`.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use anyhow::{anyhow, bail};
use discovery_core::defs::{DimensionDef, TaxonomyDef};
use discovery_core::model::{Segment, SegmentSize, SegmentSource, Taxonomy};
use rand::{RngExt, SeedableRng};
use rand_chacha::ChaCha8Rng;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::guard;
use crate::stats;
use crate::value::{as_f64, as_str};
use crate::workspace::{DataWorkspace, render_table, sql_str};

/// Default dimensions (fixed levels per the methodology, then free levels).
pub fn default_dimensions() -> Vec<DimensionDef> {
    let d = |key: &str, label: &str, expr: &str, fixed: bool, order: u32, top_n: Option<u32>| {
        DimensionDef {
            key: key.into(),
            label: label.into(),
            expr: expr.into(),
            fixed,
            order,
            top_n,
        }
    };
    vec![
        d("device", "Device", "device", true, 1, None),
        d(
            "visitor_type",
            "New vs returning",
            "visitor_type",
            true,
            2,
            None,
        ),
        d("browser", "Browser (top 3)", "browser", true, 3, Some(3)),
        d("user_type", "User type", "user_type", false, 10, None),
        d("ticket_band", "Ticket band", "ticket_band", false, 11, None),
        d(
            "payment_method",
            "Payment method",
            "payment_method",
            false,
            12,
            Some(6),
        ),
        d(
            "has_coupon",
            "Coupon",
            "CASE WHEN has_coupon THEN 'coupon' ELSE 'no_coupon' END",
            false,
            13,
            None,
        ),
        d(
            "shipping_type",
            "Shipping type",
            "shipping_type",
            false,
            14,
            None,
        ),
        d("channel", "Channel", "channel", false, 15, Some(6)),
        d("os", "OS", "os", false, 16, Some(5)),
        d("country", "Country", "country", false, 17, Some(5)),
    ]
}

/// Options for [`segment_tree_with`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TreeOptions {
    /// `conversion_rate` (default), `revenue_per_session`, `aov`, `reach:<step>`,
    /// `pass:<step>`, or `rate:<SQL boolean>`.
    pub kpi: String,
    /// Explore a child when |z vs siblings| ≥ nav_z (default 1.0).
    pub nav_z: f64,
    /// Don't explore children below this many eligible units.
    pub min_sessions: u64,
    /// Maximum depth of fixed levels.
    pub max_depth: usize,
    /// Restrict the population (SQL predicate over `session_features`).
    pub filter: Option<String>,
    /// Also report free dimensions as one-level splits.
    pub include_free: bool,
}

impl Default for TreeOptions {
    fn default() -> Self {
        TreeOptions {
            kpi: "conversion_rate".into(),
            nav_z: 1.0,
            min_sessions: 100,
            max_depth: 3,
            filter: None,
            include_free: true,
        }
    }
}

struct Kpi {
    name: String,
    eligible: String,
    metric: String,
    proportion: bool,
}

fn kpi_def(ws: &DataWorkspace, kpi: &str) -> anyhow::Result<Kpi> {
    let k = kpi.trim();
    let step_idx = |s: &str| -> anyhow::Result<usize> {
        ws.step_order()
            .iter()
            .position(|x| x == s)
            .map(|i| i + 1)
            .ok_or_else(|| anyhow!("unknown step `{s}` (known: {})", ws.step_order().join(", ")))
    };
    let (eligible, metric, proportion) = if k.is_empty() || k == "conversion_rate" {
        (
            "TRUE".to_string(),
            "CAST(converted AS INTEGER)".to_string(),
            true,
        )
    } else if k == "revenue_per_session" {
        ("TRUE".into(), "coalesce(revenue, 0)".into(), false)
    } else if k == "aov" {
        ("converted".into(), "coalesce(revenue, 0)".into(), false)
    } else if let Some(s) = k.strip_prefix("reach:") {
        let i = step_idx(s)?;
        (
            "TRUE".into(),
            format!("CAST(max_step_index >= {i} AS INTEGER)"),
            true,
        )
    } else if let Some(s) = k.strip_prefix("pass:") {
        let i = step_idx(s)?;
        (
            format!("max_step_index >= {i}"),
            format!("CAST((max_step_index > {i} OR converted) AS INTEGER)"),
            true,
        )
    } else if let Some(expr) = k.strip_prefix("rate:") {
        guard::check_expr(expr)?;
        (
            "TRUE".into(),
            format!("CAST(coalesce(({expr}), false) AS INTEGER)"),
            true,
        )
    } else {
        bail!(
            "unknown kpi `{k}` (use conversion_rate, revenue_per_session, aov, reach:<step>, pass:<step>, rate:<sql>)"
        );
    };
    Ok(Kpi {
        name: k.if_empty("conversion_rate"),
        eligible,
        metric,
        proportion,
    })
}

trait IfEmpty {
    fn if_empty(&self, d: &str) -> String;
}
impl IfEmpty for &str {
    fn if_empty(&self, d: &str) -> String {
        if self.is_empty() {
            d.to_string()
        } else {
            self.to_string()
        }
    }
}

#[derive(Debug, Clone, Default)]
struct GroupStats {
    value: String,
    sessions: u64,
    conversions: u64,
    revenue: f64,
    den: u64,
    num: f64,
    ss: f64,
}

impl GroupStats {
    fn kpi(&self) -> Option<f64> {
        if self.den > 0 {
            Some(self.num / self.den as f64)
        } else {
            None
        }
    }
    fn var(&self) -> f64 {
        if self.den < 2 {
            return 0.0;
        }
        let m = self.num / self.den as f64;
        ((self.ss - self.den as f64 * m * m) / (self.den as f64 - 1.0)).max(0.0)
    }
    fn minus(&self, other: &GroupStats) -> GroupStats {
        GroupStats {
            value: "rest".into(),
            sessions: self.sessions.saturating_sub(other.sessions),
            conversions: self.conversions.saturating_sub(other.conversions),
            revenue: self.revenue - other.revenue,
            den: self.den.saturating_sub(other.den),
            num: self.num - other.num,
            ss: self.ss - other.ss,
        }
    }
}

fn z_vs(kpi: &Kpi, a: &GroupStats, rest: &GroupStats) -> f64 {
    if kpi.proportion {
        stats::two_proportion_z(
            a.num.round() as u64,
            a.den,
            rest.num.round() as u64,
            rest.den,
        )
        .z
    } else {
        stats::welch_z(
            a.kpi().unwrap_or(0.0),
            a.var(),
            a.den,
            rest.kpi().unwrap_or(0.0),
            rest.var(),
            rest.den,
        )
    }
}

fn dim_value_expr(ws: &DataWorkspace, dim: &DimensionDef) -> anyhow::Result<String> {
    guard::check_expr(&dim.expr)?;
    let base = format!("CAST(({}) AS VARCHAR)", dim.expr);
    let n = dim.top_n.unwrap_or(12).max(1) as usize;
    let r = ws.rows(
        &format!(
            "SELECT {base} AS v, count(*) AS n FROM session_features WHERE {base} IS NOT NULL GROUP BY v ORDER BY n DESC, v LIMIT {}",
            n + 1
        ),
        n + 1,
    )?;
    if r.rows.len() <= n {
        return Ok(format!("coalesce({base}, 'unknown')"));
    }
    let top: Vec<String> = (0..n).map(|i| sql_str(&r.str_at(i, "v"))).collect();
    Ok(format!(
        "CASE WHEN {base} IS NULL THEN 'unknown' WHEN {base} IN ({}) THEN {base} ELSE 'other' END",
        top.join(", ")
    ))
}

fn group_stats(
    ws: &DataWorkspace,
    kpi: &Kpi,
    filter: &str,
    group_expr: Option<&str>,
) -> anyhow::Result<Vec<GroupStats>> {
    let g = group_expr.unwrap_or("'ALL'");
    let sql = format!(
        "SELECT {g} AS v, count(*) AS sessions, sum(CAST(converted AS INTEGER)) AS conversions, sum(coalesce(revenue, 0)) AS revenue,
                count(*) FILTER (WHERE {e}) AS den, sum({m}) FILTER (WHERE {e}) AS num, sum(({m}) * ({m})) FILTER (WHERE {e}) AS ss
         FROM session_features WHERE {filter} GROUP BY v ORDER BY sessions DESC, v",
        e = kpi.eligible,
        m = kpi.metric
    );
    let r = ws.rows(&sql, 10_000)?;
    Ok((0..r.rows.len())
        .map(|i| GroupStats {
            value: r.str_at(i, "v"),
            sessions: r.f64_at(i, "sessions").unwrap_or(0.0) as u64,
            conversions: r.f64_at(i, "conversions").unwrap_or(0.0) as u64,
            revenue: r.f64_at(i, "revenue").unwrap_or(0.0),
            den: r.f64_at(i, "den").unwrap_or(0.0) as u64,
            num: r.f64_at(i, "num").unwrap_or(0.0),
            ss: r.f64_at(i, "ss").unwrap_or(0.0),
        })
        .collect())
}

fn sanitize(v: &str) -> String {
    v.trim().replace([' ', '>'], "_")
}

struct Baseline {
    sessions: u64,
    revenue: f64,
    kpi: Option<f64>,
    conversion_rate: Option<f64>,
}

#[allow(clippy::too_many_arguments)]
fn make_segment(
    id: String,
    label: String,
    definition: String,
    taxonomy: Taxonomy,
    g: &GroupStats,
    rest: &GroupStats,
    kpi: &Kpi,
    base: &Baseline,
    notes: String,
) -> Segment {
    let mut metrics = BTreeMap::new();
    metrics.insert("sessions".into(), g.sessions as f64);
    metrics.insert("conversions".into(), g.conversions as f64);
    let cr = if g.sessions > 0 {
        Some(g.conversions as f64 / g.sessions as f64)
    } else {
        None
    };
    if let Some(cr) = cr {
        metrics.insert("conversion_rate".into(), cr);
    }
    if g.conversions > 0 {
        metrics.insert("aov".into(), g.revenue / g.conversions as f64);
    }
    metrics.insert("revenue".into(), g.revenue);
    if base.revenue > 0.0 {
        metrics.insert("revenue_share".into(), g.revenue / base.revenue);
    }
    if let Some(k) = g.kpi() {
        metrics.insert(format!("kpi:{}", kpi.name), k);
    }
    let mut deltas = BTreeMap::new();
    if let (Some(k), Some(b)) = (g.kpi(), base.kpi)
        && b != 0.0
    {
        deltas.insert(kpi.name.clone(), k / b - 1.0);
    }
    if let (Some(c), Some(b)) = (cr, base.conversion_rate)
        && b != 0.0
    {
        deltas.insert("conversion_rate".into(), c / b - 1.0);
    }
    let z = z_vs(kpi, g, rest);
    Segment {
        id,
        taxonomy,
        label,
        description: String::new(),
        definition: Some(definition),
        size: Some(SegmentSize {
            count: g.sessions,
            share: if base.sessions > 0 {
                g.sessions as f64 / base.sessions as f64
            } else {
                0.0
            },
        }),
        metrics,
        deltas_vs_overall: deltas,
        z_score: Some((z * 1000.0).round() / 1000.0),
        source: SegmentSource::Rule,
        falsifier: None,
        notes,
    }
}

/// Dimension tree with default options and the given KPI.
pub fn segment_tree(
    ws: &DataWorkspace,
    dims: &[DimensionDef],
    kpi: &str,
) -> anyhow::Result<Vec<Segment>> {
    segment_tree_with(
        ws,
        dims,
        &TreeOptions {
            kpi: kpi.to_string(),
            ..TreeOptions::default()
        },
    )
}

/// Dimension tree: fixed levels (by `order`) walked depth-first, exploring children at
/// |z| ≥ `nav_z` vs their siblings; free levels as one-level splits of the population.
pub fn segment_tree_with(
    ws: &DataWorkspace,
    dims: &[DimensionDef],
    opts: &TreeOptions,
) -> anyhow::Result<Vec<Segment>> {
    let kpi = kpi_def(ws, &opts.kpi)?;
    let root_filter = match &opts.filter {
        Some(f) => {
            guard::check_expr(f)?;
            format!("coalesce(({f}), false)")
        }
        None => "TRUE".into(),
    };
    let base_g = group_stats(ws, &kpi, &root_filter, None)?
        .into_iter()
        .next()
        .unwrap_or_default();
    let base = Baseline {
        sessions: base_g.sessions,
        revenue: base_g.revenue,
        kpi: base_g.kpi(),
        conversion_rate: if base_g.sessions > 0 {
            Some(base_g.conversions as f64 / base_g.sessions as f64)
        } else {
            None
        },
    };
    let dims = if dims.is_empty() {
        default_dimensions()
    } else {
        dims.to_vec()
    };
    let mut fixed: Vec<&DimensionDef> = dims.iter().filter(|d| d.fixed).collect();
    fixed.sort_by_key(|d| d.order);
    let mut exprs: BTreeMap<String, String> = BTreeMap::new();
    for d in &dims {
        exprs.insert(d.key.clone(), dim_value_expr(ws, d)?);
    }
    let mut out = Vec::new();
    // depth-first walk over fixed levels
    struct Node {
        filter: String,
        id: String,
        label: String,
        depth: usize,
        parent: GroupStats,
    }
    let mut stack = vec![Node {
        filter: root_filter.clone(),
        id: String::new(),
        label: String::new(),
        depth: 0,
        parent: base_g.clone(),
    }];
    let max_depth = opts.max_depth.max(1).min(fixed.len());
    while let Some(node) = stack.pop() {
        if node.depth >= max_depth {
            continue;
        }
        let dim = fixed[node.depth];
        let expr = &exprs[&dim.key];
        let groups = group_stats(ws, &kpi, &node.filter, Some(expr))?;
        let mut children = Vec::new();
        for g in &groups {
            let rest = node.parent.minus(g);
            let v = sanitize(&g.value);
            let id = if node.id.is_empty() {
                format!("{}:{v}", dim.key)
            } else {
                format!("{}>{}:{v}", node.id, dim.key)
            };
            let label = if node.label.is_empty() {
                g.value.clone()
            } else {
                format!("{} > {}", node.label, g.value)
            };
            let filter = format!("{} AND ({expr}) = {}", node.filter, sql_str(&g.value));
            let definition = filter.trim_start_matches("TRUE AND ").to_string();
            let notes = format!(
                "level {} ({}); z vs siblings{}; {} of parent",
                node.depth + 1,
                dim.key,
                if node.label.is_empty() {
                    String::new()
                } else {
                    format!(" within {}", node.label)
                },
                if node.parent.sessions > 0 {
                    format!(
                        "{:.1}%",
                        100.0 * g.sessions as f64 / node.parent.sessions as f64
                    )
                } else {
                    "-".into()
                }
            );
            let seg = make_segment(
                id.clone(),
                label.clone(),
                definition,
                Taxonomy::Dimension,
                g,
                &rest,
                &kpi,
                &base,
                notes,
            );
            let explore =
                seg.z_score.unwrap_or(0.0).abs() >= opts.nav_z && g.den >= opts.min_sessions;
            out.push(seg);
            if explore {
                children.push(Node {
                    filter,
                    id,
                    label,
                    depth: node.depth + 1,
                    parent: g.clone(),
                });
            }
        }
        // keep a deterministic order: push in reverse so the largest child is walked first
        for c in children.into_iter().rev() {
            stack.push(c);
        }
    }
    if opts.include_free {
        let mut free: Vec<&DimensionDef> = dims.iter().filter(|d| !d.fixed).collect();
        free.sort_by_key(|d| d.order);
        for dim in free {
            let expr = &exprs[&dim.key];
            let groups = group_stats(ws, &kpi, &root_filter, Some(expr))?;
            if groups.len() < 2 {
                continue;
            }
            for g in &groups {
                let rest = base_g.minus(g);
                let id = format!("{}:{}", dim.key, sanitize(&g.value));
                let definition = format!("({expr}) = {}", sql_str(&g.value));
                let seg = make_segment(
                    id,
                    format!("{} = {}", dim.label, g.value),
                    definition,
                    Taxonomy::Dimension,
                    g,
                    &rest,
                    &kpi,
                    &base,
                    format!("free level ({}); z vs rest of population", dim.key),
                );
                out.push(seg);
            }
        }
    }
    Ok(out)
}

static MACRO_BRACED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\{\{\s*p(\d{1,2})\(\s*["']?([A-Za-z_][A-Za-z0-9_]*)["']?\s*\)\s*\}\}"#)
        .expect("macro regex")
});
static MACRO_BARE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\bp(\d{1,2})\(\s*["']?([A-Za-z_][A-Za-z0-9_]*)["']?\s*\)"#).expect("macro regex")
});

/// Expand `p50(col)` / `{{ p90("col") }}` macros into quantile subqueries.
pub fn expand_macros(rule: &str) -> String {
    let rep = |caps: &regex::Captures| {
        let q: f64 = caps[1].parse::<f64>().unwrap_or(50.0) / 100.0;
        format!(
            "(SELECT quantile_cont({}, {q}) FROM session_features)",
            &caps[2]
        )
    };
    let s = MACRO_BRACED.replace_all(rule, rep).into_owned();
    MACRO_BARE.replace_all(&s, rep).into_owned()
}

/// Evaluate taxonomy rules: size, conversion, z vs rest; writes `session_labels`.
pub fn taxonomy_segments(ws: &DataWorkspace, defs: &[TaxonomyDef]) -> anyhow::Result<Vec<Segment>> {
    let kpi = kpi_def(ws, "conversion_rate")?;
    let base_g = group_stats(ws, &kpi, "TRUE", None)?
        .into_iter()
        .next()
        .unwrap_or_default();
    let base = Baseline {
        sessions: base_g.sessions,
        revenue: base_g.revenue,
        kpi: base_g.kpi(),
        conversion_rate: base_g.kpi(),
    };
    let mut out = Vec::new();
    for def in defs {
        let id = def.segment_id();
        let Some(rule) = &def.rule else {
            out.push(Segment {
                id,
                taxonomy: def.taxonomy.clone(),
                label: def.label.clone(),
                description: def.description.clone(),
                definition: None,
                size: None,
                metrics: BTreeMap::new(),
                deltas_vs_overall: BTreeMap::new(),
                z_score: None,
                source: SegmentSource::Heuristic,
                falsifier: def.falsifier.clone(),
                notes: "no data rule: heuristic segment (taster role-play only)".into(),
            });
            continue;
        };
        let expanded = expand_macros(rule);
        guard::check_expr(&expanded).map_err(|e| anyhow!("rule for {id}: {e}"))?;
        let pred = format!("coalesce(({expanded}), false)");
        let g = group_stats(ws, &kpi, &pred, None)
            .map_err(|e| anyhow!("rule for {id}: {e}"))?
            .into_iter()
            .next()
            .unwrap_or_default();
        let rest = base_g.minus(&g);
        let mut seg = make_segment(
            id.clone(),
            def.label.clone(),
            rule.clone(),
            def.taxonomy.clone(),
            &g,
            &rest,
            &kpi,
            &base,
            "z of conversion vs everyone else".into(),
        );
        seg.description = def.description.clone();
        seg.falsifier = def.falsifier.clone();
        ws.exec(&format!(
            "DELETE FROM session_labels WHERE segment_id = {sid}; INSERT INTO session_labels SELECT session_id, {sid} FROM session_features WHERE {pred};",
            sid = sql_str(&id)
        ))?;
        out.push(seg);
    }
    Ok(out)
}

/// Numeric features used by [`clusters`]: (name, SQL, log-transform, phrase-high, phrase-low).
const CLUSTER_FEATURES: &[(&str, &str, bool, &str, &str)] = &[
    (
        "pageviews",
        "pageviews",
        true,
        "many pageviews",
        "few pageviews",
    ),
    ("events", "events", true, "many events", "few events"),
    (
        "duration_s",
        "greatest(coalesce(duration_s, 0), 0)",
        true,
        "long sessions",
        "short sessions",
    ),
    (
        "cart_value",
        "cart_value",
        true,
        "high cart value",
        "low cart value",
    ),
    (
        "items_count",
        "items_count",
        false,
        "many items",
        "few items",
    ),
    (
        "max_step_index",
        "max_step_index",
        false,
        "deep in funnel",
        "early exit",
    ),
    ("errors_count", "errors_count", true, "errors", "no errors"),
    (
        "has_coupon",
        "CAST(has_coupon AS INTEGER)",
        false,
        "coupon",
        "no coupon",
    ),
    (
        "is_mobile",
        "CAST(device = 'mobile' AS INTEGER)",
        false,
        "mobile",
        "non-mobile",
    ),
    (
        "is_returning",
        "CAST(visitor_type = 'returning' AS INTEGER)",
        false,
        "returning",
        "new",
    ),
    (
        "is_logged_in",
        "CAST(user_type = 'logged_in' AS INTEGER)",
        false,
        "logged in",
        "not logged in",
    ),
];

/// Result of a k-means run (also returned as segments by [`clusters`]).
#[derive(Debug, Clone, PartialEq)]
pub struct KMeansFit {
    pub assignments: Vec<usize>,
    pub centroids: Vec<Vec<f64>>,
    pub inertia: f64,
    pub iterations: usize,
}

/// k-means++ initialisation + Lloyd iterations. Deterministic for a given seed and row order.
pub fn kmeans(points: &[Vec<f64>], k: usize, seed: u64, max_iter: usize) -> KMeansFit {
    let n = points.len();
    let dim = points.first().map(|p| p.len()).unwrap_or(0);
    let k = k.min(n).max(1);
    let dist2 = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum::<f64>();
    let mut rng = ChaCha8Rng::seed_from_u64(seed);
    let mut centroids: Vec<Vec<f64>> = Vec::with_capacity(k);
    if n == 0 {
        return KMeansFit {
            assignments: vec![],
            centroids,
            inertia: 0.0,
            iterations: 0,
        };
    }
    centroids.push(points[rng.random_range(0..n)].clone());
    let mut d2: Vec<f64> = points.iter().map(|p| dist2(p, &centroids[0])).collect();
    while centroids.len() < k {
        let total: f64 = d2.iter().sum();
        let next = if total <= 0.0 {
            rng.random_range(0..n)
        } else {
            let mut target = rng.random::<f64>() * total;
            let mut idx = n - 1;
            for (i, d) in d2.iter().enumerate() {
                target -= d;
                if target <= 0.0 {
                    idx = i;
                    break;
                }
            }
            idx
        };
        centroids.push(points[next].clone());
        let c = centroids.last().cloned().unwrap_or_default();
        for (i, p) in points.iter().enumerate() {
            d2[i] = d2[i].min(dist2(p, &c));
        }
    }
    let mut assignments = vec![0usize; n];
    let mut iterations = 0;
    for it in 0..max_iter.max(1) {
        iterations = it + 1;
        let mut changed = false;
        for (i, p) in points.iter().enumerate() {
            let mut best = 0;
            let mut bd = f64::INFINITY;
            for (j, c) in centroids.iter().enumerate() {
                let d = dist2(p, c);
                if d < bd {
                    bd = d;
                    best = j;
                }
            }
            if assignments[i] != best || it == 0 {
                changed |= assignments[i] != best;
                assignments[i] = best;
            }
        }
        let mut sums = vec![vec![0.0; dim]; k];
        let mut counts = vec![0usize; k];
        for (i, p) in points.iter().enumerate() {
            counts[assignments[i]] += 1;
            for (s, x) in sums[assignments[i]].iter_mut().zip(p) {
                *s += x;
            }
        }
        for j in 0..k {
            if counts[j] == 0 {
                // re-seed an empty cluster with the farthest point from its centroid
                let (far, _) = points
                    .iter()
                    .enumerate()
                    .map(|(i, p)| (i, dist2(p, &centroids[assignments[i]])))
                    .fold((0, -1.0), |acc, x| if x.1 > acc.1 { x } else { acc });
                centroids[j] = points[far].clone();
                assignments[far] = j;
                changed = true;
            } else {
                centroids[j] = sums[j].iter().map(|s| s / counts[j] as f64).collect();
            }
        }
        if !changed && it > 0 {
            break;
        }
    }
    let inertia = points
        .iter()
        .enumerate()
        .map(|(i, p)| dist2(p, &centroids[assignments[i]]))
        .sum();
    KMeansFit {
        assignments,
        centroids,
        inertia,
        iterations,
    }
}

/// k-means clusters over standardized session features (k clamped to 2..=12). Writes
/// `session_labels` (`cluster:1` = largest). Deterministic for a seed.
pub fn clusters(ws: &DataWorkspace, k: usize, seed: u64) -> anyhow::Result<Vec<Segment>> {
    let k = k.clamp(2, 12);
    let cols: Vec<String> = CLUSTER_FEATURES
        .iter()
        .map(|(n, sql, _, _, _)| format!("{sql} AS {n}"))
        .collect();
    let r = ws.rows(
        &format!(
            "SELECT session_id, CAST(converted AS INTEGER) AS converted, coalesce(revenue, 0) AS revenue, {} FROM session_features ORDER BY session_id LIMIT 200000",
            cols.join(", ")
        ),
        200_000,
    )?;
    let n = r.rows.len();
    if n < k * 5 {
        bail!("not enough sessions to cluster ({n} sessions for k={k})");
    }
    // raw matrix with log transforms
    let mut raw: Vec<Vec<Option<f64>>> = vec![Vec::with_capacity(CLUSTER_FEATURES.len()); n];
    for (fi, (name, _, log, _, _)) in CLUSTER_FEATURES.iter().enumerate() {
        let c = r
            .col(name)
            .ok_or_else(|| anyhow!("missing feature {name}"))?;
        let _ = fi;
        for (i, row) in r.rows.iter().enumerate() {
            let v = row
                .get(c)
                .and_then(as_f64)
                .map(|x| if *log { (x.max(0.0)).ln_1p() } else { x });
            raw[i].push(v);
        }
    }
    // standardize; drop constant features
    let mut keep = Vec::new();
    let mut means = Vec::new();
    let mut stds = Vec::new();
    for f in 0..CLUSTER_FEATURES.len() {
        let vals: Vec<f64> = raw.iter().filter_map(|row| row[f]).collect();
        if vals.len() < 2 {
            continue;
        }
        let m = vals.iter().sum::<f64>() / vals.len() as f64;
        let sd =
            (vals.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (vals.len() - 1) as f64).sqrt();
        if sd > 1e-9 {
            keep.push(f);
            means.push(m);
            stds.push(sd);
        }
    }
    if keep.is_empty() {
        bail!("no varying numeric features to cluster on");
    }
    let points: Vec<Vec<f64>> = raw
        .iter()
        .map(|row| {
            keep.iter()
                .enumerate()
                .map(|(j, &f)| row[f].map(|x| (x - means[j]) / stds[j]).unwrap_or(0.0))
                .collect()
        })
        .collect();
    let fit = kmeans(&points, k, seed, 100);
    // order clusters by size desc (ties: original index)
    let mut sizes: Vec<(usize, usize)> = (0..k)
        .map(|j| (j, fit.assignments.iter().filter(|a| **a == j).count()))
        .collect();
    sizes.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let rank: BTreeMap<usize, usize> = sizes
        .iter()
        .enumerate()
        .map(|(r, (j, _))| (*j, r + 1))
        .collect();
    let conv_c = r.col("converted").unwrap_or(1);
    let rev_c = r.col("revenue").unwrap_or(2);
    let mut total = GroupStats::default();
    let mut per: Vec<GroupStats> = vec![GroupStats::default(); k];
    for (i, row) in r.rows.iter().enumerate() {
        let conv = row.get(conv_c).and_then(as_f64).unwrap_or(0.0);
        let rev = row.get(rev_c).and_then(as_f64).unwrap_or(0.0);
        for g in [&mut total, &mut per[fit.assignments[i]]] {
            g.sessions += 1;
            g.den += 1;
            g.conversions += conv as u64;
            g.num += conv;
            g.ss += conv * conv;
            g.revenue += rev;
        }
    }
    let kpi = kpi_def(ws, "conversion_rate")?;
    let base = Baseline {
        sessions: total.sessions,
        revenue: total.revenue,
        kpi: total.kpi(),
        conversion_rate: total.kpi(),
    };
    // write labels
    ws.with_conn(|c| {
        c.execute(
            "DELETE FROM session_labels WHERE segment_id LIKE 'cluster:%'",
            [],
        )?;
        let mut app = c.appender("session_labels")?;
        let sid_c = r.col("session_id").unwrap_or(0);
        for (i, row) in r.rows.iter().enumerate() {
            let sid = row.get(sid_c).map(as_str).unwrap_or_default();
            let label = format!("cluster:{}", rank[&fit.assignments[i]]);
            app.append_row(duckdb::params![sid, label])?;
        }
        app.flush()?;
        Ok(())
    })?;
    let feature_names: Vec<&str> = keep.iter().map(|&f| CLUSTER_FEATURES[f].0).collect();
    let mut out = Vec::new();
    for (j, _) in &sizes {
        let rnk = rank[j];
        let centroid = &fit.centroids[*j];
        let mut distinct: Vec<(usize, f64)> = centroid.iter().copied().enumerate().collect();
        distinct.sort_by(|a, b| {
            b.1.abs()
                .partial_cmp(&a.1.abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let phrases: Vec<String> = distinct
            .iter()
            .filter(|(_, z)| z.abs() >= 0.4)
            .take(3)
            .map(|(fi, z)| {
                let (_, _, _, hi, lo) = CLUSTER_FEATURES[keep[*fi]];
                if *z > 0.0 {
                    hi.to_string()
                } else {
                    lo.to_string()
                }
            })
            .collect();
        let label = if phrases.is_empty() {
            format!("C{rnk}: average sessions")
        } else {
            format!("C{rnk}: {}", phrases.join(" · "))
        };
        let id = format!("cluster:{rnk}");
        let g = &per[*j];
        let rest = total.minus(g);
        let mut seg = make_segment(
            id.clone(),
            label,
            format!(
                "session_id IN (SELECT session_id FROM session_labels WHERE segment_id = '{id}')"
            ),
            Taxonomy::Cluster,
            g,
            &rest,
            &kpi,
            &base,
            format!(
                "k-means k={k} seed={seed}, features: {}",
                feature_names.join(", ")
            ),
        );
        seg.source = SegmentSource::Cluster;
        for (fi, z) in centroid.iter().enumerate() {
            seg.metrics.insert(
                format!("z:{}", feature_names[fi]),
                (z * 100.0).round() / 100.0,
            );
        }
        out.push(seg);
    }
    Ok(out)
}

/// Render segments as a compact table.
pub fn segments_text(segs: &[Segment], kpi: &str) -> String {
    let cols: Vec<String> = [
        "segment",
        "sessions",
        "share",
        "conv",
        "Δ vs all",
        "z",
        "aov",
        "rev share",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let kpi_key = format!("kpi:{kpi}");
    let rows: Vec<Vec<String>> = segs
        .iter()
        .map(|s| {
            let m = |k: &str| s.metrics.get(k).copied();
            let conv = if kpi == "conversion_rate" || kpi.is_empty() {
                m("conversion_rate")
            } else {
                m(&kpi_key)
            };
            let delta = s
                .deltas_vs_overall
                .get(if kpi.is_empty() {
                    "conversion_rate"
                } else {
                    kpi
                })
                .copied();
            let is_money = kpi == "aov" || kpi == "revenue_per_session";
            vec![
                s.id.clone(),
                s.size
                    .as_ref()
                    .map(|z| z.count.to_string())
                    .unwrap_or_else(|| "–".into()),
                s.size
                    .as_ref()
                    .map(|z| format!("{:.1}%", z.share * 100.0))
                    .unwrap_or_else(|| "–".into()),
                conv.map(|c| {
                    if is_money {
                        format!("{c:.2}")
                    } else {
                        format!("{:.2}%", c * 100.0)
                    }
                })
                .unwrap_or_else(|| "–".into()),
                delta
                    .map(|d| format!("{:+.1}%", d * 100.0))
                    .unwrap_or_else(|| "–".into()),
                s.z_score
                    .map(|z| format!("{z:.2}"))
                    .unwrap_or_else(|| "–".into()),
                m("aov")
                    .map(|a| format!("{a:.2}"))
                    .unwrap_or_else(|| "–".into()),
                m("revenue_share")
                    .map(|r| format!("{:.1}%", r * 100.0))
                    .unwrap_or_else(|| "–".into()),
            ]
        })
        .collect();
    render_table(&cols, &rows)
}

/// Sessions / outcome for a cohort predicate (used by `data_compare`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CohortStats {
    pub units: u64,
    pub successes: u64,
    pub revenue: f64,
    pub conversions: u64,
    pub days: f64,
}

/// Count units matching `predicate` and the ones also matching `outcome` (default:
/// `converted`), over `session_features`.
pub fn cohort_stats(
    ws: &DataWorkspace,
    predicate: &str,
    outcome: Option<&str>,
) -> anyhow::Result<CohortStats> {
    guard::check_expr(predicate)?;
    let outcome = outcome.unwrap_or("converted");
    guard::check_expr(outcome)?;
    let r = ws.rows(
        &format!(
            "SELECT count(*) AS n, count(*) FILTER (WHERE coalesce(({outcome}), false)) AS k, sum(coalesce(revenue, 0)) AS rev,
                    sum(CAST(converted AS INTEGER)) AS conv, greatest(count(DISTINCT day), 1) AS days
             FROM session_features WHERE coalesce(({predicate}), false)"
        ),
        1,
    )?;
    Ok(CohortStats {
        units: r.f64_at(0, "n").unwrap_or(0.0) as u64,
        successes: r.f64_at(0, "k").unwrap_or(0.0) as u64,
        revenue: r.f64_at(0, "rev").unwrap_or(0.0),
        conversions: r.f64_at(0, "conv").unwrap_or(0.0) as u64,
        days: r.f64_at(0, "days").unwrap_or(1.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macros() {
        let s = expand_macros(
            "cart_value > p90(cart_value) AND items_count >= {{ p50(\"items_count\") }}",
        );
        assert!(s.contains("quantile_cont(cart_value, 0.9)"), "{s}");
        assert!(s.contains("quantile_cont(items_count, 0.5)"), "{s}");
    }

    #[test]
    fn kmeans_deterministic() {
        let mut pts = Vec::new();
        for i in 0..60 {
            let c = (i % 3) as f64 * 10.0;
            pts.push(vec![
                c + (i as f64 * 0.37).sin(),
                c + (i as f64 * 0.11).cos(),
            ]);
        }
        let a = kmeans(&pts, 3, 7, 100);
        let b = kmeans(&pts, 3, 7, 100);
        assert_eq!(a, b);
        // three well separated blobs: every blob is pure
        for blob in 0..3 {
            let labels: std::collections::BTreeSet<usize> = (0..60)
                .filter(|i| i % 3 == blob)
                .map(|i| a.assignments[i])
                .collect();
            assert_eq!(labels.len(), 1);
        }
    }
}
