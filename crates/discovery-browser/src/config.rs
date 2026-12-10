//! Browser configuration.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Pinned Playwright MCP version (exact; bump deliberately after checking `--help` + `tools/list`).
pub const PLAYWRIGHT_MCP_VERSION: &str = "0.0.85";

/// Default mobile device (Playwright device descriptor name) for `mobile` labels.
pub const DEFAULT_MOBILE_DEVICE: &str = "iPhone 15";
/// Default tablet device for `tablet` labels.
pub const DEFAULT_TABLET_DEVICE: &str = "iPad Pro 11";
/// Desktop Safari user agent used for `safari` labels on desktop (engine stays Chromium).
pub const DESKTOP_SAFARI_UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Safari/605.1.15";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendKind {
    /// `@playwright/mcp` over stdio (one process per session).
    #[default]
    PlaywrightMcp,
}

/// How `draft_*` tools apply prototypes at runtime.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum DraftMode {
    /// Inject CSS (style tag) / JS (try/catch) into the page via evaluate.
    #[default]
    Inject,
    /// Experimental: like `Inject`, plus page-registered WebMCP tools. Navigations to target
    /// hosts get `url_params` appended (e.g. `draft=on`, `webmcp=true`). Only drafter sessions
    /// use it; every other session falls back to `Inject`.
    WebMcp {
        #[serde(default)]
        url_params: BTreeMap<String, String>,
        /// Host patterns where the page's draft mode arms (`*.vercel.app`, `localhost`). Empty =
        /// every target host. When no target host matches, drafting falls back to `Inject`, so a
        /// production target never gets the params.
        #[serde(default)]
        hosts: Vec<String>,
    },
    /// No draft tools.
    Disabled,
}

impl DraftMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            DraftMode::Inject => "inject",
            DraftMode::WebMcp { .. } => "webmcp",
            DraftMode::Disabled => "disabled",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrowserConfig {
    pub backend: BackendKind,
    /// Launcher override, e.g. `["npx", "-y", "@playwright/mcp@0.0.85"]` or
    /// `["node", "/path/to/cli.js"]`. Session flags are appended to it.
    pub command: Option<Vec<String>>,
    pub headless: bool,
    /// Lift the transaction guard (test stores only).
    pub allow_transactions: bool,
    /// Button/element texts that would complete a transaction. Plain text matches whole words
    /// case- and accent-insensitively; prefix with `re:` for a case- and accent-insensitive
    /// regex, tried against the normalized text and the text with its punctuation kept.
    /// Profile entries are always regexes: see [`BrowserConfig::add_profile_forbidden`].
    pub forbidden_patterns: Vec<String>,
    /// Field descriptors (name, id, label, autocomplete, placeholder) of payment inputs.
    pub payment_field_patterns: Vec<String>,
    /// Field descriptors of other fields the guard refuses to type into, such as a tax id.
    /// Empty by default. Same two forms as `forbidden_patterns`; profile entries are always
    /// regexes: see [`BrowserConfig::add_profile_forbidden_fields`].
    pub forbidden_field_patterns: Vec<String>,
    /// Hosts whose requests are aborted (host or any subdomain). Analytics by default, so
    /// tasting does not pollute the target's own data.
    pub block_hosts: Vec<String>,
    /// When non-empty, `browser_navigate` only goes to these hosts (+ the target's hosts).
    pub allowed_hosts: Vec<String>,
    /// `desktop`, `mobile`, `tablet` or a Playwright device name (e.g. `Pixel 7`).
    pub default_device: String,
    pub draft: DraftMode,
    /// Device used for `mobile` labels.
    pub mobile_device: String,
    /// Browser / channel passed to `--browser` (`chrome`, `msedge`, `firefox`, `webkit`).
    pub browser: String,
    /// Exact `@playwright/mcp` version used by the default launcher.
    pub playwright_version: String,
    /// Where Playwright writes its own files. Default: `<run>/evidence/browser/<session>`.
    pub output_dir: Option<PathBuf>,
    pub startup_timeout_secs: u64,
    pub call_timeout_secs: u64,
    /// Snapshot truncation (chars).
    pub snapshot_max_chars: usize,
    /// Extra raw flags for the Playwright MCP server.
    pub extra_args: Vec<String>,
    /// Request headers added to requests to the target's hosts (`allowed_hosts`) only, e.g. a
    /// preview deployment's protection bypass. A value that is exactly `${VAR}` is read from the
    /// environment by the browser process, so the secret never lands in run files; an unset
    /// variable drops the header.
    pub request_headers: BTreeMap<String, String>,
}

