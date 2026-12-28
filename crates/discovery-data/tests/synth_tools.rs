//! Synthetic dataset → planted issues detectable through the data tools; k-means determinism.

mod common;

use std::sync::Arc;

use discovery_core::target::TargetContext;
use discovery_data::segment::cohort_stats;
use discovery_data::synth::{self, SynthSpec};
use discovery_data::{
    DataToolsConfig, DataWorkspace, DateRange, FeatureSpec, SourceContext, data_tools, ingest_all,
    segment, stats,
};
use serde_json::json;

async fn synth_ws(sessions: usize) -> (tempfile::TempDir, Arc<DataWorkspace>) {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let spec = SynthSpec {
        sessions,
        ..SynthSpec::default()
    };
    let summary = synth::generate(spec, &data).unwrap();
    assert_eq!(summary.sessions, sessions);
    let ws = DataWorkspace::in_memory().unwrap();
    let target = TargetContext::from_input("http://localhost:8080");
    let ctx = SourceContext {
        target: &target,
        range: DateRange::parse("2026-10-01..2026-10-30").unwrap(),
        mcp: None,
        cache_dir: dir.path().join("cache"),
        settings: json!({"base_dir": dir.path().to_string_lossy()}),
    };
    let out = ingest_all(&[json!({"type": "files", "dir": "data"})], &ctx, &ws).await;
    assert!(out[0].ok(), "{:?}", out[0]);
    assert_eq!(out[0].tables["sessions"], sessions as u64);
    ws.finalize(&FeatureSpec {
        ticket_bands: Some(vec![100.0, 300.0, 600.0, 1500.0]),
        ..Default::default()
    })
    .unwrap();
    (dir, Arc::new(ws))
}

#[test]
fn synth_is_deterministic() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let spec = SynthSpec {
        sessions: 300,
        ..SynthSpec::default()
    };
    synth::generate(spec, a.path()).unwrap();
    synth::generate(spec, b.path()).unwrap();
    for f in [
        "sessions.csv",
        "events.csv",
        "conversions.csv",
        "conversion_items.csv",
        "errors.csv",
    ] {
        assert_eq!(
            std::fs::read(a.path().join(f)).unwrap(),
            std::fs::read(b.path().join(f)).unwrap(),
            "{f}"
        );
    }
}

