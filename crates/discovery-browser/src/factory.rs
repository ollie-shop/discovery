//! `BrowserFactory`: one isolated browser session per agent (`ToolsetFactory`).

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use async_trait::async_trait;
use discovery_core::{
    RunContext, ToolError, ToolRegistry, Toolset, ToolsetFactory, ToolsetSession,
};
use discovery_integrations::command::{self, CommandSpec};

use crate::config::{BrowserConfig, DraftMode};
use crate::draft::draft_tools;
use crate::runtime::{
    self, EventProgress, Launcher, PLAYWRIGHT_CORE_VERSION, Progress, RuntimeError, RuntimeOptions,
};
use crate::session::{BrowserSession, host_matches, slug};
use crate::tools::browser_tools;

pub struct BrowserFactory {
    cfg: BrowserConfig,
    counter: AtomicU32,
    /// Resolved once (first session or [`BrowserFactory::launcher`]), shared by every session.
    launcher: tokio::sync::Mutex<Option<Arc<Launcher>>>,
}

/// One line of `discovery doctor` (`ok`: `Some(true)` ✔, `Some(false)` ✗, `None` ·).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckLine {
    pub ok: Option<bool>,
    pub label: &'static str,
    pub detail: String,
}

impl CheckLine {
    fn new(ok: Option<bool>, label: &'static str, detail: impl Into<String>) -> CheckLine {
        CheckLine {
            ok,
            label,
            detail: detail.into(),
        }
    }
}

impl BrowserFactory {
    pub fn new(cfg: BrowserConfig) -> Self {
        BrowserFactory {
            cfg,
            counter: AtomicU32::new(0),
            launcher: tokio::sync::Mutex::new(None),
        }
    }

    pub fn config(&self) -> &BrowserConfig {
        &self.cfg
    }

    /// Where the managed runtime lives and whether it may download.
    pub fn runtime_options(&self) -> Result<RuntimeOptions, RuntimeError> {
        RuntimeOptions::from_config(&self.cfg)
    }

    /// Pick the launcher and install what it needs (downloads when `auto_download`), once.
    /// Call it before a run's UI starts to show download progress there.
    pub async fn launcher(&self, progress: &dyn Progress) -> Result<Arc<Launcher>, RuntimeError> {
        let mut slot = self.launcher.lock().await;
        if let Some(l) = slot.as_ref() {
            return Ok(l.clone());
        }
        let opts = self.runtime_options()?;
        let l = Arc::new(runtime::resolve_launcher(&self.cfg, &opts, progress).await?);
        tracing::info!(launcher = %l.describe(), "browser runtime ready");
        *slot = Some(l.clone());
        Ok(l)
    }

    /// What would stop a session from starting, without downloading anything (`None`: it can
    /// start, possibly after an automatic download).
    pub async fn blocker(&self) -> Option<RuntimeError> {
        match self.runtime_options() {
            Ok(opts) => runtime::blocker(&self.cfg, &opts).await,
            Err(e) => Some(e),
        }
    }

    /// Start a session and return it with its tool registry (what `create` wraps).
    pub async fn open(
        &self,
        run: &RunContext,
        label: &str,
    ) -> Result<(Arc<BrowserSession>, ToolRegistry), ToolError> {
        let launcher = self
            .launcher(&EventProgress::new(run.events.clone()))
            .await
            .map_err(|e| ToolError::Unavailable(format!("browser runtime: {e}")))?;
        let n = self.counter.fetch_add(1, Ordering::SeqCst) + 1;
        let dir_name = format!("{}-{n}", slug(label));
        let output_dir = match &self.cfg.output_dir {
            Some(base) => base.join(&dir_name),
            None => run.paths.evidence_dir().join("browser").join(&dir_name),
        };
        let (device, ua) = self.cfg.device_for_label(label);
        let mut cfg = self.cfg.clone();
        cfg.draft = effective_draft(&cfg.draft, label, &run.target.hosts);
        let session = Arc::new(
            BrowserSession::start(cfg, launcher, run.clone(), label, output_dir, device, ua)
                .await?,
        );
        let mut tools = ToolRegistry::new();
        tools.extend(browser_tools(&session));
        tools.extend(draft_tools(&session));
        Ok((session, tools))
    }

