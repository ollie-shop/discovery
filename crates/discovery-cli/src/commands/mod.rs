//! Subcommands that don't start a run.

pub mod data;
pub mod doctor;
pub mod profile_test;
pub mod review;

use std::path::{Path, PathBuf};

use discovery_core::Report;
use discovery_profile::{Diagnostic, KnowledgeBase, Profile, ProfileSearch, Severity};
use serde::Serialize;

use crate::cli::{KnowledgeCmd, ProfilesCmd, ReportFormat, SchemaKind};
use crate::config::{self, Config};

pub fn profile_search(cfg: &Config) -> ProfileSearch {
    let mut s = ProfileSearch::from_env();
    for p in &cfg.profile_paths {
        if !s.env_paths.contains(p) {
            s.env_paths.push(p.clone());
        }
    }
    s
}

pub fn out_dir(flag: Option<PathBuf>, cfg: &Config) -> PathBuf {
    flag.or_else(|| cfg.out.clone())
        .unwrap_or_else(config::default_out)
}

pub fn cmd_schema(kind: SchemaKind) -> anyhow::Result<()> {
    let schema = match kind {
        SchemaKind::Report => Report::json_schema(),
        SchemaKind::Profile => discovery_profile::profile_json_schema(),
    };
    println!("{}", serde_json::to_string_pretty(&schema)?);
    Ok(())
}

