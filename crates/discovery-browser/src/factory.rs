//! `BrowserFactory`: one isolated browser session per agent (`ToolsetFactory`).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use async_trait::async_trait;
use discovery_core::{
    RunContext, ToolError, ToolRegistry, Toolset, ToolsetFactory, ToolsetSession,
};
use discovery_integrations::command::{self, CommandSpec};

use crate::config::BrowserConfig;
use crate::draft::draft_tools;
use crate::session::{BrowserSession, slug};
use crate::tools::browser_tools;

pub struct BrowserFactory {
    cfg: BrowserConfig,
    counter: AtomicU32,
}

impl BrowserFactory {
    pub fn new(cfg: BrowserConfig) -> Self {
        BrowserFactory {
            cfg,
            counter: AtomicU32::new(0),
        }
    }

    pub fn config(&self) -> &BrowserConfig {
        &self.cfg
    }

    /// Start a session and return it with its tool registry (what `create` wraps).
    pub async fn open(
        &self,
        run: &RunContext,
        label: &str,
    ) -> Result<(Arc<BrowserSession>, ToolRegistry), ToolError> {
        let n = self.counter.fetch_add(1, Ordering::SeqCst) + 1;
        let dir_name = format!("{}-{n}", slug(label));
        let output_dir = match &self.cfg.output_dir {
            Some(base) => base.join(&dir_name),
            None => run.paths.evidence_dir().join("browser").join(&dir_name),
        };
        let (device, ua) = self.cfg.device_for_label(label);
        // WebMCP draft params change the page (and register its checkout tools): only drafter
        // sessions (`draft-…` labels) get them; recon/tasters must see the real experience.
        let mut cfg = self.cfg.clone();
        if matches!(cfg.draft, crate::config::DraftMode::WebMcp { .. })
            && !label.starts_with("draft")
        {
            cfg.draft = crate::config::DraftMode::Inject;
        }
        let session =
            Arc::new(BrowserSession::start(cfg, run.clone(), label, output_dir, device, ua).await?);
        let mut tools = ToolRegistry::new();
        tools.extend(browser_tools(&session));
        tools.extend(draft_tools(&session));
        Ok((session, tools))
    }

    /// Environment check for `discovery doctor`: launcher available, Playwright MCP runnable,
    /// browser present. Returns a one-paragraph status.
    pub async fn check(&self) -> anyhow::Result<String> {
        let (program, base_args): (String, Vec<String>) = match &self.cfg.command {
            Some(cmd) if !cmd.is_empty() => (cmd[0].clone(), cmd[1..].to_vec()),
            _ => (
                "npx".into(),
                vec![
                    "-y".into(),
                    format!("@playwright/mcp@{}", self.cfg.playwright_version),
                ],
            ),
        };
        let resolved = which::which(&program).map_err(|_| {
            anyhow::anyhow!("`{program}` not found on PATH (install Node.js ≥ 18 for npx)")
        })?;
        let out = command::run(
            &CommandSpec::new(resolved.to_string_lossy())
                .args(base_args.iter().cloned())
                .arg("--version")
                .timeout_secs(240),
        )
        .await?;
        if !out.success() {
            anyhow::bail!(
                "Playwright MCP did not run ({}): {}",
                if out.timed_out {
                    "timed out".to_string()
                } else {
                    format!("exit {:?}", out.status)
                },
                out.stderr.lines().last().unwrap_or("").trim()
            );
        }
        let version = out.stdout.trim().lines().last().unwrap_or("?").to_string();
        let browser = match self.cfg.browser.as_str() {
            "chrome" => match find_chrome() {
                Some(p) => format!("chrome at {}", p.display()),
                None => "chrome NOT found (install Google Chrome or run `npx playwright install chrome`)".into(),
            },
            other => format!("{other} (managed by Playwright)"),
        };
        Ok(format!(
            "{} — Playwright MCP {version} via {program}; {browser}",
            self.describe()
        ))
    }
}

fn find_chrome() -> Option<PathBuf> {
    let candidates = [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/opt/google/chrome/chrome",
        "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
    ];
    candidates
        .iter()
        .map(PathBuf::from)
        .find(|p| p.exists())
        .or_else(|| {
            ["google-chrome", "google-chrome-stable", "chrome"]
                .iter()
                .find_map(|b| which::which(b).ok())
        })
}

#[async_trait]
impl ToolsetFactory for BrowserFactory {
    fn describe(&self) -> String {
        format!(
            "playwright-mcp@{} ({}, {}, default device {}, transactions {}, draft {})",
            self.cfg.playwright_version,
            self.cfg.browser,
            if self.cfg.headless {
                "headless"
            } else {
                "headed"
            },
            self.cfg.default_device,
            if self.cfg.allow_transactions {
                "ALLOWED"
            } else {
                "blocked"
            },
            self.cfg.draft.as_str()
        )
    }

    async fn create(&self, run: &RunContext, label: &str) -> Result<Toolset, ToolError> {
        let (session, tools) = self.open(run, label).await?;
        Ok(Toolset {
            tools,
            session: Some(session as Arc<dyn ToolsetSession>),
        })
    }
}
