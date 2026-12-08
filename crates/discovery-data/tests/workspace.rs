//! Ingestion, mapping, PII scrub, coverage levels, guard, funnels, segments, clusters.

use std::collections::BTreeMap;

use discovery_core::defs::{DimensionDef, FunnelDef, FunnelStep, TaxonomyDef};
use discovery_core::model::Taxonomy;
use discovery_core::report::DataLevel;
use discovery_data::segment::{self, TreeOptions};
use discovery_data::{DataWorkspace, FeatureSpec, FileFormat, run_funnel, run_funnel_by, stats};
use serde_json::{Value, json};

fn cell(ws: &DataWorkspace, sql: &str) -> Value {
    ws.query(sql, 10).unwrap().rows[0][0].clone()
}

#[test]
fn ingest_with_mapping_and_pii_scrub() {
    let dir = tempfile::tempdir().unwrap();
    let csv = dir.path().join("orders.csv");
    std::fs::write(
        &csv,
        "order_ref,sid,created,total_cents,email,customer_name,coupon_code,warehouse\n\
         A1,s1,2026-10-01T10:00:00Z,1250,jane@example.com,Jane Doe,SAVE10,north\n\
         A2,s2,1759313100,9900,joe@example.com,Joe Roe,,south\n",
    )
    .unwrap();
    let ws = DataWorkspace::in_memory().unwrap();
    let mut cols = BTreeMap::new();
    cols.insert("conversion_id".to_string(), "order_ref".to_string());
    cols.insert("session_id".to_string(), "sid".to_string());
    cols.insert("ts".to_string(), "created".to_string());
    cols.insert("value".to_string(), "total_cents / 100.0".to_string());
    cols.insert("visitor_id".to_string(), "md5(email)".to_string());
    cols.insert("coupon".to_string(), "nullif(coupon_code, '')".to_string());
    let rep = ws
        .ingest_file("conversions", &csv, FileFormat::Csv, &cols, "orders-csv")
        .unwrap();
    assert_eq!(rep.rows, 2);
    assert!(
        rep.dropped_columns.contains(&"customer_name".to_string()),
        "{rep:?}"
    );
    assert_eq!(rep.props_columns, vec!["warehouse".to_string()]);
    assert_eq!(
        cell(
            &ws,
            "SELECT value FROM conversions WHERE conversion_id = 'A1'"
        ),
        json!(12.5)
    );
    let vid = cell(
        &ws,
        "SELECT visitor_id FROM conversions WHERE conversion_id = 'A1'",
    );
    assert_eq!(vid.as_str().unwrap().len(), 32, "md5 pseudonym");
    assert_eq!(
        cell(
            &ws,
            "SELECT CAST(ts AS VARCHAR) FROM conversions WHERE conversion_id = 'A1'"
        ),
        json!("2026-10-01 10:00:00")
    );
    // epoch seconds parsed
    assert!(
        cell(
            &ws,
            "SELECT ts IS NOT NULL FROM conversions WHERE conversion_id = 'A2'"
        )
        .as_bool()
        .unwrap()
    );
    let props = cell(
        &ws,
        "SELECT CAST(props AS VARCHAR) FROM conversions WHERE conversion_id = 'A1'",
    );
    let props = props.as_str().unwrap();
    assert!(
        props.contains("north") && !props.contains("jane") && !props.contains("Jane"),
        "{props}"
    );
    let all = ws.query("SELECT * FROM conversions", 10).unwrap().to_text();
    assert!(
        !all.contains("example.com") && !all.contains("Doe"),
        "{all}"
    );

    // JSON rows: PII keys dropped (top-level and nested), free text masked, event name kept
    let rows = vec![
        json!({"event_id": "e1", "session_id": "s1", "ts": "2026-10-01 10:00:00", "name": "coupon_error",
               "phone": "+1 415 555 0100", "props": {"email": "x@y.io", "code": "COUPON_INVALID", "note": "contact x@y.io"}}),
    ];
    let rep = ws.ingest_rows("events", &rows, "test").unwrap();
    assert_eq!(rep.rows, 1);
    assert!(rep.dropped_columns.contains(&"phone".to_string()));
    let ev = ws
        .query("SELECT name, CAST(props AS VARCHAR) AS p FROM events", 10)
        .unwrap();
    assert_eq!(ev.rows[0][0], json!("coupon_error"));
    let p = ev.rows[0][1].as_str().unwrap();
    assert!(
        p.contains("COUPON_INVALID") && !p.contains("x@y.io") && p.contains("<email>"),
        "{p}"
    );

    // free-text masking on files
    let errs = dir.path().join("errors.csv");
    std::fs::write(&errs, "error_id,session_id,ts,kind,code,message\nx1,s1,2026-10-01 10:00:00,payment,declined,card of ana@shop.io declined; call (11) 98765-4321\n").unwrap();
    ws.ingest_file("errors", &errs, FileFormat::Csv, &BTreeMap::new(), "errs")
        .unwrap();
    let msg = cell(&ws, "SELECT message FROM errors");
    let msg = msg.as_str().unwrap();
    assert!(
        !msg.contains("ana@shop.io") && !msg.contains("98765"),
        "{msg}"
    );
}