impl Default for BrowserConfig {
    fn default() -> Self {
        BrowserConfig {
            backend: BackendKind::PlaywrightMcp,
            command: None,
            headless: true,
            allow_transactions: false,
            forbidden_patterns: default_forbidden_patterns(),
            payment_field_patterns: default_payment_field_patterns(),
            forbidden_field_patterns: vec![],
            block_hosts: default_block_hosts(),
            allowed_hosts: vec![],
            default_device: "desktop".into(),
            draft: DraftMode::Inject,
            mobile_device: DEFAULT_MOBILE_DEVICE.into(),
            browser: "chrome".into(),
            playwright_version: PLAYWRIGHT_MCP_VERSION.into(),
            output_dir: None,
            startup_timeout_secs: 180,
            call_timeout_secs: 90,
            snapshot_max_chars: 15_000,
            extra_args: vec![],
            request_headers: BTreeMap::new(),
        }
    }
}

impl BrowserConfig {
    /// Add a profile's `[browser].forbidden` entries. Profiles write regexes, so each entry
    /// becomes a `re:` pattern (an entry that already starts with `re:` is kept as is).
    pub fn add_profile_forbidden(&mut self, patterns: &[String]) {
        add_regexes(&mut self.forbidden_patterns, patterns);
    }

    /// Add a profile's `[browser].forbidden_fields` entries, as regexes the same way.
    pub fn add_profile_forbidden_fields(&mut self, patterns: &[String]) {
        add_regexes(&mut self.forbidden_field_patterns, patterns);
    }

    /// Resolve a device spec (`desktop`, `mobile`, `tablet`, or a device name) into a
    /// Playwright device name (`None` = desktop viewport).
    pub fn resolve_device(&self, spec: &str) -> Option<String> {
        match spec.trim().to_ascii_lowercase().as_str() {
            "" | "desktop" | "none" => None,
            "mobile" | "phone" => Some(self.mobile_device.clone()),
            "tablet" => Some(DEFAULT_TABLET_DEVICE.to_string()),
            _ => Some(spec.trim().to_string()),
        }
    }

    /// Device + user agent for a session label such as `taster-1 · promo hunter · mobile`,
    /// `desktop`, `safari desktop` or `device=Pixel 7`.
    pub fn device_for_label(&self, label: &str) -> (Option<String>, Option<String>) {
        let lower = label.to_ascii_lowercase();
        let explicit = label.split(['·', ',', '|', ';']).find_map(|part| {
            part.trim()
                .strip_prefix("device=")
                .map(|d| d.trim().to_string())
        });
        let words: Vec<&str> = lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        let has = |w: &str| words.contains(&w);
        let device = if let Some(d) = explicit {
            self.resolve_device(&d)
        } else if has("mobile") || has("phone") || has("iphone") || has("android") {
            Some(self.mobile_device.clone())
        } else if has("tablet") || has("ipad") {
            Some(DEFAULT_TABLET_DEVICE.to_string())
        } else if has("desktop") {
            None
        } else {
            self.resolve_device(&self.default_device)
        };
        // Mobile device descriptors already carry their own UA (iPhone → Safari).
        let ua = if device.is_none() && has("safari") {
            Some(DESKTOP_SAFARI_UA.to_string())
        } else {
            None
        };
        (device, ua)
    }
}

/// Append profile entries to a guard list as `re:` patterns, skipping ones already there.
fn add_regexes(list: &mut Vec<String>, patterns: &[String]) {
    for p in patterns {
        let p = if p.starts_with("re:") {
            p.clone()
        } else {
            format!("re:{p}")
        };
        if !list.contains(&p) {
            list.push(p);
        }
    }
}

