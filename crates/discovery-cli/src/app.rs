//! App assembly: config → LLM → profile → MCP servers → target → run dir → data → tools →
//! engine, with the TUI or the headless printer attached to the event bus.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context;
use async_trait::async_trait;
use chrono::{Duration, NaiveDate, Utc};
use discovery_agent::{AgentRuntime, DemoProvider, EngineConfig, EngineDeps, run_engine};
use discovery_browser::{BrowserConfig, BrowserFactory, DraftMode};
use discovery_core::event::LogLevel;
use discovery_core::run::new_run_id;
use discovery_core::{
    Blackboard, DataCoverage, DataLevel, EventBus, Phase, Report, RunContext, RunEvent, RunPaths,
    RunStatus, TargetContext, ToolRegistry, ToolsetFactory, Verdict,
};
use discovery_data::{
    DataToolsConfig, DataWorkspace, DateRange, FeatureSpec, McpCaller, SourceContext,
};
use discovery_integrations::{McpCallResult, McpManager, McpServerConfig};
use discovery_llm::{Effort, LlmConfig, LlmProvider};
use discovery_profile::{BindingKind, Profile, ResolverBackend};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::cli::RunArgs;
use crate::commands::{out_dir, profile_search};
use crate::config::{Config, parse_range_days};

/// Everything decided before the run starts (errors here are printed before any UI).
pub struct Prepared {
    pub run: RunContext,
    pub profile: Profile,
    pub llm: Arc<dyn LlmProvider>,
    pub model_spec: String,
    pub model_id: String,
    pub engine: EngineConfig,
    pub mcp: Option<McpManager>,
    pub range: DateRange,
    pub browser: Option<Arc<dyn ToolsetFactory>>,
    pub warnings: Vec<String>,
    pub fail_on: Option<f64>,
}

/// Register `mock/demo` → the offline demo driver.
pub fn register_builtin_providers() {
    discovery_llm::register_provider(
        "mock/demo",
        Arc::new(|_, _| Ok(Arc::new(DemoProvider::new()) as Arc<dyn LlmProvider>)),
    );
}

pub fn resolve_llm(model: Option<&str>) -> anyhow::Result<(Arc<dyn LlmProvider>, String, String)> {
    register_builtin_providers();
    let spec_s = model
        .map(str::to_string)
        .unwrap_or_else(discovery_llm::default_model);
    let spec = discovery_llm::parse_model_spec(&spec_s).map_err(|e| anyhow::anyhow!("{e}"))?;
    let cfg = LlmConfig::from_env(&spec.provider);
    let llm = discovery_llm::provider_from_spec(&spec, &cfg).map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok((llm, format!("{}/{}", spec.provider, spec.model), spec.model))
}

/// Adapter: profile/data MCP calls → the MCP manager.
pub struct McpBridge(pub McpManager);