#[test]
fn coverage_levels() {
    let ws = DataWorkspace::in_memory().unwrap();
    assert_eq!(ws.coverage().unwrap().level, DataLevel::None);
    ws.ingest_rows(
        "metrics",
        &[json!({"ts": "2026-10-01", "metric": "visitors", "value": 10})],
        "m",
    )
    .unwrap();
    assert_eq!(ws.coverage().unwrap().level, DataLevel::Aggregates);
    ws.ingest_rows("events", &[json!({"event_id": "e1", "session_id": "s1", "ts": "2026-10-01 10:00:00", "name": "page_view"})], "e")
        .unwrap();
    assert_eq!(ws.coverage().unwrap().level, DataLevel::Behavioral);
    ws.ingest_rows("conversions", &[json!({"conversion_id": "o1", "session_id": "s1", "ts": "2026-10-01 10:05:00", "value": 50})], "c")
        .unwrap();
    assert_eq!(ws.coverage().unwrap().level, DataLevel::Commerce);
    ws.ingest_rows(
        "feedback",
        &[json!({"feedback_id": "f1", "ts": "2026-10-02", "score": 4, "text": "ok"})],
        "f",
    )
    .unwrap();
    let cov = ws.coverage().unwrap();
    assert_eq!(cov.level, DataLevel::Full);
    let ev = &cov.tables["events"];
    assert_eq!(ev.rows, 1);
    assert_eq!(ev.sources, vec!["e".to_string()]);
    assert!(ev.columns.contains(&"name".to_string()) && !ev.columns.contains(&"url".to_string()));
    assert!(ev.min_ts.is_some());
    // finalize derives sessions from events
    ws.finalize(&FeatureSpec::default()).unwrap();
    let cov = ws.coverage().unwrap();
    assert_eq!(cov.tables["sessions"].rows, 1);
    assert!(
        cov.tables["sessions"]
            .sources
            .contains(&"derived:events".to_string())
    );
    assert_eq!(
        cell(&ws, "SELECT converted FROM session_features"),
        json!(true)
    );
}

#[test]
fn read_only_guard_and_caps() {
    let ws = DataWorkspace::in_memory().unwrap();
    for bad in [
        "DROP TABLE sessions",
        "DELETE FROM events",
        "SELECT * FROM read_csv('/etc/passwd')",
        "SELECT 1; SELECT 2",
        "ATTACH 'x.db'",
    ] {
        assert!(ws.query(bad, 10).is_err(), "{bad}");
    }
    assert_eq!(ws.count_rows("sessions"), 0);
    let r = ws
        .query("SELECT * FROM range(1000) t(i) ORDER BY i", 25)
        .unwrap();
    assert_eq!(r.row_count, 25);
    assert!(r.truncated);
    assert_eq!(r.rows[24][0], json!(24));
    assert!(ws.query("DESCRIBE sessions", 100).unwrap().row_count >= 20);
    assert!(
        ws.query("PRAGMA table_info('events')", 100)
            .unwrap()
            .row_count
            >= 10
    );
    assert!(ws.query("SUMMARIZE events", 100).is_ok());
}

