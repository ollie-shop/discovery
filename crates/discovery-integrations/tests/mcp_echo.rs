//! End-to-end MCP tests against the `echo_mcp` example server over stdio.

use std::path::PathBuf;
use std::sync::Arc;

use discovery_core::{
    Blackboard, EventBus, Phase, RunContext, RunPaths, TargetContext, ToolContent, ToolCtx,
    ToolError,
};
use discovery_integrations::{McpManager, McpServerConfig};
use serde_json::json;
use tokio_util::sync::CancellationToken;

/// Locate (building if needed) the `echo_mcp` example next to this test binary.
fn echo_server_path() -> PathBuf {
    let exe = std::env::current_exe().expect("current exe");
    let profile_dir = exe
        .parent()
        .and_then(|p| p.parent())
        .expect("target/<profile>")
        .to_path_buf();
    let bin = profile_dir
        .join("examples")
        .join(format!("echo_mcp{}", std::env::consts::EXE_SUFFIX));
    if !bin.exists() {
        // `cargo test` builds examples, but `cargo test --test mcp_echo` does not.
        let target_dir = profile_dir.parent().expect("target dir");
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let status = std::process::Command::new(cargo)
            .args([
                "build",
                "-p",
                "discovery-integrations",
                "--example",
                "echo_mcp",
                "--target-dir",
            ])
            .arg(target_dir)
            .status()
            .expect("cargo build --example echo_mcp");
        assert!(status.success(), "building echo_mcp failed");
    }
    bin
}

fn config(name: &str) -> McpServerConfig {
    let mut cfg = McpServerConfig::stdio(name, echo_server_path().to_string_lossy(), vec![]);
    cfg.timeout_secs = 20;
    cfg
}

fn ctx() -> (ToolCtx, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let events = EventBus::new(64);
    let run = RunContext {
        run_id: "test".into(),
        paths: RunPaths::new(dir.path()),
        target: TargetContext::from_input("http://localhost:8080"),
        profile: "generic".into(),
        events: events.clone(),
        blackboard: Arc::new(Blackboard::new(events)),
        cancel: CancellationToken::new(),
        settings: Arc::new(json!({})),
    };
    (
        ToolCtx {
            run,
            agent_id: "a1".into(),
            phase: Phase::Recon,
        },
        dir,
    )
}

#[tokio::test]
async fn start_list_call_and_adapt() {
    let mut broken = McpServerConfig::stdio("broken", "definitely-not-a-binary-xyz", vec![]);
    broken.timeout_secs = 2;
    let mgr = McpManager::start(&[config("echo"), config("echo2"), broken])
        .await
        .unwrap();
    assert_eq!(mgr.servers(), vec!["echo".to_string(), "echo2".to_string()]);
    assert_eq!(mgr.warnings().len(), 1, "{:?}", mgr.warnings());

    // list
    let tools = mgr.list_tools("echo").await.unwrap();
    let names: Vec<_> = tools.iter().map(|t| t.name.as_str()).collect();
    for expected in ["echo", "add", "pixel", "fail", "slow"] {
        assert!(names.contains(&expected), "{names:?}");
    }
    let echo = tools.iter().find(|t| t.name == "echo").unwrap();
    assert!(echo.read_only);
    assert_eq!(echo.input_schema["properties"]["text"]["type"], "string");

    // call
    let r = mgr
        .call("echo", "echo", json!({"text": "hi"}))
        .await
        .unwrap();
    assert!(!r.is_error);
    assert_eq!(r.text(), "echo: hi");
    let r = mgr
        .call("echo", "add", json!({"a": 2, "b": 40}))
        .await
        .unwrap();
    assert_eq!(r.structured, Some(json!({"sum": 42})));
    let r = mgr.call("echo", "fail", json!({})).await.unwrap();
    assert!(r.is_error);
    assert!(mgr.call("echo", "echo", json!([1])).await.is_err());
    let err = mgr
        .call_with_timeout(
            "echo",
            "slow",
            json!({"millis": 3000}),
            std::time::Duration::from_millis(200),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("timed out"));

    // concurrent calls on one server
    let futs = (0..8).map(|i| {
        let mgr = mgr.clone();
        async move {
            mgr.call("echo2", "echo", json!({"text": format!("n{i}")}))
                .await
                .unwrap()
                .text()
        }
    });
    let outs = futures::future::join_all(futs).await;
    assert_eq!(outs[7], "echo: n7");

    // adapt into core tools, filtered by expose globs
    let mut filtered_cfg = config("echo3");
    filtered_cfg.expose = vec!["e*".into(), "echo3__pixel".into(), "fail".into()];
    let mgr2 = McpManager::connect(&filtered_cfg).await.unwrap();
    let core = mgr2.core_tools("echo3", "profile").await.unwrap();
    let mut core_names: Vec<_> = core.iter().map(|t| t.spec().name).collect();
    core_names.sort();
    assert_eq!(
        core_names,
        vec!["echo3__echo", "echo3__fail", "echo3__pixel"]
    );
    let echo_tool = core
        .iter()
        .find(|t| t.spec().name == "echo3__echo")
        .unwrap();
    let spec = echo_tool.spec();
    assert_eq!(spec.category, "profile");
    assert!(spec.read_only);
    assert_eq!(spec.description, "Echo the given text back.");
    assert_eq!(spec.input_schema["required"], json!(["text"]));

    let (ctx, _dir) = ctx();
    let out = echo_tool.call(&ctx, json!({"text": "core"})).await.unwrap();
    assert_eq!(out.text_content(), "echo: core");
    assert_eq!(out.summary, "echo: core");

    let pixel = core
        .iter()
        .find(|t| t.spec().name == "echo3__pixel")
        .unwrap();
    let out = pixel.call(&ctx, json!({})).await.unwrap();
    assert!(
        out.content.iter().any(
            |c| matches!(c, ToolContent::Image { media_type, .. } if media_type == "image/png")
        )
    );

    let fail = core
        .iter()
        .find(|t| t.spec().name == "echo3__fail")
        .unwrap();
    match fail.call(&ctx, json!({})).await {
        Err(ToolError::Failed(msg)) => assert!(msg.contains("always fails")),
        other => panic!("expected Failed, got {:?}", other.map(|o| o.summary)),
    }
    assert!(matches!(
        echo_tool.call(&ctx, json!("nope")).await,
        Err(ToolError::InvalidInput(_))
    ));

    mgr.shutdown().await;
    mgr2.shutdown().await;
    assert!(
        mgr.call("echo", "echo", json!({"text": "after"}))
            .await
            .is_err()
    );
}
