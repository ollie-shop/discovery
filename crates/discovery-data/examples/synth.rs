//! Generate the synthetic demo-shop dataset and print the planted-issue oracle.
//!
//! ```bash
//! cargo run -p discovery-ai-data --example synth -- examples/datasets/demo-shop 4000
//! ```

use std::path::PathBuf;

use discovery_data::synth::{self, SynthSpec};
use discovery_data::{DataWorkspace, FeatureSpec, FileFormat};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().unwrap_or_else(|| "demo-shop".into()));
    let sessions: usize = args
        .next()
        .map(|s| s.parse())
        .transpose()?
        .unwrap_or(20_000);
    let summary = synth::generate(
        SynthSpec {
            sessions,
            ..SynthSpec::default()
        },
        &out,
    )?;
    println!("{}", serde_json::to_string_pretty(&summary)?);

    let ws = DataWorkspace::in_memory()?;
    for t in [
        "sessions",
        "events",
        "conversions",
        "conversion_items",
        "errors",
    ] {
        ws.ingest_file(
            t,
            &out.join(format!("{t}.csv")),
            FileFormat::Csv,
            &Default::default(),
            "synth",
        )?;
    }
    ws.finalize(&FeatureSpec {
        ticket_bands: Some(vec![100.0, 300.0, 600.0, 1500.0]),
        ..Default::default()
    })?;
    let q = |label: &str, sql: &str| -> anyhow::Result<()> {
        println!("\n## {label}\n{}", ws.query(sql, 50)?.to_text());
        Ok(())
    };
    q(
        "overall",
        "SELECT count(*) AS sessions, avg(converted::INT) AS conversion_rate, sum(revenue) AS revenue, avg((device = 'mobile')::INT) AS mobile_share FROM session_features",
    )?;
    q(
        "#1 identification pass rate, returning visitors by device",
        "SELECT device, count(*) AS reached_identification, avg((max_step_index > 2 OR converted)::INT) AS pass_rate FROM session_features WHERE visitor_type = 'returning' AND max_step_index >= 2 GROUP BY 1 ORDER BY 1",
    )?;
    q(
        "#2 shipping pass rate by pickup intent signal",
        "SELECT list_contains(event_names, 'shipping_options_expanded') AS expanded_other_options, list_contains(event_names, 'pickup_selected') AS pickup_selected, count(*) AS reached_shipping, avg((max_step_index > 3 OR converted)::INT) AS pass_rate FROM session_features WHERE max_step_index >= 3 GROUP BY 1, 2 ORDER BY 1, 2",
    )?;
    q(
        "#3 payment pass rate by coupon outcome",
        "SELECT CASE WHEN list_contains(event_names, 'coupon_error') THEN 'coupon_error' WHEN list_contains(event_names, 'coupon_applied') THEN 'coupon_applied' ELSE 'no_coupon' END AS coupon, count(*) AS reached_payment, avg(converted::INT) AS pass_rate FROM session_features WHERE max_step_index >= 4 GROUP BY 1 ORDER BY 1",
    )?;
    q(
        "#4 Safari: TypeError_continue_btn share and shipping pass rate",
        "SELECT browser = 'Safari' AS safari, count(*) AS reached_shipping, avg(list_contains(error_codes, 'TypeError_continue_btn')::INT) AS bug_share, avg((max_step_index > 3 OR converted)::INT) AS pass_rate FROM session_features WHERE max_step_index >= 3 GROUP BY 1 ORDER BY 1",
    )?;
    q(
        "#5 payment pass rate by cart value",
        "SELECT cart_value > 1500 AS high_ticket, count(*) AS reached_payment, avg(converted::INT) AS pass_rate FROM session_features WHERE max_step_index >= 4 GROUP BY 1 ORDER BY 1",
    )?;
    Ok(())
}