trait CountRows {
    fn count_rows(&self, t: &str) -> u64;
}
impl CountRows for DataWorkspace {
    fn count_rows(&self, t: &str) -> u64 {
        self.query(&format!("SELECT count(*) FROM {t}"), 1)
            .unwrap()
            .rows[0][0]
            .as_u64()
            .unwrap()
    }
}

fn tiny_funnel_ws() -> DataWorkspace {
    let ws = DataWorkspace::in_memory().unwrap();
    let sessions: Vec<Value> = [("s1", "mobile"), ("s2", "desktop"), ("s3", "mobile"), ("s4", "mobile"), ("s5", "desktop")]
        .iter()
        .map(|(s, d)| json!({"session_id": s, "visitor_id": format!("v-{s}"), "started_at": "2026-10-01 10:00:00", "device": d}))
        .collect();
    ws.ingest_rows("sessions", &sessions, "fx").unwrap();
    let ev = |s: &str, step: &str, min: u32| {
        json!({"event_id": format!("{s}-{step}"), "session_id": s, "ts": format!("2026-10-01 10:{min:02}:00"),
               "name": "checkout_step_viewed", "step": step})
    };
    let events = vec![
        ev("s1", "cart", 1),
        ev("s1", "shipping", 2),
        ev("s1", "payment", 3),
        ev("s2", "cart", 1),
        ev("s2", "shipping", 2),
        ev("s3", "cart", 1),
        ev("s4", "shipping", 1),
        ev("s5", "payment", 1),
        ev("s5", "cart", 2),
        ev("s5", "shipping", 3),
    ];
    ws.ingest_rows("events", &events, "fx").unwrap();
    ws.ingest_rows(
        "conversions",
        &[json!({"conversion_id": "o1", "session_id": "s1", "ts": "2026-10-01 10:04:00", "value": 80, "status": "paid"})],
        "fx",
    )
    .unwrap();
    ws.finalize(&FeatureSpec {
        step_order: vec!["cart".into(), "shipping".into(), "payment".into()],
        ..Default::default()
    })
    .unwrap();
    ws
}

fn step(key: &str) -> FunnelStep {
    FunnelStep {
        key: key.into(),
        label: key.into(),
        events: vec![],
        steps: vec![key.into()],
        path_regex: None,
        from_conversions: false,
    }
}

#[test]
fn funnel_numbers_on_tiny_fixture() {
    let ws = tiny_funnel_ws();
    let mut conv = step("order");
    conv.steps.clear();
    conv.from_conversions = true;
    let def = FunnelDef {
        id: "checkout".into(),
        label: "Checkout".into(),
        unit: "session".into(),
        steps: vec![step("cart"), step("shipping"), step("payment"), conv],
    };
    let r = run_funnel(&ws, &def, None).unwrap();
    let counts: Vec<u64> = r.steps.iter().map(|s| s.count).collect();
    // s4 never reached cart; s5 hit payment before shipping (ordered funnel)
    assert_eq!(counts, vec![4, 3, 1, 1]);
    assert!((r.steps[1].step_conversion.unwrap() - 0.75).abs() < 1e-12);
    assert_eq!(r.steps[2].drop_off_count, 2);
    assert!((r.overall_conversion.unwrap() - 0.25).abs() < 1e-12);
    let mobile = run_funnel(&ws, &def, Some("device = 'mobile'")).unwrap();
    assert_eq!(
        mobile.steps.iter().map(|s| s.count).collect::<Vec<_>>(),
        vec![2, 1, 1, 1]
    );
    let by = run_funnel_by(&ws, &def, None, "device", 5).unwrap();
    let desktop = by.groups.iter().find(|g| g.value == "desktop").unwrap();
    assert_eq!(
        desktop
            .result
            .steps
            .iter()
            .map(|s| s.count)
            .collect::<Vec<_>>(),
        vec![2, 2, 0, 0]
    );
    assert!(by.to_text().contains("desktop"));
    // session_features step index
    assert_eq!(
        ws.query(
            "SELECT max_step_index FROM session_features WHERE session_id = 's1'",
            1
        )
        .unwrap()
        .rows[0][0],
        json!(3)
    );
    assert!(run_funnel(&ws, &def, Some("1; DROP TABLE sessions")).is_err());
}

