//! The harness backend behind `discovery mcp`: starts runs in the background and answers status,
//! report, knowledge and data queries from run directories.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use discovery_core::event::read_jsonl;
use discovery_core::{Artifact, Report, RunEvent};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::app;
use crate::cli::RunArgs;
use crate::commands::profile_test::{ProfileTestArgs, test_profile};
use crate::commands::{knowledge_for, out_dir, profile_search};
use crate::config::{self, Config};
use crate::mcp_server::{HarnessBackend, ProfileTestRequest, RunRequest, serve_stdio};

pub struct Backend {
    cfg: Config,
    out: PathBuf,
    /// Runs started by this server: run_id → join handle finished?
    runs: Mutex<BTreeMap<String, tokio::task::JoinHandle<()>>>,
}

pub async fn serve(cfg: Config) -> anyhow::Result<()> {
    let out = out_dir(None, &cfg);
    let backend = Arc::new(Backend {
        cfg,
        out,
        runs: Mutex::new(BTreeMap::new()),
    });
    serve_stdio(backend).await
}

impl Backend {
    fn run_dir(&self, run_id: &str) -> anyhow::Result<PathBuf> {
        config::resolve_run(run_id, &self.out)
    }
}

#[async_trait]
impl HarnessBackend for Backend {
    async fn start_run(&self, req: RunRequest) -> anyhow::Result<Value> {
        let args = RunArgs {
            target: Some(req.target.clone()),
            profile: req.profile.clone(),
            goal: req.goal.clone(),
            phases: req.phases.clone(),
            model: req.model.clone(),
            data: req.data_dir.as_ref().map(PathBuf::from),
            sources: req.sources.clone(),
            range: req.range.clone(),
            tasters: req.tasters,
            non_interactive: true,
            out: Some(self.out.clone()),
            ..RunArgs::default()
        };
        let prepared = app::prepare(&args, &self.cfg).await?;
        let run = prepared.run.clone();
        let writer = run.events.spawn_jsonl_writer(&run.paths.events());
        let events = run.events.clone();
        let handle = tokio::spawn(async move {
            if let Err(e) = app::execute(prepared).await {
                app::emit_failure(&events, &e);
            }
            let _ = writer.await;
        });
        self.runs.lock().await.insert(run.run_id.clone(), handle);
        Ok(json!({
            "run_id": run.run_id,
            "run_dir": run.paths.root,
            "status": "running",
            "next": "poll discovery_status every 30-60s; then discovery_report",
        }))
    }

    async fn status(&self, run_id: &str) -> anyhow::Result<Value> {
        let dir = self.run_dir(run_id)?;
        let events = read_jsonl(&dir.join("events.jsonl")).unwrap_or_default();
        let mut phase: Option<String> = None;
        let mut done_phases = vec![];
        let mut agents_running: BTreeMap<String, String> = BTreeMap::new();
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        let mut finished: Option<Value> = None;
        let mut recent = vec![];
        let mut ids: BTreeMap<String, ()> = BTreeMap::new();
        for env in &events {
            match &env.event {
                RunEvent::PhaseStarted { phase: p } => phase = Some(p.as_str().into()),
                RunEvent::PhaseFinished { phase: p, .. } => {
                    done_phases.push(p.as_str().to_string())
                }
                RunEvent::AgentSpawned { agent } => {
                    agents_running.insert(agent.id.clone(), agent.name.clone());
                }
                RunEvent::AgentStatus {
                    agent_id, status, ..
                } => {
                    use discovery_core::event::AgentStatus as S;
                    if matches!(status, S::Done | S::Failed | S::Cancelled) {
                        agents_running.remove(agent_id);
                    }
                }
                RunEvent::ArtifactRecorded { artifact } => {
                    let kind = match artifact {
                        Artifact::Segment(_) => "segments",
                        Artifact::Evidence(_) => "evidence",
                        Artifact::Observation(_) => "observations",
                        Artifact::Hypothesis(_) => "hypotheses",
                        Artifact::Coverage(_) => "coverage",
                        Artifact::Ruler(_) => "ruler_updates",
                        Artifact::Gap(_) => "gap_updates",
                    };
                    if ids
                        .insert(format!("{kind}:{}", artifact.id()), ())
                        .is_none()
                    {
                        *counts.entry(kind).or_default() += 1;
                    }
                }
                RunEvent::RunFinished {
                    status,
                    report_path,
                    usage,
                } => {
                    finished = Some(
                        json!({ "status": status, "report_path": report_path, "usage": usage }),
                    );
                }
                _ => {}
            }
            if let Some(line) = discovery_tui::render_line(env, false) {
                recent.push(line);
            }
        }
        let tail: Vec<String> = recent.iter().rev().take(8).rev().cloned().collect();
        Ok(json!({
            "run_id": run_id,
            "finished": finished.is_some(),
            "result": finished,
            "current_phase": phase,
            "completed_phases": done_phases,
            "agents_running": agents_running.values().collect::<Vec<_>>(),
            "counts": counts,
            "recent": tail,
            "report_md": dir.join("report.md"),
        }))
    }

