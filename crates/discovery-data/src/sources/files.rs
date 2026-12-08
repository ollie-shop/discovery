//! `files` source: local CSV / JSON / NDJSON / Parquet files.
//!
//! ```json
//! {"type": "files", "dir": "examples/datasets/demo-shop"}
//! {"type": "files", "path": "exports/orders-*.parquet", "table": "conversions",
//!  "format": "parquet", "columns": {"conversion_id": "order_id", "value": "total / 100"}}
//! {"type": "files", "path": "exports/orders.csv", "table": "conversions",
//!  "columns": {"conversion_id": "order_group"}, "unmapped": "drop", "distinct_on": "conversion_id"}
//! ```

use std::path::PathBuf;

use anyhow::{anyhow, bail};
use serde::Deserialize;
use serde_json::Value;

use super::{SourceContext, SourceOutcome, mapping_of, parse_cfg};
use crate::schema;
use crate::template;
use crate::workspace::{DataWorkspace, FileFormat};

#[derive(Debug, Deserialize)]
struct FilesCfg {
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    paths: Vec<String>,
    #[serde(default)]
    dir: Option<String>,
    #[serde(default)]
    table: Option<String>,
    #[serde(default)]
    format: Option<String>,
}

const EXTS: &[&str] = &["csv", "csv.gz", "ndjson", "jsonl", "json", "parquet"];

pub(super) fn ingest(
    id: &str,
    cfg: &Value,
    ctx: &SourceContext<'_>,
    ws: &DataWorkspace,
    out: &mut SourceOutcome,
) -> anyhow::Result<()> {
    let c: FilesCfg = parse_cfg(cfg, "files")?;
    let mapping = mapping_of(cfg)?;
    let tctx = ctx.template_ctx(id, "files");
    let fmt = match &c.format {
        Some(f) => Some(FileFormat::parse(f).ok_or_else(|| anyhow!("unknown format `{f}`"))?),
        None => None,
    };
    let mut any = false;
    if c.dir.is_some()
        && (!mapping.columns.is_empty() || mapping.drop_unmapped || mapping.distinct_on.is_some())
    {
        // A mapping is written for one table; `dir` loads several canonical files as they are.
        // Ignoring it would keep the columns `unmapped = "drop"` was meant to remove.
        bail!(
            "`columns`, `unmapped` and `distinct_on` need `path` or `paths` with one `table`; \
             a `dir` source loads canonical files as they are"
        );
    }
    if let Some(dir) = &c.dir {
        let dir = ctx.resolve_path(&template::resolve(dir, &tctx)?);
        if !dir.is_dir() {
            bail!("directory not found: {}", dir.display());
        }
        for t in schema::TABLES {
            for ext in EXTS {
                let p = dir.join(format!("{}.{ext}", t.name));
                if p.is_file() {
                    let f = FileFormat::from_path(&p)
                        .ok_or_else(|| anyhow!("unknown format: {}", p.display()))?;
                    let rep = ws.ingest_file(t.name, &p, f, &Default::default(), id)?;
                    out.add(&rep);
                    any = true;
                    break;
                }
            }
        }
        if !any {
            out.warnings.push(format!(
                "no canonical table files (<table>.csv|ndjson|json|parquet) in {}",
                dir.display()
            ));
        }
    }
    let mut patterns: Vec<String> = c.paths.clone();
    if let Some(p) = &c.path {
        patterns.insert(0, p.clone());
    }
    for pat in patterns {
        let pat = template::resolve(&pat, &tctx)?;
        let full = ctx.resolve_path(&pat);
        let mut files: Vec<PathBuf> = glob::glob(&full.to_string_lossy())
            .map_err(|e| anyhow!("invalid glob `{pat}`: {e}"))?
            .filter_map(Result::ok)
            .filter(|p| p.is_file())
            .collect();
        files.sort();
        if files.is_empty() {
            out.warnings.push(format!("no files match {pat}"));
            continue;
        }
        for f in files {
            let table = match &c.table {
                Some(t) => t.clone(),
                None => {
                    let stem = f
                        .file_name()
                        .map(|s| {
                            s.to_string_lossy()
                                .split('.')
                                .next()
                                .unwrap_or("")
                                .to_string()
                        })
                        .unwrap_or_default();
                    if schema::table(&stem).is_some() {
                        stem
                    } else {
                        bail!("cannot infer table for {} (set `table`)", f.display());
                    }
                }
            };
            let format = fmt
                .or_else(|| FileFormat::from_path(&f))
                .ok_or_else(|| anyhow!("cannot infer format of {} (set `format`)", f.display()))?;
            let rep = ws.ingest_file_with(&table, &f, format, &mapping, id)?;
            out.add(&rep);
            any = true;
        }
    }
    if c.dir.is_none() && c.path.is_none() && c.paths.is_empty() {
        bail!("`files` source needs `dir`, `path` or `paths`");
    }
    let _ = any;
    Ok(())
}
