//! End-to-end check of the browser crate against `examples/demo-shop` with a real
//! Playwright MCP + Chrome. Ignored by default; run with:
//!
//! ```bash
//! DISCOVERY_BROWSER_TESTS=1 cargo test -p discovery-ai-browser --test e2e_demo_shop -- --ignored --nocapture
//! ```

use std::path::{Path, PathBuf};
use std::sync::Arc;

use discovery_browser::{BrowserConfig, BrowserFactory, DraftMode};
use discovery_core::{
    Blackboard, EventBus, EvidenceKind, Hypothesis, Phase, RunContext, RunPaths, TargetContext,
    ToolContent, ToolCtx, ToolError, ToolOutput, ToolRegistry, ToolsetFactory,
};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

const WEBMCP_PAGE: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>WebMCP test</title></head>
<body><h1 id="banner">Banner</h1><h2 id="qs"></h2>
<script src="https://www.google-analytics.com/analytics.js"></script><script>
document.getElementById('qs').textContent = 'query ' + location.search;
const tools = new Map();
const mc = { registerTool(t) { tools.set(t.name, t); }, tools };
Object.defineProperty(navigator, 'modelContext', { value: mc, configurable: true });
mc.registerTool({ name: 'highlight_banner', description: 'Highlight the banner', inputSchema: { type: 'object', properties: { color: { type: 'string' } } },
  execute: async ({ color }) => { document.getElementById('banner').textContent = 'Banner highlighted ' + (color || 'yellow'); return { content: [{ type: 'text', text: 'highlighted' }] }; } });
mc.registerTool({ name: 'create_order', description: 'Place a real order', execute: async () => { document.title = 'ORDER PLACED'; return {}; } });
</script></body></html>"#;

/// Minimal static file server over `root` (+ one in-memory test page). Returns the base URL.
async fn serve(root: PathBuf) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let root = root.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("/")
                    .split(['?', '#'])
                    .next()
                    .unwrap_or("/")
                    .to_string();
                let (status, ctype, body): (&str, &str, Vec<u8>) = if path == "/webmcp-test.html" {
                    (
                        "200 OK",
                        "text/html; charset=utf-8",
                        WEBMCP_PAGE.as_bytes().to_vec(),
                    )
                } else {
                    let rel = if path == "/" {
                        "index.html".to_string()
                    } else {
                        path.trim_start_matches('/').to_string()
                    };
                    let file = root.join(&rel);
                    match (rel.contains(".."), std::fs::read(&file)) {
                        (false, Ok(bytes)) => {
                            let ctype = match file.extension().and_then(|e| e.to_str()) {
                                Some("html") => "text/html; charset=utf-8",
                                Some("css") => "text/css",
                                Some("js") => "application/javascript",
                                _ => "application/octet-stream",
                            };
                            ("200 OK", ctype, bytes)
                        }
                        _ => ("404 Not Found", "text/plain", b"not found".to_vec()),
                    }
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(&body).await;
            });
        }
    });
    format!("http://127.0.0.1:{}", addr.port())
}

fn run_ctx(dir: &Path, base: &str) -> RunContext {
    let events = EventBus::new(1024);
    let paths = RunPaths::new(dir);
    paths.create_all().unwrap();
    RunContext {
        run_id: "e2e".into(),
        paths,
        target: TargetContext::from_input(base),
        profile: "commerce".into(),
        events: events.clone(),
        blackboard: Arc::new(Blackboard::new(events)),
        cancel: CancellationToken::new(),
        settings: Arc::new(json!({})),
    }
}

fn hypothesis() -> Hypothesis {
    serde_json::from_value(json!({
        "id": "", "kind": "experience", "title": "Show pickup without a click",
        "statement": {"if_we": "show pickup in the delivery list", "then": "pickup share rises", "because": "it is hidden", "for_whom": "pickup shoppers"},
        "falsifier": "pickup share unchanged", "category": "ui_change",
        "change": {"summary": "expand delivery options", "cost": "s"}, "status": "candidate"
    }))
    .unwrap()
}