#[tokio::test]
async fn planted_issues_detectable_via_tools() {
    let (dir, ws) = synth_ws(6000).await;
    let cfg = DataToolsConfig {
        currency: Some("USD".into()),
        ..Default::default()
    };
    let tools = data_tools(ws.clone(), cfg);
    assert_eq!(tools.len(), 11);
    assert!(
        tools
            .iter()
            .all(|t| t.spec().read_only && t.spec().category == "data")
    );
    let ctx = common::tool_ctx(dir.path());

    let cat = common::call(&tools, &ctx, "data_catalog", json!({})).await;
    let cat_text = cat.text_content();
    assert!(cat_text.contains("commerce"), "{cat_text}");
    assert!(
        cat_text.contains("cart > identification > shipping > payment > confirmation"),
        "{cat_text}"
    );

    // ---- planted #1: login wall for returning visitors on mobile at identification
    let f = common::call(
        &tools,
        &ctx,
        "data_funnel",
        json!({"segment_filter": "visitor_type = 'returning'", "breakdown": "device"}),
    )
    .await;
    assert!(
        f.text_content().contains("→identification"),
        "{}",
        f.text_content()
    );
    let a = cohort_stats(
        &ws,
        "visitor_type = 'returning' AND device = 'mobile' AND max_step_index >= 2",
        Some("max_step_index > 2 OR converted"),
    )
    .unwrap();
    let b = cohort_stats(
        &ws,
        "visitor_type = 'returning' AND device = 'desktop' AND max_step_index >= 2",
        Some("max_step_index > 2 OR converted"),
    )
    .unwrap();
    let (ra, rb) = (
        a.successes as f64 / a.units as f64,
        b.successes as f64 / b.units as f64,
    );
    assert!(
        ra < 0.55 && rb > 0.8,
        "identification pass: returning mobile {ra:.3} vs desktop {rb:.3}"
    );
    let cmp = common::call(
        &tools,
        &ctx,
        "data_compare",
        json!({"a": "visitor_type = 'returning' AND device = 'mobile'", "b": "visitor_type = 'returning' AND device = 'desktop'",
               "kpi": "pass:identification", "label_a": "returning mobile", "label_b": "returning desktop",
               "record_as_evidence": true, "summary": "identification pass rate, returning mobile vs desktop"}),
    )
    .await;
    assert!(
        cmp.summary.contains("significant") && !cmp.summary.contains("not significant"),
        "{}",
        cmp.summary
    );
    assert!(cmp.summary.contains("E-001"), "{}", cmp.summary);
    assert_eq!(ctx.run.blackboard.snapshot().evidence.len(), 1);

    // ---- planted #4: Safari JS error breaks continue-to-payment at shipping
    let q = common::call(
        &tools,
        &ctx,
        "data_query",
        json!({"sql": "SELECT sf.browser, count(DISTINCT e.session_id) AS sessions FROM errors e JOIN session_features sf USING (session_id) \
                       WHERE e.kind = 'js' AND e.code = 'TypeError_continue_btn' GROUP BY 1 ORDER BY 2 DESC",
               "record_as_evidence": true, "summary": "TypeError_continue_btn sessions by browser"}),
    )
    .await;
    let qt = q.text_content();
    assert!(qt.contains("Safari") && !qt.contains("Chrome"), "{qt}");
    let safari_reach = cohort_stats(&ws, "browser = 'Safari' AND max_step_index >= 3", None)
        .unwrap()
        .units as f64;
    let bugged = cohort_stats(
        &ws,
        "browser = 'Safari' AND list_contains(error_codes, 'TypeError_continue_btn')",
        None,
    )
    .unwrap()
    .units as f64;
    let share = bugged / safari_reach;
    assert!(
        (0.5..0.7).contains(&share),
        "bug share among Safari sessions reaching shipping: {share:.3}"
    );
    let s = cohort_stats(
        &ws,
        "browser = 'Safari' AND max_step_index >= 3",
        Some("max_step_index > 3 OR converted"),
    )
    .unwrap();
    let o = cohort_stats(
        &ws,
        "browser <> 'Safari' AND max_step_index >= 3",
        Some("max_step_index > 3 OR converted"),
    )
    .unwrap();
    let t = stats::two_proportion_z(s.successes, s.units, o.successes, o.units);
    assert!(t.z < -10.0, "Safari shipping pass z {}", t.z);
    let tree = common::call(
        &tools,
        &ctx,
        "data_segment_tree",
        json!({"kpi": "pass:shipping", "levels": ["browser"]}),
    )
    .await;
    assert!(
        tree.text_content().contains("browser:Safari"),
        "{}",
        tree.text_content()
    );

    // ---- planted #3 and #5 are visible too
    let coupon = cohort_stats(
        &ws,
        "list_contains(event_names, 'coupon_error')",
        Some("converted"),
    )
    .unwrap();
    let no_coupon = cohort_stats(
        &ws,
        "max_step_index >= 4 AND NOT has_coupon",
        Some("converted"),
    )
    .unwrap();
    assert!(
        (coupon.successes as f64 / coupon.units as f64)
            < (no_coupon.successes as f64 / no_coupon.units as f64) * 0.7
    );
    let high = cohort_stats(
        &ws,
        "max_step_index >= 4 AND cart_value > 1500",
        Some("converted"),
    )
    .unwrap();
    assert!(
        (high.successes as f64 / high.units as f64) < 0.55,
        "high ticket pass {:?}",
        high
    );

    // ---- smoke the remaining tools
    let segs = common::call(
        &tools,
        &ctx,
        "data_segments",
        json!({"rules": [{"id": "pickup", "taxonomy": "flow", "label": "Pickup intent", "rule": "list_contains(event_names, 'pickup_selected')"}]}),
    )
    .await;
    assert!(segs.text_content().contains("flow:pickup"));
    let cl = common::call(&tools, &ctx, "data_clusters", json!({"k": 4})).await;
    assert!(cl.text_content().contains("cluster:4"));
    let ss = common::call(
        &tools,
        &ctx,
        "data_sample_size",
        json!({"cohort": "device = 'mobile'", "mde": 0.1}),
    )
    .await;
    assert!(
        ss.text_content().contains("units per arm"),
        "{}",
        ss.text_content()
    );
    let ts = common::call(
        &tools,
        &ctx,
        "data_timeseries",
        json!({"metric": "conversion_rate"}),
    )
    .await;
    assert!(ts.text_content().contains("2026-10-01"));
    let es = common::call(
        &tools,
        &ctx,
        "data_timeseries",
        json!({"metric": "error:TypeError_continue_btn", "granularity": "week"}),
    )
    .await;
    assert!(es.summary.contains("weeks"));
    let sp = common::call(&tools, &ctx, "data_shopper_profiles", json!({"n": 5})).await;
    let spt = sp.text_content();
    let json_part = spt
        .split("profiles (ShopperProfile JSON):\n")
        .nth(1)
        .unwrap()
        .trim();
    let profiles: Vec<discovery_core::defs::ShopperProfile> =
        serde_json::from_str(json_part).unwrap();
    assert_eq!(profiles.len(), 5);
    assert!(profiles.iter().any(|p| p.device == "mobile"));
    // guard surfaces as a tool error
    let bad = tools
        .iter()
        .find(|t| t.spec().name == "data_query")
        .unwrap()
        .call(&ctx, json!({"sql": "DROP TABLE sessions"}))
        .await;
    assert!(bad.is_err());
}

