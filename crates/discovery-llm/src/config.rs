//! Model specs (`provider/model`), provider configuration from the environment, default
//! model resolution and the provider factory (with an override registry).

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, OnceLock, RwLock};

use crate::anthropic::AnthropicProvider;
use crate::claude_code::ClaudeCodeProvider;
use crate::mock::MockProvider;
use crate::openai::{OpenAiProvider, preset};
use crate::types::{LlmError, LlmProvider};

/// Default model when a key for Anthropic is available (and the final fallback).
pub const DEFAULT_ANTHROPIC_MODEL: &str = "anthropic/claude-opus-5-5";
/// Default model when only an OpenAI key is available.
pub const DEFAULT_OPENAI_MODEL: &str = "openai/gpt-5";
/// Default model when only a local Claude Code login is available.
pub const DEFAULT_CLAUDE_CODE_MODEL: &str = "claude-code/claude-opus-5-5";

/// Providers known to [`provider_from_spec`] (overrides can add more).
pub const KNOWN_PROVIDERS: &[&str] = &[
    "anthropic",
    "openai",
    "openrouter",
    "deepseek",
    "groq",
    "ollama",
    "gemini",
    "litellm",
    "claude-code",
    "mock",
];

/// A parsed `provider/model` spec, e.g. `anthropic/claude-opus-5-5`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ModelSpec {
    /// Lower-case provider id (`anthropic`, `openai`, `claude-code`, `mock`…).
    pub provider: String,
    /// Model id as the provider expects it (may itself contain `/`, e.g. OpenRouter ids).
    pub model: String,
}

impl ModelSpec {
    /// Build a spec from parts.
    pub fn new(provider: impl Into<String>, model: impl Into<String>) -> Self {
        ModelSpec {
            provider: provider.into(),
            model: model.into(),
        }
    }
}

impl fmt::Display for ModelSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.provider, self.model)
    }
}

impl std::str::FromStr for ModelSpec {
    type Err = LlmError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        parse_model_spec(s)
    }
}

/// Parse `provider/model`.
///
/// * The provider is everything before the first `/` (lower-cased; `claude_code`,
///   `claudecode` and `cc` are aliases of `claude-code`); the model is the rest, verbatim.
/// * Bare model ids: `claude-*` → `anthropic`, `gpt-*` / `o1*` / `o3*` / `o4*` → `openai`.
/// * Unknown providers are accepted here (an override may serve them); [`provider_from_spec`]
///   rejects them if nothing does.
pub fn parse_model_spec(s: &str) -> Result<ModelSpec, LlmError> {
    let s = s.trim();
    if s.is_empty() {
        return Err(LlmError::Config(
            "empty model spec (expected provider/model, e.g. anthropic/claude-opus-5-5)".into(),
        ));
    }
    if let Some((provider, model)) = s.split_once('/') {
        let provider = match provider.trim().to_ascii_lowercase().as_str() {
            "claude_code" | "claudecode" | "cc" => "claude-code".to_string(),
            p => p.to_string(),
        };
        let model = model.trim();
        if provider.is_empty()
            || !provider
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        {
            return Err(LlmError::Config(format!(
                "invalid provider in model spec `{s}`"
            )));
        }
        if model.is_empty() {
            return Err(LlmError::Config(format!(
                "missing model in spec `{s}` (expected provider/model)"
            )));
        }
        return Ok(ModelSpec::new(provider, model));
    }
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("claude-") {
        return Ok(ModelSpec::new("anthropic", s));
    }
    if lower.starts_with("gpt-")
        || lower.starts_with("o1")
        || lower.starts_with("o3")
        || lower.starts_with("o4")
    {
        return Ok(ModelSpec::new("openai", s));
    }
    Err(LlmError::Config(format!(
        "cannot infer provider for `{s}`; use provider/model (providers: {})",
        KNOWN_PROVIDERS.join(", ")
    )))
}

