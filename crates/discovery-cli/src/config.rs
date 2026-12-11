//! User configuration: `~/.config/discovery/config.toml` (or `$DISCOVERY_CONFIG`), overridden
//! by environment variables and CLI flags.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Default model spec (`provider/model`).
    pub model: Option<String>,
    pub effort: Option<String>,
    pub profile: Option<String>,
    /// Runs directory.
    pub out: Option<PathBuf>,
    pub tasters: Option<usize>,
    pub top_k: Option<usize>,
    pub max_turns: Option<u32>,
    pub parallel: Option<usize>,
    pub budget_usd: Option<f64>,
    pub range: Option<String>,
    /// Extra profile search paths.
    pub profile_paths: Vec<PathBuf>,
}

impl Config {
    pub fn path() -> Option<PathBuf> {
        if let Ok(p) = std::env::var("DISCOVERY_CONFIG") {
            return Some(PathBuf::from(p));
        }
        directories::ProjectDirs::from("shop", "ollie", "discovery")
            .map(|d| d.config_dir().join("config.toml"))
            .or_else(|| {
                directories::BaseDirs::new()
                    .map(|b| b.home_dir().join(".config/discovery/config.toml"))
            })
    }

    pub fn load() -> Config {
        Self::path()
            .map(|p| Self::load_from(&p))
            .unwrap_or_default()
    }

    pub fn load_from(path: &Path) -> Config {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).unwrap_or_else(|e| {
                eprintln!("warning: ignoring invalid config {}: {e}", path.display());
                Config::default()
            }),
            Err(_) => Config::default(),
        }
    }
}

/// Default runs directory: `./.discovery/runs`.
pub fn default_out() -> PathBuf {
    PathBuf::from(".discovery").join("runs")
}

/// Resolve a run reference (`latest`, a run id, or a path) to a run directory.
pub fn resolve_run(reference: &str, out: &Path) -> anyhow::Result<PathBuf> {
    let p = PathBuf::from(reference);
    if p.join("events.jsonl").exists() || p.join("report.json").exists() {
        return Ok(p);
    }
    let candidate = out.join(reference);
    if candidate.is_dir() {
        return Ok(candidate);
    }
    let mut runs = list_runs(out)?;
    if reference == "latest" {
        return runs
            .pop()
            .ok_or_else(|| anyhow::anyhow!("no runs found in {}", out.display()));
    }
    runs.into_iter()
        .rev()
        .find(|r| {
            r.file_name()
                .map(|n| n.to_string_lossy().contains(reference))
                .unwrap_or(false)
        })
        .ok_or_else(|| anyhow::anyhow!("run '{reference}' not found in {}", out.display()))
}

/// Run directories sorted oldest → newest (ids are timestamp-prefixed).
pub fn list_runs(out: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let mut runs: Vec<PathBuf> = match std::fs::read_dir(out) {
        Ok(rd) => rd
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect(),
        Err(_) => vec![],
    };
    runs.sort();
    Ok(runs)
}
