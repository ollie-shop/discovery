mod common;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use common::*;
use discovery_agent::engine::EngineDeps;
use discovery_agent::{AgentRuntime, DemoProvider, EngineConfig, run_engine};
use discovery_core::{
    DataCoverage, DataLevel, HypothesisStatus, Phase, Report, RunEvent, RunStatus,
};

#[tokio::test]
async fn demo_run_produces_a_complete_report() {
    let dir = tempfile::tempdir().unwrap();
    let run = run_context(dir.path());
    let mut rx = run.events.subscribe();
    let rt = AgentRuntime::new(Arc::new(DemoProvider::new()), "mock/demo", run.clone());
    let browser = Arc::new(FakeBrowser::default());
    let mut deps = EngineDeps::new(rt);
    deps.data = Some(fake_data_tools());
    deps.browser = Some(browser.clone());
    deps.coverage = DataCoverage {
        level: DataLevel::Commerce,
        ..Default::default()
    };
    let cfg = EngineConfig {
        goal: Some("lift mobile conversion".into()),
        tasters: 2,
        top_k: 1,
        ..Default::default()
    };

    let report = run_engine(cfg, deps).await.unwrap();

    assert_eq!(
        report.run.status,
        RunStatus::Completed,
        "summary: {}",
        report.summary
    );
    assert_eq!(report.run.model, "mock/demo");
    assert!(report.run.phases.contains(&Phase::Taste) && report.run.phases.contains(&Phase::Draft));
    assert!(!report.measurement.kpis.is_empty(), "ruler recorded");
    let gap = report.gap.as_ref().expect("gap recorded");
    assert_eq!(gap.total, 429.0);
    assert!(report.segments.len() >= 3);
    assert!(report.observations.len() >= 3, "data + taster observations");
    assert!(report.hypotheses.len() >= 3);
    assert!(
        report
            .hypotheses
            .iter()
            .all(|h| h.sizing.is_some() && h.priority.is_some())
    );
    let rec = report
        .recommended
        .clone()
        .expect("a recommended hypothesis");
    let top = report.hypotheses.iter().find(|h| h.id == rec).unwrap();
    assert_eq!(top.status, HypothesisStatus::Accepted);
    assert!(
        top.prototype
            .as_ref()
            .map(|p| p.files.len() >= 2)
            .unwrap_or(false),
        "prototype files attached"
    );
    assert!(
        top.draft.as_ref().map(|d| d.applied).unwrap_or(false),
        "draft recorded"
    );
    assert!(
        report
            .hypotheses
            .iter()
            .any(|h| h.status == HypothesisStatus::NeedsRevision)
    );
    assert_eq!(report.hypotheses[0].priority.as_ref().unwrap().rank, 1);
    assert!(report.summary.contains("Recommended"), "{}", report.summary);
    assert!(!report.next_steps.is_empty());

    // Every browser session was closed.
    assert!(
        browser.created.load(Ordering::SeqCst) >= 4,
        "recon + 2 tasters + drafter"
    );
    assert_eq!(
        browser.created.load(Ordering::SeqCst),
        browser.closed.load(Ordering::SeqCst)
    );

    // Files on disk.
    let paths = &run.paths;
    let json = std::fs::read_to_string(paths.report_json()).unwrap();
    let parsed: Report = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed.hypotheses.len(), report.hypotheses.len());
    let md = std::fs::read_to_string(paths.report_md()).unwrap();
    if let Ok(out) = std::env::var("DISCOVERY_TEST_REPORT_OUT") {
        let _ = std::fs::write(out, &md);
    }
    for section in [
        "## Summary",
        "## ★ Recommended",
        "## Measurement ruler",
        "## Gap account",
        "## Segments",
        "## Hypotheses",
        "## Coverage",
        "## Evidence index",
    ] {
        assert!(md.contains(section), "report.md misses {section}");
    }
    assert!(md.contains("orders/month"));
    assert!(paths.blackboard().exists());
    let proto_dir = paths.prototypes_dir().join(&rec);
    assert!(proto_dir.join("change.css").exists() && proto_dir.join("recipe.md").exists());
    let transcripts: Vec<_> = std::fs::read_dir(paths.transcripts_dir())
        .unwrap()
        .flatten()
        .collect();
    assert!(transcripts.len() >= 8, "one transcript per agent");

    // Events.
    let mut started = false;
    let mut finished = false;
    let mut phases = 0;
    while let Ok(env) = rx.try_recv() {
        match env.event {
            RunEvent::RunStarted { .. } => started = true,
            RunEvent::RunFinished { status, .. } => {
                finished = true;
                assert_eq!(status, RunStatus::Completed);
            }
            RunEvent::PhaseFinished { .. } => phases += 1,
            _ => {}
        }
    }
    assert!(started && finished);
    assert_eq!(phases, 8);
}

#[tokio::test]
async fn heuristic_run_without_data_or_browser() {
    let dir = tempfile::tempdir().unwrap();
    let run = run_context(dir.path());
    let rt = AgentRuntime::new(Arc::new(DemoProvider::new()), "mock/demo", run.clone());
    let report = run_engine(EngineConfig::default(), EngineDeps::new(rt))
        .await
        .unwrap();
    assert_eq!(report.run.status, RunStatus::Completed);
    assert!(!report.run.phases.contains(&Phase::Data));
    assert!(!report.run.phases.contains(&Phase::Taste));
    assert_eq!(report.data_coverage.level, DataLevel::None);
    assert!(report.hypotheses.len() >= 3, "strategist still proposes");
    assert!(run.paths.report_md().exists());
}

#[tokio::test]
async fn cancelled_run_still_writes_a_report() {
    let dir = tempfile::tempdir().unwrap();
    let run = run_context(dir.path());
    run.cancel.cancel();
    let rt = AgentRuntime::new(Arc::new(DemoProvider::new()), "mock/demo", run.clone());
    let report = run_engine(EngineConfig::default(), EngineDeps::new(rt))
        .await
        .unwrap();
    assert_eq!(report.run.status, RunStatus::Cancelled);
    assert!(run.paths.report_json().exists());
}
