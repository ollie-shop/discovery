//! `discovery mcp`: expose the harness to MCP clients (Claude Code, Codex, any agent) over stdio.
//!
//! The server is decoupled from app assembly through [`HarnessBackend`]: the CLI implements
//! it (start runs in the background, read run dirs, query profiles/knowledge/data), this
//! module only maps MCP tools onto it. Backend errors become MCP tool errors (`isError`)
//! with readable text; nothing but the protocol is written to stdout (log to stderr).

use std::sync::Arc;

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::{ServerHandler, ServiceExt, schemars, tool, tool_handler, tool_router};
use serde::Deserialize;
use serde_json::Value;

/// Parameters of `discovery_run` (mirrors `discovery run` flags).
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct RunRequest {
    /// What to analyze: URL, host, local URL, store id or path.
    pub target: String,
    /// Profile name or path (default: auto / `generic`).
    #[serde(default)]
    pub profile: Option<String>,
    /// Optional goal in plain words, e.g. "why do mobile returning shoppers drop at identification?".
    #[serde(default)]
    pub goal: Option<String>,
    /// Subset of phases: recon, data, taste, hypothesize, judge, prototype, draft, report. Empty = default playbook.
    #[serde(default)]
    pub phases: Vec<String>,
    /// LLM as `provider/model`, e.g. `anthropic/claude-opus-5-5`. Default: configured model.
    #[serde(default)]
    pub model: Option<String>,
    /// Directory with exported data files (events/sessions/orders CSV/Parquet/JSON).
    #[serde(default)]
    pub data_dir: Option<String>,
    /// Data connectors to add with their defaults: `posthog`, `plausible`. Credentials come from
    /// the server's environment.
    #[serde(default)]
    pub sources: Vec<String>,
    /// Data window, e.g. `30d`, `2026-10-01..2026-10-31`.
    #[serde(default)]
    pub range: Option<String>,
    /// Number of parallel synthetic shoppers in the taste phase.
    #[serde(default)]
    pub tasters: Option<usize>,
}

/// Parameters of `discovery_profile_test` (mirrors `discovery profiles test` flags).
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ProfileTestRequest {
    /// Profile name or path, as `discovery_run` takes it.
    pub profile: String,
    /// Target to resolve through the profile: URL, host, store id or path.
    pub target: String,
    /// Directory with exported data files (events/sessions/orders CSV/Parquet/JSON).
    #[serde(default)]
    pub data_dir: Option<String>,
    /// Data connectors to add with their defaults: `posthog`, `plausible`. Credentials come from
    /// the server's environment.
    #[serde(default)]
    pub sources: Vec<String>,
    /// Data window, e.g. `30d`.
    #[serde(default)]
    pub range: Option<String>,
}