#[tokio::test]
async fn kmeans_clusters_are_deterministic() {
    let (_dir, ws) = synth_ws(1500).await;
    let a = segment::clusters(&ws, 4, 7).unwrap();
    let la = ws.query("SELECT session_id, segment_id FROM session_labels WHERE segment_id LIKE 'cluster:%' ORDER BY 1", 2000).unwrap();
    let b = segment::clusters(&ws, 4, 7).unwrap();
    let lb = ws.query("SELECT session_id, segment_id FROM session_labels WHERE segment_id LIKE 'cluster:%' ORDER BY 1", 2000).unwrap();
    assert_eq!(a, b);
    assert_eq!(la.rows, lb.rows);
    assert_eq!(la.row_count, 1500);
    let sizes: Vec<u64> = a.iter().map(|s| s.size.as_ref().unwrap().count).collect();
    assert!(
        sizes.windows(2).all(|w| w[0] >= w[1]),
        "clusters ordered by size: {sizes:?}"
    );
    assert!(a.iter().all(|s| s.label.starts_with('C')));
}

/// The bundled `generic` + `commerce` profiles must run unchanged on the synthetic dataset.
#[tokio::test]
async fn commerce_profile_rules_run_on_synth() {
    use discovery_core::defs::{DimensionDef, FunnelDef, TaxonomyDef};
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../discovery-profile/profiles");
    let load = |p: &str| -> serde_json::Value {
        let text = std::fs::read_to_string(root.join(p)).unwrap_or_else(|e| panic!("{p}: {e}"));
        serde_json::to_value(toml::from_str::<toml::Value>(&text).unwrap()).unwrap()
    };
    if !root.join("commerce/taxonomies/funnels.toml").exists() {
        eprintln!("profiles not present; skipping");
        return;
    }
    let (_dir, ws) = synth_ws(2000).await;
    let mut dims: Vec<DimensionDef> =
        serde_json::from_value(load("generic/taxonomies/dimensions.toml")["dimensions"].clone())
            .unwrap();
    dims.extend(
        serde_json::from_value::<Vec<DimensionDef>>(
            load("commerce/taxonomies/dimensions.toml")["dimensions"].clone(),
        )
        .unwrap(),
    );
    let segs = segment::segment_tree(&ws, &dims, "conversion_rate").unwrap();
    assert!(
        segs.iter().any(|s| s.id.starts_with("device:mobile")),
        "{:?}",
        segs.iter().map(|s| &s.id).collect::<Vec<_>>()
    );
    assert!(segs.iter().any(|s| s.id == "has_coupon:coupon"));
    let mut taxa = Vec::new();
    for (file, key, kind) in [
        ("commerce/taxonomies/flows.toml", "flows", "flow"),
        ("commerce/taxonomies/personas.toml", "personas", "persona"),
    ] {
        for mut v in load(file)[key].as_array().unwrap().clone() {
            v["taxonomy"] = json!(kind);
            taxa.push(serde_json::from_value::<TaxonomyDef>(v).unwrap());
        }
    }
    let t = segment::taxonomy_segments(&ws, &taxa).unwrap();
    let size = |id: &str| {
        t.iter()
            .find(|s| s.id == id)
            .and_then(|s| s.size.as_ref())
            .map(|z| z.count)
            .unwrap_or(0)
    };
    for id in [
        "flow:pickup",
        "flow:delivery",
        "flow:single_item",
        "flow:multi_item",
        "flow:high_value_cart",
        "flow:high_value_item",
        "persona:new_visitor",
        "persona:returning_customer",
        "persona:promo_hunter",
        "persona:high_value_buyer",
    ] {
        assert!(size(id) > 0, "{id} matched no session");
    }
    let funnels: Vec<FunnelDef> =
        serde_json::from_value(load("commerce/taxonomies/funnels.toml")["funnels"].clone())
            .unwrap();
    for f in &funnels {
        let r = discovery_data::run_funnel(&ws, f, None).unwrap();
        let counts: Vec<u64> = r.steps.iter().map(|s| s.count).collect();
        assert_eq!(counts[0], 2000, "{}: {counts:?}", f.id);
        assert!(
            counts.windows(2).all(|w| w[0] >= w[1]) && *counts.last().unwrap() > 0,
            "{}: {counts:?}",
            f.id
        );
    }
    let checkout = discovery_data::run_funnel(&ws, &funnels[0], None).unwrap();
    let ga4 = discovery_data::run_funnel(&ws, &funnels[1], None).unwrap();
    assert_eq!(
        checkout.steps.last().unwrap().count,
        ga4.steps.last().unwrap().count,
        "orders = purchase events"
    );
}