    /// Environment check for `discovery doctor`: which Node and which `playwright-core` a run
    /// uses (installing them when `auto_download` is on), whether the server starts, and which
    /// browser it drives.
    pub async fn check(&self, progress: &dyn Progress) -> Vec<CheckLine> {
        let mut lines = vec![];
        let launcher = match self.launcher(progress).await {
            Ok(l) => l,
            Err(e) => {
                // Without a browser the runtime is still installed: say which one it is.
                if matches!(e, RuntimeError::NoBrowser(_))
                    && let Some(rt) = self.installed_runtime().await
                {
                    lines.extend(runtime_lines(&rt));
                }
                lines.push(CheckLine::new(Some(false), e.part(), e.to_string()));
                return lines;
            }
        };
        match &launcher.runtime {
            Some(rt) => lines.extend(runtime_lines(rt)),
            None => lines.push(CheckLine::new(None, "launcher", launcher.describe())),
        }
        let out = command::run(
            &CommandSpec::new(&launcher.program)
                .args(launcher.args.iter().cloned())
                .arg("--version")
                .timeout_secs(120),
        )
        .await;
        match out {
            Ok(o) if o.success() => lines.push(CheckLine::new(
                Some(true),
                "mcp server",
                format!(
                    "Playwright MCP starts ({})",
                    o.stdout.trim().lines().last().unwrap_or("?")
                ),
            )),
            Ok(o) => lines.push(CheckLine::new(
                Some(false),
                "mcp server",
                format!(
                    "Playwright MCP did not run ({}): {}",
                    if o.timed_out {
                        "timed out".to_string()
                    } else {
                        format!("exit {:?}", o.status)
                    },
                    o.stderr.lines().last().unwrap_or("").trim()
                ),
            )),
            Err(e) => lines.push(CheckLine::new(Some(false), "mcp server", format!("{e:#}"))),
        }
        let browser = match (launcher.browser.as_deref(), self.cfg.browser.as_str()) {
            (Some("chromium"), _) => {
                let version = launcher
                    .runtime
                    .as_ref()
                    .and_then(|rt| rt.chromium())
                    .unwrap_or_else(|| "?".into());
                CheckLine::new(
                    Some(true),
                    "browser",
                    format!(
                        "chromium {version} (Google Chrome not found; installed by `discovery browser install`)"
                    ),
                )
            }
            (_, "chrome") => match runtime::find_chrome() {
                Some(p) => {
                    CheckLine::new(Some(true), "browser", format!("chrome at {}", p.display()))
                }
                None => CheckLine::new(Some(false), "browser", runtime::NO_CHROME),
            },
            (_, other) => {
                CheckLine::new(None, "browser", format!("{other} (managed by Playwright)"))
            }
        };
        lines.push(browser);
        lines.push(CheckLine::new(None, "browser cfg", self.describe()));
        lines
    }
}

impl BrowserFactory {
    /// The runtime already in the cache for this machine's Node choice (never downloads).
    async fn installed_runtime(&self) -> Option<runtime::Runtime> {
        let opts = self.runtime_options().ok()?;
        let custom = self.cfg.command.as_deref().filter(|c| !c.is_empty());
        let system = runtime::probe_system_node().await;
        match runtime::plan_launcher(custom, system) {
            runtime::LauncherPlan::Node(choice) => {
                runtime::ensure_runtime(choice, &opts, false, &runtime::NoProgress)
                    .await
                    .ok()
            }
            runtime::LauncherPlan::Command(_) => None,
        }
    }
}

/// `node` and `playwright` lines of `doctor`.
fn runtime_lines(rt: &runtime::Runtime) -> [CheckLine; 2] {
    [
        CheckLine::new(Some(true), "node", rt.node.to_string()),
        CheckLine::new(
            Some(true),
            "playwright",
            format!(
                "playwright-core {PLAYWRIGHT_CORE_VERSION} at {}",
                rt.playwright_dir.display()
            ),
        ),
    ]
}

#[async_trait]
impl ToolsetFactory for BrowserFactory {
    fn describe(&self) -> String {
        let launcher = match self.cfg.command.as_deref() {
            // Only the program: arguments may carry tokens, and this line reaches logs.
            Some(cmd) if !cmd.is_empty() => format!("custom launcher `{}`", cmd[0]),
            _ => format!("playwright-core@{PLAYWRIGHT_CORE_VERSION}"),
        };
        format!(
            "{launcher} ({}, {}, default device {}, transactions {}, draft {})",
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

/// The draft mode a session actually gets. WebMCP draft params change the page (and register
/// its checkout tools), so only drafter sessions (`draft-…` labels) get them, and only when a
/// target host is one where the page's draft mode arms (`hosts`; empty = any). Everything else
/// falls back to CSS/JS injection: recon and tasters see the real experience.
pub(crate) fn effective_draft(mode: &DraftMode, label: &str, target_hosts: &[String]) -> DraftMode {
    let DraftMode::WebMcp { hosts, .. } = mode else {
        return mode.clone();
    };
    let armed = hosts.is_empty()
        || target_hosts
            .iter()
            .any(|t| hosts.iter().any(|p| host_matches(t, p)));
    if label.starts_with("draft") && armed {
        mode.clone()
    } else {
        DraftMode::Inject
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn webmcp(hosts: &[&str]) -> DraftMode {
        DraftMode::WebMcp {
            url_params: BTreeMap::from([("draft".into(), "on".into())]),
            hosts: hosts.iter().map(|h| h.to_string()).collect(),
        }
    }

    #[test]
    fn webmcp_only_for_drafters_on_armed_hosts() {
        let preview = vec!["web-abc123-team.vercel.app".to_string()];
        let prod = vec!["www.store.com".to_string()];
        let gated = webmcp(&["*.vercel.app", "localhost"]);
        assert_eq!(effective_draft(&gated, "draft-H-001", &preview), gated);
        assert_eq!(
            effective_draft(&gated, "draft-H-001", &prod),
            DraftMode::Inject
        );
        assert_eq!(
            effective_draft(&gated, "taster-1", &preview),
            DraftMode::Inject
        );
        assert_eq!(
            effective_draft(&gated, "recon", &preview),
            DraftMode::Inject
        );
        let open = webmcp(&[]);
        assert_eq!(effective_draft(&open, "draft-H-002", &prod), open);
        assert_eq!(
            effective_draft(&DraftMode::Disabled, "draft-H-001", &prod),
            DraftMode::Disabled
        );
        let local = vec!["localhost".to_string()];
        assert_eq!(effective_draft(&gated, "draft-H-003", &local), gated);
    }
}
