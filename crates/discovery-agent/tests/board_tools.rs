mod common;

use common::*;
use discovery_agent::{BoardConfig, BoardToolkit};
use discovery_core::{
    HypothesisStatus, ObservationBasis, Phase, RunContext, ToolCtx, ToolError, ToolOutput,
    ToolRegistry,
};
use serde_json::{Value, json};

struct Fixture {
    _dir: tempfile::TempDir,
    run: RunContext,
    kit: BoardToolkit,
    tools: ToolRegistry,
}

fn fixture(cfg: BoardConfig) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let run = run_context(dir.path());
    let kit = BoardToolkit::new(cfg);
    let tools = kit.registry();
    Fixture {
        _dir: dir,
        run,
        kit,
        tools,
    }
}

impl Fixture {
    async fn call_as(
        &self,
        agent: &str,
        phase: Phase,
        tool: &str,
        input: Value,
    ) -> Result<ToolOutput, ToolError> {
        let ctx = ToolCtx {
            run: self.run.clone(),
            agent_id: agent.into(),
            phase,
        };
        self.tools
            .get(tool)
            .unwrap_or_else(|| panic!("no tool {tool}"))
            .call(&ctx, input)
            .await
    }
    async fn call(&self, tool: &str, input: Value) -> Result<ToolOutput, ToolError> {
        self.call_as("tester-1", Phase::Hypothesize, tool, input)
            .await
    }
}

fn hypothesis(
    kind: &str,
    segments: Value,
    evidence: Value,
    sizing: Option<(f64, f64, f64)>,
) -> Value {
    let mut h = json!({
        "kind": kind,
        "title": format!("A {kind} hypothesis"),
        "statement": {"if_we": "change X", "then": "KPI rises", "because": "O-001 shows friction", "for_whom": "mobile"},
        "falsifier": "KPI moves < 1 pp",
        "category": "ui_change",
        "segments": segments,
        "change": {"summary": "Do X", "current_state": "Y today", "cost": "S"},
        "evidence": evidence,
    });
    if let Some((l, c, hi)) = sizing {
        h["sizing"] = json!({"unit": "orders", "per_month": {"low": l, "central": c, "high": hi}, "label": "ceiling", "reference": "desktop", "arithmetic": "a × b"});
    }
    h
}

fn checks(all: bool) -> Value {
    json!({"evidence_backed": all, "segment_specific": all, "sized": all, "falsifiable": all, "replicated": all,
           "not_already_present": all, "no_unverified_rules": all, "correctly_typed": all, "measurement_sound": all, "non_duplicate": all})
}

#[tokio::test]
async fn schemas_are_inline_objects() {
    let f = fixture(BoardConfig::default());
    for spec in f.tools.specs() {
        let s = spec.input_schema.to_string();
        assert!(!s.contains("$ref"), "{} schema has $ref", spec.name);
        assert_eq!(spec.input_schema["type"], "object", "{}", spec.name);
        assert_eq!(spec.category, "board");
    }
    assert!(f.tools.get("read_board").unwrap().spec().read_only);
    assert!(!f.tools.get("propose_hypothesis").unwrap().spec().read_only);
    let names = f.tools.names();
    for n in [
        "record_kpi",
        "record_check",
        "record_segment",
        "record_gap",
        "record_evidence",
        "record_observation",
        "record_coverage",
        "propose_hypothesis",
        "update_hypothesis",
        "judge_hypothesis",
        "read_board",
        "add_note",
        "record_shopper",
        "finish",
    ] {
        assert!(names.contains(&n.to_string()), "missing {n}");
    }
}

#[tokio::test]
async fn hypotheses_need_segments_unless_bug_or_measurement() {
    let f = fixture(BoardConfig::default());
    let err = f
        .call(
            "propose_hypothesis",
            hypothesis("experience", json!([]), json!([]), Some((1.0, 2.0, 3.0))),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("at least one segment"), "{err}");
    let ok = f
        .call(
            "propose_hypothesis",
            hypothesis("bug", json!([]), json!([]), Some((1.0, 2.0, 3.0))),
        )
        .await
        .unwrap();
    assert!(ok.text_content().contains("H-001"));
}