/// One session per status: `paid`, `pending`, `cancelled` and none. Every session reaches `cart`.
fn status_ws(converted_statuses: &[&str]) -> DataWorkspace {
    let ws = DataWorkspace::in_memory().unwrap();
    let ids = ["s_paid", "s_pending", "s_cancelled", "s_none"];
    let sessions: Vec<Value> = ids
        .iter()
        .map(|s| json!({"session_id": s, "started_at": "2026-10-01 10:00:00"}))
        .collect();
    ws.ingest_rows("sessions", &sessions, "fx").unwrap();
    let events: Vec<Value> = ids
        .iter()
        .map(|s| json!({"event_id": format!("{s}-cart"), "session_id": s, "ts": "2026-10-01 10:01:00", "name": "checkout_step_viewed", "step": "cart"}))
        .collect();
    ws.ingest_rows("events", &events, "fx").unwrap();
    let conv = |id: &str, s: &str, value: u32, status: Option<&str>| {
        let mut c = json!({"conversion_id": id, "session_id": s, "ts": "2026-10-01 10:05:00", "value": value});
        if let Some(st) = status {
            c["status"] = json!(st);
        }
        c
    };
    ws.ingest_rows(
        "conversions",
        &[
            conv("o1", "s_paid", 100, Some("paid")),
            conv("o2", "s_pending", 50, Some("pending")),
            conv("o3", "s_cancelled", 70, Some("cancelled")),
            conv("o4", "s_none", 30, None),
        ],
        "fx",
    )
    .unwrap();
    ws.finalize(&FeatureSpec {
        step_order: vec!["cart".into()],
        converted_statuses: converted_statuses.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    })
    .unwrap();
    ws
}

fn converted_sessions(ws: &DataWorkspace) -> Vec<String> {
    ws.query(
        "SELECT session_id FROM session_features WHERE converted ORDER BY session_id",
        10,
    )
    .unwrap()
    .rows
    .iter()
    .map(|r| r[0].as_str().unwrap().to_string())
    .collect()
}

#[test]
fn converted_statuses_decide_what_counts_as_converted() {
    let mut order = step("order");
    order.steps.clear();
    order.from_conversions = true;
    let def = FunnelDef {
        id: "checkout".into(),
        label: "Checkout".into(),
        unit: "session".into(),
        steps: vec![step("cart"), order],
    };
    let counts = |ws: &DataWorkspace| -> Vec<u64> {
        run_funnel(ws, &def, None)
            .unwrap()
            .steps
            .iter()
            .map(|s| s.count)
            .collect()
    };

    // default: everything except cancelled, pending and a missing status included
    let ws = status_ws(&[]);
    assert_eq!(converted_sessions(&ws), ["s_none", "s_paid", "s_pending"]);
    assert_eq!(
        cell(&ws, "SELECT sum(revenue) FROM session_features"),
        json!(180.0)
    );
    assert_eq!(
        cell(&ws, "SELECT sum(conversions) FROM session_features"),
        json!(3)
    );
    assert_eq!(
        cell(&ws, "SELECT count(*) FROM sessions WHERE converted"),
        json!(3)
    );
    assert_eq!(counts(&ws), [4, 3]);
    assert!(ws.converted_statuses().is_empty());

    // paid only: pending stops counting; a conversion without a status still counts
    let ws = status_ws(&[" Paid "]);
    assert_eq!(ws.converted_statuses(), ["paid"]);
    assert_eq!(converted_sessions(&ws), ["s_none", "s_paid"]);
    assert_eq!(
        cell(&ws, "SELECT sum(revenue) FROM session_features"),
        json!(130.0)
    );
    assert_eq!(
        cell(&ws, "SELECT sum(conversions) FROM session_features"),
        json!(2)
    );
    assert_eq!(
        cell(&ws, "SELECT count(*) FROM sessions WHERE converted"),
        json!(2)
    );
    assert_eq!(counts(&ws), [4, 2]);
}

