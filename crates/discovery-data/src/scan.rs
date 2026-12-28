//! Event scan: per funnel step, the pass rate to a later step with and without each event name
//! and error code, Benjamini–Hochberg corrected and merged by mechanism. Method and output:
//! `docs/data-model.md`, *Event scan*.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::bail;
use discovery_core::defs::{FunnelDef, FunnelStep};
use regex::Regex;
use std::sync::LazyLock;

use crate::funnel::step_predicate;
use crate::guard;
use crate::stats;
use crate::value::{as_f64, as_str};
use crate::workspace::{DataWorkspace, QueryResult, render_table, sql_str};

/// Event names and codes that read like a failure.
static FAILURE_LIKE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)error|fail|exception|invalid|denied|declin|reject|required|not_ready|unauthori|expired|timeout|abort|blocked")
        .expect("static regex")
});

/// Share of each side's sessions two marks must share to count as one mechanism.
const SAME_MECHANISM: f64 = 0.9;
/// Uncorrected p below which a cell that is not confirmed is still a candidate.
const CANDIDATE_P: f64 = 0.05;
/// Fewest sessions with a mark for an untested cell to be listed.
const MIN_LISTED: u64 = 3;
/// Most rows one scan query may return; past it the scan fails instead of testing part of them.
const MAX_ROWS: usize = 50_000;

#[derive(Debug, Clone)]
pub struct ScanOptions {
    /// SQL expression over `session_features` to scan each group apart (e.g. `device`).
    pub group_expr: Option<String>,
    /// SQL predicate over `session_features` restricting the sessions.
    pub filter: Option<String>,
    /// Minimum sessions with and without a mark for it to be tested.
    pub min_sessions: u64,
    /// False discovery rate for `confirmed`.
    pub fdr: f64,
}

impl Default for ScanOptions {
    fn default() -> Self {
        ScanOptions {
            group_expr: None,
            filter: None,
            min_sessions: 30,
            fdr: 0.10,
        }
    }
}

/// Ordered from strongest to weakest: a merged row takes its strongest member's status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    Confirmed,
    Candidate,
    /// Tested and not lower (or not clearly lower).
    Clear,
    /// Below the minimum cell.
    TooFew,
}

#[derive(Debug, Clone)]
pub struct ScanRow {
    pub step: String,
    pub group: String,
    /// Event names / error codes, several when they hit the same sessions.
    pub marks: Vec<String>,
    pub sessions: u64,
    pub pass_with: f64,
    pub pass_without: f64,
    pub z: f64,
    pub p: f64,
    pub q: Option<f64>,
    /// Passes lost against the sessions without the mark (window).
    pub lost_passes: f64,
    pub conv_with: f64,
    pub conv_without: f64,
    /// Conversions lost against the sessions without the mark (window).
    pub lost_conversions: f64,
    pub status: Status,
}

#[derive(Debug, Clone)]
pub struct ScanResult {
    pub funnel: String,
    /// (step key, sessions that reached it).
    pub steps: Vec<(String, u64)>,
    pub grouped: bool,
    pub tests: usize,
    pub fdr: f64,
    pub min_sessions: u64,
    /// Confirmed and candidate rows, merged by mechanism.
    pub rows: Vec<ScanRow>,
    /// Failure-like marks that were tested and do not lower passing.
    pub cleared: Vec<ScanRow>,
    /// Failure-like marks with lower passing but too few sessions to test.
    pub too_few: Vec<ScanRow>,
    /// Events and errors in the cohort with no timestamp and no step of their own (not assessed).
    pub unplaced: u64,
}

impl ScanRow {
    /// Every name of the row; the first carries the numbers.
    fn name(&self) -> String {
        self.marks.join(" = ")
    }

    /// The first name, with the count of the others (listed in full under the table).
    fn label(&self) -> String {
        match self.marks.len() {
            1 => self.marks[0].clone(),
            n => format!("{} (+{})", self.marks[0], n - 1),
        }
    }
}

fn failure_like(r: &ScanRow) -> bool {
    r.marks.iter().any(|m| FAILURE_LIKE.is_match(m))
}

/// The funnel's session steps (conversion steps are the outcome, not a step to scan).
fn session_steps(def: &FunnelDef) -> Vec<&FunnelStep> {
    def.steps.iter().filter(|s| !s.from_conversions).collect()
}