#[tokio::test]
async fn evidence_ids_must_exist() {
    let f = fixture(BoardConfig::default());
    let err = f
        .call(
            "propose_hypothesis",
            hypothesis(
                "experience",
                json!(["device:mobile"]),
                json!(["E-042"]),
                None,
            ),
        )
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("unknown evidence id(s): E-042"),
        "{err}"
    );
    let ev = f
        .call("record_evidence", json!({"kind": "metric", "summary": "2.1% vs 3.2%", "confidence": "verified_firsthand", "window": "30d"}))
        .await
        .unwrap();
    assert!(ev.text_content().contains("E-001"));
    let ok = f
        .call(
            "propose_hypothesis",
            hypothesis(
                "experience",
                json!(["device:mobile"]),
                json!(["E-001"]),
                None,
            ),
        )
        .await
        .unwrap();
    let text = ok.text_content();
    assert!(text.contains("unsized"), "unsized warning: {text}");
    assert!(text.contains("segment `device:mobile` is not on the board"));

    // A measurement item is sized by the line it gates, in `validation`, not by `sizing`.
    let ok = f
        .call(
            "propose_hypothesis",
            hypothesis("measurement", json!([]), json!(["E-001"]), None),
        )
        .await
        .unwrap();
    let text = ok.text_content();
    assert!(!text.contains("unsized"), "{text}");
    assert!(text.contains("the line it gates"), "{text}");
}

#[tokio::test]
async fn sizing_must_be_ordered() {
    let f = fixture(BoardConfig::default());
    let err = f
        .call(
            "propose_hypothesis",
            hypothesis(
                "experience",
                json!(["device:mobile"]),
                json!([]),
                Some((5.0, 2.0, 9.0)),
            ),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("low ≤ central ≤ high"), "{err}");
}

#[tokio::test]
async fn enums_are_closed_sets() {
    let f = fixture(BoardConfig::default());
    let err = f
        .call(
            "record_evidence",
            json!({"kind": "rumor", "summary": "x", "confidence": "verified_firsthand"}),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, ToolError::InvalidInput(_)));
}

#[tokio::test]
async fn judge_rules() {
    let f = fixture(BoardConfig::default());
    f.call(
        "propose_hypothesis",
        hypothesis("experience", json!(["device:mobile"]), json!([]), None),
    )
    .await
    .unwrap();
    f.call(
        "propose_hypothesis",
        hypothesis(
            "loss",
            json!(["device:mobile"]),
            json!([]),
            Some((10.0, 20.0, 40.0)),
        ),
    )
    .await
    .unwrap();
    // Unsized cannot be accepted.
    let err = f
        .call("judge_hypothesis", json!({"id": "H-001", "verdict": "accept", "checks": checks(true), "critique": "fine", "alternative_explanations": ["mix shift"]}))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("unsized"), "{err}");
    // Alternative explanations are mandatory.
    let err = f
        .call("judge_hypothesis", json!({"id": "H-002", "verdict": "accept", "checks": checks(true), "critique": "fine", "alternative_explanations": []}))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("alternative"), "{err}");
    // Accept with failed checks is inconsistent.
    let err = f
        .call("judge_hypothesis", json!({"id": "H-002", "verdict": "accept", "checks": checks(false), "critique": "fine", "alternative_explanations": ["x"]}))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("inconsistent"), "{err}");
    f.call("judge_hypothesis", json!({"id": "H-002", "verdict": "accept", "checks": checks(true), "critique": "solid", "alternative_explanations": ["late tags"]}))
        .await
        .unwrap();
    f.call("judge_hypothesis", json!({"id": "H-001", "verdict": "revise", "checks": checks(false), "critique": "size it", "alternative_explanations": ["x"]}))
        .await
        .unwrap();
    let state = f.run.blackboard.snapshot();
    assert_eq!(state.hypotheses[1].status, HypothesisStatus::Accepted);
    assert_eq!(
        state.hypotheses[1].judgement.as_ref().unwrap().judge,
        "tester-1"
    );
    assert_eq!(state.hypotheses[0].status, HypothesisStatus::NeedsRevision);
    // Revising content puts it back to candidate.
    f.call("update_hypothesis", json!({"id": "H-001", "sizing": {"unit": "orders", "per_month": {"low": 1.0, "central": 2.0, "high": 4.0}, "label": "ceiling", "reference": "r", "arithmetic": "a"}}))
        .await
        .unwrap();
    assert_eq!(
        f.run.blackboard.hypothesis("H-001").unwrap().status,
        HypothesisStatus::Candidate
    );
    // Only the judge sets verdicts.
    let err = f
        .call(
            "update_hypothesis",
            json!({"id": "H-001", "status": "accepted"}),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("judge_hypothesis"));
    // read_board filters by status.
    let out = f
        .call(
            "read_board",
            json!({"section": "hypotheses", "status": "accepted"}),
        )
        .await
        .unwrap();
    let text = out.text_content();
    assert!(text.contains("H-002") && !text.contains("H-001"), "{text}");
    let detail = f
        .call("read_board", json!({"ids": ["H-001"]}))
        .await
        .unwrap();
    assert!(detail.text_content().contains("\"falsifier\""));
}

