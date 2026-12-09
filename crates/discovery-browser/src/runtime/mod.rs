//! The browser runtime: which Node runs which Playwright MCP server (ADR 0019).
//!
//! Launcher order:
//! 1. `browser.command`, when set, as is (the user owns that Playwright);
//! 2. `node` on PATH when it is at least [`MIN_NODE_MAJOR`], running our cached, pinned
//!    `playwright-core` (`lib/entry/mcp.js`);
//! 3. otherwise the pinned Node, downloaded into the cache, running the same `playwright-core`.
//!
//! Downloads come from nodejs.org and registry.npmjs.org, are checked against hashes compiled
//! into the binary before anything is unpacked, are unpacked into a staging folder inside the
//! cache, and are renamed into place only when complete, so a crash never leaves a runtime that
//! looks installed. One folder per version: `node-v<version>-<platform>/`,
//! `playwright-core-<version>/`, and Playwright's own browsers under `ms-playwright/`.

mod archive;
mod fetch;
pub mod pins;

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;

pub use pins::{MIN_NODE_MAJOR, NODE_VERSION, PLAYWRIGHT_CORE_INTEGRITY, PLAYWRIGHT_CORE_VERSION};

use crate::config::BrowserConfig;
use fetch::Expected;
use pins::NodeFile;

/// What the managed runtime reports and why it may refuse to start.
#[derive(Debug, thiserror::Error)]
pub enum RuntimeError {
    #[error(
        "no managed Node.js for {0}: install Node.js {MIN_NODE_MAJOR} or later (https://nodejs.org) so `node` is on PATH"
    )]
    UnsupportedPlatform(String),
    #[error("{what} is missing and automatic downloads are off. {hint}")]
    DownloadsOff { what: String, hint: String },
    #[error("downloading {url} failed: {reason}")]
    Download { url: String, reason: String },
    #[error(
        "{what}: the download does not match the pinned hash (expected {expected}, got {actual}); nothing was installed"
    )]
    HashMismatch {
        what: String,
        expected: String,
        actual: String,
    },
    #[error("unsafe or broken archive: {0}")]
    Archive(String),
    #[error("{}: {source}", path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("no cache folder for the browser runtime (is HOME set?)")]
    NoCacheDir,
    #[error("{0}")]
    NoBrowser(String),
    #[error("{0}")]
    Install(String),
}

impl RuntimeError {
    /// Which part of the runtime failed, for `doctor`: `node`, `playwright`, `browser` or
    /// `runtime`.
    pub fn part(&self) -> &'static str {
        let playwright = |s: &str| s.contains("playwright-core");
        match self {
            RuntimeError::NoBrowser(_) | RuntimeError::Install(_) => "browser",
            RuntimeError::UnsupportedPlatform(_) => "node",
            RuntimeError::DownloadsOff { what, .. } | RuntimeError::HashMismatch { what, .. } => {
                if playwright(what) {
                    "playwright"
                } else {
                    "node"
                }
            }
            RuntimeError::Download { url, .. } => {
                if playwright(url) {
                    "playwright"
                } else {
                    "node"
                }
            }
            RuntimeError::Archive(_) | RuntimeError::Io { .. } | RuntimeError::NoCacheDir => {
                "runtime"
            }
        }
    }

    pub(crate) fn io(path: &Path, source: std::io::Error) -> RuntimeError {
        RuntimeError::Io {
            path: path.to_path_buf(),
            source,
        }
    }
}

/// Where downloads report to. Both methods default to doing nothing.
pub trait Progress: Send + Sync {
    /// A one-line status ("downloading Node.js 24.24.0 from …").
    fn message(&self, _msg: &str) {}
    /// Bytes received so far (called a few times per second at most, and once at the end).
    fn download(&self, _what: &str, _done: u64, _total: Option<u64>) {}
}

/// Reports nothing.
pub struct NoProgress;
impl Progress for NoProgress {}

/// Logs downloads to the run's event stream, at most every 25%.
pub(crate) struct EventProgress {
    events: discovery_core::EventBus,
    last: Mutex<Option<(String, u64)>>,
}

impl EventProgress {
    pub(crate) fn new(events: discovery_core::EventBus) -> Self {
        EventProgress {
            events,
            last: Mutex::new(None),
        }
    }
}

impl Progress for EventProgress {
    fn message(&self, msg: &str) {
        self.events.log(
            discovery_core::event::LogLevel::Info,
            format!("browser: {msg}"),
        );
    }