#[tokio::test]
async fn event_scan_finds_the_planted_issues_without_a_model() {
    let (dir, ws) = synth_ws(6000).await;
    let tools = data_tools(ws.clone(), DataToolsConfig::default());
    let ctx = common::tool_ctx(dir.path());
    let text = common::call(&tools, &ctx, "data_event_scan", json!({}))
        .await
        .text_content();
    let rows: Vec<&str> = text
        .lines()
        .filter(|l| l.starts_with("confirmed |") || l.starts_with("candidate |"))
        .collect();
    let confirmed = |rows: &[&str], step: &str, mark: &str| {
        rows.iter()
            .any(|l| l.starts_with("confirmed") && l.contains(step) && l.contains(mark))
    };
    // The Safari TypeError ranks first, as one mechanism under its three names.
    assert!(
        rows[0].contains("shipping") && rows[0].contains("error:TypeError_continue_btn (+2)"),
        "{text}"
    );
    assert!(
        text.contains(
            "- error:TypeError_continue_btn = continue_to_payment_clicked = js_error:TypeError_continue_btn"
        ),
        "{text}"
    );
    assert!(
        confirmed(&rows, "identification", "login_prompt_shown"),
        "{text}"
    );
    assert!(
        confirmed(&rows, "payment", "error:COUPON_INVALID"),
        "{text}"
    );
    assert!(
        confirmed(&rows, "payment", "antifraud_verification_shown"),
        "{text}"
    );
    // A failure-like code that costs nothing is cleared, not flagged.
    assert!(
        text.contains("- error:ZIP_INVALID = form_error:ZIP_INVALID @shipping"),
        "{text}"
    );
    assert!(!rows.iter().any(|l| l.contains("ZIP_INVALID")), "{text}");

    // By device, the login wall is a mobile loss only.
    let by = common::call(
        &tools,
        &ctx,
        "data_event_scan",
        json!({"by": "device", "top": 60}),
    )
    .await
    .text_content();
    let by_rows: Vec<&str> = by
        .lines()
        .filter(|l| l.starts_with("confirmed |"))
        .collect();
    assert!(
        confirmed(&by_rows, "| mobile ", "login_prompt_shown"),
        "{by}"
    );
    assert!(
        !confirmed(&by_rows, "| desktop ", "login_prompt_shown"),
        "{by}"
    );
}

#[tokio::test]
async fn event_scan_scales_a_date_filter_to_its_own_days() {
    let (dir, ws) = synth_ws(6000).await;
    let tools = data_tools(ws.clone(), DataToolsConfig::default());
    let ctx = common::tool_ctx(dir.path());
    // Lost conv/month of the Safari error row: the table's last column.
    let monthly = |t: &str| -> f64 {
        let row = t
            .lines()
            .find(|l| l.starts_with("confirmed |") && l.contains("TypeError_continue_btn"))
            .unwrap_or_else(|| panic!("{t}"));
        row.trim_end_matches('|')
            .rsplit('|')
            .next()
            .unwrap()
            .trim()
            .parse()
            .unwrap()
    };
    let all = common::call(&tools, &ctx, "data_event_scan", json!({}))
        .await
        .text_content();
    let half = common::call(
        &tools,
        &ctx,
        "data_event_scan",
        json!({"filter": "day < DATE '2026-10-16'"}),
    )
    .await
    .text_content();
    let (all, half) = (monthly(&all), monthly(&half));
    // Half the window at the same rate loses about as much per month, not half as much.
    assert!(
        half > 0.75 * all && half < 1.33 * all,
        "all {all}, first half {half}"
    );
}
