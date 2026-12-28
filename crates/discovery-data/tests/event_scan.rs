//! Event scan on a configured funnel: steps from the profile, events without a step, skipped steps.

use std::collections::BTreeMap;
use std::fmt::Write;

use discovery_core::defs::{FunnelDef, FunnelStep};
use discovery_data::scan::{self, ScanOptions};
use discovery_data::{DataWorkspace, FeatureSpec, FileFormat};

/// 400 sessions: half skip `address`; a quarter hit `quote_failed` at shipping (no step on the
/// event) and mostly stop; `promo_seen` and `coupon_rejected` change nothing.
fn workspace() -> (tempfile::TempDir, DataWorkspace) {
    workspace_with(true)
}

/// `workspace()`; without timestamps, the failure events carry their step and `promo_seen` none.
fn workspace_with(timestamps: bool) -> (tempfile::TempDir, DataWorkspace) {
    let dir = tempfile::tempdir().unwrap();
    let (mut sessions, mut events) = (
        String::from("session_id,started_at,device,converted\n"),
        String::from("session_id,ts,name,step\n"),
    );
    for i in 0..400 {
        let sid = format!("s{i:03}");
        let ts = |m: u32| format!("2026-11-01 10:{m:02}:{:02}", i % 60);
        let mut ev = |m: u32, name: &str, step: &str| {
            let (t, step) = match (timestamps, name) {
                (true, _) => (ts(m), step),
                (false, "quote_failed") => (String::new(), "shipping"),
                (false, "coupon_rejected") => (String::new(), "payment"),
                (false, _) => (String::new(), step),
            };
            writeln!(events, "{sid},{t},{name},{step}").unwrap();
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
    let text = r.to_text(30.0, 20, 0);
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

#[test]
fn events_without_a_timestamp_still_reach_steps_and_unplaced_ones_are_reported() {
    let (_dir, ws) = workspace_with(false);
    let r = scan::run(&ws, &funnel(), &ScanOptions::default()).unwrap();
    let reached: BTreeMap<_, _> = r.steps.iter().cloned().collect();
    assert_eq!(reached["address"], 200);
    assert_eq!(reached["shipping"], 400);
    assert_eq!(r.rows.len(), 1);
    assert_eq!(r.rows[0].marks, vec!["quote_failed".to_string()]);
    assert_eq!(r.rows[0].step, "shipping");
    // `promo_seen` has neither a timestamp nor a step: 80 events the scan cannot place.
    assert_eq!(r.unplaced, 80);
    let text = r.to_text(30.0, 20, 0);
    assert!(
        text.contains("80 events or errors in these sessions have no timestamp"),
        "{text}"
    );
}

/// 400 sessions that reach cart and shipping; `marks(i)` are events after the shipping view and
/// `pays(i)` says whether the session reaches payment.
fn shipping_workspace(
    marks: impl Fn(usize) -> Vec<&'static str>,
    pays: impl Fn(usize) -> bool,
) -> (tempfile::TempDir, DataWorkspace) {
    let dir = tempfile::tempdir().unwrap();
    let mut sessions = String::from("session_id,started_at,device,converted\n");
    let mut events = String::from("session_id,ts,name,step\n");
    for i in 0..400 {
        let sid = format!("s{i:03}");
        let ts = |m: u32| format!("2026-11-01 10:{m:02}:{:02}", i % 60);
        writeln!(events, "{sid},{},step_view,cart", ts(0)).unwrap();
        writeln!(events, "{sid},{},step_view,shipping", ts(3)).unwrap();
        for m in marks(i) {
            writeln!(events, "{sid},{},{m},", ts(4)).unwrap();
        }
        if pays(i) {
            writeln!(events, "{sid},{},step_view,payment", ts(5)).unwrap();
        }
        writeln!(sessions, "{sid},{},mobile,{}", ts(0), pays(i)).unwrap();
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

#[test]
fn a_confirmed_row_is_not_hidden_behind_an_untested_one_on_the_same_sessions() {
    // `retry_prompt` on 32 sessions (tested); `card_declined` on 29 of them (too few, with a
    // more negative z). They merge, and the confirmed row carries the numbers.
    let (_dir, ws) = shipping_workspace(
        |i| match i {
            0..29 => vec!["retry_prompt", "card_declined"],
            29..32 => vec!["retry_prompt"],
            _ => vec![],
        },
        |i| i >= 29 && i % 5 != 0,
    );
    let r = scan::run(&ws, &funnel(), &ScanOptions::default()).unwrap();
    assert_eq!(r.rows.len(), 1, "{}", r.to_text(30.0, 20, 0));
    let row = &r.rows[0];
    assert_eq!(
        row.marks,
        vec!["retry_prompt".to_string(), "card_declined".into()]
    );
    assert_eq!((row.status, row.sessions), (scan::Status::Confirmed, 32));
    assert!(r.too_few.is_empty());
}

/// `alpha` ⊂ `beta` and `beta` ~ `gamma` share ≥ 90% both ways; `alpha` and `gamma` do not.
fn chained_workspace() -> (tempfile::TempDir, DataWorkspace) {
    shipping_workspace(
        |i| {
            let mut m = vec![];
            if i < 95 {
                m.push("alpha_error");
            }
            if i < 100 {
                m.push("beta_error");
            }
            if (8..108).contains(&i) {
                m.push("gamma_error");
            }
            m
        },
        |i| i >= 108 && i % 5 != 0,
    )
}

#[test]
fn rows_merge_only_when_every_member_shares_the_sessions() {
    let (_dir, ws) = chained_workspace();
    let r = scan::run(&ws, &funnel(), &ScanOptions::default()).unwrap();
    let names: Vec<Vec<String>> = r.rows.iter().map(|r| r.marks.clone()).collect();
    assert_eq!(r.rows.len(), 2, "{names:?}");
    assert!(names.iter().all(|m| m.len() <= 2), "{names:?}");
}

#[test]
fn lists_past_top_are_read_with_offset() {
    let (_dir, ws) = chained_workspace();
    let r = scan::run(&ws, &funnel(), &ScanOptions::default()).unwrap();
    let rows = |t: &str| -> Vec<String> {
        t.lines()
            .filter(|l| l.starts_with("confirmed |"))
            .map(String::from)
            .collect()
    };
    let first = r.to_text(30.0, 1, 0);
    assert!(
        first.contains("Rows 1–1 of each list shown (2 flagged"),
        "{first}"
    );
    assert!(first.contains("offset 1 for the next ones"), "{first}");
    let second = r.to_text(30.0, 1, 1);
    assert!(!second.contains("for the next ones"), "{second}");
    let (a, b) = (rows(&first), rows(&second));
    assert_eq!((a.len(), b.len()), (1, 1), "{first}\n{second}");
    assert_ne!(a, b);
    // An offset past every list (even the largest) shows no rows and does not overflow.
    let past = r.to_text(30.0, 20, usize::MAX);
    assert!(rows(&past).is_empty(), "{past}");
}

#[test]
fn a_step_value_shared_by_two_funnel_steps_is_placed_by_time() {
    // Shipping and payment both carry `step = checkout` and differ by event name. A quarter of the
    // sessions get `card_declined` (step `checkout`) after the payment view and never convert.
    let dir = tempfile::tempdir().unwrap();
    let mut sessions = String::from("session_id,started_at,device,converted\n");
    let mut events = String::from("session_id,ts,name,step\n");
    for i in 0..400 {
        let sid = format!("s{i:03}");
        let ts = |m: u32| format!("2026-11-01 10:{m:02}:{:02}", i % 60);
        writeln!(events, "{sid},{},step_view,cart", ts(0)).unwrap();
        writeln!(events, "{sid},{},shipping_view,checkout", ts(3)).unwrap();
        writeln!(events, "{sid},{},payment_view,checkout", ts(5)).unwrap();
        let declined = i % 4 == 1;
        if declined {
            writeln!(events, "{sid},{},card_declined,checkout", ts(6)).unwrap();
        }
        let converted = !declined && i % 5 != 0;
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
    let step = |key: &str, event: &str, step: &str| FunnelStep {
        key: key.into(),
        label: key.into(),
        events: vec![event.into()],
        steps: vec![step.into()],
        path_regex: None,
        from_conversions: false,
    };
    let def = FunnelDef {
        id: "checkout".into(),
        label: "Checkout".into(),
        unit: "session".into(),
        steps: vec![
            step("cart", "step_view", "cart"),
            step("shipping", "shipping_view", "checkout"),
            step("payment", "payment_view", "checkout"),
        ],
    };
    let r = scan::run(&ws, &def, &ScanOptions::default()).unwrap();
    let declined: Vec<_> = r
        .rows
        .iter()
        .filter(|r| r.marks.iter().any(|m| m == "card_declined"))
        .collect();
    assert_eq!(declined.len(), 1, "{}", r.to_text(30.0, 20, 0));
    assert_eq!(declined[0].step, "payment");
    assert_eq!(declined[0].status, scan::Status::Confirmed);
}
