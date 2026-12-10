//! `discovery doctor` — check the local setup.

use std::process::Command;
use std::time::Duration;

use discovery_browser::{BrowserConfig, BrowserFactory};
use discovery_profile::{KnowledgeBase, Profile};

use crate::config::Config;

fn version_of(bin: &str, arg: &str) -> Option<String> {
    let out = Command::new(bin).arg(arg).output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!s.is_empty()).then(|| s.lines().next().unwrap_or_default().to_string())
}

fn line(ok: Option<bool>, label: &str, detail: impl AsRef<str>) {
    let mark = match ok {
        Some(true) => "✔",
        Some(false) => "✗",
        None => "·",
    };
    println!("{mark} {label:<14} {}", detail.as_ref());
}

pub async fn cmd_doctor(profile: Option<String>, cfg: &Config) -> anyhow::Result<()> {
    println!("discovery {}\n", discovery_core::display_version());

    // LLM
    crate::app::register_builtin_providers();
    let model = std::env::var("DISCOVERY_MODEL")
        .ok()
        .or_else(|| cfg.model.clone())
        .unwrap_or_else(discovery_llm::default_model);
    line(None, "model", &model);
    let keys = [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "OPENAI_API_KEY",
        "OPENROUTER_API_KEY",
        "DEEPSEEK_API_KEY",
        "GEMINI_API_KEY",
        "GROQ_API_KEY",
        "DISCOVERY_API_KEY",
    ];
    let set: Vec<&str> = keys
        .iter()
        .copied()
        .filter(|k| std::env::var(k).map(|v| !v.is_empty()).unwrap_or(false))
        .collect();
    line(
        Some(!set.is_empty() || model.starts_with("claude-code/") || model.starts_with("mock/")),
        "api keys",
        if set.is_empty() {
            "none set".to_string()
        } else {
            set.join(", ")
        },
    );
    match crate::app::resolve_llm(Some(&model)) {
        Ok((llm, spec, _)) => line(Some(true), "provider", format!("{} ({spec})", llm.id())),
        Err(e) => line(Some(false), "provider", e.to_string()),
    }
    match version_of("claude", "--version") {
        Some(v) => line(
            Some(true),
            "claude CLI",
            format!("{v} — use -m claude-code/claude-opus-5-5 without an API key"),
        ),
        None => line(None, "claude CLI", "not found (optional)"),
    }

    // Browser: which Node and playwright-core a run uses (installed now when automatic
    // downloads are on, so the first run starts without waiting), and which browser.
    let browser_cfg = BrowserConfig {
        auto_download: cfg.browser_auto_download(),
        ..BrowserConfig::default()
    };
    let factory = BrowserFactory::new(browser_cfg);
    let progress = crate::commands::browser::StderrProgress::new();
    match tokio::time::timeout(Duration::from_secs(600), factory.check(&progress)).await {
        Ok(lines) => {
            for l in lines {
                line(l.ok, l.label, l.detail);
            }
        }
        Err(_) => line(
            Some(false),
            "browser",
            "timed out setting up the browser runtime (downloads took over 10 minutes)",
        ),
    }
    if !cfg.browser_auto_download() {
        line(
            None,
            "  downloads",
            format!(
                "automatic downloads are off ({} or [browser] auto_download)",
                crate::config::AUTO_DOWNLOAD_ENV
            ),
        );
    }

    // Data engine
    match discovery_data::DataWorkspace::in_memory() {
        Ok(_) => line(Some(true), "duckdb", "ok"),
        Err(e) => line(Some(false), "duckdb", e.to_string()),
    }

    // Profiles + knowledge
    let search = crate::commands::profile_search(cfg);
    let names: Vec<String> = discovery_profile::list_profiles(&search)
        .into_iter()
        .map(|p| p.name)
        .collect();
    line(Some(!names.is_empty()), "profiles", names.join(", "));
    line(
        Some(true),
        "knowledge",
        format!("{} builtin packs", KnowledgeBase::builtin().packs().count()),
    );
    if let Some(p) = profile {
        match Profile::load(&p, &search) {
            Ok(prof) => {
                line(
                    Some(true),
                    "profile",
                    format!(
                        "{} (chain: {})",
                        prof.manifest.profile.name,
                        prof.chain.join(" → ")
                    ),
                );
                for w in &prof.warnings {
                    line(Some(false), "  warning", w.to_string());
                }
                line(
                    None,
                    "  sources",
                    format!(
                        "{} data source(s), {} MCP server(s)",
                        prof.data_sources.len(),
                        prof.mcp_servers.len()
                    ),
                );
            }
            Err(e) => line(Some(false), "profile", format!("{e:#}")),
        }
    }
    Ok(())
}