/// CTEs shared by the scan queries: `hits`, `cohort` and `marks`.
fn ctes(def: &FunnelDef, opts: &ScanOptions) -> anyhow::Result<String> {
    let steps = session_steps(def);
    if steps.is_empty() {
        bail!("funnel `{}` has no session steps to scan", def.id);
    }
    let own_names = |st: &FunnelStep| -> Vec<String> {
        if st.steps.is_empty() && st.events.is_empty() && st.path_regex.is_none() {
            vec![st.key.clone()]
        } else {
            st.steps.clone()
        }
    };
    // A `step` value shared by several funnel steps does not say which one; time places it.
    let mut uses: BTreeMap<String, usize> = BTreeMap::new();
    for st in &steps {
        for n in own_names(st).into_iter().collect::<BTreeSet<_>>() {
            *uses.entry(n).or_default() += 1;
        }
    }
    let mut hits = Vec::new();
    let mut own = Vec::new();
    for (i, st) in steps.iter().enumerate() {
        let k = i + 1;
        // A hit without `ts` still counts as reaching the step; it only cannot place other events.
        hits.push(format!(
            "SELECT e.session_id, {k} AS k, e.ts FROM events e WHERE e.session_id IS NOT NULL AND {}",
            step_predicate(st)?
        ));
        let names: Vec<String> = own_names(st)
            .into_iter()
            .filter(|n| uses.get(n) == Some(&1))
            .collect();
        if !names.is_empty() {
            own.push(format!(
                "WHEN r.step IN ({}) THEN {k}",
                names
                    .iter()
                    .map(|s| sql_str(s))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    let own_case = if own.is_empty() {
        "NULL::INTEGER".to_string()
    } else {
        format!("CASE {} ELSE NULL END", own.join(" "))
    };
    let grp = opts
        .group_expr
        .as_deref()
        .map(|g| format!("coalesce(CAST(({g}) AS VARCHAR), 'unknown')"))
        .unwrap_or_else(|| "'ALL'".into());
    let filter = opts
        .filter
        .as_deref()
        .map(|f| format!("AND coalesce(({f}), false)"))
        .unwrap_or_default();
    let code = "nullif(coalesce(json_extract_string(e.props, '$.error_code'), json_extract_string(e.props, '$.code'), json_extract_string(e.props, '$.status_code')), '')";
    Ok(format!(
        "WITH hits AS ({hits}),
reach AS (SELECT DISTINCT session_id, k FROM hits),
last_step AS (SELECT session_id, max(k) AS maxk FROM reach GROUP BY 1),
cohort AS (
  SELECT r.session_id, r.k, {grp} AS grp,
         (l.maxk > r.k OR coalesce(f.converted, false)) AS pass,
         coalesce(f.converted, false) AS conv
  FROM reach r JOIN last_step l USING (session_id) JOIN session_features f USING (session_id)
  WHERE true {filter}
),
raw AS (
  SELECT e.session_id, e.ts, e.step, e.name || coalesce(':' || {code}, '') AS mark
  FROM events e WHERE e.session_id IS NOT NULL AND e.name IS NOT NULL
  UNION ALL
  SELECT x.session_id, x.ts, x.step, 'error:' || coalesce(nullif(x.code, ''), x.kind, 'unknown')
  FROM errors x WHERE x.session_id IS NOT NULL
),
placed AS (
  SELECT r.session_id, r.mark, r.ts, coalesce({own_case}, h.k) AS k
  FROM raw r ASOF LEFT JOIN hits h ON r.session_id = h.session_id AND r.ts >= h.ts
),
marks AS (SELECT DISTINCT session_id, k, mark FROM placed WHERE k IS NOT NULL)",
        hits = hits.join(" UNION ALL "),
    ))
}

struct Cell {
    k: usize,
    group: String,
    mark: String,
    nw: u64,
    pw: u64,
    cw: u64,
    n: u64,
    p: u64,
    cv: u64,
}

fn u(v: Option<f64>) -> u64 {
    v.unwrap_or(0.0).max(0.0) as u64
}

fn rate(x: u64, n: u64) -> f64 {
    if n > 0 { x as f64 / n as f64 } else { 0.0 }
}

/// Every row of a scan query, or an error when there are more than `cap`.
fn all_rows(ws: &DataWorkspace, sql: &str, cap: usize) -> anyhow::Result<QueryResult> {
    let r = ws.rows(sql, cap)?;
    if r.truncated {
        bail!(
            "the scan has more than {cap} step × group × event rows to read; narrow it with `filter` or a coarser `by`"
        );
    }
    Ok(r)
}

/// Run the scan over a finalized workspace.
pub fn run(ws: &DataWorkspace, def: &FunnelDef, opts: &ScanOptions) -> anyhow::Result<ScanResult> {
    if let Some(g) = &opts.group_expr {
        guard::check_expr(g)?;
    }
    if let Some(f) = &opts.filter {
        guard::check_expr(f)?;
    }
    let with = ctes(def, opts)?;
    let keys: Vec<String> = session_steps(def).iter().map(|s| s.key.clone()).collect();
    let key = |k: usize| keys.get(k.wrapping_sub(1)).cloned().unwrap_or_default();

    let per_step = all_rows(
        ws,
        &format!(
            "{with}\nSELECT k, count(DISTINCT session_id) AS n FROM cohort GROUP BY 1 ORDER BY 1"
        ),
        MAX_ROWS,
    )?;
    let unplaced = ws
        .scalar_f64(&format!(
            "{with}\nSELECT count(*) FROM placed WHERE k IS NULL AND ts IS NULL \
             AND session_id IN (SELECT session_id FROM cohort)"
        ))?
        .map(|n| n as u64)
        .unwrap_or(0);
    let steps: Vec<(String, u64)> = (0..per_step.rows.len())
        .map(|i| {
            (
                key(u(per_step.f64_at(i, "k")) as usize),
                u(per_step.f64_at(i, "n")),
            )
        })
        .collect();

    // Cells below both the test minimum and the listing minimum can never be shown.
    let floor = opts.min_sessions.min(MIN_LISTED);
    let r = all_rows(
        ws,
        &format!(
            "{with},
cells AS (
  SELECT c.k, c.grp, m.mark, count(*) AS nw,
         count(*) FILTER (WHERE c.pass) AS pw, count(*) FILTER (WHERE c.conv) AS cw
  FROM cohort c JOIN marks m ON m.session_id = c.session_id AND m.k = c.k GROUP BY ALL
  HAVING count(*) >= {floor}
),
tot AS (
  SELECT k, grp, count(*) AS n, count(*) FILTER (WHERE pass) AS p, count(*) FILTER (WHERE conv) AS cv
  FROM cohort GROUP BY ALL
)
SELECT cells.k, cells.grp, cells.mark, nw, pw, cw, n, p, cv
FROM cells JOIN tot USING (k, grp) ORDER BY cells.k, cells.grp, cells.mark"
        ),
        MAX_ROWS,
    )?;
    let cells: Vec<Cell> = r
        .rows
        .iter()
        .map(|row| {
            let f = |i: usize| row.get(i).and_then(as_f64);
            Cell {
                k: u(f(0)) as usize,
                group: row.get(1).map(as_str).unwrap_or_default(),
                mark: row.get(2).map(as_str).unwrap_or_default(),
                nw: u(f(3)),
                pw: u(f(4)),
                cw: u(f(5)),
                n: u(f(6)),
                p: u(f(7)),
                cv: u(f(8)),
            }
        })
        .collect();

    // Test every cell with enough sessions on both sides, then correct over all of them.
    let mut out: Vec<ScanRow> = Vec::new();
    let mut tested_idx = Vec::new();
    for c in &cells {
        let (nwo, pwo, cwo) = (
            c.n.saturating_sub(c.nw),
            c.p.saturating_sub(c.pw),
            c.cv.saturating_sub(c.cw),
        );
        let t = stats::two_proportion_z(c.pw, c.nw, pwo, nwo);
        let tested = c.nw >= opts.min_sessions && nwo >= opts.min_sessions;
        if tested {
            tested_idx.push(out.len());
        }
        let (cr, cro) = (rate(c.cw, c.nw), rate(cwo, nwo));
        out.push(ScanRow {
            step: key(c.k),
            group: c.group.clone(),
            marks: vec![c.mark.clone()],
            sessions: c.nw,
            pass_with: t.rate_a,
            pass_without: t.rate_b,
            z: t.z,
            p: t.p,
            q: None,
            lost_passes: c.nw as f64 * (t.rate_b - t.rate_a),
            conv_with: cr,
            conv_without: cro,
            lost_conversions: c.nw as f64 * (cro - cr),
            status: if tested {
                Status::Clear
            } else {
                Status::TooFew
            },
        });
    }
    let pvals: Vec<f64> = tested_idx.iter().map(|&i| out[i].p).collect();
    for (&i, q) in tested_idx.iter().zip(stats::bh_adjusted(&pvals)) {
        let row = &mut out[i];
        row.q = Some(q);
        if row.pass_with < row.pass_without {
            if q <= opts.fdr {
                row.status = Status::Confirmed;
            } else if row.p < CANDIDATE_P {
                row.status = Status::Candidate;
            }
        }
    }

    // Shown: every flagged cell, and the failure-like ones that were cleared or are too small.
    let shown: Vec<usize> = (0..out.len())
        .filter(|&i| {
            let r = &out[i];
            match r.status {
                Status::Confirmed | Status::Candidate => true,
                Status::Clear => failure_like(r),
                Status::TooFew => failure_like(r) && r.sessions >= MIN_LISTED && r.z <= -1.0,
            }
        })
        .collect();
    let merged = merge(ws, &with, &cells, &out, &shown)?;
    let mut rows: Vec<ScanRow> = merged
        .iter()
        .filter(|r| matches!(r.status, Status::Confirmed | Status::Candidate))
        .cloned()
        .collect();
    rows.sort_by(|a, b| {
        (a.status != Status::Confirmed)
            .cmp(&(b.status != Status::Confirmed))
            .then(b.lost_conversions.total_cmp(&a.lost_conversions))
    });
    let mut cleared: Vec<ScanRow> = merged
        .iter()
        .filter(|r| r.status == Status::Clear)
        .cloned()
        .collect();
    cleared.sort_by_key(|r| std::cmp::Reverse(r.sessions));
    let mut too_few: Vec<ScanRow> = merged
        .iter()
        .filter(|r| r.status == Status::TooFew)
        .cloned()
        .collect();
    too_few.sort_by(|a, b| b.lost_passes.total_cmp(&a.lost_passes));

    Ok(ScanResult {
        funnel: def.id.clone(),
        steps,
        grouped: opts.group_expr.is_some(),
        tests: tested_idx.len(),
        fdr: opts.fdr,
        min_sessions: opts.min_sessions,
        rows,
        cleared,
        too_few,
        unplaced,
    })
}

/// Merge the shown rows of one step and group whose sessions nearly coincide. Strongest first
/// (status, then z), each row joins the first group whose every member shares ≥ `SAME_MECHANISM`
/// of the sessions with it both ways; the group's first member carries the numbers.
fn merge(
    ws: &DataWorkspace,
    with: &str,
    cells: &[Cell],
    out: &[ScanRow],
    listed: &[usize],
) -> anyhow::Result<Vec<ScanRow>> {
    let shared = if listed.len() < 2 {
        BTreeMap::new()
    } else {
        shared_sessions(ws, with, cells, listed)?
    };
    let same = |a: usize, b: usize| {
        let both = shared.get(&(a.min(b), a.max(b))).copied().unwrap_or(0.0);
        both >= SAME_MECHANISM * cells[a].nw as f64 && both >= SAME_MECHANISM * cells[b].nw as f64
    };
    // On a tie, a failure-like or shorter name leads; the cell order settles the rest.
    let rank = |i: usize| (!failure_like(&out[i]), out[i].marks[0].len(), i);
    let mut order = listed.to_vec();
    order.sort_by(|&a, &b| {
        (out[a].status.cmp(&out[b].status))
            .then(out[a].z.total_cmp(&out[b].z))
            .then(rank(a).cmp(&rank(b)))
    });
    // A group can only take `i` if it holds one of `i`'s partners, so only those groups are checked.
    let mut partners: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &(a, b) in shared.keys() {
        if same(a, b) {
            partners.entry(a).or_default().push(b);
            partners.entry(b).or_default().push(a);
        }
    }
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut group_of: BTreeMap<usize, usize> = BTreeMap::new();
    for i in order {
        let mut candidates: Vec<usize> = partners
            .get(&i)
            .into_iter()
            .flatten()
            .filter_map(|j| group_of.get(j).copied())
            .collect();
        candidates.sort_unstable();
        candidates.dedup();
        let g = match candidates
            .into_iter()
            .find(|&g| groups[g].iter().all(|&j| same(i, j)))
        {
            Some(g) => g,
            None => {
                groups.push(Vec::new());
                groups.len() - 1
            }
        };
        groups[g].push(i);
        group_of.insert(i, g);
    }
    Ok(groups
        .into_iter()
        .map(|members| {
            let mut row = out[members[0]].clone();
            let mut rest: Vec<String> = members[1..]
                .iter()
                .map(|&i| out[i].marks[0].clone())
                .collect();
            rest.sort();
            row.marks.extend(rest);
            row
        })
        .collect())
}

/// Sessions shared by each pair of listed cells of the same step and group, keyed by
/// (lower index, higher index); pairs that share none are absent.
fn shared_sessions(
    ws: &DataWorkspace,
    with: &str,
    cells: &[Cell],
    listed: &[usize],
) -> anyhow::Result<BTreeMap<(usize, usize), f64>> {
    let names: Vec<String> = listed.iter().map(|&i| sql_str(&cells[i].mark)).collect();
    let names = names.join(", ");
    let r = all_rows(
        ws,
        &format!(
            "{with}
SELECT a.k, c.grp, a.mark AS ma, b.mark AS mb, count(*) AS n
FROM marks a JOIN marks b ON a.session_id = b.session_id AND a.k = b.k AND a.mark < b.mark
JOIN cohort c ON c.session_id = a.session_id AND c.k = a.k
WHERE a.mark IN ({names}) AND b.mark IN ({names}) GROUP BY ALL"
        ),
        MAX_ROWS,
    )?;
    let index: BTreeMap<(usize, String, String), usize> = listed
        .iter()
        .map(|&i| {
            (
                (cells[i].k, cells[i].group.clone(), cells[i].mark.clone()),
                i,
            )
        })
        .collect();
    let mut shared = BTreeMap::new();
    for row in &r.rows {
        let f = |i: usize| row.get(i);
        let k = f(0).and_then(as_f64).unwrap_or(0.0) as usize;
        let g = f(1).map(as_str).unwrap_or_default();
        let (ma, mb) = (
            f(2).map(as_str).unwrap_or_default(),
            f(3).map(as_str).unwrap_or_default(),
        );
        if let (Some(&a), Some(&b)) = (index.get(&(k, g.clone(), ma)), index.get(&(k, g, mb))) {
            shared.insert((a.min(b), a.max(b)), f(4).and_then(as_f64).unwrap_or(0.0));
        }
    }
    Ok(shared)
}

fn pct(x: f64) -> String {
    format!("{:.1}%", x * 100.0)
}

impl ScanResult {
    /// Text for the agent: method, rows, then the cleared and too-few lists, each from row
    /// `offset + 1` for `top` rows.
    pub fn to_text(&self, window_days: f64, top: usize, offset: usize) -> String {
        let steps = self
            .steps
            .iter()
            .map(|(k, n)| format!("{k} {n}"))
            .collect::<Vec<_>>()
            .join(" · ");
        let mut out = format!(
            "event scan · funnel `{}` · sessions that reached each step: {steps}\n\
             For each step: sessions with vs without each event or error code; pass = reached a later step \
             or converted. {} cells tested (≥ {} sessions each side), Benjamini–Hochberg q; confirmed: q ≤ {}, \
             candidate: p < {CANDIDATE_P} but not confirmed (needs a mechanism, a reproduction or a second window). \
             Lost = with-mark sessions × (rate without − rate with), so the baseline is the same step.\n",
            self.funnel, self.tests, self.min_sessions, self.fdr
        );
        if self.unplaced > 0 {
            out.push_str(&format!(
                "{} events or errors in these sessions have no timestamp and no step of their own: the scan \
                 cannot place them at a step and did not assess them.\n",
                self.unplaced
            ));
        }
        let longest = self
            .rows
            .len()
            .max(self.cleared.len())
            .max(self.too_few.len());
        let end = offset.saturating_add(top);
        if longest > end || offset > 0 {
            out.push_str(&format!(
                "Rows {}–{end} of each list shown ({} flagged, {} cleared, {} too few).{}\n",
                offset.saturating_add(1),
                self.rows.len(),
                self.cleared.len(),
                self.too_few.len(),
                if longest > end {
                    format!(" Call again with the same inputs and offset {end} for the next ones.")
                } else {
                    String::new()
                }
            ));
        }
        let page = |list: &[ScanRow]| -> Vec<ScanRow> {
            list.iter().skip(offset).take(top).cloned().collect()
        };
        let shown = page(&self.rows);
        if self.rows.is_empty() {
            out.push_str("\nNo event or error code goes with lower passing at any step.\n");
        } else if !shown.is_empty() {
            let mut cols = vec!["status", "step"];
            if self.grouped {
                cols.push("group");
            }
            cols.extend([
                "event or error",
                "sessions",
                "pass with",
                "pass without",
                "z",
                "q",
                "lost passes",
                "conv with",
                "conv without",
                "lost conv/month",
            ]);
            let cols: Vec<String> = cols.iter().map(|s| s.to_string()).collect();
            let rows: Vec<Vec<String>> = shown
                .iter()
                .map(|r| {
                    let mut v = vec![
                        if r.status == Status::Confirmed {
                            "confirmed"
                        } else {
                            "candidate"
                        }
                        .to_string(),
                        r.step.clone(),
                    ];
                    if self.grouped {
                        v.push(r.group.clone());
                    }
                    v.extend([
                        r.label(),
                        r.sessions.to_string(),
                        pct(r.pass_with),
                        pct(r.pass_without),
                        format!("{:.1}", r.z),
                        r.q.map(|q| format!("{q:.3}")).unwrap_or_default(),
                        format!("{:.0}", r.lost_passes),
                        pct(r.conv_with),
                        pct(r.conv_without),
                        format!("{:.0}", stats::per_month(r.lost_conversions, window_days)),
                    ]);
                    v
                })
                .collect();
            out.push('\n');
            out.push_str(&render_table(&cols, &rows));
            let same: Vec<String> = shown
                .iter()
                .filter(|r| r.marks.len() > 1)
                .map(|r| format!("- {}\n", r.name()))
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            if !same.is_empty() {
                out.push_str(
                    "\nRows marked (+N) are one mechanism under several names (same sessions):\n",
                );
                same.iter().for_each(|l| out.push_str(l));
            }
        }
        let line = |r: &ScanRow| {
            let g = if self.grouped {
                format!(" [{}]", r.group)
            } else {
                String::new()
            };
            format!(
                "- {} @{}{g}: {} sessions, pass {} vs {} without (z {:+.1})\n",
                r.name(),
                r.step,
                r.sessions,
                pct(r.pass_with),
                pct(r.pass_without),
                r.z
            )
        };
        let cleared = page(&self.cleared);
        if !cleared.is_empty() {
            out.push_str("\nFailure-like events tested with no significant loss at their step (not a loss at this level):\n");
            cleared.iter().for_each(|r| out.push_str(&line(r)));
        }
        let too_few = page(&self.too_few);
        if !too_few.is_empty() {
            out.push_str(
                "\nFailure-like events with lower passing but too few sessions to test:\n",
            );
            too_few.iter().for_each(|r| out.push_str(&line(r)));
        }
        out
    }

    /// One line for logs and the TUI.
    pub fn summary(&self) -> String {
        let confirmed = self
            .rows
            .iter()
            .filter(|r| r.status == Status::Confirmed)
            .count();
        let candidates = self.rows.len() - confirmed;
        let top = self
            .rows
            .first()
            .map(|r| format!("; top: {} @{}", r.name(), r.step))
            .unwrap_or_default();
        format!(
            "event scan {}: {confirmed} confirmed, {candidates} candidates{top}",
            self.funnel
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_past_the_cap_fails_instead_of_testing_part_of_the_cells() {
        let ws = DataWorkspace::in_memory().unwrap();
        assert_eq!(
            all_rows(&ws, "SELECT * FROM range(5)", 5)
                .unwrap()
                .rows
                .len(),
            5
        );
        let e = all_rows(&ws, "SELECT * FROM range(6)", 5).unwrap_err();
        assert!(e.to_string().contains("narrow it with `filter`"), "{e}");
    }
}
