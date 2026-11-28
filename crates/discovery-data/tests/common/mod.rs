#![allow(dead_code)]

use std::path::Path;
use std::sync::{Arc, Mutex};

use discovery_core::run::{Phase, RunContext, RunPaths};
use discovery_core::target::TargetContext;
use discovery_core::tool::{Tool, ToolCtx, ToolOutput};
use discovery_core::{Blackboard, EventBus};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

pub fn tool_ctx(dir: &Path) -> ToolCtx {
    let events = EventBus::new(256);
    let run = RunContext {
        run_id: "test".into(),
        paths: RunPaths::new(dir),
        target: TargetContext::from_input("shop.test"),
        profile: "test".into(),
        events: events.clone(),
        blackboard: Arc::new(Blackboard::new(events)),
        cancel: CancellationToken::new(),
        settings: Arc::new(json!({})),
    };
    ToolCtx {
        run,
        agent_id: "analyst-1".into(),
        phase: Phase::Data,
    }
}

pub async fn call(tools: &[Arc<dyn Tool>], ctx: &ToolCtx, name: &str, input: Value) -> ToolOutput {
    let t = tools
        .iter()
        .find(|t| t.spec().name == name)
        .unwrap_or_else(|| panic!("tool {name} missing"));
    match t.call(ctx, input).await {
        Ok(o) => o,
        Err(e) => panic!("{name} failed: {e}"),
    }
}

/// A tiny HTTP/1.1 server: every request is recorded as `(headers, body)` and answered with
/// `respond(body)` as JSON.
pub async fn mock_server(
    respond: impl Fn(&str) -> String + Send + Sync + 'static,
) -> (String, Arc<Mutex<Vec<(String, String)>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let log = Arc::new(Mutex::new(Vec::new()));
    let log2 = log.clone();
    let respond = Arc::new(respond);
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let log = log2.clone();
            let respond = respond.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 8192];
                let (head, mut body) = loop {
                    let n = sock.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..pos]).to_string();
                        break (head, buf[pos + 4..].to_vec());
                    }
                };
                let len = head
                    .lines()
                    .find_map(|l| {
                        let l = l.to_ascii_lowercase();
                        l.strip_prefix("content-length:")
                            .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                    })
                    .unwrap_or(0);
                while body.len() < len {
                    let n = sock.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    body.extend_from_slice(&tmp[..n]);
                }
                let body = String::from_utf8_lossy(&body).to_string();
                let resp = respond(&body);
                log.lock().unwrap().push((head, body));
                let out = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{resp}",
                    resp.len()
                );
                let _ = sock.write_all(out.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (format!("http://{addr}"), log)
}