#[test]
fn explicit_statuses_override_conversion_flags_the_session_source_supplied() {
    // a session source (PostHog-style) marks both sessions converted from purchase events;
    // the orders say one is paid and the other pending
    let build = |statuses: &[&str]| {
        let ws = DataWorkspace::in_memory().unwrap();
        let sessions = [("s_paid", 100), ("s_pending", 50), ("s_no_orders", 70)]
            .iter()
            .map(|(s, rev)| json!({"session_id": s, "started_at": "2026-10-01 10:00:00", "converted": true, "revenue": rev}))
            .collect::<Vec<_>>();
        ws.ingest_rows("sessions", &sessions, "posthog").unwrap();
        ws.ingest_rows(
            "conversions",
            &[
                json!({"conversion_id": "o1", "session_id": "s_paid", "ts": "2026-10-01 10:05:00", "value": 100, "status": "paid"}),
                json!({"conversion_id": "o2", "session_id": "s_pending", "ts": "2026-10-01 10:05:00", "value": 50, "status": "pending"}),
            ],
            "orders",
        )
        .unwrap();
        ws.finalize(&FeatureSpec {
            converted_statuses: statuses.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        })
        .unwrap();
        ws
    };
    // default: the source's flags stand, as before
    let ws = build(&[]);
    assert_eq!(
        converted_sessions(&ws),
        ["s_no_orders", "s_paid", "s_pending"]
    );
    // paid only: the orders decide for sessions that have orders; the others keep the source's flags
    let ws = build(&["paid"]);
    assert_eq!(converted_sessions(&ws), ["s_no_orders", "s_paid"]);
    assert_eq!(
        cell(
            &ws,
            "SELECT revenue FROM session_features WHERE session_id = 's_pending'"
        ),
        json!(0.0)
    );
    assert_eq!(
        cell(&ws, "SELECT sum(revenue) FROM session_features"),
        json!(170.0)
    );
}

#[test]
fn finalizing_again_with_other_statuses_starts_from_the_source_values() {
    let ws = DataWorkspace::in_memory().unwrap();
    // s_mixed has a paid and a pending order; s_pending only a pending one; s_source has a pending
    // order but its session source said converted with 40 of revenue
    let sessions = vec![
        json!({"session_id": "s_mixed", "started_at": "2026-10-01 10:00:00"}),
        json!({"session_id": "s_pending", "started_at": "2026-10-01 10:00:00"}),
        json!({"session_id": "s_source", "started_at": "2026-10-01 10:00:00", "converted": true, "revenue": 40}),
    ];
    ws.ingest_rows("sessions", &sessions, "fx").unwrap();
    let conv = |id: &str, s: &str, value: u32, status: &str| json!({"conversion_id": id, "session_id": s, "ts": "2026-10-01 10:05:00", "value": value, "status": status});
    ws.ingest_rows(
        "conversions",
        &[
            conv("o1", "s_mixed", 100, "paid"),
            conv("o2", "s_mixed", 30, "pending"),
            conv("o3", "s_pending", 50, "pending"),
            conv("o4", "s_source", 40, "pending"),
        ],
        "fx",
    )
    .unwrap();
    let finalize = |statuses: &[&str]| {
        ws.finalize(&FeatureSpec {
            converted_statuses: statuses.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        })
        .unwrap();
    };
    let revenue = |s: &str| {
        cell(
            &ws,
            &format!("SELECT revenue FROM session_features WHERE session_id = '{s}'"),
        )
    };

    finalize(&[]);
    let default_sessions = converted_sessions(&ws);
    let default_mixed = revenue("s_mixed");
    assert_eq!(default_sessions, ["s_mixed", "s_pending", "s_source"]);
    assert_eq!(default_mixed, json!(130.0));

    finalize(&["paid"]);
    assert_eq!(converted_sessions(&ws), ["s_mixed"]);
    assert_eq!(revenue("s_mixed"), json!(100.0));

    // back to the default: the same numbers as the first time, source values included
    finalize(&[]);
    assert_eq!(converted_sessions(&ws), default_sessions);
    assert_eq!(revenue("s_mixed"), default_mixed);
    assert_eq!(revenue("s_source"), json!(40.0));
    assert_eq!(
        cell(&ws, "SELECT count(*) FROM sessions WHERE converted"),
        json!(3)
    );
}