    async fn report(
        &self,
        run_id: &str,
        format: &str,
        hypothesis_id: Option<&str>,
    ) -> anyhow::Result<String> {
        let dir = self.run_dir(run_id)?;
        if let Some(id) = hypothesis_id {
            let report: Report = serde_json::from_slice(&std::fs::read(dir.join("report.json"))?)?;
            let h = report
                .hypotheses
                .iter()
                .find(|h| h.id.eq_ignore_ascii_case(id))
                .ok_or_else(|| anyhow::anyhow!("hypothesis {id} not found"))?;
            return Ok(serde_json::to_string_pretty(h)?);
        }
        let file = if format == "md" {
            "report.md"
        } else {
            "report.json"
        };
        std::fs::read_to_string(dir.join(file)).map_err(|_| {
            anyhow::anyhow!("report not ready yet for {run_id} (check discovery_status)")
        })
    }

    async fn list_runs(&self) -> anyhow::Result<Value> {
        let mut out = vec![];
        for r in config::list_runs(&self.out)?.iter().rev().take(30) {
            let report = std::fs::read(r.join("report.json"))
                .ok()
                .and_then(|b| serde_json::from_slice::<Report>(&b).ok());
            out.push(json!({
                "run_id": r.file_name().map(|n| n.to_string_lossy().to_string()),
                "status": report.as_ref().map(|x| x.run.status),
                "target": report.as_ref().map(|x| x.target.display_name.clone()),
                "profile": report.as_ref().map(|x| x.run.profile.clone()),
                "hypotheses": report.as_ref().map(|x| x.hypotheses.len()),
                "recommended": report.as_ref().and_then(|x| x.recommended.clone()),
            }));
        }
        Ok(Value::Array(out))
    }

    async fn profiles(&self) -> anyhow::Result<Value> {
        let list: Vec<Value> = discovery_profile::list_profiles(&profile_search(&self.cfg))
            .into_iter()
            .map(|p| json!({ "name": p.name, "description": p.description }))
            .collect();
        Ok(Value::Array(list))
    }

    async fn profile_validate(&self, profile: &str) -> anyhow::Result<Value> {
        Ok(serde_json::to_value(crate::commands::validate_profile(
            profile, &self.cfg,
        ))?)
    }

    async fn profile_test(&self, req: ProfileTestRequest) -> anyhow::Result<Value> {
        let report = test_profile(
            ProfileTestArgs {
                profile: req.profile,
                target: req.target,
                data: req.data_dir.map(PathBuf::from),
                sources: req.sources,
                range: req.range,
            },
            &self.cfg,
        )
        .await?;
        Ok(serde_json::to_value(report)?)
    }

    async fn knowledge_search(&self, query: &str, profile: Option<&str>) -> anyhow::Result<Value> {
        let kb = knowledge_for(profile, &self.cfg)?;
        let hits: Vec<Value> = kb
            .search(query, 10)
            .into_iter()
            .map(|s| json!({ "id": s.id, "description": s.description }))
            .collect();
        Ok(Value::Array(hits))
    }

    async fn knowledge_read(&self, id: &str, profile: Option<&str>) -> anyhow::Result<String> {
        let kb = knowledge_for(profile, &self.cfg)?;
        kb.get(id)
            .map(|p| p.body.clone())
            .ok_or_else(|| anyhow::anyhow!("knowledge pack '{id}' not found"))
    }

    async fn data_query(&self, run_id: &str, sql: &str) -> anyhow::Result<String> {
        let dir = self.run_dir(run_id)?;
        let ws = discovery_data::DataWorkspace::open(&dir.join("data").join("workspace.duckdb"))?;
        Ok(ws.query(sql, 500)?.to_text())
    }

    async fn review(
        &self,
        run_id: &str,
        hypothesis_id: &str,
        mark: &str,
        note: &str,
    ) -> anyhow::Result<()> {
        let dir = self.run_dir(run_id)?;
        crate::commands::review::apply_review(
            &dir,
            hypothesis_id,
            crate::commands::review::parse_mark(mark)?,
            note,
        )
    }

    fn report_schema(&self) -> Value {
        Report::json_schema()
    }
}