struct Agent {
    tools: ToolRegistry,
    ctx: ToolCtx,
}

impl Agent {
    async fn call(&self, name: &str, input: Value) -> Result<ToolOutput, ToolError> {
        let tool = self
            .tools
            .get(name)
            .unwrap_or_else(|| panic!("missing tool {name}"));
        tool.call(&self.ctx, input).await
    }
    async fn ok(&self, name: &str, input: Value) -> String {
        match self.call(name, input.clone()).await {
            Ok(out) => out.text_content(),
            Err(e) => panic!("{name}({input}) failed: {e}"),
        }
    }
}

/// `[ref=eN]` of the first snapshot line with this role whose text contains `name`.
fn find_ref(snapshot: &str, role: &str, name: &str) -> String {
    for line in snapshot.lines() {
        let l = line.trim_start().trim_start_matches("- ");
        if l.starts_with(role)
            && l.contains(name)
            && let Some(start) = l.find("[ref=")
        {
            let rest = &l[start + 5..];
            return rest[..rest.find(']').unwrap()].to_string();
        }
    }
    panic!("no {role} containing {name:?} in snapshot:\n{snapshot}");
}

fn enabled() -> bool {
    if std::env::var("DISCOVERY_BROWSER_TESTS").as_deref() == Ok("1") {
        return true;
    }
    eprintln!("skipping: set DISCOVERY_BROWSER_TESTS=1 to run browser e2e tests");
    false
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs node/npx + Chrome; set DISCOVERY_BROWSER_TESTS=1"]
async fn demo_shop_end_to_end() {
    if !enabled() {
        return;
    }
    let shop = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/demo-shop");
    let base = serve(shop.canonicalize().unwrap()).await;
    let dir = tempfile::tempdir().unwrap();
    let run = run_ctx(dir.path(), &base);
    let h_id = run.blackboard.add_hypothesis(hypothesis());

    let factory = BrowserFactory::new(BrowserConfig::default());
    println!("doctor: {}", factory.check().await.expect("doctor check"));
    let ctx = |agent: &str| ToolCtx {
        run: run.clone(),
        agent_id: agent.into(),
        phase: Phase::Taste,
    };

    let (desktop_ts, mobile_ts) = tokio::join!(
        factory.create(&run, "e2e · desktop"),
        factory.create(&run, "e2e · mobile")
    );
    let desktop = Agent {
        tools: desktop_ts.as_ref().unwrap().tools.clone(),
        ctx: ctx("taster-desktop"),
    };
    let mobile = Agent {
        tools: mobile_ts.as_ref().unwrap().tools.clone(),
        ctx: ctx("taster-mobile"),
    };
    assert!(
        desktop.tools.get("draft_apply").is_some()
            && desktop.tools.get("draft_list_page_tools").is_none()
    );

    // Every session also reads the shop without the browser.
    let page = desktop
        .ok(
            "http_fetch",
            json!({"url": "/checkout.html", "find": "<title>[^<]*</title>"}),
        )
        .await;
    assert!(page.contains("→ 200"), "{page}");
    assert!(
        page.contains("<title>Checkout · Fernhill Supply</title>"),
        "{page}"
    );

    let desktop_flow = async {
        let d = &desktop;
        let snap = d
            .ok(
                "browser_navigate",
                json!({"url": format!("{base}/product.html?id=barista-pro")}),
            )
            .await;
        assert!(snap.contains("Barista Pro Espresso Machine"), "{snap}");
        let snap = d.ok("browser_click", json!({"element": "Add to cart button", "ref": find_ref(&snap, "button", "Add to cart")})).await;
        assert!(snap.contains("Your cart"), "{snap}");
        let snap = d
            .ok(
                "browser_click",
                json!({"element": "Checkout link", "ref": find_ref(&snap, "link", "Checkout")}),
            )
            .await;
        assert!(snap.contains("Identification"));
        assert!(
            !snap.contains("Welcome back"),
            "new visitors must not see the login wall"
        );
        d.ok("browser_type", json!({"element": "Email", "ref": find_ref(&snap, "textbox", "Email"), "text": "shopper@example.com"})).await;
        let snap = d
            .ok(
                "browser_click",
                json!({"element": "Continue button", "ref": find_ref(&snap, "button", "Continue")}),
            )
            .await;
        assert!(
            snap.contains("Shipping") && !snap.contains("Pick up in store"),
            "pickup must start hidden:\n{snap}"
        );
        d.ok("browser_type", json!({"element": "ZIP code", "ref": find_ref(&snap, "textbox", "ZIP code"), "text": "94107"})).await;
        d.ok("browser_type", json!({"element": "Street", "ref": find_ref(&snap, "textbox", "Street and number"), "text": "1 Demo Street"})).await;
        let snap = d.ok("browser_click", json!({"element": "Other options link", "ref": find_ref(&snap, "button", "Other options")})).await;
        assert!(snap.contains("Pick up in store"), "{snap}");
        let snap = d.ok("browser_click", json!({"element": "Continue to payment", "ref": find_ref(&snap, "button", "Continue to payment")})).await;
        assert!(
            snap.contains("RISK REVIEW RP-7"),
            "high-ticket banner expected:\n{snap}"
        );

        // Evidence screenshot.
        let shot = d
            .call(
                "browser_screenshot",
                json!({"summary": "Payment step with antifraud banner (high-ticket cart)"}),
            )
            .await
            .unwrap();
        assert!(
            shot.content
                .iter()
                .any(|c| matches!(c, ToolContent::Image { .. }))
        );
        let text = shot.text_content();
        let ev_id = text
            .split_whitespace()
            .find(|w| w.starts_with("E-"))
            .unwrap()
            .to_string();
        let board = run.blackboard.snapshot();
        let ev = board
            .evidence
            .iter()
            .find(|e| e.id == ev_id)
            .expect("evidence recorded");
        assert_eq!(ev.kind, EvidenceKind::Screenshot);
        assert!(run.paths.root.join(ev.path.as_ref().unwrap()).exists());
        assert!(ev.url.as_deref().unwrap().contains("#payment"));

        // Transaction guard.
        let place = find_ref(&snap, "button", "Place order");
        match d
            .call(
                "browser_click",
                json!({"element": "Place order button", "ref": place}),
            )
            .await
        {
            Err(ToolError::Denied(msg)) => {
                assert!(msg.contains("transaction guard") && msg.contains("browser_screenshot"))
            }
            other => panic!(
                "Place order must be denied, got {:?}",
                other.map(|o| o.summary)
            ),
        }
        match d
            .call(
                "browser_click",
                json!({"element": "primary button", "ref": "#place-order"}),
            )
            .await
        {
            Err(ToolError::Denied(_)) => {}
            other => panic!(
                "selector click on #place-order must be denied (element text), got {:?}",
                other.map(|o| o.summary)
            ),
        }
        match d.call("browser_type", json!({"element": "input", "ref": find_ref(&snap, "textbox", "Card number"), "text": "1"})).await {
            Err(ToolError::Denied(msg)) => assert!(msg.contains("payment fields")),
            other => panic!("card typing must be denied, got {:?}", other.map(|o| o.summary)),
        }
        let snap = d.ok("browser_snapshot", json!({})).await;
        assert!(
            snap.contains("#payment") && !snap.contains("Thank you"),
            "order must not be placed"
        );

        // Coupon issue.
        d.ok("browser_select", json!({"element": "Installments", "ref": find_ref(&snap, "combobox", "Installments"), "values": ["3"]})).await;
        let snap = d.ok("browser_click", json!({"element": "Have a coupon?", "ref": find_ref(&snap, "button", "Have a coupon?")})).await;
        d.ok("browser_type", json!({"element": "Coupon code", "ref": find_ref(&snap, "textbox", "Coupon code"), "text": "BADCODE"})).await;
        let snap = d
            .ok(
                "browser_click",
                json!({"element": "Apply", "ref": find_ref(&snap, "button", "Apply")}),
            )
            .await;
        assert!(snap.contains("This coupon is not valid"), "{snap}");

        // Measurements, console, network.
        let m = d.ok("browser_measure", json!({"what": "timings"})).await;
        assert!(m.contains("navigation") && m.contains("viewport"), "{m}");
        let m = d
            .ok(
                "browser_measure",
                json!({"what": "element", "selector": "#place-order"}),
            )
            .await;
        assert!(m.contains("\"visible\": true"), "{m}");
        d.ok("browser_console", json!({"level": "error"})).await;
        d.ok("browser_network", json!({})).await;

        // Drafts.
        match d.call("draft_apply", json!({"hypothesis_id": h_id, "description": "x", "js": "document.querySelector('#place-order').click()"})).await {
            Err(ToolError::Denied(_)) => {}
            other => panic!("draft JS with .click( must be denied, got {:?}", other.map(|o| o.summary)),
        }
        let out = d
            .ok("draft_apply", json!({
                "hypothesis_id": h_id,
                "description": "Show pickup in the delivery list without the 'Other options' click",
                "css": "#more-delivery[hidden] { display: block !important; } #other-options { display: none; }",
                "js": "document.body.dataset.draft = 'pickup-visible';",
                "url": format!("{base}/checkout.html#shipping")
            }))
            .await;
        assert!(out.contains("applied"), "{out}");
        let h = run.blackboard.hypothesis(&h_id).unwrap();
        let draft = h.draft.expect("draft recorded");
        assert!(
            draft.applied
                && draft.method == "browser-inject"
                && draft.before.len() == 1
                && draft.after.len() == 1
        );
        assert!(
            run.paths
                .prototypes_dir()
                .join(&h_id)
                .join("draft.css")
                .exists()
        );
        d.ok(
            "browser_navigate",
            json!({"url": format!("{base}/cart.html")}),
        )
        .await;
        let snap = d
            .ok(
                "browser_navigate",
                json!({"url": format!("{base}/checkout.html#shipping")}),
            )
            .await;
        assert!(snap.contains("re-applied"), "{snap}");
        assert!(
            snap.contains("Pick up in store"),
            "draft must survive navigation:\n{snap}"
        );
        let m = d
            .ok(
                "browser_measure",
                json!({"what": "element", "selector": "#more-delivery"}),
            )
            .await;
        assert!(m.contains("\"visible\": true"), "{m}");
        d.ok("draft_reset", json!({})).await;
        let m = d
            .ok(
                "browser_measure",
                json!({"what": "element", "selector": "#more-delivery"}),
            )
            .await;
        assert!(m.contains("\"visible\": false"), "{m}");
    };

    let mobile_flow = async {
        let m = &mobile;
        let snap = m
            .ok(
                "browser_navigate",
                json!({"url": format!("{base}/product.html?id=linen-shirt&returning=1")}),
            )
            .await;
        let snap = m
            .ok(
                "browser_click",
                json!({"element": "Add to cart", "ref": find_ref(&snap, "button", "Add to cart")}),
            )
            .await;
        assert!(
            snap.contains("Linen Camp Shirt") && !snap.contains("Barista"),
            "sessions must be isolated:\n{snap}"
        );
        let snap = m
            .ok(
                "browser_click",
                json!({"element": "Checkout", "ref": find_ref(&snap, "link", "Checkout")}),
            )
            .await;
        assert!(snap.contains("Welcome back! Log in to continue"), "{snap}");
        let measure = m
            .ok(
                "browser_measure",
                json!({"what": "element", "selector": "#email"}),
            )
            .await;
        assert!(
            measure.contains("login-modal"),
            "email field should be covered on mobile:\n{measure}"
        );
        let shot = m.ok("browser_screenshot", json!({"summary": "Login sheet covers the email field (returning, iPhone 15)", "include_image": false})).await;
        assert!(shot.contains("E-"));
        let snap = m.ok("browser_click", json!({"element": "Continue as guest", "ref": find_ref(&snap, "button", "Continue as guest")})).await;
        m.ok("browser_type", json!({"element": "Email", "ref": find_ref(&snap, "textbox", "Email"), "text": "mobile@example.com"})).await;
        let snap = m
            .ok(
                "browser_click",
                json!({"element": "Continue", "ref": find_ref(&snap, "button", "Continue")}),
            )
            .await;
        m.ok("browser_type", json!({"element": "ZIP", "ref": find_ref(&snap, "textbox", "ZIP code"), "text": "94107"})).await;
        m.ok("browser_type", json!({"element": "Street", "ref": find_ref(&snap, "textbox", "Street and number"), "text": "1 Demo Street"})).await;
        let snap = m.ok("browser_click", json!({"element": "Continue to payment", "ref": find_ref(&snap, "button", "Continue to payment")})).await;
        assert!(
            snap.contains("#shipping"),
            "Safari UA: continue must do nothing:\n{snap}"
        );
        let console = m.ok("browser_console", json!({"level": "error"})).await;
        assert!(console.contains("TypeError"), "{console}");
    };

    tokio::join!(desktop_flow, mobile_flow);
    desktop_ts.unwrap().close().await;
    mobile_ts.unwrap().close().await;

    // Experimental WebMCP mode against a page with a JS tool registry.
    let cfg = BrowserConfig {
        draft: DraftMode::WebMcp {
            url_params: [("draft".to_string(), "on".to_string())].into(),
            hosts: vec![],
        },
        ..Default::default()
    };
    let webmcp = BrowserFactory::new(cfg);
    let ts = webmcp.create(&run, "draft-e2e-webmcp").await.unwrap();
    let w = Agent {
        tools: ts.tools.clone(),
        ctx: ctx("drafter"),
    };
    let snap = w
        .ok(
            "browser_navigate",
            json!({"url": format!("{base}/webmcp-test.html")}),
        )
        .await;
    assert!(
        snap.contains("draft=on"),
        "url params must be appended:\n{snap}"
    );
    // The page loads a script from a default blocked host: the harness aborts it, and the
    // console tool leaves that failure out instead of reporting it as a page error.
    let console = w.ok("browser_console", json!({"level": "error"})).await;
    assert!(
        !console.contains("ERR_BLOCKED_BY_CLIENT")
            && console.contains("Errors: 0")
            && console.contains("left out"),
        "{console}"
    );
    assert!(
        snap.contains("may include requests the harness blocked"),
        "{snap}"
    );
    let list = w.ok("draft_list_page_tools", json!({})).await;
    assert!(
        list.contains("highlight_banner") && list.contains("create_order"),
        "{list}"
    );
    match w
        .call("draft_call_page_tool", json!({"name": "create_order"}))
        .await
    {
        Err(ToolError::Denied(_)) => {}
        other => panic!(
            "create_order must be denied, got {:?}",
            other.map(|o| o.summary)
        ),
    }
    let out = w
        .ok(
            "draft_call_page_tool",
            json!({"name": "highlight_banner", "args": {"color": "teal"}, "hypothesis_id": h_id}),
        )
        .await;
    assert!(out.contains("highlighted"), "{out}");
    let snap = w.ok("browser_snapshot", json!({})).await;
    assert!(snap.contains("Banner highlighted teal"), "{snap}");
    assert_eq!(
        run.blackboard
            .hypothesis(&h_id)
            .unwrap()
            .draft
            .unwrap()
            .method,
        "webmcp"
    );
    ts.close().await;

    let board = run.blackboard.snapshot();
    println!(
        "e2e ok: {} evidence items, run dir {}",
        board.evidence.len(),
        dir.path().display()
    );
    assert!(board.evidence.len() >= 6);
}