/// Provider connection settings. Build with [`LlmConfig::from_env`] or by hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmConfig {
    /// API key (Anthropic `x-api-key`, OpenAI-style `Authorization: Bearer`).
    pub api_key: Option<String>,
    /// Anthropic OAuth / bearer token (`ANTHROPIC_AUTH_TOKEN`), used only when `api_key` is unset.
    pub auth_token: Option<String>,
    /// Base URL override (provider default when `None`).
    pub base_url: Option<String>,
    /// Per-request timeout in seconds (HTTP: max idle time between reads; claude-code: whole call).
    pub timeout_secs: u64,
    /// Retries for transient failures (429/5xx/529/connection).
    pub max_retries: u32,
    /// Extra HTTP headers sent with every request (an `anthropic-beta` value is merged).
    pub extra_headers: BTreeMap<String, String>,
}

impl Default for LlmConfig {
    fn default() -> Self {
        LlmConfig {
            api_key: None,
            auth_token: None,
            base_url: None,
            timeout_secs: 600,
            max_retries: 3,
            extra_headers: BTreeMap::new(),
        }
    }
}

impl LlmConfig {
    /// Configuration for `provider` from the process environment.
    ///
    /// | provider | key | base URL |
    /// |---|---|---|
    /// | anthropic | `ANTHROPIC_API_KEY` (or bearer `ANTHROPIC_AUTH_TOKEN`) | `ANTHROPIC_BASE_URL` |
    /// | openai | `OPENAI_API_KEY` | `OPENAI_BASE_URL` |
    /// | openrouter / deepseek / groq / gemini | `<NAME>_API_KEY` | `<NAME>_BASE_URL` |
    /// | litellm | `LITELLM_API_KEY` | `LITELLM_BASE_URL` |
    /// | ollama | — | `OLLAMA_BASE_URL` |
    ///
    /// `DISCOVERY_API_KEY` / `DISCOVERY_API_BASE` override key / base URL for any provider.
    /// `DISCOVERY_LLM_TIMEOUT` (seconds, default 600; claude-code: `DISCOVERY_CLAUDE_CODE_TIMEOUT`,
    /// default 900) and `DISCOVERY_LLM_MAX_RETRIES` (default 3) tune transport behaviour.
    pub fn from_env(provider: &str) -> Self {
        Self::from_lookup(provider, |k| std::env::var(k).ok())
    }