pub fn cmd_runs(out: &Path) -> anyhow::Result<()> {
    let runs = config::list_runs(out)?;
    if runs.is_empty() {
        println!("no runs in {}", out.display());
        return Ok(());
    }
    for r in runs.iter().rev().take(30) {
        let report = std::fs::read(r.join("report.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Report>(&b).ok());
        match report {
            Some(rep) => println!(
                "{}  {:<10} {:>3} hyp  {}  {}",
                r.file_name().unwrap_or_default().to_string_lossy(),
                format!("{:?}", rep.run.status).to_lowercase(),
                rep.hypotheses.len(),
                rep.run.profile,
                rep.target.display_name
            ),
            None => println!(
                "{}  (no report)",
                r.file_name().unwrap_or_default().to_string_lossy()
            ),
        }
    }
    Ok(())
}

pub fn cmd_report(run: &str, format: ReportFormat, out: &Path) -> anyhow::Result<()> {
    let dir = config::resolve_run(run, out)?;
    match format {
        ReportFormat::Json => print!("{}", std::fs::read_to_string(dir.join("report.json"))?),
        ReportFormat::Md => print!("{}", std::fs::read_to_string(dir.join("report.md"))?),
    }
    Ok(())
}

/// What `discovery profiles validate` found; `discovery_profile_validate` returns it as JSON.
#[derive(Debug, Clone, Serialize)]
pub struct ProfileValidation {
    pub valid: bool,
    /// The argument: a profile name or path.
    pub profile: String,
    /// Where it was found: its directory, or `builtin:profiles/<name>`.
    pub location: String,
    pub errors: usize,
    pub warnings: usize,
    pub diagnostics: Vec<Diagnostic>,
}

/// Validate a profile by name or path: the manifest checks of `discovery-profile` plus the
/// `columns` mappings of its data sources against the canonical schema.
pub fn validate_profile(profile: &str, cfg: &Config) -> ProfileValidation {
    let v = discovery_profile::validate_profile(profile, &profile_search(cfg));
    let mut diagnostics = v.diagnostics;
    if let Some(p) = &v.profile {
        diagnostics.extend(source_mapping_diagnostics(p, &v.location));
    }
    let count = |s: Severity| diagnostics.iter().filter(|d| d.severity == s).count();
    let errors = count(Severity::Error);
    let warnings = count(Severity::Warning);
    ProfileValidation {
        valid: errors == 0,
        profile: profile.to_string(),
        location: v.location,
        errors,
        warnings,
        diagnostics,
    }
}

pub async fn cmd_profiles(cmd: ProfilesCmd, cfg: &Config) -> anyhow::Result<()> {
    let search = profile_search(cfg);
    match cmd {
        ProfilesCmd::List => {
            let mut seen = std::collections::BTreeSet::new();
            for p in discovery_profile::list_profiles(&search) {
                if !seen.insert(p.name.clone()) {
                    continue;
                }
                println!(
                    "{:<14} {:<10} {}",
                    p.name,
                    format!("{:?}", p.origin).to_lowercase(),
                    p.description
                );
            }
        }
        ProfilesCmd::Show { name } => {
            let p = Profile::load(&name, &search)?;
            println!(
                "profile  {}  (chain: {})",
                p.manifest.profile.name,
                p.chain.join(" → ")
            );
            println!("root     {}", p.root.display());
            println!("industry {}", p.brief().industry);
            println!(
                "dimensions {}  taxonomies {}  funnels {}  shoppers {}",
                p.dimensions.len(),
                p.taxonomies.len(),
                p.funnels.len(),
                p.shoppers.len()
            );
            println!(
                "data sources {}  mcp servers {}  knowledge packs {}",
                p.data_sources.len(),
                p.mcp_servers.len(),
                p.knowledge.packs().count()
            );
            for w in &p.warnings {
                println!("warning: {w}");
            }
            println!("\n{}", toml::to_string_pretty(&p.manifest)?);
        }
        ProfilesCmd::Validate { profile } => {
            let v = validate_profile(&profile, cfg);
            if v.diagnostics.is_empty() {
                println!("✓ {profile} is valid ({})", v.location);
            }
            for d in &v.diagnostics {
                println!("{d}");
            }
            if v.errors > 0 {
                anyhow::bail!("{} error(s)", v.errors);
            }
        }
        ProfilesCmd::Test {
            profile,
            target,
            data,
            sources,
            range,
        } => {
            profile_test::cmd_profiles_test(
                profile_test::ProfileTestArgs {
                    profile,
                    target,
                    data,
                    sources,
                    range,
                },
                cfg,
            )
            .await?;
        }
        ProfilesCmd::New { name, extends, dir } => {
            let target = dir.join(&name);
            discovery_profile::scaffold_profile(&target, &name, std::slice::from_ref(&extends))?;
            println!("✓ created {} (extends {extends})", target.display());
            println!(
                "  next: edit profile.toml, then `discovery profiles validate {0}` and \
                 `discovery profiles test {0} -t <target>`",
                target.display()
            );
        }
    }
    Ok(())
}

pub fn knowledge_for(profile: Option<&str>, cfg: &Config) -> anyhow::Result<KnowledgeBase> {
    match profile {
        Some(p) => Ok(Profile::load(p, &profile_search(cfg))?.knowledge),
        None => Ok(KnowledgeBase::builtin()),
    }
}

pub fn cmd_knowledge(cmd: KnowledgeCmd, cfg: &Config) -> anyhow::Result<()> {
    match cmd {
        KnowledgeCmd::List { profile } => {
            let kb = knowledge_for(profile.as_deref(), cfg)?;
            // with a profile, only the packs its industry filter indexes
            for p in kb.relevant_packs() {
                println!("{:<34} {}", p.id, p.description);
            }
        }
        KnowledgeCmd::Show { id, profile } => {
            let kb = knowledge_for(profile.as_deref(), cfg)?;
            let pack = kb
                .get(&id)
                .ok_or_else(|| anyhow::anyhow!("knowledge pack '{id}' not found"))?;
            println!("{}", pack.body);
        }
        KnowledgeCmd::Search { query, profile } => {
            let kb = knowledge_for(profile.as_deref(), cfg)?;
            for s in kb.search(&query, 10) {
                println!("{:<34} {}", s.id, s.description);
            }
        }
    }
    Ok(())
}

/// `columns` mappings whose keys aren't columns of the source's table, which fail the source at
/// run time. The profile crate doesn't know the canonical schema, so this check lives here.
/// `location` is where the profile was found, for the diagnostics.
fn source_mapping_diagnostics(profile: &Profile, location: &str) -> Vec<Diagnostic> {
    let mut out = vec![];
    for s in &profile.data_sources {
        let (Some(table), Some(cols)) = (
            s.get("table").and_then(serde_json::Value::as_str),
            s.get("columns").and_then(serde_json::Value::as_object),
        ) else {
            continue;
        };
        let Some(def) = discovery_data::schema::table(table) else {
            continue;
        };
        let cols: std::collections::BTreeMap<String, String> = cols
            .iter()
            .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string())))
            .collect();
        let id = s
            .get("id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("?");
        for problem in discovery_data::schema::mapping_problems(def, &cols) {
            out.push(Diagnostic::error(
                format!("data source `{id}`: {problem}"),
                Some(location.to_string()),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_flags_a_backwards_columns_mapping() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("acme");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("profile.toml"),
            r#"[profile]
name = "acme"
extends = ["commerce"]

[[data.sources]]
type = "files"
id = "orders"
table = "conversions"
path = "orders.csv"
format = "csv"
columns = { order_id = "conversion_id", value = "total / 100.0" }
"#,
        )
        .unwrap();
        let profile = Profile::load(dir.to_str().unwrap(), &ProfileSearch::builtin_only()).unwrap();
        let diags = source_mapping_diagnostics(&profile, "acme");
        assert_eq!(diags.len(), 1, "{diags:?}");
        let msg = diags[0].to_string();
        assert!(
            msg.contains("`order_id` is not a column of `conversions`"),
            "{msg}"
        );
        assert!(msg.contains("conversion_id = \"order_id\""), "{msg}");
    }
}