    fn download(&self, what: &str, done: u64, total: Option<u64>) {
        let Some(total) = total.filter(|t| *t > 0) else {
            return;
        };
        let step = (done.saturating_mul(4) / total).min(4);
        let Ok(mut last) = self.last.lock() else {
            return;
        };
        if last.as_ref().is_some_and(|(w, s)| w == what && *s >= step) {
            return;
        }
        *last = Some((what.to_string(), step));
        self.events.log(
            discovery_core::event::LogLevel::Info,
            format!(
                "browser: downloading {what}: {}% of {}",
                step * 25,
                megabytes(total)
            ),
        );
    }
}

/// `12.3 MB`.
pub fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.0)
}

/// A Node version (`v20.11.1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct NodeVersion {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl NodeVersion {
    /// Parse `node --version` output: `v20.11.1`, `20.11.1`, `v26.0.0-nightly2026…`.
    pub fn parse(s: &str) -> Option<NodeVersion> {
        let s = s.trim();
        let s = s.strip_prefix('v').unwrap_or(s);
        let mut parts = s.splitn(3, '.');
        let num = |p: Option<&str>| -> Option<u64> {
            let digits: String = p?.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()
        };
        let major = num(parts.next())?;
        let minor = num(parts.next())?;
        let patch = num(parts.next())?;
        Some(NodeVersion {
            major,
            minor,
            patch,
        })
    }
}

impl fmt::Display for NodeVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "v{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// A `node` found on PATH.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemNode {
    pub path: PathBuf,
    /// `None` when `node --version` failed or printed something unexpected.
    pub version: Option<NodeVersion>,
}

/// Which Node a session will run on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeChoice {
    /// `node` on PATH, recent enough.
    System(SystemNode),
    /// The pinned Node from the cache. `system` is a `node` on PATH that is too old or broken.
    Managed { system: Option<SystemNode> },
}

/// How Playwright MCP is launched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LauncherPlan {
    /// `browser.command`, as configured.
    Command(Vec<String>),
    /// Our pinned `playwright-core` on this Node.
    Node(NodeChoice),
}

/// The launcher order (pure, for tests): `command` if set, else `node` on PATH when it is at
/// least [`MIN_NODE_MAJOR`], else the managed Node.
pub fn plan_launcher(command: Option<&[String]>, system: Option<SystemNode>) -> LauncherPlan {
    if let Some(cmd) = command.filter(|c| !c.is_empty()) {
        return LauncherPlan::Command(cmd.to_vec());
    }
    match system {
        Some(n) if n.version.is_some_and(|v| v.major >= MIN_NODE_MAJOR) => {
            LauncherPlan::Node(NodeChoice::System(n))
        }
        other => LauncherPlan::Node(NodeChoice::Managed { system: other }),
    }
}

/// `node` on PATH and its version.
pub async fn probe_system_node() -> Option<SystemNode> {
    let path = which::which("node").ok()?;
    let out = tokio::time::timeout(
        Duration::from_secs(10),
        tokio::process::Command::new(&path)
            .arg("--version")
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await;
    let version = match out {
        Ok(Ok(o)) if o.status.success() => NodeVersion::parse(&String::from_utf8_lossy(&o.stdout)),
        _ => None,
    };
    Some(SystemNode { path, version })
}

/// Where the runtime lives and whether it may download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeOptions {
    pub cache_dir: PathBuf,
    pub auto_download: bool,
}

impl RuntimeOptions {
    pub fn from_config(cfg: &BrowserConfig) -> Result<RuntimeOptions, RuntimeError> {
        let cache_dir = match &cfg.cache_dir {
            Some(d) => d.clone(),
            None => default_cache_dir().ok_or(RuntimeError::NoCacheDir)?,
        };
        // Sessions start Node from their own folder, so the script path must not be relative.
        let cache_dir =
            std::path::absolute(&cache_dir).map_err(|e| RuntimeError::io(&cache_dir, e))?;
        Ok(RuntimeOptions {
            cache_dir,
            auto_download: cfg.auto_download,
        })
    }

    /// Playwright's browsers (`PLAYWRIGHT_BROWSERS_PATH` for our sessions and installer).
    pub fn browsers_dir(&self) -> PathBuf {
        self.cache_dir.join("ms-playwright")
    }

    pub fn playwright_dir(&self) -> PathBuf {
        self.cache_dir.join(playwright_artifact().dir_name)
    }

    /// The managed Node's folder for this machine, if we pin one.
    pub fn managed_node_dir(&self) -> Option<PathBuf> {
        node_artifact().map(|a| self.cache_dir.join(a.dir_name))
    }
}

/// The platform cache folder: `~/Library/Caches/shop.ollie.discovery/runtime` (macOS),
/// `~/.cache/discovery/runtime` (Linux), `%LOCALAPPDATA%\ollie\discovery\cache\runtime`.
pub fn default_cache_dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("shop", "ollie", "discovery")
        .map(|d| d.cache_dir().join("runtime"))
}