    /// Like [`LlmConfig::from_env`] with a custom variable lookup (testable).
    pub fn from_lookup(provider: &str, get: impl Fn(&str) -> Option<String>) -> Self {
        let get = |k: &str| {
            get(k)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let (key_env, base_env): (Option<&str>, Option<&str>) = match provider {
            "anthropic" => (Some("ANTHROPIC_API_KEY"), Some("ANTHROPIC_BASE_URL")),
            p => match preset(p) {
                Some(pr) => (pr.key_env, pr.base_env),
                None => (None, None),
            },
        };
        let api_key = get("DISCOVERY_API_KEY").or_else(|| key_env.and_then(&get));
        let auth_token = if provider == "anthropic" {
            get("ANTHROPIC_AUTH_TOKEN")
        } else {
            None
        };
        let base_url = get("DISCOVERY_API_BASE").or_else(|| base_env.and_then(&get));
        let timeout_secs = if provider == "claude-code" {
            get("DISCOVERY_CLAUDE_CODE_TIMEOUT")
                .and_then(|v| v.parse().ok())
                .unwrap_or(900)
        } else {
            get("DISCOVERY_LLM_TIMEOUT")
                .and_then(|v| v.parse().ok())
                .unwrap_or(600)
        };
        let max_retries = get("DISCOVERY_LLM_MAX_RETRIES")
            .and_then(|v| v.parse().ok())
            .unwrap_or(3);
        LlmConfig {
            api_key,
            auth_token,
            base_url,
            timeout_secs,
            max_retries,
            extra_headers: BTreeMap::new(),
        }
    }
}

/// Resolve the default model spec string.
///
/// `DISCOVERY_MODEL` → `ANTHROPIC_API_KEY` (or `ANTHROPIC_AUTH_TOKEN`) set ⇒
/// `anthropic/claude-opus-5-5` → `OPENAI_API_KEY` set ⇒ `openai/gpt-5` → `claude` on `PATH` ⇒
/// `claude-code/claude-opus-5-5` → otherwise `anthropic/claude-opus-5-5` (which will fail with
/// a clear "set ANTHROPIC_API_KEY" error when used).
pub fn default_model() -> String {
    default_model_with(|k| std::env::var(k).ok(), || which::which("claude").is_ok())
}

/// [`default_model`] with injectable environment lookup and `claude`-on-PATH probe.
pub fn default_model_with(
    get: impl Fn(&str) -> Option<String>,
    claude_on_path: impl FnOnce() -> bool,
) -> String {
    let set = |k: &str| get(k).map(|v| !v.trim().is_empty()).unwrap_or(false);
    if let Some(m) = get("DISCOVERY_MODEL")
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
    {
        return m;
    }
    if set("ANTHROPIC_API_KEY") || set("ANTHROPIC_AUTH_TOKEN") {
        return DEFAULT_ANTHROPIC_MODEL.into();
    }
    if set("OPENAI_API_KEY") {
        return DEFAULT_OPENAI_MODEL.into();
    }
    if claude_on_path() {
        return DEFAULT_CLAUDE_CODE_MODEL.into();
    }
    DEFAULT_ANTHROPIC_MODEL.into()
}

/// Factory used to override or extend [`provider_from_spec`].
///
/// Register one with [`register_provider`]. Example: `discovery-agent` (or the CLI) registers
/// its offline demo driver for `mock/demo`:
///
/// ```no_run
/// use std::sync::Arc;
/// use discovery_llm::{register_provider, MockProvider, LlmResponse};
/// register_provider("mock/demo", Arc::new(|_spec, _cfg| {
///     Ok(Arc::new(MockProvider::with_rule(|_req| LlmResponse::text("demo"))) as _)
/// }));
/// ```
pub type ProviderOverride =
    Arc<dyn Fn(&ModelSpec, &LlmConfig) -> Result<Arc<dyn LlmProvider>, LlmError> + Send + Sync>;

fn overrides() -> &'static RwLock<Vec<(String, ProviderOverride)>> {
    static OVERRIDES: OnceLock<RwLock<Vec<(String, ProviderOverride)>>> = OnceLock::new();
    OVERRIDES.get_or_init(|| RwLock::new(Vec::new()))
}

/// Register an override for `key`: either `provider/model` (exact match) or `provider`
/// (every model of that provider). Exact matches win; re-registering a key replaces it.
pub fn register_provider(key: &str, factory: ProviderOverride) {
    let key = key.trim().to_ascii_lowercase();
    let mut guard = match overrides().write() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard.retain(|(k, _)| *k != key);
    guard.push((key, factory));
}

/// Remove an override registered with [`register_provider`]. Returns whether one existed.
pub fn unregister_provider(key: &str) -> bool {
    let key = key.trim().to_ascii_lowercase();
    let mut guard = match overrides().write() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    let before = guard.len();
    guard.retain(|(k, _)| *k != key);
    guard.len() != before
}

fn find_override(spec: &ModelSpec) -> Option<ProviderOverride> {
    let guard = match overrides().read() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    let exact = format!("{}/{}", spec.provider, spec.model).to_ascii_lowercase();
    guard
        .iter()
        .find(|(k, _)| *k == exact)
        .or_else(|| guard.iter().find(|(k, _)| *k == spec.provider))
        .map(|(_, f)| f.clone())
}

