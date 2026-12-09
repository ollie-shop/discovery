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
    /// `[browser]`: how the browser runtime is set up on this machine.
    pub browser: BrowserSettings,
}

/// `[browser]` in `config.toml`. Machine settings, unlike a profile's `[browser]`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BrowserSettings {
    /// Download the pinned Node.js and playwright-core when they are missing (default `true`).
    /// `DISCOVERY_BROWSER_AUTO_DOWNLOAD=0` turns it off too.
    pub auto_download: Option<bool>,
}

/// Environment switch for [`BrowserSettings::auto_download`].
pub const AUTO_DOWNLOAD_ENV: &str = "DISCOVERY_BROWSER_AUTO_DOWNLOAD";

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

    /// Whether the browser runtime may be downloaded automatically: the environment variable,
    /// then `[browser] auto_download`, then on.
    pub fn browser_auto_download(&self) -> bool {
        auto_download(
            std::env::var(AUTO_DOWNLOAD_ENV).ok().as_deref(),
            self.browser.auto_download,
        )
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

fn auto_download(env: Option<&str>, setting: Option<bool>) -> bool {
    match env.map(|v| v.trim().to_ascii_lowercase()) {
        Some(v) if ["0", "false", "no", "off"].contains(&v.as_str()) => false,
        Some(v) if ["1", "true", "yes", "on"].contains(&v.as_str()) => true,
        _ => setting.unwrap_or(true),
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

/// Parse `30d` / `2w` / `12h` into days (fractional allowed for hours).
pub fn parse_range_days(s: &str) -> anyhow::Result<u32> {
    let s = s.trim().to_ascii_lowercase();
    let (num, unit) = s.split_at(s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len()));
    let n: u32 = num
        .parse()
        .map_err(|_| anyhow::anyhow!("invalid range '{s}' (use e.g. 30d)"))?;
    Ok(match unit {
        "" | "d" => n,
        "w" => n * 7,
        "m" => n * 30,
        _ => anyhow::bail!("invalid range unit in '{s}' (use d, w or m)"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_download_switch() {
        assert!(auto_download(None, None));
        assert!(!auto_download(None, Some(false)));
        assert!(!auto_download(Some("0"), Some(true)));
        assert!(!auto_download(Some(" OFF "), None));
        assert!(auto_download(Some("1"), Some(false)));
        assert!(!auto_download(Some("maybe"), Some(false)));
        let cfg: Config = toml::from_str("[browser]\nauto_download = false\n").unwrap();
        assert_eq!(cfg.browser.auto_download, Some(false));
    }

    #[test]
    fn ranges() {
        assert_eq!(parse_range_days("30d").unwrap(), 30);
        assert_eq!(parse_range_days("2w").unwrap(), 14);
        assert_eq!(parse_range_days("14").unwrap(), 14);
        assert!(parse_range_days("x").is_err());
    }
}
