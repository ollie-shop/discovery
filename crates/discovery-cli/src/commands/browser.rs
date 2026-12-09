//! `discovery browser install` and the terminal progress of runtime downloads.

use std::io::{IsTerminal, Write};
use std::sync::Mutex;

use discovery_browser::runtime::{self, LauncherPlan};
use discovery_browser::{BrowserConfig, PLAYWRIGHT_CORE_VERSION, Progress, RuntimeOptions};

/// Download progress on stderr: a line that updates in place on a terminal, 25% steps
/// otherwise (logs, CI).
pub struct StderrProgress {
    tty: bool,
    /// (what, last 25% step printed, finished)
    last: Mutex<Option<(String, u64, bool)>>,
}

impl StderrProgress {
    pub fn new() -> Self {
        StderrProgress {
            tty: std::io::stderr().is_terminal(),
            last: Mutex::new(None),
        }
    }
}

impl Default for StderrProgress {
    fn default() -> Self {
        Self::new()
    }
}

impl Progress for StderrProgress {
    fn message(&self, msg: &str) {
        eprintln!("browser: {msg}");
    }

    fn download(&self, what: &str, done: u64, total: Option<u64>) {
        let Ok(mut last) = self.last.lock() else {
            return;
        };
        let same = last.as_ref().filter(|(w, _, _)| w == what);
        if same.is_some_and(|(_, _, finished)| *finished) {
            return;
        }
        let finished = total.is_some_and(|t| done >= t);
        let size = match total {
            Some(t) => format!(
                "{} / {} ({}%)",
                runtime::megabytes(done),
                runtime::megabytes(t),
                done.saturating_mul(100) / t.max(1)
            ),
            None => runtime::megabytes(done),
        };
        if self.tty {
            eprint!("\r\x1b[2K  {what}: {size}");
            if finished {
                eprintln!();
            }
            let _ = std::io::stderr().flush();
            *last = Some((what.to_string(), 0, finished));
            return;
        }
        let step = total
            .filter(|t| *t > 0)
            .map(|t| (done.saturating_mul(4) / t).min(4))
            .unwrap_or(0);
        if same.is_some_and(|(_, s, _)| *s >= step) && !finished {
            return;
        }
        eprintln!("  {what}: {size}");
        *last = Some((what.to_string(), step, finished));
    }
}

/// `discovery browser install`: put the pinned Node (when `node` on PATH is missing or older
/// than 20) and playwright-core in the cache, and Chromium when Google Chrome is missing.
/// Explicit, so it downloads even when automatic downloads are off.
pub async fn cmd_install(with_deps: bool) -> anyhow::Result<()> {
    let browser_cfg = BrowserConfig::default();
    let opts = RuntimeOptions::from_config(&browser_cfg)?;
    let progress = StderrProgress::new();
    let system = runtime::probe_system_node().await;
    let choice = match runtime::plan_launcher(None, system) {
        LauncherPlan::Node(choice) => choice,
        LauncherPlan::Command(_) => anyhow::bail!("a custom browser command needs no install"),
    };
    let rt = runtime::ensure_runtime(choice, &opts, true, &progress).await?;
    println!("✔ node           {}", rt.node);
    println!(
        "✔ playwright     playwright-core {PLAYWRIGHT_CORE_VERSION} at {}",
        rt.playwright_dir.display()
    );
    if let Some(chrome) = runtime::find_chrome() {
        println!(
            "✔ browser        Google Chrome at {}: sessions use it, Chromium is not needed",
            chrome.display()
        );
        return Ok(());
    }
    // With `--with-deps` the installer still runs: a cache reused in a fresh container has
    // Chromium but not its system libraries (Playwright skips the download it already has).
    if let Some(v) = rt.chromium().filter(|_| !with_deps) {
        println!(
            "✔ browser        chromium {v} already installed in {}",
            rt.browsers_dir.display()
        );
        return Ok(());
    }
    eprintln!(
        "browser: Google Chrome not found; installing Playwright's Chromium (~150 MB) into {}",
        rt.browsers_dir.display()
    );
    let version = runtime::install_chromium(&rt, with_deps).await?;
    println!(
        "✔ browser        chromium {version} in {}: sessions use --browser chromium",
        rt.browsers_dir.display()
    );
    Ok(())
}