/// One pinned download.
#[derive(Debug, Clone)]
pub(crate) struct Artifact {
    /// `Node.js 24.24.0`.
    what: String,
    url: String,
    expected: Expected,
    /// Folder name under the cache.
    dir_name: String,
    layout: Layout,
    /// A file (relative to the folder) that exists only in a complete install.
    ready_file: PathBuf,
}

#[derive(Debug, Clone)]
enum Layout {
    /// `.tar.gz` whose content is under one `top` folder.
    TarGz { top: String },
    /// A single executable, saved as `name`.
    Exe { name: String },
}

impl Artifact {
    fn home(&self, cache: &Path) -> PathBuf {
        cache.join(&self.dir_name)
    }

    fn is_ready(&self, cache: &Path) -> bool {
        self.home(cache).join(&self.ready_file).is_file()
    }
}

fn node_artifact() -> Option<Artifact> {
    pins::node_pin_here().map(|pin| {
        let dir_name = format!("node-v{NODE_VERSION}-{}", pin.platform);
        let (layout, ready_file) = match pin.kind {
            NodeFile::TarGz => (
                Layout::TarGz {
                    top: dir_name.clone(),
                },
                PathBuf::from("bin").join("node"),
            ),
            NodeFile::Exe => (
                Layout::Exe {
                    name: "node.exe".into(),
                },
                PathBuf::from("node.exe"),
            ),
        };
        Artifact {
            what: format!("Node.js {NODE_VERSION}"),
            url: format!("{}/v{NODE_VERSION}/{}", pins::NODE_DIST_URL, pin.file),
            expected: Expected::sha256_hex(pin.sha256),
            dir_name,
            layout,
            ready_file,
        }
    })
}

fn playwright_artifact() -> Artifact {
    Artifact {
        what: format!("playwright-core {PLAYWRIGHT_CORE_VERSION}"),
        url: format!(
            "{}/playwright-core/-/playwright-core-{PLAYWRIGHT_CORE_VERSION}.tgz",
            pins::NPM_REGISTRY_URL
        ),
        // A malformed pin fails closed: an empty hash matches no download.
        expected: Expected::npm_integrity(PLAYWRIGHT_CORE_INTEGRITY)
            .unwrap_or_else(|_| Expected::Sha512Base64(String::new())),
        dir_name: format!("playwright-core-{PLAYWRIGHT_CORE_VERSION}"),
        layout: Layout::TarGz {
            top: "package".into(),
        },
        ready_file: ["lib", "entry", "mcp.js"].iter().collect(),
    }
}

/// One install at a time in this process; across processes the final rename decides.
static INSTALL_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Make sure `art` is in the cache, downloading it when allowed. Returns its folder.
async fn ensure_artifact(
    art: &Artifact,
    cache: &Path,
    allow_download: bool,
    hint: &str,
    progress: &dyn Progress,
) -> Result<PathBuf, RuntimeError> {
    let home = art.home(cache);
    if art.is_ready(cache) {
        return Ok(home);
    }
    if !allow_download {
        return Err(RuntimeError::DownloadsOff {
            what: art.what.clone(),
            hint: hint.to_string(),
        });
    }
    let _guard = INSTALL_LOCK.lock().await;
    if art.is_ready(cache) {
        return Ok(home);
    }
    std::fs::create_dir_all(cache).map_err(|e| RuntimeError::io(cache, e))?;
    remove_stale_staging(cache);
    let staging = tempfile::Builder::new()
        .prefix(STAGING_PREFIX)
        .tempdir_in(cache)
        .map_err(|e| RuntimeError::io(cache, e))?;
    let file = staging.path().join("download");
    progress.message(&format!("downloading {} from {}", art.what, art.url));
    fetch::download(&art.url, &file, &art.what, progress).await?;
    let (art2, staging_dir, cache2) = (
        art.clone(),
        staging.path().to_path_buf(),
        cache.to_path_buf(),
    );
    let home =
        tokio::task::spawn_blocking(move || install_verified(&file, &art2, &staging_dir, &cache2))
            .await
            .map_err(|e| RuntimeError::Install(format!("install task failed: {e}")))??;
    progress.message(&format!("installed {} in {}", art.what, home.display()));
    Ok(home)
}

const STAGING_PREFIX: &str = ".staging-";

