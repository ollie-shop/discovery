//! Event scan on a configured funnel: steps from the profile, events without a step, skipped steps.

use std::collections::BTreeMap;
use std::fmt::Write;

use discovery_core::defs::{FunnelDef, FunnelStep};
use discovery_data::scan::{self, ScanOptions};
use discovery_data::{DataWorkspace, FeatureSpec, FileFormat};

/// 400 sessions: half skip `address`; a quarter hit `quote_failed` at shipping (no step on the
/// event) and mostly stop; `promo_seen` and `coupon_rejected` change nothing.
fn workspace() -> (tempfile::TempDir, DataWorkspace) {
    let dir = tempfile::tempdir().unwrap();
    let (mut sessions, mut events) = (
        String::from("session_id,started_at,device,converted\n"),
        String::from("session_id,ts,name,step\n"),
    );
    for i in 0..400 {
        let sid = format!("s{i:03}");
        let ts = |m: u32| format!("2026-11-01 10:{m:02}:{:02}", i % 60);
        let mut ev = |m: u32, name: &str, step: &str| {
            writeln!(events, "{sid},{},{name},{step}", ts(m)).unwrap();
        };
        ev(0, "step_view", "cart");
        if i % 5 == 0 {
            ev(1, "promo_seen", "");
        }
        if i % 2 == 0 {
            ev(2, "step_view", "address");
        }
        ev(3, "step_view", "shipping");
        let failed = i % 4 == 1;
        if failed {
            ev(4, "quote_failed", "");
        }
        let pays = if failed { i % 10 < 2 } else { i % 4 != 3 };
        let mut converted = false;
        if pays {
            ev(5, "step_view", "payment");
            if i % 6 == 0 {
                ev(6, "coupon_rejected", "");
            }
            converted = i % 5 != 4;
        }
        writeln!(sessions, "{sid},{},mobile,{converted}", ts(0)).unwrap();
    }
    let ws = DataWorkspace::in_memory().unwrap();
    for (table, body) in [("sessions", &sessions), ("events", &events)] {
        let path = dir.path().join(format!("{table}.csv"));
        std::fs::write(&path, body).unwrap();
        ws.ingest_file(table, &path, FileFormat::Csv, &BTreeMap::new(), "test")
            .unwrap();
    }
    ws.finalize(&FeatureSpec::default()).unwrap();
    (dir, ws)
}

fn funnel() -> FunnelDef {
    let step = |key: &str| FunnelStep {
        key: key.into(),
        label: key.into(),
        events: vec!["step_view".into()],
        steps: vec![key.into()],
        path_regex: None,
        from_conversions: false,
    };
    FunnelDef {
        id: "checkout".into(),
        label: "Checkout".into(),
        unit: "session".into(),
        steps: ["cart", "address", "shipping", "payment"]
            .into_iter()
            .map(step)
            .collect(),
    }
}

#[test]
fn steps_come_from_the_funnel_and_events_take_the_last_step_viewed() {
    let (_dir, ws) = workspace();
    let r = scan::run(&ws, &funnel(), &ScanOptions::default()).unwrap();
    let reached: BTreeMap<_, _> = r.steps.iter().cloned().collect();
    // Sessions that skipped `address` still count at shipping.
    assert_eq!(reached["address"], 200);
    assert_eq!(reached["shipping"], 400);
    let text = r.to_text(30.0, 20);
    let rows: Vec<&str> = text
        .lines()
        .filter(|l| l.starts_with("confirmed |") || l.starts_with("candidate |"))
        .collect();
    assert_eq!(rows.len(), 1, "{text}");
    assert!(
        rows[0].starts_with("confirmed | shipping") && rows[0].contains("quote_failed"),
        "{text}"
    );
    assert!(!text.contains("promo_seen"), "{text}");
    assert!(
        text.contains("- coupon_rejected @payment: "),
        "cleared failure-like line: {text}"
    );
}