#[test]
fn a_reopened_workspace_keeps_its_features_settings() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("workspace.duckdb");
    {
        let ws = DataWorkspace::open(&db).unwrap();
        let fresh = status_ws(&["paid"]);
        // copy the fixture rows into the file-backed workspace
        for table in ["sessions", "events", "conversions"] {
            let rows = fresh
                .query(&format!("SELECT to_json(t) FROM {table} t"), 100)
                .unwrap()
                .rows
                .iter()
                .map(|r| serde_json::from_str::<Value>(r[0].as_str().unwrap()).unwrap())
                .collect::<Vec<_>>();
            ws.ingest_rows(table, &rows, "fx").unwrap();
        }
        ws.finalize(&FeatureSpec {
            step_order: vec!["cart".into()],
            ticket_bands: Some(vec![60.0]),
            converted_statuses: vec!["paid".into()],
            ..Default::default()
        })
        .unwrap();
        assert_eq!(converted_sessions(&ws), ["s_none", "s_paid"]);
    }
    let ws = DataWorkspace::open(&db).unwrap();
    assert!(ws.is_finalized());
    assert_eq!(ws.converted_statuses(), ["paid"]);
    assert_eq!(ws.step_order(), ["cart"]);
    assert_eq!(ws.ticket_edges(), [60.0]);
    assert_eq!(converted_sessions(&ws), ["s_none", "s_paid"]);
    assert_eq!(
        cell(&ws, "SELECT sum(revenue) FROM session_features"),
        json!(130.0)
    );
    // a new workspace still starts unfinalized
    let other = DataWorkspace::open(&dir.path().join("new.duckdb")).unwrap();
    assert!(!other.is_finalized());
    assert!(other.converted_statuses().is_empty());
}

