//! `discovery data …` — synthetic data, imports and ad-hoc queries.

use chrono::{Duration, Utc};
use discovery_core::TargetContext;
use discovery_data::synth::{SynthSpec, generate};
use discovery_data::{DataWorkspace, DateRange, FeatureSpec, SourceContext};
use serde_json::json;

use crate::cli::DataCmd;
use crate::config::{self, Config};

pub async fn cmd_data(cmd: DataCmd, cfg: &Config) -> anyhow::Result<()> {
    match cmd {
        DataCmd::Synth {
            out,
            sessions,
            days,
            seed,
        } => {
            let start_date = Utc::now().date_naive() - Duration::days(days as i64);
            let summary = generate(
                SynthSpec {
                    sessions,
                    days,
                    seed,
                    start_date,
                },
                &out,
            )?;
            println!("✓ wrote synthetic dataset to {}", out.display());
            println!("{}", serde_json::to_string_pretty(&summary)?);
            println!("planted issues: see examples/datasets/demo-shop/README.md");
        }
        DataCmd::Import { dir, db } => {
            let ws = match &db {
                Some(p) => DataWorkspace::open(p)?,
                None => DataWorkspace::in_memory()?,
            };
            let sources = discovery_profile::data_dir_sources(&dir);
            if sources.is_empty() {
                anyhow::bail!(
                    "no canonical files found in {} (sessions.csv, events.parquet, …)",
                    dir.display()
                );
            }
            let target = TargetContext::from_input("local-import");
            let today = Utc::now().date_naive();
            let ctx = SourceContext {
                target: &target,
                range: DateRange::new(today - Duration::days(3650), today),
                mcp: None,
                cache_dir: std::env::temp_dir().join("discovery-import"),
                settings: json!({}),
            };
            for o in discovery_data::ingest_all(&sources, &ctx, &ws).await {
                match o.error {
                    Some(e) => println!("✗ {}: {e}", o.id),
                    None => println!("✓ {}: {:?}", o.id, o.tables),
                }
            }
            let spec: FeatureSpec = serde_json::from_value(json!({}))?;
            ws.finalize(&spec)?;
            println!("{}", serde_json::to_string_pretty(&ws.coverage()?)?);
            if let Some(p) = db {
                println!("workspace: {}", p.display());
            }
        }
        DataCmd::Query { run, sql, out } => {
            let dir = config::resolve_run(&run, &super::out_dir(out, cfg))?;
            let ws = DataWorkspace::open(&dir.join("data").join("workspace.duckdb"))?;
            let res = ws.query(&sql, 500)?;
            println!("{}", res.to_text());
        }
    }
    Ok(())
}