/// Remove staging folders a crashed install left behind. Only those older than a day: a
/// folder's age is all we know, and another process's slow install must be left alone.
fn remove_stale_staging(cache: &Path) {
    let Ok(rd) = std::fs::read_dir(cache) else {
        return;
    };
    for e in rd.flatten() {
        let stale = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > Duration::from_secs(24 * 3600));
        if stale && e.file_name().to_string_lossy().starts_with(STAGING_PREFIX) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// Check `file` against the pinned hash, then unpack it under `staging` and rename the result
/// into `cache`. Nothing is unpacked when the hash differs.
fn install_verified(
    file: &Path,
    art: &Artifact,
    staging: &Path,
    cache: &Path,
) -> Result<PathBuf, RuntimeError> {
    fetch::verify_file(file, &art.expected, &art.what)?;
    let unpack = staging.join("unpacked");
    std::fs::create_dir_all(&unpack).map_err(|e| RuntimeError::io(&unpack, e))?;
    let src = match &art.layout {
        Layout::TarGz { top } => {
            archive::extract_tar_gz(file, &unpack)?;
            unpack.join(top)
        }
        Layout::Exe { name } => {
            let dir = unpack.join(&art.dir_name);
            std::fs::create_dir_all(&dir).map_err(|e| RuntimeError::io(&dir, e))?;
            let exe = dir.join(name);
            std::fs::rename(file, &exe).map_err(|e| RuntimeError::io(&exe, e))?;
            dir
        }
    };
    if !src.join(&art.ready_file).is_file() {
        return Err(RuntimeError::Archive(format!(
            "{} has no {}",
            art.what,
            art.ready_file.display()
        )));
    }
    let home = art.home(cache);
    match std::fs::rename(&src, &home) {
        Ok(()) => Ok(home),
        // Another process finished the same install first.
        Err(_) if art.is_ready(cache) => Ok(home),
        Err(e) => Err(RuntimeError::io(&home, e)),
    }
}

/// Whether a node is the system one or ours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeSource {
    System,
    Managed,
}

/// The Node a run uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeInfo {
    pub source: NodeSource,
    pub version: String,
    pub path: PathBuf,
    /// Why the managed Node is used ("no `node` on PATH", "`node` on PATH is v18.19.0, …").
    pub note: Option<String>,
}

impl fmt::Display for NodeInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let source = match self.source {
            NodeSource::System => "system",
            NodeSource::Managed => "managed",
        };
        write!(f, "{source} {} at {}", self.version, self.path.display())?;
        if let Some(n) = &self.note {
            write!(f, " ({n})")?;
        }
        Ok(())
    }
}

fn managed_reason(system: &Option<SystemNode>) -> String {
    match system {
        None => "no `node` on PATH".into(),
        Some(SystemNode {
            version: Some(v), ..
        }) => format!("`node` on PATH is {v}, older than {MIN_NODE_MAJOR}"),
        Some(SystemNode { path, .. }) => {
            format!("`{}` --version did not answer", path.display())
        }
    }
}

/// An installed runtime: a Node plus our `playwright-core`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Runtime {
    pub node: NodeInfo,
    pub playwright_dir: PathBuf,
    pub browsers_dir: PathBuf,
}

impl Runtime {
    /// The Playwright MCP server script.
    pub fn mcp_entry(&self) -> PathBuf {
        self.playwright_dir.join("lib").join("entry").join("mcp.js")
    }

    /// `playwright-core`'s own CLI (browser installer).
    pub fn installer(&self) -> PathBuf {
        self.playwright_dir.join("cli.js")
    }

    /// The Chromium version our `playwright-core` installed under `browsers_dir`, if complete.
    pub fn chromium(&self) -> Option<String> {
        chromium_installed(&self.playwright_dir, &self.browsers_dir)
    }

    /// The command line that starts Playwright MCP, choosing Chromium when `browser` is
    /// `chrome` and Chrome is missing but `discovery browser install` put Chromium in place.
    pub fn launcher(&self, browser: &str) -> Result<Launcher, RuntimeError> {
        let chrome = browser == "chrome" && find_chrome().is_some();
        let chromium = browser == "chrome" && !chrome && self.chromium().is_some();
        let browser = pick_browser(browser, chrome, chromium)?;
        Ok(Launcher {
            program: self.node.path.to_string_lossy().into_owned(),
            args: vec![self.mcp_entry().to_string_lossy().into_owned()],
            env: BTreeMap::from([(
                "PLAYWRIGHT_BROWSERS_PATH".to_string(),
                self.browsers_dir.to_string_lossy().into_owned(),
            )]),
            browser,
            runtime: Some(self.clone()),
        })
    }
}

/// `--browser` override: `None` keeps the configured browser; `chromium` replaces a missing
/// Chrome when Chromium is installed; neither is an error that says what to install.
pub(crate) fn pick_browser(
    requested: &str,
    chrome_found: bool,
    chromium_installed: bool,
) -> Result<Option<String>, RuntimeError> {
    if requested != "chrome" || chrome_found {
        return Ok(None);
    }
    if chromium_installed {
        return Ok(Some("chromium".into()));
    }
    Err(RuntimeError::NoBrowser(NO_CHROME.into()))
}