#[test]
fn segment_tree_z_scores() {
    let ws = DataWorkspace::in_memory().unwrap();
    let mut rows = Vec::new();
    for i in 0..2000 {
        let mobile = i < 1000;
        let converted = if mobile { i % 10 == 0 } else { i % 5 == 0 };
        rows.push(json!({
            "session_id": format!("s{i}"), "started_at": "2026-10-01 10:00:00",
            "device": if mobile { "Mobile" } else { "desktop" },
            "visitor_type": if i % 2 == 0 { "new" } else { "returning" },
            "converted": converted, "revenue": if converted { 100.0 } else { 0.0 }
        }));
    }
    ws.ingest_rows("sessions", &rows, "fx").unwrap();
    ws.finalize(&FeatureSpec::default()).unwrap();
    let dims = vec![DimensionDef {
        key: "device".into(),
        label: "Device".into(),
        expr: "device".into(),
        fixed: true,
        order: 1,
        top_n: None,
    }];
    let segs = segment::segment_tree(&ws, &dims, "conversion_rate").unwrap();
    assert_eq!(segs.len(), 2);
    let mobile = segs
        .iter()
        .find(|s| s.id == "device:mobile")
        .expect("normalized device value");
    let expected = stats::two_proportion_z(100, 1000, 200, 1000).z;
    assert!(
        (mobile.z_score.unwrap() - expected).abs() < 1e-3,
        "{:?} vs {expected}",
        mobile.z_score
    );
    assert!(expected < -6.0);
    assert!((mobile.metrics["conversion_rate"] - 0.1).abs() < 1e-12);
    assert!((mobile.deltas_vs_overall["conversion_rate"] + 1.0 / 3.0).abs() < 1e-9);
    assert!((mobile.size.as_ref().unwrap().share - 0.5).abs() < 1e-12);
    // two fixed levels: mobile (|z| ≥ 1) is explored, its children carry path ids
    let dims2 = vec![
        dims[0].clone(),
        DimensionDef {
            key: "visitor_type".into(),
            label: "Visitor".into(),
            expr: "visitor_type".into(),
            fixed: true,
            order: 2,
            top_n: None,
        },
    ];
    let segs = segment::segment_tree_with(
        &ws,
        &dims2,
        &TreeOptions {
            include_free: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        segs.iter()
            .any(|s| s.id == "device:mobile>visitor_type:new")
    );
    // taxonomy rule with macro + labels
    let defs = vec![TaxonomyDef {
        id: "converters".into(),
        taxonomy: Taxonomy::Persona,
        label: "Converters".into(),
        description: String::new(),
        rule: Some("revenue >= p50(revenue) AND converted".into()),
        signals: vec![],
        falsifier: None,
    }];
    let t = segment::taxonomy_segments(&ws, &defs).unwrap();
    assert_eq!(t[0].id, "persona:converters");
    assert_eq!(t[0].size.as_ref().unwrap().count, 300);
    assert_eq!(
        ws.query(
            "SELECT count(*) FROM session_labels WHERE segment_id = 'persona:converters'",
            1
        )
        .unwrap()
        .rows[0][0],
        json!(300)
    );
}

#[test]
fn epoch_timestamps_in_any_unit_land_on_the_same_instant() {
    let dir = tempfile::tempdir().unwrap();
    let csv = dir.path().join("events.csv");
    // 2025-10-01 10:05:00 UTC in seconds, milliseconds, microseconds (GA4) and nanoseconds.
    std::fs::write(
        &csv,
        "event_id,session_id,name,ts\n\
         s,a,view,1759313100\n\
         ms,a,view,1759313100000\n\
         us,a,view,1759313100000000\n\
         ns,a,view,1759313100000000000\n",
    )
    .unwrap();
    let ws = DataWorkspace::in_memory().unwrap();
    ws.ingest_file("events", &csv, FileFormat::Csv, &BTreeMap::new(), "csv")
        .unwrap();
    for id in ["s", "ms", "us", "ns"] {
        assert_eq!(
            cell(
                &ws,
                &format!("SELECT CAST(ts AS VARCHAR) FROM events WHERE event_id = '{id}'")
            ),
            json!("2025-10-01 10:05:00"),
            "{id}"
        );
    }
    // The same values as strings.
    let rows = vec![
        json!({"event_id": "us-str", "session_id": "a", "name": "view", "ts": "1759313100000000"}),
        json!({"event_id": "ns-str", "session_id": "a", "name": "view", "ts": "1759313100000000000"}),
    ];
    ws.ingest_rows("events", &rows, "rows").unwrap();
    for id in ["us-str", "ns-str"] {
        assert_eq!(
            cell(
                &ws,
                &format!("SELECT CAST(ts AS VARCHAR) FROM events WHERE event_id = '{id}'")
            ),
            json!("2025-10-01 10:05:00"),
            "{id}"
        );
    }
}

#[test]
fn a_backwards_columns_mapping_explains_the_direction() {
    let dir = tempfile::tempdir().unwrap();
    let csv = dir.path().join("orders.csv");
    std::fs::write(&csv, "order_id,total\nA1,10\n").unwrap();
    let ws = DataWorkspace::in_memory().unwrap();
    let mut cols = BTreeMap::new();
    cols.insert("order_id".to_string(), "conversion_id".to_string());
    let err = ws
        .ingest_file("conversions", &csv, FileFormat::Csv, &cols, "orders")
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("`order_id` is not a column of `conversions`")
            && err.contains("conversion_id = \"order_id\""),
        "{err}"
    );
}
