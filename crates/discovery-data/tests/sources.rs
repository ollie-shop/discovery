//! Source adapters: posthog and plausible against a local mock server, http, mcp, command.

mod common;

use async_trait::async_trait;
use discovery_core::target::TargetContext;
use discovery_data::{DataWorkspace, DateRange, McpCaller, SourceContext, ingest_all};
use serde_json::{Value, json};

fn ctx<'a>(
    target: &'a TargetContext,
    dir: &std::path::Path,
    mcp: Option<&'a dyn McpCaller>,
) -> SourceContext<'a> {
    SourceContext {
        target,
        range: DateRange::parse("2026-10-01..2026-10-30").unwrap(),
        mcp,
        cache_dir: dir.join("cache"),
        settings: json!({}),
    }
}

#[tokio::test]
async fn posthog_adapter_against_mock_server() {
    let (base, log) = common::mock_server(|body| {
        if body.contains("GROUP BY session_id") {
            json!({
                "columns": ["session_id", "visitor_id", "started_at", "ended_at", "device", "os", "browser", "country", "region",
                            "referrer", "utm_source", "utm_medium", "utm_campaign", "landing_path", "exit_path", "pageviews",
                            "events", "converted", "revenue"],
                "results": [
                    ["ph-s1", "p1", "2026-10-02T10:00:00Z", "2026-10-02T10:05:00Z", "Mobile", "iOS", "Safari", "US", null, null, null, null, null, "/cart", "/checkout", 2, 3, true, 120.5],
                    ["ph-s2", "p2", "2026-10-02T11:00:00Z", "2026-10-02T11:01:00Z", "Desktop", "Windows", "Chrome", "US", null, null, null, null, null, "/cart", "/cart", 1, 1, false, null]
                ],
                "hasMore": false
            })
            .to_string()
        } else {
            json!({
                "columns": ["event_id", "session_id", "visitor_id", "ts", "name", "step", "path", "p__device", "p__browser", "p__os",
                            "p__country", "p__cart_total", "p__customer_email"],
                "results": [
                    ["u1", "ph-s1", "p1", "2026-10-02T10:00:00Z", "checkout_step_viewed", "cart", "/cart", "Mobile", "Safari", "iOS", "US", 120.5, "a@b.co"],
                    ["u2", "ph-s1", "p1", "2026-10-02T10:03:00Z", "checkout_step_viewed", "payment", "/checkout", "Mobile", "Safari", "iOS", "US", 120.5, null],
                    ["u3", "ph-s2", "p2", "2026-10-02T11:00:00Z", "checkout_step_viewed", "cart", "/cart", "Desktop", "Chrome", "Windows", "US", 40, null]
                ],
                "hasMore": false
            })
            .to_string()
        }
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let target = TargetContext::from_input("shop.test");
    let ws = DataWorkspace::in_memory().unwrap();
    let source = json!({
        "type": "posthog", "host": base, "project_id": "123",
        "api_key": "${DISCOVERY_TEST_UNSET_PH_KEY:-phx_test_key}",
        "filter": "properties.$host = '{{ target.hosts[0] }}'",
        "event_allowlist": ["checkout_step_viewed", "purchase"],
        "property_allowlist": ["cart_total"],
        "step_property": "checkout_step",
        "revenue_property": "value"
    });
    let out = ingest_all(&[source], &ctx(&target, dir.path(), None), &ws).await;
    assert!(out[0].ok(), "{:?}", out[0]);
    assert_eq!(out[0].tables["events"], 3);
    assert_eq!(out[0].tables["sessions"], 2);
    let reqs = log.lock().unwrap().clone();
    assert_eq!(reqs.len(), 2);
    for (head, body) in &reqs {
        assert!(head.starts_with("POST /api/projects/123/query/"), "{head}");
        assert!(
            head.to_ascii_lowercase()
                .contains("authorization: bearer phx_test_key"),
            "{head}"
        );
        let v: Value = serde_json::from_str(body).unwrap();
        assert_eq!(v["query"]["kind"], "HogQLQuery");
        let q = v["query"]["query"].as_str().unwrap();
        assert!(q.contains("properties.$host = 'shop.test'"), "{q}");
        assert!(
            q.contains("toDateTime('2026-10-01 00:00:00')")
                && q.contains("toDateTime('2026-10-31 00:00:00')"),
            "{q}"
        );
        assert!(!q.contains("distinct_id"), "{q}");
        assert!(q.contains("LIMIT") && !q.contains("OFFSET"), "{q}");
    }
    assert!(
        reqs.iter()
            .any(|(_, b)| b.contains("event IN ('checkout_step_viewed', 'purchase')"))
    );
    assert!(
        reqs.iter()
            .any(|(_, b)| b.contains("properties.cart_total AS p__cart_total"))
    );
    let props = ws
        .query(
            "SELECT CAST(props AS VARCHAR) FROM events WHERE event_id = 'u1'",
            1,
        )
        .unwrap()
        .rows[0][0]
        .clone();
    let props = props.as_str().unwrap().to_string();
    assert!(
        props.contains("cart_total") && !props.contains("a@b.co") && !props.contains("email"),
        "{props}"
    );
    ws.finalize(&Default::default()).unwrap();
    let r = ws
        .query(
            "SELECT device, converted, revenue FROM session_features WHERE session_id = 'ph-s1'",
            1,
        )
        .unwrap();
    assert_eq!(r.rows[0], vec![json!("mobile"), json!(true), json!(120.5)]);
}

#[tokio::test]
async fn posthog_pages_after_the_last_row_without_offset() {
    // PostHog refuses OFFSET with a personal API key (#125). Page 1 is full (100 rows, the
    // smallest page) and its last event shares its timestamp with page 2's first event.
    let (base, log) = common::mock_server(|body| {
        let event = |i: usize| {
            let ts = format!("2026-10-02T10:{:02}:00Z", i / 2);
            json!([format!("e{i:03}"), "s001", "p1", ts, "page_viewed"])
        };
        let session = |i: usize| json!([format!("s{i:03}"), "p1", "2026-10-02T10:00:00Z"]);
        let (columns, results): (Value, Vec<Value>) = if body.contains("GROUP BY session_id") {
            let rows = if body.contains("> 's100'") {
                101..=101
            } else {
                1..=100
            };
            (
                json!(["session_id", "visitor_id", "started_at"]),
                rows.map(session).collect(),
            )
        } else {
            let rows = if body.contains("> 'e100'") {
                101..=102
            } else {
                1..=100
            };
            (
                json!(["event_id", "session_id", "visitor_id", "ts", "name"]),
                rows.map(event).collect(),
            )
        };
        json!({"columns": columns, "results": results, "hasMore": null}).to_string()
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let target = TargetContext::from_input("shop.test");
    let ws = DataWorkspace::in_memory().unwrap();
    let source = json!({
        "type": "posthog", "host": base, "project_id": "1",
        "api_key": "${DISCOVERY_TEST_UNSET_PH_KEY:-phx_test_key}", "page_size": 100
    });
    let out = ingest_all(&[source], &ctx(&target, dir.path(), None), &ws).await;
    assert!(out[0].ok(), "{:?}", out[0]);
    assert_eq!(out[0].tables["events"], 102);
    assert_eq!(out[0].tables["sessions"], 101);
    let queries: Vec<String> = log
        .lock()
        .unwrap()
        .iter()
        .map(|(_, body)| {
            let v: Value = serde_json::from_str(body).unwrap();
            v["query"]["query"].as_str().unwrap().to_string()
        })
        .collect();
    assert_eq!(queries.len(), 4, "{queries:?}");
    assert!(
        queries
            .iter()
            .all(|q| q.ends_with(" LIMIT 100") && !q.contains("OFFSET")),
        "{queries:?}"
    );
    let ts = "toDateTime('2026-10-02T10:50:00Z')";
    let events_page_2 = format!(
        " AND (timestamp > {ts} OR (timestamp = {ts} AND toString(uuid) > 'e100')) \
         ORDER BY timestamp, event_id LIMIT 100"
    );
    assert!(
        queries.iter().any(|q| q.ends_with(&events_page_2)),
        "{queries:?}"
    );
    let sessions_page_2 = " AND toString(properties.$session_id) > 's100' \
                           GROUP BY session_id ORDER BY session_id LIMIT 100";
    assert!(
        queries.iter().any(|q| q.ends_with(sessions_page_2)),
        "{queries:?}"
    );
}

/// The HogQL queries a PostHog source sent, for a config with an empty mock project.
async fn posthog_queries(source: Value, target: &TargetContext) -> (Vec<String>, Option<String>) {
    let (base, log) = common::mock_server(|_| {
        json!({"columns": [], "results": [], "hasMore": false}).to_string()
    })
    .await;
    let mut source = source;
    source["host"] = json!(base);
    source["project_id"] = json!("1");
    source["api_key"] = json!("${DISCOVERY_TEST_UNSET_PH_KEY:-phx_test_key}");
    let dir = tempfile::tempdir().unwrap();
    let ws = DataWorkspace::in_memory().unwrap();
    let out = ingest_all(&[source], &ctx(target, dir.path(), None), &ws).await;
    let queries = log
        .lock()
        .unwrap()
        .iter()
        .map(|(_, body)| {
            let v: Value = serde_json::from_str(body).unwrap();
            v["query"]["query"].as_str().unwrap().to_string()
        })
        .collect();
    (queries, out[0].error.clone())
}

#[tokio::test]
async fn posthog_defaults_to_the_target_hosts_and_the_default_properties() {
    let target = TargetContext::from_input("shop.test");
    let (queries, error) = posthog_queries(json!({"type": "posthog"}), &target).await;
    assert!(error.is_none(), "{error:?}");
    assert_eq!(queries.len(), 2);
    assert!(
        queries
            .iter()
            .all(|q| q.contains("properties.$host IN ('shop.test')")),
        "{queries:?}"
    );
    assert!(
        queries
            .iter()
            .any(|q| q.contains("properties.cart_value AS p__cart_value")),
        "{queries:?}"
    );

    // An empty filter reads the whole project.
    let (queries, error) = posthog_queries(json!({"type": "posthog", "filter": ""}), &target).await;
    assert!(error.is_none(), "{error:?}");
    assert!(
        queries.iter().all(|q| !q.contains("$host IN")),
        "{queries:?}"
    );

    // No filter and no host to filter on: the source fails instead of reading everything.
    let mut no_host = TargetContext::from_input("shop.test");
    no_host.hosts.clear();
    let (queries, error) = posthog_queries(json!({"type": "posthog"}), &no_host).await;
    assert!(queries.is_empty());
    assert!(error.unwrap().contains("no host to filter on"));
}

#[tokio::test]
async fn plausible_site_defaults_to_the_target_host() {
    let (base, log) = common::mock_server(|_| json!({"results": []}).to_string()).await;
    let target = TargetContext::from_input("shop.test");
    let dir = tempfile::tempdir().unwrap();
    let ws = DataWorkspace::in_memory().unwrap();
    let source = json!({
        "type": "plausible", "host": base,
        "api_key": "${DISCOVERY_TEST_UNSET_PLAUSIBLE_KEY:-test_key}"
    });
    let out = ingest_all(&[source], &ctx(&target, dir.path(), None), &ws).await;
    assert!(out[0].ok(), "{:?}", out[0]);
    let reqs = log.lock().unwrap().clone();
    assert!(!reqs.is_empty());
    for (_, body) in &reqs {
        let v: Value = serde_json::from_str(body).unwrap();
        assert_eq!(v["site_id"], "shop.test");
    }
}

#[tokio::test]
async fn http_source_with_pointer_and_failure_is_a_warning() {
    let (base, log) = common::mock_server(|_| {
        json!({"data": {"items": [{"day": "2026-10-01", "orders": 12}, {"day": "2026-10-02", "orders": 15}]}}).to_string()
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let target = TargetContext::from_input("shop.test");
    let ws = DataWorkspace::in_memory().unwrap();
    let sources = vec![
        json!({"type": "http", "id": "kpis", "url": format!("{base}/daily?from={{{{ range.start }}}}"),
               "headers": {"Authorization": "Bearer ${DISCOVERY_TEST_UNSET_TOKEN:-tok}"},
               "rows_pointer": "/data/items", "table": "metrics",
               "columns": {"ts": "day", "metric": "'orders'", "value": "orders", "granularity": "'day'"}}),
        json!({"type": "http", "id": "broken", "url": "http://127.0.0.1:9/x", "table": "metrics", "timeout_secs": 2}),
        json!({"type": "nope"}),
        json!({"type": "posthog", "id": "nokey", "project_id": "1", "api_key": "${DISCOVERY_TEST_SURELY_UNSET_KEY}"}),
    ];
    let out = ingest_all(&sources, &ctx(&target, dir.path(), None), &ws).await;
    assert!(out[0].ok(), "{:?}", out[0]);
    assert_eq!(out[0].tables["metrics"], 2);
    assert!(
        log.lock().unwrap()[0]
            .0
            .contains("GET /daily?from=2026-10-01")
    );
    assert!(out[1].error.is_some());
    assert!(
        out[2]
            .error
            .as_deref()
            .unwrap()
            .contains("unknown source type")
    );
    let e = out[3].error.as_deref().unwrap();
    assert!(
        e.contains("DISCOVERY_TEST_SURELY_UNSET_KEY is not set"),
        "{e}"
    );
    assert_eq!(
        ws.query("SELECT sum(value) FROM metrics", 1).unwrap().rows[0][0],
        json!(27.0)
    );
}

struct FakeMcp;

#[async_trait]
impl McpCaller for FakeMcp {
    async fn call_tool(&self, server: &str, tool: &str, args: Value) -> anyhow::Result<Value> {
        assert_eq!((server, tool), ("warehouse", "query"));
        let sql = args["sql"].as_str().unwrap_or("");
        assert!(sql.contains("store = 'shop.test'"), "{sql}");
        Ok(
            json!({"content": [{"type": "text", "text": json!({"columns": ["conversion_id", "session_id", "value"], "rows": [["o1", "s1", 10.0], ["o2", "s2", 20.0]]}).to_string()}]}),
        )
    }
}

#[tokio::test]
async fn mcp_and_command_sources() {
    let dir = tempfile::tempdir().unwrap();
    let target = TargetContext::from_input("shop.test");
    let ws = DataWorkspace::in_memory().unwrap();
    let mcp = FakeMcp;
    let mut sources = vec![json!({
        "type": "mcp", "server": "warehouse", "tool": "query",
        "args": {"sql": "SELECT * FROM orders WHERE store = '{{ target.hosts[0] }}'"}, "table": "conversions"
    })];
    if cfg!(unix) {
        sources.push(json!({
            "type": "command", "id": "metrics-cmd", "command": "sh",
            "args": ["-c", "printf 'ts,metric,value\\n{{ range.start }},orders,5\\n'"], "table": "metrics"
        }));
        sources.push(json!({"type": "command", "id": "failing", "command": "sh", "args": ["-c", "echo boom >&2; exit 3"], "table": "metrics"}));
    }
    let out = ingest_all(&sources, &ctx(&target, dir.path(), Some(&mcp)), &ws).await;
    assert!(out[0].ok(), "{:?}", out[0]);
    assert_eq!(out[0].tables["conversions"], 2);
    if cfg!(unix) {
        assert!(out[1].ok(), "{:?}", out[1]);
        assert_eq!(out[1].tables["metrics"], 1);
        let e = out[2].error.as_deref().unwrap();
        assert!(e.contains("boom") && e.contains("exit"), "{e}");
    }
    // mcp source without a caller is a warning, not a panic
    let out = ingest_all(&sources[..1], &ctx(&target, dir.path(), None), &ws).await;
    assert!(out[0].error.as_deref().unwrap().contains("no MCP"));
}

#[tokio::test]
async fn a_source_keeps_each_load_with_its_columns_and_time_range() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("events.csv"),
        "event_id,session_id,ts,name,step,coupon_code,email\n\
         e1,s1,2026-10-03 09:00:00,page_view,cart,,a@example.test\n\
         e2,s1,2026-10-05 18:30:00,page_view,payment,SAVE10,\n",
    )
    .unwrap();
    // `orders.csv` has no time column mapped onto `conversions.ts`, so no range.
    std::fs::write(dir.path().join("orders.csv"), "order_id,total\no1,10.5\n").unwrap();
    let target = TargetContext::from_input("shop.test");
    let ws = DataWorkspace::in_memory().unwrap();
    let sources = [
        json!({"type": "files", "id": "web", "path": dir.path().join("events.csv").to_string_lossy()}),
        json!({"type": "files", "id": "orders", "table": "conversions",
               "path": dir.path().join("orders.csv").to_string_lossy(),
               "columns": {"conversion_id": "order_id", "value": "total"}}),
    ];
    let out = ingest_all(&sources, &ctx(&target, dir.path(), None), &ws).await;

    assert!(out[0].ok(), "{:?}", out[0]);
    assert_eq!(out[0].reports.len(), 1);
    let ev = &out[0].reports[0];
    assert_eq!((ev.table.as_str(), ev.rows), ("events", 2));
    for c in ["event_id", "session_id", "ts", "name", "step"] {
        assert!(ev.mapped.contains(&c.to_string()), "{c} in {:?}", ev.mapped);
    }
    assert_eq!(ev.props_columns, vec!["coupon_code".to_string()]);
    assert_eq!(ev.dropped_columns, vec!["email".to_string()]);
    assert_eq!(
        ev.min_ts.map(|t| t.to_string()).as_deref(),
        Some("2026-10-03 09:00:00 UTC")
    );
    assert_eq!(
        ev.max_ts.map(|t| t.to_string()).as_deref(),
        Some("2026-10-05 18:30:00 UTC")
    );

    assert!(out[1].ok(), "{:?}", out[1]);
    let conv = &out[1].reports[0];
    assert_eq!((conv.table.as_str(), conv.rows), ("conversions", 1));
    assert_eq!((conv.min_ts, conv.max_ts), (None, None));
}