#[tokio::test]
async fn failed_check_blocks_accepting_non_measurement_items() {
    let f = fixture(BoardConfig::default());
    let out = f
        .call("record_check", json!({"id": "purchase_event", "label": "purchase fires for all payments", "status": "fail", "detail": "redirect payments missing"}))
        .await
        .unwrap();
    assert!(out.text_content().contains("BLOCKED"));
    f.call(
        "propose_hypothesis",
        hypothesis(
            "experience",
            json!(["device:mobile"]),
            json!([]),
            Some((1.0, 2.0, 3.0)),
        ),
    )
    .await
    .unwrap();
    f.call(
        "propose_hypothesis",
        hypothesis("measurement", json!([]), json!([]), None),
    )
    .await
    .unwrap();
    let err = f
        .call("judge_hypothesis", json!({"id": "H-001", "verdict": "accept", "checks": checks(true), "critique": "ok", "alternative_explanations": ["x"]}))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("verdicts blocked"), "{err}");
    f.call("judge_hypothesis", json!({"id": "H-002", "verdict": "accept", "checks": checks(true), "critique": "fix tracking", "alternative_explanations": ["x"]}))
        .await
        .unwrap();
}

#[tokio::test]
async fn gap_contributions_are_checked() {
    let f = fixture(BoardConfig::default());
    let err = f
        .call("record_gap", json!({"kpi": "cr", "unit": "orders/month", "reference": "desktop", "total": 100.0, "arithmetic": "a",
            "contributions": [{"label": "a", "kind": "segment", "value": 80.0}, {"label": "b", "kind": "segment", "value": 60.0}]}))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("double counting"), "{err}");
    let ok = f
        .call("record_gap", json!({"kpi": "cr", "unit": "orders/month", "reference": "desktop", "total": 100.0, "arithmetic": "a",
            "contributions": [{"label": "bug", "kind": "bug", "value": 30.0}]}))
        .await
        .unwrap();
    let text = ok.text_content();
    assert!(
        text.contains("not attributed") && text.contains("not on the ruler"),
        "{text}"
    );
    let gap = f.run.blackboard.snapshot().gap.unwrap();
    assert!((gap.contributions[0].share - 0.3).abs() < 1e-9);
}

#[tokio::test]
async fn taster_findings_are_capped() {
    let f = fixture(BoardConfig {
        taster_findings_cap: 1,
        highlight_cap: 3,
        ..BoardConfig::default()
    });
    let obs = json!({"kind": "experience", "title": "t", "observed": "o", "severity": "low", "confidence": 0.5, "segments": ["device:mobile"]});
    let first = f
        .call_as("taster-1", Phase::Taste, "record_observation", obs.clone())
        .await
        .unwrap();
    assert!(
        first.text_content().contains("screenshot"),
        "screenshot warning"
    );
    let err = f
        .call_as("taster-1", Phase::Taste, "record_observation", obs.clone())
        .await
        .unwrap_err();
    assert!(matches!(err, ToolError::Denied(_)));
    // Another taster has its own cap.
    f.call_as("taster-2", Phase::Taste, "record_observation", obs)
        .await
        .unwrap();
}