pub fn default_forbidden_patterns() -> Vec<String> {
    [
        // English
        "place order",
        "place your order",
        "place my order",
        "complete purchase",
        "complete my purchase",
        "complete order",
        "confirm order",
        "confirm purchase",
        "confirm and pay",
        "pay now",
        "submit order",
        "buy and pay",
        // Portuguese
        "finalizar compra",
        "finalizar pedido",
        "finalizar pagamento",
        "finalizar e pagar",
        "confirmar pedido",
        "confirmar compra",
        "confirmar pagamento",
        "pagar agora",
        "concluir compra",
        "concluir pedido",
        "realizar pedido",
        "fechar pedido",
        "efetuar pagamento",
        // Spanish
        "pagar ahora",
        "completar compra",
        "realizar compra",
        // "Pay $1,234.00" / "Pagar R$ 99,90"
        r"re:^(pay|pagar)( now| agora| ahora)?( r| us| usd| brl| eur| gbp| mxn)? ?\d",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

pub fn default_payment_field_patterns() -> Vec<String> {
    [
        "card number",
        "cardnumber",
        "card no",
        "cc number",
        "ccnumber",
        "cc num",
        "credit card",
        "debit card",
        "numero do cartao",
        "cartao",
        "tarjeta",
        "cvv",
        "cvc",
        "cvn",
        "csc",
        "cc csc",
        "security code",
        "card verification",
        "codigo de seguranca",
        "codigo de seguridad",
        "cc exp",
        "expiry",
        "expiration",
        "exp date",
        "validade",
        "vencimento",
        "mm yy",
        "mm aa",
        "name on card",
        "cardholder",
        "card holder",
        "cc name",
        "titular",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

pub fn default_block_hosts() -> Vec<String> {
    [
        "google-analytics.com",
        "analytics.google.com",
        "googletagmanager.com",
        "doubleclick.net",
        "googleadservices.com",
        "posthog.com",
        "hotjar.com",
        "hotjar.io",
        "clarity.ms",
        "facebook.net",
        "connect.facebook.net",
        "segment.io",
        "segment.com",
        "mixpanel.com",
        "amplitude.com",
        "fullstory.com",
        "heap.io",
        "heapanalytics.com",
        "mouseflow.com",
        "logrocket.io",
        "tiktok.com",
        "analytics.tiktok.com",
        "bat.bing.com",
        "snap.licdn.com",
        "plausible.io",
        "sentry.io",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_choose_devices() {
        let cfg = BrowserConfig::default();
        assert_eq!(
            cfg.device_for_label("Taster · promo hunter · mobile")
                .0
                .as_deref(),
            Some("iPhone 15")
        );
        assert_eq!(cfg.device_for_label("returning · desktop").0, None);
        assert_eq!(
            cfg.device_for_label("x · device=Pixel 7").0.as_deref(),
            Some("Pixel 7")
        );
        assert_eq!(
            cfg.device_for_label("tablet shopper").0.as_deref(),
            Some("iPad Pro 11")
        );
        let (d, ua) = cfg.device_for_label("safari desktop");
        assert!(d.is_none() && ua.unwrap().contains("Safari"));
        assert_eq!(cfg.device_for_label("mobile safari").1, None);
        let mobile_default = BrowserConfig {
            default_device: "mobile".into(),
            ..Default::default()
        };
        assert!(mobile_default.device_for_label("taster-1").0.is_some());
    }

    #[test]
    fn config_deserializes_partially() {
        let cfg: BrowserConfig = serde_json::from_value(serde_json::json!({
            "allow_transactions": true,
            "draft": {"mode": "web_mcp", "url_params": {"draft": "on"}}
        }))
        .unwrap();
        assert!(cfg.allow_transactions && cfg.headless);
        assert!(
            matches!(cfg.draft, DraftMode::WebMcp { ref url_params, .. } if url_params["draft"] == "on")
        );
        assert!(!cfg.block_hosts.is_empty());
    }
}
