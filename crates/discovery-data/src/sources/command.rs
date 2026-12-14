//! `command` source: run a local command (no shell), read stdout or an output file as
//! CSV / NDJSON / JSON / Parquet into `table`.
//!
//! ```json
//! {"type": "command", "id": "orders", "command": "bq",
//!  "args": ["query", "--format=csv", "--use_legacy_sql=false",
//!           "SELECT … WHERE store = '{{ target.ids.account }}' AND day >= '{{ range.start }}'"],
//!  "table": "conversions", "format": "csv", "timeout_secs": 300}
//! ```

use std::collections::BTreeMap;
use std::process::Stdio;

use anyhow::{Context, anyhow, bail};
use serde::Deserialize;
use serde_json::Value;
use tokio::io::AsyncReadExt;

use super::{SourceContext, SourceOutcome, mapping_of, parse_cfg};
use crate::template;
use crate::workspace::{DataWorkspace, FileFormat};

fn default_timeout() -> u64 {
    300
}

#[derive(Debug, Deserialize)]
struct CommandCfg {
    command: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default = "default_timeout")]
    timeout_secs: u64,
    table: String,
    #[serde(default)]
    format: Option<String>,
    /// Read this file (templated) instead of stdout.
    #[serde(default)]
    output_path: Option<String>,
}

fn redact(s: &str, secrets: &[String]) -> String {
    let mut out = s.to_string();
    for sec in secrets.iter().filter(|s| s.len() >= 6) {
        out = out.replace(sec.as_str(), "***");
    }
    out
}

pub(super) async fn ingest(
    id: &str,
    cfg: &Value,
    ctx: &SourceContext<'_>,
    ws: &DataWorkspace,
    out: &mut SourceOutcome,
) -> anyhow::Result<()> {
    let c: CommandCfg = parse_cfg(cfg, "command")?;
    let mapping = mapping_of(cfg)?;
    let tctx = ctx.template_ctx(id, "command");
    let program = template::resolve(&c.command, &tctx)?;
    let args: Vec<String> = c
        .args
        .iter()
        .map(|a| template::resolve(a, &tctx))
        .collect::<anyhow::Result<_>>()?;
    let mut env = BTreeMap::new();
    for (k, v) in &c.env {
        env.insert(k.clone(), template::resolve(v, &tctx)?);
    }
    let secrets: Vec<String> = env.values().cloned().collect();
    let format = match &c.format {
        Some(f) => FileFormat::parse(f).ok_or_else(|| anyhow!("unknown format `{f}`"))?,
        None => FileFormat::Csv,
    };
    let mut cmd = tokio::process::Command::new(&program);
    cmd.args(&args)
        .envs(&env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(cwd) = &c.cwd {
        cmd.current_dir(ctx.resolve_path(&template::resolve(cwd, &tctx)?));
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| anyhow!("cannot start `{program}`: {e}"))?;
    let mut stdout = child.stdout.take().ok_or_else(|| anyhow!("no stdout"))?;
    let mut stderr = child.stderr.take().ok_or_else(|| anyhow!("no stderr"))?;
    let run = async {
        let mut so = Vec::new();
        let mut se = Vec::new();
        let (a, b, status) = tokio::join!(
            stdout.read_to_end(&mut so),
            stderr.read_to_end(&mut se),
            child.wait()
        );
        a?;
        b?;
        anyhow::Ok((status?, so, se))
    };
    let (status, so, se) =
        tokio::time::timeout(std::time::Duration::from_secs(c.timeout_secs.max(1)), run)
            .await
            .map_err(|_| anyhow!("`{program}` timed out after {}s", c.timeout_secs))??;
    let stderr_text = redact(&String::from_utf8_lossy(&se), &secrets);
    if !status.success() {
        let tail: String = stderr_text
            .chars()
            .rev()
            .take(500)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        bail!("`{program}` exited with {status}: {}", tail.trim());
    }
    let path = match &c.output_path {
        Some(p) => ctx.resolve_path(&template::resolve(p, &tctx)?),
        None => {
            std::fs::create_dir_all(&ctx.cache_dir)
                .with_context(|| format!("creating {}", ctx.cache_dir.display()))?;
            let ext = match format {
                FileFormat::Csv => "csv",
                FileFormat::Json => "json",
                FileFormat::Ndjson => "ndjson",
                FileFormat::Parquet => "parquet",
            };
            let safe: String = id
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            let p = ctx.cache_dir.join(format!("{safe}.{ext}"));
            if so.iter().all(|b| b.is_ascii_whitespace()) {
                out.warnings.push("command produced no output".into());
                return Ok(());
            }
            std::fs::write(&p, &so).with_context(|| format!("writing {}", p.display()))?;
            p
        }
    };
    let rep = ws.ingest_file_with(&c.table, &path, format, &mapping, id)?;
    out.add(&rep);
    Ok(())
}