/// Build a provider for `spec`.
///
/// Registered overrides ([`register_provider`]) are consulted first. Built-ins:
/// `anthropic`, the OpenAI-compatible presets (`openai`, `openrouter`, `deepseek`, `groq`,
/// `ollama`, `gemini`, `litellm`), `claude-code`, and `mock` (`mock/<path.json>` script,
/// `mock/echo`). `mock/demo` returns `LlmError::Config` unless an override is registered
/// for it (the demo driver lives in `discovery-agent`).
pub fn provider_from_spec(
    spec: &ModelSpec,
    cfg: &LlmConfig,
) -> Result<Arc<dyn LlmProvider>, LlmError> {
    if let Some(factory) = find_override(spec) {
        return factory(spec, cfg);
    }
    match spec.provider.as_str() {
        "anthropic" => Ok(Arc::new(AnthropicProvider::new(cfg)?)),
        "claude-code" => Ok(Arc::new(ClaudeCodeProvider::new(cfg))),
        "mock" => match spec.model.as_str() {
            "demo" => Err(LlmError::Config(
                "mock/demo is provided by discovery-agent (register it with discovery_llm::register_provider)".into(),
            )),
            "echo" => Ok(Arc::new(MockProvider::echo())),
            path => Ok(Arc::new(MockProvider::from_json_file(std::path::Path::new(path))?)),
        },
        p if preset(p).is_some() => Ok(Arc::new(OpenAiProvider::new(p, cfg)?)),
        p => Err(LlmError::Config(format!("unknown provider `{p}` (known: {})", KNOWN_PROVIDERS.join(", ")))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::LlmResponse;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: BTreeMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |k: &str| map.get(k).cloned()
    }

    #[test]
    fn parses_specs() {
        assert_eq!(
            parse_model_spec("anthropic/claude-opus-5-5").unwrap(),
            ModelSpec::new("anthropic", "claude-opus-5-5")
        );
        assert_eq!(
            parse_model_spec("claude-sonnet-5-5").unwrap(),
            ModelSpec::new("anthropic", "claude-sonnet-5-5")
        );
        assert_eq!(
            parse_model_spec("gpt-5").unwrap(),
            ModelSpec::new("openai", "gpt-5")
        );
        assert_eq!(
            parse_model_spec("openrouter/anthropic/claude-opus-5-5").unwrap(),
            ModelSpec::new("openrouter", "anthropic/claude-opus-5-5")
        );
        assert_eq!(
            parse_model_spec(" Claude_Code/claude-haiku-5-5 ")
                .unwrap()
                .provider,
            "claude-code"
        );
        assert_eq!(
            parse_model_spec("mock/./script.json").unwrap().model,
            "./script.json"
        );
        assert!(parse_model_spec("").is_err());
        assert!(parse_model_spec("anthropic/").is_err());
        assert!(parse_model_spec("/x").is_err());
        assert!(parse_model_spec("llama3").is_err());
        assert_eq!(ModelSpec::new("a", "b").to_string(), "a/b");
        assert_eq!(
            "claude-opus-5".parse::<ModelSpec>().unwrap().provider,
            "anthropic"
        );
    }

    #[test]
    fn config_from_env() {
        let c = LlmConfig::from_lookup(
            "anthropic",
            env(&[
                ("ANTHROPIC_API_KEY", "k1"),
                ("ANTHROPIC_BASE_URL", "http://x"),
            ]),
        );
        assert_eq!(c.api_key.as_deref(), Some("k1"));
        assert_eq!(c.base_url.as_deref(), Some("http://x"));
        assert_eq!((c.timeout_secs, c.max_retries), (600, 3));

        let c = LlmConfig::from_lookup(
            "anthropic",
            env(&[
                ("ANTHROPIC_API_KEY", "k1"),
                ("DISCOVERY_API_KEY", "override"),
                ("DISCOVERY_API_BASE", "http://y"),
            ]),
        );
        assert_eq!(c.api_key.as_deref(), Some("override"));
        assert_eq!(c.base_url.as_deref(), Some("http://y"));

        let c = LlmConfig::from_lookup("anthropic", env(&[("ANTHROPIC_AUTH_TOKEN", "tok")]));
        assert_eq!((c.api_key, c.auth_token.as_deref()), (None, Some("tok")));

        let c = LlmConfig::from_lookup(
            "groq",
            env(&[("GROQ_API_KEY", "g"), ("OPENAI_API_KEY", "o")]),
        );
        assert_eq!(c.api_key.as_deref(), Some("g"));
        assert_eq!(c.auth_token, None);

        let c = LlmConfig::from_lookup(
            "claude-code",
            env(&[("DISCOVERY_CLAUDE_CODE_TIMEOUT", "30")]),
        );
        assert_eq!(c.timeout_secs, 30);
        assert_eq!(
            LlmConfig::from_lookup("claude-code", env(&[])).timeout_secs,
            900
        );
        assert_eq!(
            LlmConfig::from_lookup("openai", env(&[("DISCOVERY_LLM_MAX_RETRIES", "0")]))
                .max_retries,
            0
        );
        assert_eq!(
            LlmConfig::from_lookup("openai", env(&[("OPENAI_API_KEY", "  ")])).api_key,
            None
        );
    }

    #[test]
    fn default_model_resolution() {
        assert_eq!(
            default_model_with(
                env(&[
                    ("DISCOVERY_MODEL", "mock/x.json"),
                    ("ANTHROPIC_API_KEY", "k")
                ]),
                || true
            ),
            "mock/x.json"
        );
        assert_eq!(
            default_model_with(
                env(&[("ANTHROPIC_API_KEY", "k"), ("OPENAI_API_KEY", "o")]),
                || true
            ),
            DEFAULT_ANTHROPIC_MODEL
        );
        assert_eq!(
            default_model_with(env(&[("OPENAI_API_KEY", "o")]), || true),
            DEFAULT_OPENAI_MODEL
        );
        assert_eq!(
            default_model_with(env(&[]), || true),
            DEFAULT_CLAUDE_CODE_MODEL
        );
        assert_eq!(
            default_model_with(env(&[]), || false),
            DEFAULT_ANTHROPIC_MODEL
        );
        assert_eq!(
            default_model_with(env(&[("DISCOVERY_MODEL", " ")]), || false),
            DEFAULT_ANTHROPIC_MODEL
        );
    }

    #[test]
    fn factory_and_overrides() {
        let cfg = LlmConfig::default();
        let err = provider_from_spec(&ModelSpec::new("mock", "demo"), &cfg)
            .err()
            .unwrap();
        assert!(err.to_string().contains("discovery-agent"));
        assert!(matches!(
            provider_from_spec(&ModelSpec::new("nope", "x"), &cfg),
            Err(LlmError::Config(_))
        ));
        assert!(matches!(
            provider_from_spec(&ModelSpec::new("anthropic", "claude-opus-5-5"), &cfg),
            Err(LlmError::Config(_))
        ));
        assert!(matches!(
            provider_from_spec(&ModelSpec::new("openai", "gpt-5"), &cfg),
            Err(LlmError::Config(_))
        ));
        assert_eq!(
            provider_from_spec(&ModelSpec::new("ollama", "llama3.2"), &cfg)
                .unwrap()
                .id(),
            "ollama"
        );
        assert_eq!(
            provider_from_spec(&ModelSpec::new("claude-code", "claude-haiku-5-5"), &cfg)
                .unwrap()
                .id(),
            "claude-code"
        );
        assert_eq!(
            provider_from_spec(&ModelSpec::new("mock", "echo"), &cfg)
                .unwrap()
                .id(),
            "mock"
        );

        register_provider(
            "MOCK/demo",
            Arc::new(|_s: &ModelSpec, _c: &LlmConfig| {
                Ok(Arc::new(MockProvider::scripted(vec![LlmResponse::text("d")])) as _)
            }),
        );
        assert_eq!(
            provider_from_spec(&ModelSpec::new("mock", "demo"), &cfg)
                .unwrap()
                .id(),
            "mock"
        );
        register_provider(
            "custom",
            Arc::new(|_s: &ModelSpec, _c: &LlmConfig| {
                Ok(Arc::new(MockProvider::scripted(vec![]).with_id("custom")) as _)
            }),
        );
        assert_eq!(
            provider_from_spec(&ModelSpec::new("custom", "anything"), &cfg)
                .unwrap()
                .id(),
            "custom"
        );
        assert!(unregister_provider("custom"));
        assert!(unregister_provider("mock/demo"));
        assert!(!unregister_provider("mock/demo"));
    }
}