fn call_result_json(r: McpCallResult) -> anyhow::Result<Value> {
    let text: String = r
        .content
        .iter()
        .filter_map(|c| match c {
            discovery_core::ToolContent::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    if r.is_error {
        anyhow::bail!("MCP tool error: {text}");
    }
    if let Some(s) = r.structured {
        return Ok(s);
    }
    Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

#[async_trait]
impl ResolverBackend for McpBridge {
    async fn call_mcp(&self, server: &str, tool: &str, args: Value) -> anyhow::Result<Value> {
        call_result_json(self.0.call(server, tool, args).await?)
    }
}

#[async_trait]
impl McpCaller for McpBridge {
    async fn call_tool(&self, server: &str, tool: &str, args: Value) -> anyhow::Result<Value> {
        call_result_json(self.0.call(server, tool, args).await?)
    }
}

fn default_profile_for(target: &str) -> &'static str {
    let ctx = TargetContext::from_input(target);
    match ctx.kind {
        discovery_core::TargetKind::LocalUrl
        | discovery_core::TargetKind::Url
        | discovery_core::TargetKind::Host => "commerce",
        _ => "generic",
    }
}

fn parse_phases(list: &[String]) -> anyhow::Result<Vec<Phase>> {
    if list.is_empty() {
        return Ok(EngineConfig::default_phases());
    }
    let mut phases = vec![];
    for p in list {
        let ph = Phase::parse(p).ok_or_else(|| anyhow::anyhow!("unknown phase '{p}'"))?;
        if !phases.contains(&ph) {
            phases.push(ph);
        }
    }
    // hypothesize implies judge; always end with report
    if phases.contains(&Phase::Hypothesize) && !phases.contains(&Phase::Judge) {
        phases.push(Phase::Judge);
    }
    if !phases.contains(&Phase::Report) {
        phases.push(Phase::Report);
    }
    phases.sort();
    Ok(phases)
}

fn browser_config(
    profile: &Profile,
    args: &RunArgs,
    target: &TargetContext,
    paths: &RunPaths,
) -> BrowserConfig {
    let mut cfg = BrowserConfig::default();
    let prefs = &profile.browser;
    cfg.headless = !args.headed;
    cfg.allow_transactions = args.allow_transactions || prefs.allow_transactions;
    cfg.add_profile_forbidden(&prefs.forbidden);
    for h in &prefs.block_hosts {
        if !cfg.block_hosts.contains(h) {
            cfg.block_hosts.push(h.clone());
        }
    }
    cfg.allowed_hosts = target.hosts.clone();
    cfg.output_dir = Some(paths.evidence_dir().join("browser"));
    cfg.draft = match profile.capabilities.draft.as_ref().map(|b| &b.kind) {
        Some(BindingKind::None) => DraftMode::Disabled,
        Some(BindingKind::Webmcp) => DraftMode::WebMcp {
            url_params: profile
                .capabilities
                .draft
                .as_ref()
                .map(|b| b.url_params.clone())
                .filter(|m| !m.is_empty())
                .unwrap_or_else(|| prefs.url_params.clone()),
            hosts: profile
                .capabilities
                .draft
                .as_ref()
                .map(|b| b.hosts.clone())
                .unwrap_or_default(),
        },
        _ => DraftMode::Inject,
    };
    cfg.request_headers = prefs.headers.clone();
    cfg
}

/// The profile with `--data` and `--source` applied, the MCP servers it declares (started) and
/// the resolved target: what a run and `discovery profiles test` both need before any data.
pub struct Loaded {
    pub profile: Profile,
    pub mcp: Option<McpManager>,
    pub target: TargetContext,
    pub warnings: Vec<String>,
}

/// Load the profile `args` names (or the default for the target), apply `--data` and
/// `--source`, start its MCP servers and resolve the target through it.
pub async fn load_profile_and_target(args: &RunArgs, cfg: &Config) -> anyhow::Result<Loaded> {
    let target_input = args
        .target
        .clone()
        .ok_or_else(|| anyhow::anyhow!("missing --target (a URL, host, store id or local app)"))?;
    let mut warnings = vec![];

    // Profile
    let profile_name = args
        .profile
        .clone()
        .or_else(|| cfg.profile.clone())
        .unwrap_or_else(|| default_profile_for(&target_input).to_string());
    let mut profile = Profile::load(&profile_name, &profile_search(cfg))
        .with_context(|| format!("loading profile '{profile_name}'"))?;
    if let Some(dir) = &args.data {
        profile = profile.with_data_dir(dir);
    }
    for kind in &args.sources {
        let kind = kind.trim();
        if !discovery_data::BUILTIN_CONNECTORS.contains(&kind) {
            anyhow::bail!(
                "unknown --source `{kind}` (expected {}). For exports use --data DIR; declare \
                 other sources in a profile (docs/profiles.md)",
                discovery_data::BUILTIN_CONNECTORS.join(", ")
            );
        }
        profile = profile.with_connector(kind);
    }
    for w in &profile.warnings {
        warnings.push(format!("profile: {w}"));
    }

    // MCP servers declared by the profile
    let mcp = if profile.mcp_servers.is_empty() {
        None
    } else {
        let configs: Vec<McpServerConfig> = profile
            .mcp_servers
            .iter()
            .map(|d| McpServerConfig {
                name: d.name.clone(),
                command: d.command.clone(),
                args: d.args.clone(),
                env: d.env.clone(),
                cwd: d.cwd.clone(),
                expose: d.expose.clone(),
                roles: d.roles.clone(),
                timeout_secs: d.timeout_secs,
                url: None,
                headers: BTreeMap::new(),
            })
            .collect();
        let m = McpManager::start(&configs).await?;
        warnings.extend(m.warnings().into_iter().map(|w| format!("mcp: {w}")));
        Some(m)
    };

    // Target
    let bridge = mcp.clone().map(McpBridge);
    let target = discovery_profile::resolve_target(
        &target_input,
        &profile,
        bridge.as_ref().map(|b| b as &dyn ResolverBackend),
    )
    .await?;
    Ok(Loaded {
        profile,
        mcp,
        target,
        warnings,
    })
}

/// The data window: `--range`, else the config, else the profile, else 30 days. A relative value
/// (`30d`, `12w`, `6m`, `1y`, `12h`) ends today; a date window (`2026-01-01..2026-02-01`) is those
/// dates. An invalid value is an error wherever it comes from, not a silent 30 days.
pub fn data_range(args: &RunArgs, cfg: &Config, profile: &Profile) -> anyhow::Result<DateRange> {
    let (range_s, from) = if let Some(r) = &args.range {
        (r.as_str(), "--range")
    } else if let Some(r) = &cfg.range {
        (r.as_str(), "config `range`")
    } else if let Some(r) = &profile.manifest.data.range {
        (r.as_str(), "profile `[data] range`")
    } else {
        ("30d", "default range")
    };
    parse_data_range(range_s, Utc::now().date_naive()).context(from)
}

fn parse_data_range(s: &str, today: NaiveDate) -> anyhow::Result<DateRange> {
    if let Some((a, b)) = s.trim().split_once("..") {
        let date = |d: &str| {
            d.trim().parse::<NaiveDate>().map_err(|_| {
                anyhow::anyhow!(
                    "invalid date '{}' in range '{s}' (use YYYY-MM-DD..YYYY-MM-DD)",
                    d.trim()
                )
            })
        };
        return Ok(DateRange::new(date(a)?, date(b)?));
    }
    let days = parse_range_days(s)?.max(1);
    Ok(DateRange::new(today - Duration::days(days as i64), today))
}

/// Settings every data source of `profile` gets: relative paths resolve against its directory.
pub fn source_settings(profile: &Profile) -> Value {
    json!({ "base_dir": profile.root })
}

/// How [`DataWorkspace::finalize`] derives features for `profile`.
pub fn feature_spec(profile: &Profile) -> anyhow::Result<FeatureSpec> {
    Ok(serde_json::from_value(json!({
        "step_order": profile.methodology.journey_steps,
    }))?)
}

/// Load everything needed for a run. Prints nothing; returns warnings.
pub async fn prepare(args: &RunArgs, cfg: &Config) -> anyhow::Result<Prepared> {
    // LLM
    let model = args.model.clone().or_else(|| cfg.model.clone());
    let (llm, model_spec, model_id) = resolve_llm(model.as_deref())?;

    let Loaded {
        profile,
        mcp,
        target,
        mut warnings,
    } = load_profile_and_target(args, cfg).await?;

    // Data range: checked before the run directory exists, so a bad value leaves nothing behind.
    let range = data_range(args, cfg, &profile)?;

    // Run directory + context
    let out = out_dir(args.out.clone(), cfg);
    let run_id = new_run_id(&target.display_name);
    let paths = RunPaths::new(out.join(&run_id));
    paths.create_all()?;
    let events = EventBus::new(8192);
    let blackboard = Arc::new(Blackboard::new(events.clone()));
    let settings = json!({
        "goal": args.goal,
        "profile": profile.manifest.profile.name,
        "model": model_spec,
    });
    let run = RunContext {
        run_id: run_id.clone(),
        paths: paths.clone(),
        target: target.clone(),
        profile: profile.manifest.profile.name.clone(),
        events: events.clone(),
        blackboard,
        cancel: CancellationToken::new(),
        settings: Arc::new(settings),
    };

    // Engine config
    let phases = parse_phases(&args.phases)?;
    let mut engine = EngineConfig {
        phases,
        goal: args.goal.clone(),
        ..EngineConfig::default()
    };
    if let Some(e) = args.effort.clone().or_else(|| cfg.effort.clone()) {
        engine.effort =
            Some(Effort::parse(&e).ok_or_else(|| anyhow::anyhow!("invalid effort '{e}'"))?);
    }
    if let Some(v) = args.tasters.or(cfg.tasters) {
        engine.tasters = v;
    }
    if let Some(v) = args.top_k.or(cfg.top_k) {
        engine.top_k = v;
    }
    if let Some(v) = args.max_turns.or(cfg.max_turns) {
        engine.max_turns = v;
    }
    if let Some(v) = args.parallel.or(cfg.parallel) {
        engine.max_parallel = v.max(1);
    }
    engine.budget_usd = args.budget_usd.or(cfg.budget_usd);

    // Browser (only for browsable targets, and only if npx exists)
    let wants_browser = engine
        .phases
        .iter()
        .any(|p| matches!(p, Phase::Taste | Phase::Draft | Phase::Recon));
    let browser: Option<Arc<dyn ToolsetFactory>> = if !wants_browser || target.urls.is_empty() {
        None
    } else if which::which("npx").is_err() {
        warnings.push(
            "browser: `npx` not found — taste/draft phases disabled (install Node.js)".into(),
        );
        None
    } else {
        Some(Arc::new(BrowserFactory::new(browser_config(
            &profile, args, &target, &paths,
        ))))
    };

    Ok(Prepared {
        run,
        profile,
        llm,
        model_spec,
        model_id,
        engine,
        mcp,
        range,
        browser,
        warnings,
        fail_on: args.fail_on,
    })
}

/// Ingest data sources into the run workspace. Returns (data tools, coverage).
async fn ingest(p: &Prepared) -> anyhow::Result<(Option<ToolRegistry>, DataCoverage)> {
    let ev = &p.run.events;
    if p.profile.data_sources.is_empty() {
        ev.info("data: no data sources — heuristic + experience analysis only");
        return Ok((None, DataCoverage::default()));
    }
    let ws = DataWorkspace::open(&p.run.paths.data_dir().join("workspace.duckdb"))?;
    let bridge = p.mcp.clone().map(McpBridge);
    let ctx = SourceContext {
        target: &p.run.target,
        range: p.range,
        mcp: bridge.as_ref().map(|b| b as &dyn McpCaller),
        cache_dir: p.run.paths.data_dir().join("cache"),
        settings: source_settings(&p.profile),
    };
    ev.info(format!(
        "data: ingesting {} source(s) for {}..{}",
        p.profile.data_sources.len(),
        p.range.start,
        p.range.end
    ));
    let outcomes = discovery_data::ingest_all(&p.profile.data_sources, &ctx, &ws).await;
    for o in &outcomes {
        match &o.error {
            Some(e) => ev.log(
                LogLevel::Warn,
                format!("data source {} ({}) failed: {e}", o.id, o.kind),
            ),
            None => {
                let tables: Vec<String> =
                    o.tables.iter().map(|(t, n)| format!("{t}={n}")).collect();
                ev.info(format!(
                    "data source {} ({}): {} [{} ms]",
                    o.id,
                    o.kind,
                    tables.join(" "),
                    o.duration_ms
                ));
            }
        }
        for w in &o.warnings {
            ev.log(LogLevel::Warn, format!("data source {}: {w}", o.id));
        }
    }
    ws.finalize(&feature_spec(&p.profile)?)?;
    let coverage = ws.coverage()?;
    ev.info(format!(
        "data: coverage level {:?}, {} table(s)",
        coverage.level,
        coverage.tables.len()
    ));
    if coverage.level == DataLevel::None {
        return Ok((None, coverage));
    }
    let mut reg = ToolRegistry::new();
    reg.extend(discovery_data::data_tools(
        Arc::new(ws),
        DataToolsConfig {
            dimensions: p.profile.dimensions.clone(),
            taxonomies: p.profile.taxonomies.clone(),
            funnels: p.profile.funnels.clone(),
            currency: p.profile.manifest.profile.currency.clone(),
        },
    ));
    Ok((Some(reg), coverage))
}

/// Build engine deps and run the engine to completion.
pub async fn execute(p: Prepared) -> anyhow::Result<Report> {
    let ev = p.run.events.clone();
    for w in &p.warnings {
        ev.log(LogLevel::Warn, w.clone());
    }
    let (data, coverage) = match ingest(&p).await {
        Ok(x) => x,
        Err(e) => {
            ev.log(LogLevel::Error, format!("data ingestion failed: {e:#}"));
            (None, DataCoverage::default())
        }
    };

    // Profile MCP tools exposed to agents
    let mut profile_tools = ToolRegistry::new();
    if let Some(m) = &p.mcp {
        for server in m.servers() {
            let category = binding_category(&p.profile, &server);
            match m.core_tools(&server, &category).await {
                Ok(tools) => profile_tools.extend(tools),
                Err(e) => ev.log(LogLevel::Warn, format!("mcp {server}: {e:#}")),
            }
        }
    }

    let kb = Arc::new(p.profile.knowledge.clone());
    let mut knowledge = ToolRegistry::new();
    knowledge.extend(discovery_profile::knowledge_tools(kb.clone()));

    let mut runtime = AgentRuntime::new(p.llm.clone(), p.model_id.clone(), p.run.clone());
    runtime.budget_usd = p.engine.budget_usd;

    let mut deps = EngineDeps::new(runtime);
    deps.profile = p.profile.brief();
    deps.knowledge_provider = kb;
    deps.knowledge = knowledge;
    deps.data = data;
    deps.profile_tools = profile_tools;
    deps.browser = p.browser.clone();
    deps.coverage = coverage;

    let report = run_engine(p.engine.clone(), deps).await;
    if let Some(m) = &p.mcp {
        m.shutdown().await;
    }
    let report = report?;
    write_run_json(&p, &report)?;
    Ok(report)
}

/// Category for a profile MCP server's tools: `prototype` if bound to the prototype capability,
/// `benchmarks` for benchmarks, else `profile`.
fn binding_category(profile: &Profile, server: &str) -> String {
    let caps = &profile.capabilities;
    let is = |b: &Option<discovery_profile::CapabilityBinding>| {
        b.as_ref()
            .map(|b| b.kind == BindingKind::Mcp && b.server.as_deref() == Some(server))
            .unwrap_or(false)
    };
    if is(&caps.prototype) {
        "prototype".into()
    } else if is(&caps.benchmarks) {
        "benchmarks".into()
    } else {
        "profile".into()
    }
}

fn write_run_json(p: &Prepared, report: &Report) -> anyhow::Result<()> {
    let run = json!({
        "run": report.run,
        "target": report.target,
        "profile_chain": p.profile.chain,
        "model": p.model_spec,
        "range": { "start": p.range.start, "end": p.range.end },
        "data_level": report.data_coverage.level,
        "warnings": p.warnings,
        "hypotheses": report.hypotheses.len(),
        "recommended": report.recommended,
    });
    std::fs::write(
        p.run.paths.root.join("run.json"),
        serde_json::to_vec_pretty(&run)?,
    )?;
    Ok(())
}

/// Exit code policy: 0 ok, 2 when `--fail-on` threshold is met, 130 cancelled, 1 failed.
pub fn exit_code(report: &Report, fail_on: Option<f64>) -> i32 {
    match report.run.status {
        RunStatus::Cancelled => 130,
        RunStatus::Failed => 1,
        _ => {
            if let Some(th) = fail_on {
                let hit = report.hypotheses.iter().any(|h| {
                    h.judgement
                        .as_ref()
                        .map(|j| j.verdict == Verdict::Accept)
                        .unwrap_or(false)
                        && h.central_size() >= th
                });
                if hit {
                    return 2;
                }
            }
            0
        }
    }
}

/// Short path for display.
pub fn display_path(p: &Path) -> String {
    let cwd = std::env::current_dir().unwrap_or_default();
    p.strip_prefix(&cwd)
        .map(|x| x.display().to_string())
        .unwrap_or_else(|_| p.display().to_string())
}

pub fn report_path(run: &RunContext) -> PathBuf {
    run.paths.report_md()
}

/// Emit a final RunFinished if the engine failed before emitting one (so UIs can exit).
pub fn emit_failure(events: &EventBus, err: &anyhow::Error) {
    events.log(LogLevel::Error, format!("run failed: {err:#}"));
    events.emit(RunEvent::RunFinished {
        status: RunStatus::Failed,
        report_path: None,
        usage: Default::default(),
    });
}

#[cfg(test)]
mod tests {
    use discovery_profile::ProfileSearch;

    use super::*;

    fn commerce() -> Profile {
        Profile::load("commerce", &ProfileSearch::builtin_only()).unwrap()
    }

    #[test]
    fn an_invalid_range_is_an_error_wherever_it_comes_from() {
        let args = |r: Option<&str>| RunArgs {
            range: r.map(str::to_string),
            ..RunArgs::default()
        };
        let cfg = |r: Option<&str>| Config {
            range: r.map(str::to_string),
            ..Config::default()
        };
        let mut bad_profile = commerce();
        bad_profile.manifest.data.range = Some("2q".into());

        let e = data_range(&args(Some("3x")), &cfg(None), &commerce()).unwrap_err();
        assert!(
            format!("{e:#}").starts_with("--range: invalid range unit in '3x'"),
            "{e:#}"
        );
        let e = data_range(&args(None), &cfg(Some("abc")), &commerce()).unwrap_err();
        assert!(
            format!("{e:#}").starts_with("config `range`: invalid range"),
            "{e:#}"
        );
        let e = data_range(&args(None), &cfg(None), &bad_profile).unwrap_err();
        assert!(
            format!("{e:#}").starts_with("profile `[data] range`: invalid range unit in '2q'"),
            "{e:#}"
        );

        // The first value set wins, so a valid flag overrides a bad config.
        let r = data_range(&args(Some("7d")), &cfg(Some("abc")), &bad_profile).unwrap();
        assert_eq!((r.end - r.start).num_days(), 7);
        // Nothing set: 30 days.
        let mut none = commerce();
        none.manifest.data.range = None;
        let r = data_range(&args(None), &cfg(None), &none).unwrap();
        assert_eq!((r.end - r.start).num_days(), 30);
    }

    #[test]
    fn every_documented_range_form_is_accepted() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        let days = |s: &str| {
            let r = parse_data_range(s, today).unwrap();
            assert_eq!(r.end, today, "{s}");
            (r.end - r.start).num_days()
        };
        assert_eq!(days("30d"), 30);
        assert_eq!(days("12w"), 84);
        assert_eq!(days("6m"), 180);
        assert_eq!(days("1y"), 365);
        assert_eq!(days("12h"), 1);
        assert_eq!(days("14"), 14);

        // A date window is those dates, not a window ending today.
        let r = parse_data_range("2026-01-01..2026-02-01", today).unwrap();
        assert_eq!(r.start, NaiveDate::from_ymd_opt(2026, 1, 1).unwrap());
        assert_eq!(r.end, NaiveDate::from_ymd_opt(2026, 2, 1).unwrap());
        let r = parse_data_range(" 2026-10-01 .. 2026-10-31 ", today).unwrap();
        assert_eq!(r.start, NaiveDate::from_ymd_opt(2026, 10, 1).unwrap());

        // The profile's own `[data] range` takes the same forms.
        let mut p = commerce();
        p.manifest.data.range = Some("2026-01-01..2026-02-01".into());
        let r = data_range(&RunArgs::default(), &Config::default(), &p).unwrap();
        assert_eq!(r.start, NaiveDate::from_ymd_opt(2026, 1, 1).unwrap());

        let e = parse_data_range("2026-13-01..2026-02-01", today).unwrap_err();
        assert!(
            format!("{e:#}").starts_with("invalid date '2026-13-01'"),
            "{e:#}"
        );
    }
}
