//! `discovery profiles test`: load a profile's data the way a run does, without a model, and say
//! what landed: per source the rows per table, the mapped, props and dropped columns and the time
//! range; after `finalize`, the funnel step counts and the segment sizes. `discovery mcp` returns
//! the same [`ProfileTestReport`] as JSON (`discovery_profile_test`).

use std::fmt::Write as _;

use chrono::{DateTime, Utc};
use discovery_core::model::Taxonomy;
use discovery_core::{SegmentSource, TargetContext};
use discovery_data::funnel::default_funnel;
use discovery_data::segment::taxonomy_segments;
use discovery_data::{
    DataWorkspace, FunnelResult, IngestReport, McpCaller, SourceContext, ingest_all, run_funnel,
};
use discovery_profile::Profile;
use serde::Serialize;
use serde_json::Value;

use crate::app::{self, Loaded, McpBridge};
use crate::cli::RunArgs;
use crate::config::Config;

/// What `discovery profiles test` found. `ok` is false when a source failed or loaded no rows,
/// or a funnel or segment rule could not be evaluated; `problems` says which.
#[derive(Debug, Clone, Serialize)]
pub struct ProfileTestReport {
    pub ok: bool,
    pub profile: ProfileRef,
    pub target: TargetRef,
    pub range: RangeRef,
    pub sources: Vec<SourceResult>,
    /// Profile, MCP and workspace warnings (e.g. sessions derived from events).
    pub warnings: Vec<String>,
    pub funnels: Vec<FunnelResult>,
    pub segments: Vec<SegmentResult>,
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProfileRef {
    pub name: String,
    /// The profile's directory, or `builtin:profiles/<name>` for an embedded one.
    pub location: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct TargetRef {
    pub input: String,
    pub display_name: String,
    pub urls: Vec<String>,
    pub hosts: Vec<String>,
    pub ids: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RangeRef {
    pub start: String,
    pub end: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceStatus {
    Ok,
    /// Ran without error but loaded no rows.
    Empty,
    Failed,
    /// `enabled = false` in the profile.
    Skipped,
}

#[derive(Debug, Clone, Serialize)]
pub struct SourceResult {
    pub id: String,
    pub kind: String,
    pub status: SourceStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub rows: u64,
    pub duration_ms: u64,
    pub warnings: Vec<String>,
    /// One entry per table load, in order.
    pub tables: Vec<IngestReport>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SegmentResult {
    pub id: String,
    pub taxonomy: Taxonomy,
    pub label: String,
    /// False for a segment without a data rule (taster role-play only): it has no size.
    pub rule: bool,
    /// Sessions matching the rule.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<u64>,
    /// Share of all sessions (0..1).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub share: Option<f64>,
}

/// Arguments of `discovery profiles test` and `discovery_profile_test`.
#[derive(Debug, Clone, Default)]
pub struct ProfileTestArgs {
    pub profile: String,
    pub target: String,
    pub data: Option<std::path::PathBuf>,
    pub sources: Vec<String>,
    pub range: Option<String>,
}

/// Load the profile and target, ingest every source into an in-memory workspace, finalize it and
/// size the funnels and segments. Errors only when nothing can be tested (unknown profile,
/// target that doesn't resolve, invalid `--range`, no data source); everything else lands in the
/// report.
pub async fn test_profile(a: ProfileTestArgs, cfg: &Config) -> anyhow::Result<ProfileTestReport> {
    let args = RunArgs {
        target: Some(a.target),
        profile: Some(a.profile),
        data: a.data,
        sources: a.sources,
        range: a.range,
        ..RunArgs::default()
    };
    let Loaded {
        profile,
        mcp,
        target,
        warnings,
    } = app::load_profile_and_target(&args, cfg).await?;
    let res = run_sources(&args, cfg, &profile, mcp.clone(), &target, warnings).await;
    if let Some(m) = &mcp {
        m.shutdown().await;
    }
    res
}

async fn run_sources(
    args: &RunArgs,
    cfg: &Config,
    profile: &Profile,
    mcp: Option<discovery_integrations::McpManager>,
    target: &TargetContext,
    mut warnings: Vec<String>,
) -> anyhow::Result<ProfileTestReport> {
    if profile.data_sources.is_empty() {
        anyhow::bail!(
            "profile `{}` declares no data source: pass --data DIR or --source {}, or add \
             [[data.sources]] to the profile (docs/profiles.md)",
            profile.manifest.profile.name,
            discovery_data::BUILTIN_CONNECTORS.join("|")
        );
    }
    let range = app::data_range(args, cfg, profile)?;
    let ws = DataWorkspace::in_memory()?;
    let bridge = mcp.map(McpBridge);
    // Private to this call and removed when it ends: `command` sources write files named after
    // the source id, so a shared directory would mix concurrent tests.
    let cache = tempfile::Builder::new()
        .prefix("discovery-profile-test-")
        .tempdir()?;
    let ctx = SourceContext {
        target,
        range,
        mcp: bridge.as_ref().map(|b| b as &dyn McpCaller),
        cache_dir: cache.path().to_path_buf(),
        settings: app::source_settings(profile),
    };
    let outcomes = ingest_all(&profile.data_sources, &ctx, &ws).await;

    let mut problems = vec![];
    let mut sources = vec![];
    // `ingest_all` returns one outcome per source, in order.
    for (cfg_s, o) in profile.data_sources.iter().zip(outcomes) {
        let disabled = cfg_s.get("enabled").and_then(Value::as_bool) == Some(false);
        let status = if disabled {
            SourceStatus::Skipped
        } else if o.error.is_some() {
            SourceStatus::Failed
        } else if o.rows() == 0 {
            SourceStatus::Empty
        } else {
            SourceStatus::Ok
        };
        match (status, &o.error) {
            (SourceStatus::Failed, Some(e)) => {
                problems.push(format!("source {} ({}) failed: {e}", o.id, o.kind));
            }
            (SourceStatus::Empty, _) => {
                problems.push(format!("source {} ({}) loaded no rows", o.id, o.kind));
            }
            _ => {}
        }
        sources.push(SourceResult {
            rows: o.rows(),
            id: o.id,
            kind: o.kind,
            status,
            error: o.error,
            duration_ms: o.duration_ms,
            warnings: o.warnings,
            tables: o.reports,
        });
    }

    if sources
        .iter()
        .all(|s| matches!(s.status, SourceStatus::Skipped))
    {
        problems
            .push("no source is enabled: every [[data.sources]] entry has enabled = false".into());
    }

    let mut funnels = vec![];
    let mut segments = vec![];
    match app::feature_spec(profile).and_then(|spec| ws.finalize(&spec)) {
        Err(e) => problems.push(format!("finalize failed: {e:#}")),
        Ok(()) => {
            match ws.coverage() {
                Ok(c) => warnings.extend(c.warnings),
                Err(e) => problems.push(format!("coverage: {e:#}")),
            }
            let defs = if !profile.funnels.is_empty() {
                profile.funnels.clone()
            } else {
                match default_funnel(&ws) {
                    Ok(f) => f.into_iter().collect(),
                    Err(e) => {
                        problems.push(format!("default funnel: {e:#}"));
                        vec![]
                    }
                }
            };
            for def in &defs {
                match run_funnel(&ws, def, None) {
                    Ok(r) => {
                        if r.steps.iter().all(|s| s.count == 0) {
                            warnings
                                .push(format!("funnel {}: no {} matched any step", r.id, r.unit));
                        } else {
                            for s in r.steps.iter().filter(|s| s.count == 0) {
                                warnings.push(format!(
                                    "funnel {}: step `{}` counted no {}",
                                    r.id, s.key, r.unit
                                ));
                            }
                        }
                        funnels.push(r);
                    }
                    Err(e) => problems.push(format!("funnel {}: {e:#}", def.id)),
                }
            }
            // One at a time, so a broken rule doesn't hide the sizes of the others.
            for def in &profile.taxonomies {
                match taxonomy_segments(&ws, std::slice::from_ref(def)) {
                    Ok(segs) => segments.extend(segs.into_iter().map(|s| SegmentResult {
                        rule: s.source != SegmentSource::Heuristic,
                        count: s.size.as_ref().map(|z| z.count),
                        share: s.size.as_ref().map(|z| z.share),
                        id: s.id,
                        taxonomy: s.taxonomy,
                        label: s.label,
                    })),
                    Err(e) => problems.push(format!("segment {}: {e:#}", def.segment_id())),
                }
            }
        }
    }

    Ok(ProfileTestReport {
        ok: problems.is_empty(),
        profile: ProfileRef {
            name: profile.manifest.profile.name.clone(),
            location: profile.root.display().to_string(),
        },
        target: TargetRef {
            input: target.input.clone(),
            display_name: target.display_name.clone(),
            urls: target.urls.clone(),
            hosts: target.hosts.clone(),
            ids: target.ids.clone(),
        },
        range: RangeRef {
            start: range.start.to_string(),
            end: range.end.to_string(),
        },
        sources,
        warnings,
        funnels,
        segments,
        problems,
    })
}

fn ts(t: Option<DateTime<Utc>>) -> String {
    t.map(|t| t.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|| "?".into())
}

fn list(v: &[String]) -> String {
    if v.is_empty() {
        "–".into()
    } else {
        v.join(", ")
    }
}

impl ProfileTestReport {
    /// What `discovery profiles test` prints.
    pub fn to_text(&self) -> String {
        let mut o = String::new();
        let _ = writeln!(
            o,
            "profile  {} ({})",
            self.profile.name, self.profile.location
        );
        let urls = if self.target.urls.is_empty() {
            String::new()
        } else {
            format!("  → {}", self.target.urls.join(", "))
        };
        let _ = writeln!(o, "target   {}{urls}", self.target.display_name);
        let _ = writeln!(
            o,
            "range    {}..{} (sources that query by date; files load whole)",
            self.range.start, self.range.end
        );
        for s in &self.sources {
            let _ = writeln!(o);
            let mark = match s.status {
                SourceStatus::Ok => "✓",
                SourceStatus::Skipped => "-",
                SourceStatus::Empty | SourceStatus::Failed => "✗",
            };
            let what = match (s.status, &s.error) {
                (SourceStatus::Failed, Some(e)) => format!("failed: {e}"),
                (SourceStatus::Skipped, _) => "skipped (enabled = false)".into(),
                (SourceStatus::Empty, _) => "loaded no rows".into(),
                _ => format!("{} rows", s.rows),
            };
            let _ = writeln!(
                o,
                "{mark} source {} ({}): {what} [{} ms]",
                s.id, s.kind, s.duration_ms
            );
            for t in &s.tables {
                let range = if t.min_ts.is_some() || t.max_ts.is_some() {
                    format!("  {} → {}", ts(t.min_ts), ts(t.max_ts))
                } else {
                    String::new()
                };
                let _ = writeln!(o, "    {:<16} {:>9} rows{range}", t.table, t.rows);
                let _ = writeln!(o, "      mapped   {}", list(&t.mapped));
                let _ = writeln!(o, "      props    {}", list(&t.props_columns));
                let _ = writeln!(o, "      dropped  {}", list(&t.dropped_columns));
            }
            for w in &s.warnings {
                let _ = writeln!(o, "    ! {w}");
            }
        }
        if !self.warnings.is_empty() {
            let _ = writeln!(o);
            for w in &self.warnings {
                let _ = writeln!(o, "! {w}");
            }
        }
        for f in &self.funnels {
            let _ = writeln!(o);
            let _ = write!(o, "{}", f.to_text());
        }
        if !self.segments.is_empty() {
            let _ = writeln!(o, "\nsegments");
            for s in &self.segments {
                match (s.count, s.share) {
                    (Some(n), Some(share)) => {
                        let _ = writeln!(
                            o,
                            "  {:<36} {:>9} sessions ({:.1}%)",
                            s.id,
                            n,
                            share * 100.0
                        );
                    }
                    _ => {
                        let _ = writeln!(o, "  {:<36} no rule (taster role-play only)", s.id);
                    }
                }
            }
        }
        let _ = writeln!(o);
        let tables: usize = self.sources.iter().map(|s| s.tables.len()).sum();
        let rows: u64 = self.sources.iter().map(|s| s.rows).sum();
        if self.ok {
            let _ = writeln!(
                o,
                "✓ {} source(s), {tables} table load(s), {rows} rows",
                self.sources.len()
            );
        } else {
            for p in &self.problems {
                let _ = writeln!(o, "✗ {p}");
            }
        }
        o
    }
}

/// `discovery profiles test`: print the report; fail when it isn't ok.
pub async fn cmd_profiles_test(a: ProfileTestArgs, cfg: &Config) -> anyhow::Result<()> {
    let report = test_profile(a, cfg).await?;
    print!("{}", report.to_text());
    if !report.ok {
        anyhow::bail!("{} problem(s)", report.problems.len());
    }
    Ok(())
}