/// Records a screenshot and a metric, then one observation of each kind given, and returns
/// each observation's `basis`.
async fn bases(model_sees_images: bool, obs: Vec<Value>) -> Vec<Option<ObservationBasis>> {
    let f = fixture(BoardConfig {
        model_sees_images,
        ..BoardConfig::default()
    });
    for ev in [
        json!({"kind": "screenshot", "summary": "cart on mobile", "confidence": "verified_firsthand"}),
        json!({"kind": "metric", "summary": "2.1% vs 3.2%", "confidence": "verified_firsthand"}),
    ] {
        f.call("record_evidence", ev).await.unwrap();
    }
    for o in obs {
        f.call_as("taster-1", Phase::Taste, "record_observation", o)
            .await
            .unwrap();
    }
    f.run
        .blackboard
        .snapshot()
        .observations
        .iter()
        .map(|o| o.basis)
        .collect()
}

fn obs(kind: &str, evidence: &[&str]) -> Value {
    json!({"kind": kind, "title": "t", "observed": "o", "severity": "low", "confidence": 0.5,
           "segments": ["device:mobile"], "evidence": evidence})
}

#[tokio::test]
async fn basis_is_dom_when_the_model_cannot_view_the_screenshot() {
    let got = bases(
        false,
        vec![
            obs("experience", &["E-001"]),
            obs("experience", &[]),
            obs("technical", &["E-001"]),
            obs("data", &["E-002"]),
        ],
    )
    .await;
    use ObservationBasis::Dom;
    assert_eq!(got, vec![Some(Dom), Some(Dom), Some(Dom), None]);
}

#[tokio::test]
async fn basis_is_visual_only_with_a_cited_screenshot_the_model_can_view() {
    let got = bases(
        true,
        vec![
            obs("experience", &["E-001"]),
            obs("experience", &["E-002"]),
            obs("heuristic", &["E-001"]),
        ],
    )
    .await;
    use ObservationBasis::{Dom, Visual};
    assert_eq!(got, vec![Some(Visual), Some(Dom), None]);
}

#[tokio::test]
async fn a_technical_observation_from_data_has_no_basis() {
    // A payment error sized from events is not a screen observation, with or without images.
    for images in [false, true] {
        let got = bases(images, vec![obs("technical", &["E-002"])]).await;
        assert_eq!(got, vec![None], "images: {images}");
    }
}

#[tokio::test]
async fn shoppers_are_collected_and_pii_is_rejected() {
    let f = fixture(BoardConfig::default());
    let err = f
        .call("record_shopper", json!({"label": "x", "device": "mobile", "mission": "buy", "context": {"email": "ana@shop.com.br"}}))
        .await
        .unwrap_err();
    assert!(matches!(err, ToolError::Denied(_)));
    let err = f
        .call(
            "record_shopper",
            json!({"label": "x", "device": "phone", "mission": "buy"}),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("device"));
    f.call("record_shopper", json!({"label": "Mobile hurried", "device": "Mobile", "traits": ["hurried"], "mission": "buy one item"}))
        .await
        .unwrap();
    let shoppers = f.kit.shoppers();
    assert_eq!(shoppers.len(), 1);
    assert_eq!(shoppers[0].id, "shopper-1");
    assert_eq!(shoppers[0].device, "mobile");
    // A test address on a reserved example domain, as an operator writes it in the goal, passes.
    f.call("record_shopper", json!({"id": "test-buyer", "label": "Test buyer", "device": "desktop", "mission": "check out as qa+1@example.com"}))
        .await
        .unwrap();
    assert_eq!(f.kit.shoppers().len(), 2);
}

#[tokio::test]
async fn finish_requires_a_summary_and_leaves_a_note() {
    let f = fixture(BoardConfig::default());
    assert!(f.call("finish", json!({})).await.is_err());
    f.call(
        "finish",
        json!({"summary": "did things", "open_items": ["check X"]}),
    )
    .await
    .unwrap();
    let notes = f.run.blackboard.snapshot().notes;
    assert!(
        notes.last().unwrap().text.contains("did things")
            && notes.last().unwrap().text.contains("check X")
    );
}