pub(crate) const NO_CHROME: &str = "Google Chrome not found: install Google Chrome, or run `discovery browser install` to download Chromium for Playwright (~150 MB)";

/// How to start the Playwright MCP server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launcher {
    pub program: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    /// Replaces the configured `--browser` (Chromium instead of a missing Chrome).
    pub browser: Option<String>,
    /// `None` for a custom `browser.command`.
    pub runtime: Option<Runtime>,
}

impl Launcher {
    /// `browser.command`, as configured (program + leading args).
    pub fn custom(command: &[String]) -> Launcher {
        Launcher {
            program: command.first().cloned().unwrap_or_default(),
            args: command.iter().skip(1).cloned().collect(),
            env: BTreeMap::new(),
            browser: None,
            runtime: None,
        }
    }

    /// One line for logs and `doctor`.
    pub fn describe(&self) -> String {
        match &self.runtime {
            Some(rt) => format!(
                "playwright-core {PLAYWRIGHT_CORE_VERSION} on {} node {}",
                match rt.node.source {
                    NodeSource::System => "system",
                    NodeSource::Managed => "managed",
                },
                rt.node.version
            ),
            // Only the program: arguments may carry tokens, and this line reaches logs.
            None => format!(
                "custom command `{}` ({} argument(s))",
                self.program,
                self.args.len()
            ),
        }
    }
}

/// Install (or find) Node and `playwright-core` for `choice`. `allow_download` false turns a
/// missing piece into [`RuntimeError::DownloadsOff`] naming what to install.
pub async fn ensure_runtime(
    choice: NodeChoice,
    opts: &RuntimeOptions,
    allow_download: bool,
    progress: &dyn Progress,
) -> Result<Runtime, RuntimeError> {
    let node = match choice {
        NodeChoice::System(n) => NodeInfo {
            source: NodeSource::System,
            version: n
                .version
                .map(|v| v.to_string())
                .unwrap_or_else(|| "?".into()),
            path: n.path,
            note: None,
        },
        NodeChoice::Managed { system } => {
            let art = node_artifact().ok_or_else(|| {
                RuntimeError::UnsupportedPlatform(format!(
                    "{}/{}",
                    std::env::consts::OS,
                    std::env::consts::ARCH
                ))
            })?;
            let hint = format!(
                "Install Node.js {MIN_NODE_MAJOR} or later (https://nodejs.org) so `node` is on PATH, or run `discovery browser install` to download Node.js {NODE_VERSION} into {}.",
                opts.cache_dir.display()
            );
            let home = ensure_artifact(&art, &opts.cache_dir, allow_download, &hint, progress)
                .await
                .map_err(|e| with_reason(e, &system))?;
            NodeInfo {
                source: NodeSource::Managed,
                version: format!("v{NODE_VERSION}"),
                path: home.join(&art.ready_file),
                note: Some(managed_reason(&system)),
            }
        }
    };
    let art = playwright_artifact();
    let hint = format!(
        "Run `discovery browser install` to download it into {}.",
        opts.cache_dir.display()
    );
    let playwright_dir =
        ensure_artifact(&art, &opts.cache_dir, allow_download, &hint, progress).await?;
    Ok(Runtime {
        node,
        playwright_dir,
        browsers_dir: opts.browsers_dir(),
    })
}

/// Prefix a "downloads off" error for Node with why the system node was not used.
fn with_reason(e: RuntimeError, system: &Option<SystemNode>) -> RuntimeError {
    match e {
        RuntimeError::DownloadsOff { what, hint } => RuntimeError::DownloadsOff {
            what: format!("{what} ({})", managed_reason(system)),
            hint,
        },
        other => other,
    }
}

/// Pick and prepare the launcher for `cfg` (downloads when `opts.auto_download`).
pub async fn resolve_launcher(
    cfg: &BrowserConfig,
    opts: &RuntimeOptions,
    progress: &dyn Progress,
) -> Result<Launcher, RuntimeError> {
    let custom = cfg.command.as_deref().filter(|c| !c.is_empty());
    let system = if custom.is_some() {
        None
    } else {
        probe_system_node().await
    };
    match plan_launcher(custom, system) {
        LauncherPlan::Command(cmd) => Ok(Launcher::custom(&cmd)),
        LauncherPlan::Node(choice) => {
            let rt = ensure_runtime(choice, opts, opts.auto_download, progress).await?;
            rt.launcher(&cfg.browser)
        }
    }
}