/// What the MCP server needs from the harness. Implemented by the CLI.
#[async_trait::async_trait]
pub trait HarnessBackend: Send + Sync + 'static {
    /// Start a run in the background; returns `{run_id, run_dir, status}` immediately.
    async fn start_run(&self, req: RunRequest) -> anyhow::Result<Value>;
    /// Phase, agents, counts, finished?, report_path.
    async fn status(&self, run_id: &str) -> anyhow::Result<Value>;
    /// Report as `json` or `md`; optionally one hypothesis only.
    async fn report(
        &self,
        run_id: &str,
        format: &str,
        hypothesis_id: Option<&str>,
    ) -> anyhow::Result<String>;
    async fn list_runs(&self) -> anyhow::Result<Value>;
    async fn profiles(&self) -> anyhow::Result<Value>;
    /// Validate a profile by name or path: `{valid, profile, location, errors, warnings, diagnostics}`.
    async fn profile_validate(&self, profile: &str) -> anyhow::Result<Value>;
    /// Load a profile's data without a model; the report of `discovery profiles test`. Errors
    /// only when nothing can be tested; a failing source is `ok: false` in the result.
    async fn profile_test(&self, req: ProfileTestRequest) -> anyhow::Result<Value>;
    async fn knowledge_search(&self, query: &str, profile: Option<&str>) -> anyhow::Result<Value>;
    async fn knowledge_read(&self, id: &str, profile: Option<&str>) -> anyhow::Result<String>;
    async fn data_query(&self, run_id: &str, sql: &str) -> anyhow::Result<String>;
    async fn review(
        &self,
        run_id: &str,
        hypothesis_id: &str,
        mark: &str,
        note: &str,
    ) -> anyhow::Result<()>;
    fn report_schema(&self) -> Value;
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct RunIdArgs {
    /// Run id as returned by discovery_run / discovery_runs (`latest` is accepted by most backends).
    pub run_id: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ReportArgs {
    pub run_id: String,
    /// `json` (machine-readable contract, default) or `md` (human summary).
    #[serde(default)]
    pub format: Option<String>,
    /// Return only this hypothesis (e.g. `H-003`), with its evidence.
    #[serde(default)]
    pub hypothesis_id: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ProfileArgs {
    /// Profile name (as discovery_run's `profile` finds it, built-ins included) or path.
    pub profile: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct KnowledgeSearchArgs {
    pub query: String,
    /// Search this profile's knowledge (default: open knowledge packs).
    #[serde(default)]
    pub profile: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct KnowledgeReadArgs {
    /// Pack id, e.g. `core/methodology`.
    pub id: String,
    #[serde(default)]
    pub profile: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct DataQueryArgs {
    pub run_id: String,
    /// Read-only DuckDB SQL over the run's canonical tables (events, sessions, orders, session_features…).
    pub sql: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ReviewArgs {
    pub run_id: String,
    pub hypothesis_id: String,
    /// One of `would_test`, `already_known`, `too_small`, `wrong`.
    pub mark: String,
    /// Why (optional, short).
    #[serde(default)]
    pub note: Option<String>,
}

const REVIEW_MARKS: &[&str] = &["would_test", "already_known", "too_small", "wrong"];

const INSTRUCTIONS: &str = "discovery analyzes a digital experience (checkout, storefront, web app) through data \
and browsing and returns segment-targeted, sized, falsifiable hypotheses. Flow: call discovery_run (returns a \
run_id immediately; runs take minutes) → poll discovery_status every 30–60 s until finished → read \
discovery_report (format json is the contract for implementing agents, md for humans). Use discovery_profiles \
to pick a profile, discovery_knowledge_search/read for methodology and heuristics (read `core/methodology` to \
run the discovery loop yourself in pilot mode), discovery_data_query to check numbers in a run's data, \
discovery_review to record human feedback, and discovery_schema for the report JSON Schema. When writing or \
changing a profile, check it with discovery_profile_validate, then discovery_profile_test to see what its data \
sources load (no model, seconds) before spending a run on it.";

/// The MCP server (one per stdio connection).
#[derive(Clone)]
pub struct DiscoveryMcp {
    backend: Arc<dyn HarnessBackend>,
    tool_router: ToolRouter<Self>,
}

fn ok_text(text: impl Into<String>) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(text.into())])
}

fn ok_json(v: &Value) -> CallToolResult {
    ok_text(serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string()))
}

fn tool_error(context: &str, e: impl std::fmt::Display) -> CallToolResult {
    tracing::warn!("mcp tool {context} failed: {e}");
    CallToolResult::error(vec![ContentBlock::text(format!("{context} failed: {e}"))])
}

/// `Some(error result)` when `v` is blank.
fn non_empty(field: &str, v: &str) -> Option<CallToolResult> {
    v.trim().is_empty().then(|| {
        CallToolResult::error(vec![ContentBlock::text(format!(
            "`{field}` must not be empty"
        ))])
    })
}

macro_rules! try_arg {
    ($e:expr) => {
        if let Some(err) = $e {
            return err;
        }
    };
}

#[tool_router]
impl DiscoveryMcp {
    pub fn new(backend: Arc<dyn HarnessBackend>) -> Self {
        DiscoveryMcp {
            backend,
            tool_router: Self::tool_router(),
        }
    }

    #[tool(
        description = "Start a discovery run on a target (URL, host, store id or path). Returns immediately \
        with {run_id, run_dir, status}; the run continues in the background and takes minutes (data analysis, \
        parallel synthetic shoppers, hypotheses, judge). Then poll discovery_status every 30–60 s and read \
        discovery_report when finished. Do not start a second run for the same target while one is running."
    )]
    async fn discovery_run(&self, Parameters(req): Parameters<RunRequest>) -> CallToolResult {
        try_arg!(non_empty("target", &req.target));
        match self.backend.start_run(req).await {
            Ok(v) => ok_json(&v),
            Err(e) => tool_error("discovery_run", e),
        }
    }

    #[tool(
        description = "Check a run's progress: current phase, agents, counts of segments/observations/hypotheses, \
        whether it finished and the report path. Poll every 30–60 s after discovery_run; stop polling once \
        `finished` is true, then call discovery_report.",
        annotations(read_only_hint = true)
    )]
    async fn discovery_status(&self, Parameters(a): Parameters<RunIdArgs>) -> CallToolResult {
        try_arg!(non_empty("run_id", &a.run_id));
        match self.backend.status(&a.run_id).await {
            Ok(v) => ok_json(&v),
            Err(e) => tool_error("discovery_status", e),
        }
    }

    #[tool(
        description = "Read a finished run's report. `json` (default) is the machine-readable contract \
        (ranked, sized, falsifiable hypotheses with segments, evidence, validation plans, prototypes) for \
        implementing agents; `md` is the human summary. Pass `hypothesis_id` to fetch one hypothesis only \
        (keeps context small).",
        annotations(read_only_hint = true)
    )]
    async fn discovery_report(&self, Parameters(a): Parameters<ReportArgs>) -> CallToolResult {
        try_arg!(non_empty("run_id", &a.run_id));
        let format = a.format.as_deref().unwrap_or("json").to_ascii_lowercase();
        if format != "json" && format != "md" {
            return CallToolResult::error(vec![ContentBlock::text(
                "`format` must be `json` or `md`",
            )]);
        }
        match self
            .backend
            .report(&a.run_id, &format, a.hypothesis_id.as_deref())
            .await
        {
            Ok(text) => ok_text(text),
            Err(e) => tool_error("discovery_report", e),
        }
    }

    #[tool(
        description = "List past and running runs (id, target, profile, status, started, report path), newest \
        first. Use it to find a run_id or check whether a target was analyzed recently.",
        annotations(read_only_hint = true)
    )]
    async fn discovery_runs(&self) -> CallToolResult {
        match self.backend.list_runs().await {
            Ok(v) => ok_json(&v),
            Err(e) => tool_error("discovery_runs", e),
        }
    }

    #[tool(
        description = "List available profiles (built-in and local) with what they provide (data sources, \
        dimensions, knowledge). Call before discovery_run when unsure which profile fits the target.",
        annotations(read_only_hint = true)
    )]
    async fn discovery_profiles(&self) -> CallToolResult {
        match self.backend.profiles().await {
            Ok(v) => ok_json(&v),
            Err(e) => tool_error("discovery_profiles", e),
        }
    }

    #[tool(
        description = "Validate a profile by name or path: manifest, segmentation files, regexes, SQL \
        fragments, templates, data source column mappings. Returns {valid, location, errors, warnings, \
        diagnostics}. Call after writing or editing a profile, before discovery_profile_test.",
        annotations(read_only_hint = true)
    )]
    async fn discovery_profile_validate(
        &self,
        Parameters(a): Parameters<ProfileArgs>,
    ) -> CallToolResult {
        try_arg!(non_empty("profile", &a.profile));
        match self.backend.profile_validate(&a.profile).await {
            Ok(v) => ok_json(&v),
            Err(e) => tool_error("discovery_profile_validate", e),
        }
    }

    #[tool(
        description = "Load a profile's data for a target without a model, in seconds: per source the \
        rows per table, mapped / props / dropped columns and time range, then funnel step counts and \
        segment sizes. `ok` is false, with `problems`, when a source fails or loads no rows or a funnel or \
        segment rule fails. Call it after discovery_profile_validate and before discovery_run with a new \
        or changed profile. It runs the profile's data sources (commands, MCP servers, HTTP requests) as \
        a run would."
    )]
    async fn discovery_profile_test(
        &self,
        Parameters(req): Parameters<ProfileTestRequest>,
    ) -> CallToolResult {
        try_arg!(non_empty("profile", &req.profile));
        try_arg!(non_empty("target", &req.target));
        match self.backend.profile_test(req).await {
            Ok(v) => ok_json(&v),
            Err(e) => tool_error("discovery_profile_test", e),
        }
    }

    #[tool(
        description = "Search knowledge packs (methodology, UX heuristics, checkout design, sizing, \
        statistics) by keywords. Returns ids + summaries; read one with discovery_knowledge_read.",
        annotations(read_only_hint = true)
    )]
    async fn discovery_knowledge_search(
        &self,
        Parameters(a): Parameters<KnowledgeSearchArgs>,
    ) -> CallToolResult {
        try_arg!(non_empty("query", &a.query));
        match self
            .backend
            .knowledge_search(&a.query, a.profile.as_deref())
            .await
        {
            Ok(v) => ok_json(&v),
            Err(e) => tool_error("discovery_knowledge_search", e),
        }
    }

    #[tool(
        description = "Read one knowledge pack by id (e.g. `core/methodology` — the discovery loop to follow \
        when piloting an analysis yourself instead of calling discovery_run).",
        annotations(read_only_hint = true)
    )]
    async fn discovery_knowledge_read(
        &self,
        Parameters(a): Parameters<KnowledgeReadArgs>,
    ) -> CallToolResult {
        try_arg!(non_empty("id", &a.id));
        match self
            .backend
            .knowledge_read(&a.id, a.profile.as_deref())
            .await
        {
            Ok(text) => ok_text(text),
            Err(e) => tool_error("discovery_knowledge_read", e),
        }
    }

    #[tool(
        description = "Run a read-only SQL query (DuckDB) against a run's data workspace to verify or extend a \
        number from the report (e.g. conversion by device × step). Results are row-capped; aggregate rather \
        than selecting raw rows.",
        annotations(read_only_hint = true)
    )]
    async fn discovery_data_query(
        &self,
        Parameters(a): Parameters<DataQueryArgs>,
    ) -> CallToolResult {
        try_arg!(non_empty("run_id", &a.run_id));
        try_arg!(non_empty("sql", &a.sql));
        match self.backend.data_query(&a.run_id, &a.sql).await {
            Ok(text) => ok_text(text),
            Err(e) => tool_error("discovery_data_query", e),
        }
    }

    #[tool(
        description = "Record a human review mark on a hypothesis: `would_test`, `already_known`, \
        `too_small` or `wrong` (+ optional note). Use it only to relay a person's judgement; it calibrates \
        future runs."
    )]
    async fn discovery_review(&self, Parameters(a): Parameters<ReviewArgs>) -> CallToolResult {
        try_arg!(non_empty("run_id", &a.run_id));
        try_arg!(non_empty("hypothesis_id", &a.hypothesis_id));
        let mark = a.mark.trim().to_ascii_lowercase();
        if !REVIEW_MARKS.contains(&mark.as_str()) {
            return CallToolResult::error(vec![ContentBlock::text(format!(
                "`mark` must be one of {}",
                REVIEW_MARKS.join(", ")
            ))]);
        }
        let note = a.note.unwrap_or_default();
        match self
            .backend
            .review(&a.run_id, &a.hypothesis_id, &mark, &note)
            .await
        {
            Ok(()) => ok_text(format!(
                "Recorded `{mark}` on {} in run {}.",
                a.hypothesis_id, a.run_id
            )),
            Err(e) => tool_error("discovery_review", e),
        }
    }

    #[tool(
        description = "Return the JSON Schema of report.json (the output contract). Use it when writing code \
        or agents that consume discovery reports.",
        annotations(read_only_hint = true)
    )]
    async fn discovery_schema(&self) -> CallToolResult {
        ok_json(&self.backend.report_schema())
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for DiscoveryMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("discovery", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}

/// Serve the harness over stdio until the client disconnects. Only protocol goes to stdout;
/// configure tracing to write to stderr before calling this.
pub async fn serve_stdio(backend: Arc<dyn HarnessBackend>) -> anyhow::Result<()> {
    let service = DiscoveryMcp::new(backend)
        .serve(rmcp::transport::stdio())
        .await
        .map_err(|e| anyhow::anyhow!("mcp server failed to start: {e}"))?;
    service
        .waiting()
        .await
        .map_err(|e| anyhow::anyhow!("mcp server stopped: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rmcp::model::CallToolRequestParams;
    use serde_json::json;
    use std::sync::Mutex;

    #[derive(Default)]
    struct FakeBackend {
        reviews: Mutex<Vec<(String, String, String, String)>>,
    }

    #[async_trait::async_trait]
    impl HarnessBackend for FakeBackend {
        async fn start_run(&self, req: RunRequest) -> anyhow::Result<Value> {
            Ok(
                json!({"run_id": "20261128-120000-demo", "run_dir": "/tmp/runs/demo", "status": "running",
                      "target": req.target, "tasters": req.tasters, "phases": req.phases}),
            )
        }
        async fn status(&self, run_id: &str) -> anyhow::Result<Value> {
            if run_id == "missing" {
                anyhow::bail!("run `missing` not found");
            }
            Ok(json!({"run_id": run_id, "phase": "taste", "finished": false}))
        }
        async fn report(
            &self,
            run_id: &str,
            format: &str,
            hypothesis_id: Option<&str>,
        ) -> anyhow::Result<String> {
            Ok(format!(
                "report {run_id} {format} {}",
                hypothesis_id.unwrap_or("all")
            ))
        }
        async fn list_runs(&self) -> anyhow::Result<Value> {
            Ok(json!([]))
        }
        async fn profiles(&self) -> anyhow::Result<Value> {
            Ok(json!(["generic", "commerce"]))
        }
        async fn profile_validate(&self, profile: &str) -> anyhow::Result<Value> {
            Ok(json!({"valid": true, "profile": profile}))
        }
        async fn profile_test(&self, req: ProfileTestRequest) -> anyhow::Result<Value> {
            if req.profile == "missing" {
                anyhow::bail!("profile `missing` not found");
            }
            Ok(
                json!({"ok": false, "profile": {"name": req.profile}, "target": {"input": req.target},
                      "data_dir": req.data_dir, "problems": ["source orders (files) loaded no rows"]}),
            )
        }
        async fn knowledge_search(
            &self,
            query: &str,
            _profile: Option<&str>,
        ) -> anyhow::Result<Value> {
            Ok(json!([{"id": "core/methodology", "query": query}]))
        }
        async fn knowledge_read(&self, id: &str, _profile: Option<&str>) -> anyhow::Result<String> {
            Ok(format!("# {id}"))
        }
        async fn data_query(&self, _run_id: &str, _sql: &str) -> anyhow::Result<String> {
            anyhow::bail!("run has no data workspace")
        }
        async fn review(
            &self,
            run_id: &str,
            h: &str,
            mark: &str,
            note: &str,
        ) -> anyhow::Result<()> {
            self.reviews
                .lock()
                .unwrap()
                .push((run_id.into(), h.into(), mark.into(), note.into()));
            Ok(())
        }
        fn report_schema(&self) -> Value {
            json!({"title": "Report"})
        }
    }

    fn text(r: &CallToolResult) -> String {
        r.content
            .iter()
            .filter_map(|c| c.as_text().map(|t| t.text.clone()))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn call(name: &'static str, args: Value) -> CallToolRequestParams {
        CallToolRequestParams::new(name)
            .with_arguments(args.as_object().cloned().unwrap_or_default())
    }

    #[tokio::test]
    async fn serves_tools_over_in_process_transport() {
        let backend = Arc::new(FakeBackend::default());
        let (server_io, client_io) = tokio::io::duplex(64 * 1024);
        let server_backend: Arc<dyn HarnessBackend> = backend.clone();
        let server = tokio::spawn(async move {
            let svc = DiscoveryMcp::new(server_backend)
                .serve(server_io)
                .await
                .expect("server start");
            let _ = svc.waiting().await;
        });
        let client = ().serve(client_io).await.expect("client start");

        let info = client.peer_info().expect("server info");
        let server_info = info
            .server_info
            .as_ref()
            .expect("server implementation info");
        assert_eq!(server_info.name, "discovery");
        assert_eq!(server_info.version, env!("CARGO_PKG_VERSION"));
        assert!(
            info.instructions
                .as_deref()
                .unwrap()
                .contains("core/methodology")
        );

        let tools = client.list_all_tools().await.unwrap();
        let mut names: Vec<String> = tools.iter().map(|t| t.name.to_string()).collect();
        names.sort();
        assert_eq!(
            names,
            [
                "discovery_data_query",
                "discovery_knowledge_read",
                "discovery_knowledge_search",
                "discovery_profile_test",
                "discovery_profile_validate",
                "discovery_profiles",
                "discovery_report",
                "discovery_review",
                "discovery_run",
                "discovery_runs",
                "discovery_schema",
                "discovery_status",
            ]
        );
        let run_tool = tools.iter().find(|t| t.name == "discovery_run").unwrap();
        assert!(
            run_tool
                .description
                .as_deref()
                .unwrap()
                .contains("discovery_status")
        );
        assert_eq!(run_tool.input_schema["required"], json!(["target"]));
        let status_tool = tools.iter().find(|t| t.name == "discovery_status").unwrap();
        assert_eq!(
            status_tool
                .annotations
                .as_ref()
                .and_then(|a| a.read_only_hint),
            Some(true)
        );

        // Success paths.
        let r = client
            .call_tool(call(
                "discovery_run",
                json!({"target": "http://localhost:8080", "tasters": 2, "phases": ["taste"]}),
            ))
            .await
            .unwrap();
        assert_ne!(r.is_error, Some(true));
        let v: Value = serde_json::from_str(&text(&r)).unwrap();
        assert_eq!(v["run_id"], "20261128-120000-demo");
        assert_eq!(v["tasters"], 2);

        let r = client
            .call_tool(call(
                "discovery_report",
                json!({"run_id": "r1", "format": "md", "hypothesis_id": "H-002"}),
            ))
            .await
            .unwrap();
        assert_eq!(text(&r), "report r1 md H-002");

        let r = client
            .call_tool(call(
                "discovery_review",
                json!({"run_id": "r1", "hypothesis_id": "H-001", "mark": "Would_Test"}),
            ))
            .await
            .unwrap();
        assert_ne!(r.is_error, Some(true), "{}", text(&r));
        assert_eq!(backend.reviews.lock().unwrap()[0].2, "would_test");

        let r = client
            .call_tool(CallToolRequestParams::new("discovery_schema"))
            .await
            .unwrap();
        assert!(text(&r).contains("Report"));

        // Error paths become isError results, never protocol failures.
        let r = client
            .call_tool(call("discovery_status", json!({"run_id": "missing"})))
            .await
            .unwrap();
        assert_eq!(r.is_error, Some(true));
        assert!(text(&r).contains("run `missing` not found"));
        let r = client
            .call_tool(call(
                "discovery_data_query",
                json!({"run_id": "r1", "sql": "select 1"}),
            ))
            .await
            .unwrap();
        assert_eq!(r.is_error, Some(true));
        let r = client
            .call_tool(call(
                "discovery_review",
                json!({"run_id": "r1", "hypothesis_id": "H-1", "mark": "meh"}),
            ))
            .await
            .unwrap();
        assert_eq!(r.is_error, Some(true));
        assert!(text(&r).contains("would_test"));
        let r = client
            .call_tool(call(
                "discovery_report",
                json!({"run_id": "r1", "format": "pdf"}),
            ))
            .await
            .unwrap();
        assert_eq!(r.is_error, Some(true));
        let r = client
            .call_tool(call("discovery_run", json!({"target": "  "})))
            .await
            .unwrap();
        assert_eq!(r.is_error, Some(true));

        // Profile checks: a failing source is a result (`ok: false`), not a tool error.
        let r = client
            .call_tool(call(
                "discovery_profile_validate",
                json!({"profile": "commerce"}),
            ))
            .await
            .unwrap();
        assert_ne!(r.is_error, Some(true), "{}", text(&r));
        assert!(text(&r).contains("\"valid\": true"), "{}", text(&r));
        let r = client
            .call_tool(call(
                "discovery_profile_test",
                json!({"profile": "acme", "target": "shop.test", "data_dir": "exports"}),
            ))
            .await
            .unwrap();
        assert_ne!(r.is_error, Some(true), "{}", text(&r));
        let v: Value = serde_json::from_str(&text(&r)).unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(v["data_dir"], "exports");
        let r = client
            .call_tool(call(
                "discovery_profile_test",
                json!({"profile": "missing", "target": "shop.test"}),
            ))
            .await
            .unwrap();
        assert_eq!(r.is_error, Some(true));
        assert!(
            text(&r).contains("profile `missing` not found"),
            "{}",
            text(&r)
        );
        for args in [
            json!({"profile": " ", "target": "shop.test"}),
            json!({"profile": "acme", "target": ""}),
        ] {
            let r = client
                .call_tool(call("discovery_profile_test", args))
                .await
                .unwrap();
            assert_eq!(r.is_error, Some(true));
        }
        let r = client
            .call_tool(call("discovery_profile_validate", json!({"profile": ""})))
            .await
            .unwrap();
        assert_eq!(r.is_error, Some(true));

        client.cancel().await.unwrap();
        let _ = server.await;
    }
}