/// What a run would need, without downloading anything: `None` when the browser can start
/// (possibly after an automatic download), or the error that would stop it.
pub async fn blocker(cfg: &BrowserConfig, opts: &RuntimeOptions) -> Option<RuntimeError> {
    let custom = cfg.command.as_deref().filter(|c| !c.is_empty());
    let system = if custom.is_some() {
        None
    } else {
        probe_system_node().await
    };
    let LauncherPlan::Node(choice) = plan_launcher(custom, system) else {
        return None;
    };
    if opts.auto_download {
        if matches!(choice, NodeChoice::Managed { .. }) && node_artifact().is_none() {
            return Some(RuntimeError::UnsupportedPlatform(format!(
                "{}/{}",
                std::env::consts::OS,
                std::env::consts::ARCH
            )));
        }
        // Chromium is only ever installed explicitly, so a missing Chrome is known now.
        let chromium = chromium_installed(&opts.playwright_dir(), &opts.browsers_dir()).is_some();
        let chrome = cfg.browser == "chrome" && find_chrome().is_some();
        return pick_browser(&cfg.browser, chrome, chromium).err();
    }
    match ensure_runtime(choice, opts, false, &NoProgress).await {
        Ok(rt) => rt.launcher(&cfg.browser).err(),
        Err(e) => Some(e),
    }
}

/// The installed Chrome, where Playwright's `chrome` channel looks for it.
pub fn find_chrome() -> Option<PathBuf> {
    let mut candidates = vec![
        PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),
        PathBuf::from("/opt/google/chrome/chrome"),
        PathBuf::from("C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe"),
        PathBuf::from("C:\\Program Files (x86)\\Google\\Chrome\\Application\\chrome.exe"),
    ];
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        candidates.push(PathBuf::from(local).join("Google\\Chrome\\Application\\chrome.exe"));
    }
    if let Some(home) = directories::BaseDirs::new() {
        candidates.push(
            home.home_dir()
                .join("Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),
        );
    }
    candidates.into_iter().find(|p| p.exists()).or_else(|| {
        ["google-chrome", "google-chrome-stable"]
            .iter()
            .find_map(|b| which::which(b).ok())
    })
}

/// The Chromium version `playwright-core` in `playwright_dir` uses, when both its `chromium`
/// and `chromium-headless-shell` builds are fully installed under `browsers_dir`.
pub fn chromium_installed(playwright_dir: &Path, browsers_dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(playwright_dir.join("browsers.json")).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    let browsers = json.get("browsers")?.as_array()?;
    let find = |name: &str| {
        browsers
            .iter()
            .find(|b| b.get("name").and_then(|n| n.as_str()) == Some(name))
    };
    let mut version = None;
    for (name, folder) in [
        ("chromium", "chromium"),
        ("chromium-headless-shell", "chromium_headless_shell"),
    ] {
        let b = find(name)?;
        let rev = b.get("revision")?.as_str()?;
        let dir = browsers_dir.join(format!("{folder}-{rev}"));
        if !dir.join("INSTALLATION_COMPLETE").is_file() {
            return None;
        }
        if version.is_none() {
            version = b
                .get("browserVersion")
                .and_then(|v| v.as_str())
                .map(str::to_string);
        }
    }
    Some(version.unwrap_or_else(|| "?".into()))
}

/// Run `playwright-core`'s installer for its Chromium (and headless shell) into
/// `rt.browsers_dir`, with the terminal attached so its own progress bars show.
pub async fn install_chromium(rt: &Runtime, with_deps: bool) -> Result<String, RuntimeError> {
    let mut cmd = tokio::process::Command::new(&rt.node.path);
    cmd.arg(rt.installer())
        .arg("install")
        .arg("chromium")
        .env("PLAYWRIGHT_BROWSERS_PATH", &rt.browsers_dir)
        .stdin(Stdio::null());
    if with_deps {
        cmd.arg("--with-deps");
    }
    let status = cmd
        .status()
        .await
        .map_err(|e| RuntimeError::io(&rt.node.path, e))?;
    if !status.success() {
        return Err(RuntimeError::Install(format!(
            "the Chromium installer exited with {status}{}",
            if with_deps || !cfg!(target_os = "linux") {
                ""
            } else {
                " (on Linux, missing system libraries need `--with-deps`, which uses sudo/apt)"
            }
        )));
    }
    rt.chromium().ok_or_else(|| {
        RuntimeError::Install(format!(
            "the installer finished but Chromium is not complete under {}",
            rt.browsers_dir.display()
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::archive::tests::{Item, tar_gz};
    use super::*;

    fn node(v: &str) -> Option<SystemNode> {
        Some(SystemNode {
            path: PathBuf::from("/usr/bin/node"),
            version: NodeVersion::parse(v),
        })
    }

    #[test]
    fn parses_node_versions() {
        let v = NodeVersion::parse("v20.11.1\n").unwrap();
        assert_eq!((v.major, v.minor, v.patch), (20, 11, 1));
        assert_eq!(NodeVersion::parse("18.19.0").unwrap().major, 18);
        assert_eq!(
            NodeVersion::parse("v26.0.0-nightly20261101abc").unwrap(),
            NodeVersion {
                major: 26,
                minor: 0,
                patch: 0
            }
        );
        assert_eq!(
            NodeVersion::parse("v24.24.0").unwrap().to_string(),
            "v24.24.0"
        );
        for bad in [
            "",
            "node",
            "v",
            "vX.1.2",
            "20",
            "20.1",
            "Welcome to Node.js",
        ] {
            assert!(NodeVersion::parse(bad).is_none(), "{bad:?}");
        }
        assert!(NodeVersion::parse("v20.0.0") > NodeVersion::parse("v18.20.4"));
    }

    #[test]
    fn launcher_order() {
        let custom = vec![
            "npx".to_string(),
            "-y".into(),
            "@playwright/mcp@0.0.85".into(),
        ];
        // 1. browser.command wins, whatever node there is.
        assert_eq!(
            plan_launcher(Some(&custom), node("v26.1.0")),
            LauncherPlan::Command(custom.clone())
        );
        // An empty command counts as unset.
        assert!(matches!(
            plan_launcher(Some(&[]), node("v22.0.0")),
            LauncherPlan::Node(NodeChoice::System(_))
        ));
        // 2. node on PATH ≥ 20.
        for v in ["v20.0.0", "v24.24.0", "v26.12.1"] {
            assert!(
                matches!(
                    plan_launcher(None, node(v)),
                    LauncherPlan::Node(NodeChoice::System(_))
                ),
                "{v}"
            );
        }
        // 3. otherwise managed: too old, no node, or a node that did not answer.
        for system in [node("v18.20.4"), node("v19.9.0"), None, node("garbage")] {
            assert_eq!(
                plan_launcher(None, system.clone()),
                LauncherPlan::Node(NodeChoice::Managed { system })
            );
        }
        assert_eq!(
            managed_reason(&node("v18.20.4")),
            "`node` on PATH is v18.20.4, older than 20"
        );
    }

    #[test]
    fn missing_chrome_falls_back_to_installed_chromium_only() {
        assert_eq!(pick_browser("chrome", true, false).unwrap(), None);
        assert_eq!(
            pick_browser("chrome", false, true).unwrap().as_deref(),
            Some("chromium")
        );
        let err = pick_browser("chrome", false, false)
            .unwrap_err()
            .to_string();
        assert!(err.contains("discovery browser install"), "{err}");
        // Other browsers are Playwright's business.
        assert_eq!(pick_browser("firefox", false, false).unwrap(), None);
    }

    fn fake_playwright() -> Vec<u8> {
        tar_gz(&[
            ("package/", Item::Dir),
            ("package/lib/entry/mcp.js", Item::File(b"// mcp")),
            ("package/cli.js", Item::File(b"// cli")),
        ])
    }

    fn artifact(expected: Expected) -> Artifact {
        Artifact {
            expected,
            url: "https://example.invalid/pc.tgz".into(),
            ..playwright_artifact()
        }
    }

    fn sha256_hex(data: &[u8]) -> String {
        use sha2::Digest;
        sha2::Sha256::digest(data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    #[test]
    fn verified_archive_is_installed_in_one_rename() {
        let cache = tempfile::tempdir().unwrap();
        let staging = tempfile::tempdir_in(cache.path()).unwrap();
        let bytes = fake_playwright();
        let file = staging.path().join("download");
        std::fs::write(&file, &bytes).unwrap();
        let art = artifact(Expected::sha256_hex(&sha256_hex(&bytes)));
        let home = install_verified(&file, &art, staging.path(), cache.path()).unwrap();
        assert_eq!(home, cache.path().join("playwright-core-1.65.2"));
        assert!(art.is_ready(cache.path()));
        assert!(home.join("cli.js").is_file());
    }

    #[test]
    fn tampered_archive_is_not_extracted() {
        let cache = tempfile::tempdir().unwrap();
        let staging = tempfile::tempdir_in(cache.path()).unwrap();
        let good = fake_playwright();
        // The pin is the good archive's hash; the download is a different (tampered) archive.
        let art = artifact(Expected::sha256_hex(&sha256_hex(&good)));
        let tampered = tar_gz(&[
            ("package/", Item::Dir),
            ("package/lib/entry/mcp.js", Item::File(b"require('evil')")),
        ]);
        let file = staging.path().join("download");
        std::fs::write(&file, &tampered).unwrap();
        let err = install_verified(&file, &art, staging.path(), cache.path()).unwrap_err();
        assert!(matches!(err, RuntimeError::HashMismatch { .. }), "{err}");
        assert!(err.to_string().contains("nothing was installed"));
        assert!(
            !staging.path().join("unpacked").exists(),
            "nothing unpacked"
        );
        assert!(!cache.path().join("playwright-core-1.65.2").exists());
        // The real npm integrity is checked the same way.
        let pinned = artifact(playwright_artifact().expected);
        assert!(matches!(
            install_verified(&file, &pinned, staging.path(), cache.path()),
            Err(RuntimeError::HashMismatch { .. })
        ));
    }

    #[test]
    fn archive_without_the_entry_point_is_refused() {
        let cache = tempfile::tempdir().unwrap();
        let staging = tempfile::tempdir_in(cache.path()).unwrap();
        let bytes = tar_gz(&[("package/README.md", Item::File(b"hi"))]);
        let file = staging.path().join("download");
        std::fs::write(&file, &bytes).unwrap();
        let art = artifact(Expected::sha256_hex(&sha256_hex(&bytes)));
        let err = install_verified(&file, &art, staging.path(), cache.path()).unwrap_err();
        assert!(matches!(err, RuntimeError::Archive(_)), "{err}");
        assert!(!cache.path().join("playwright-core-1.65.2").exists());
    }

    #[test]
    fn a_relative_cache_dir_becomes_absolute() {
        let cfg = BrowserConfig {
            cache_dir: Some(PathBuf::from(".browser-cache")),
            ..BrowserConfig::default()
        };
        let opts = RuntimeOptions::from_config(&cfg).unwrap();
        assert!(opts.cache_dir.is_absolute(), "{}", opts.cache_dir.display());
        assert!(opts.playwright_dir().is_absolute());
    }

    #[tokio::test]
    async fn downloads_off_names_what_to_install() {
        let cache = tempfile::tempdir().unwrap();
        let opts = RuntimeOptions {
            cache_dir: cache.path().to_path_buf(),
            auto_download: false,
        };
        let err = ensure_runtime(
            NodeChoice::Managed { system: None },
            &opts,
            false,
            &NoProgress,
        )
        .await
        .unwrap_err()
        .to_string();
        if node_artifact().is_some() {
            assert!(err.contains("automatic downloads are off"), "{err}");
            assert!(err.contains("Node.js 20 or later"), "{err}");
            assert!(err.contains("no `node` on PATH"), "{err}");
        }
        let sys = SystemNode {
            path: PathBuf::from("/usr/bin/node"),
            version: NodeVersion::parse("v22.1.0"),
        };
        let err = ensure_runtime(NodeChoice::System(sys), &opts, false, &NoProgress)
            .await
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("playwright-core 1.65.2") && err.contains("discovery browser install"),
            "{err}"
        );
        let err = ensure_runtime(
            NodeChoice::System(SystemNode {
                path: PathBuf::from("/usr/bin/node"),
                version: NodeVersion::parse("v22.1.0"),
            }),
            &opts,
            false,
            &NoProgress,
        )
        .await
        .unwrap_err();
        assert_eq!(err.part(), "playwright");
    }

    #[test]
    fn chromium_needs_both_complete_builds() {
        let pw = tempfile::tempdir().unwrap();
        std::fs::write(
            pw.path().join("browsers.json"),
            r#"{"browsers":[{"name":"chromium","revision":"1255","browserVersion":"159.0"},
               {"name":"chromium-headless-shell","revision":"1255","browserVersion":"159.0"}]}"#,
        )
        .unwrap();
        let browsers = tempfile::tempdir().unwrap();
        assert!(chromium_installed(pw.path(), browsers.path()).is_none());
        for d in ["chromium-1255", "chromium_headless_shell-1255"] {
            std::fs::create_dir_all(browsers.path().join(d)).unwrap();
        }
        assert!(chromium_installed(pw.path(), browsers.path()).is_none());
        std::fs::write(
            browsers.path().join("chromium-1255/INSTALLATION_COMPLETE"),
            "",
        )
        .unwrap();
        assert!(chromium_installed(pw.path(), browsers.path()).is_none());
        std::fs::write(
            browsers
                .path()
                .join("chromium_headless_shell-1255/INSTALLATION_COMPLETE"),
            "",
        )
        .unwrap();
        assert_eq!(
            chromium_installed(pw.path(), browsers.path()).as_deref(),
            Some("159.0")
        );
    }
}
