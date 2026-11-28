//! Targets: what `discovery --target <input>` points at.
//!
//! The raw input (an id, a host, a URL, a local URL or a path) is classified into a
//! [`TargetKind`] and then enriched by the active profile's resolvers into a
//! [`TargetContext`]: entry URLs to browse, hosts, identifiers used to filter data
//! (e.g. `store_id`), and free-form attributes (platform, locale, currency...).

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    /// A full public URL, e.g. `https://www.store.com/checkout`.
    Url,
    /// A bare host, e.g. `www.store.com`.
    Host,
    /// An opaque identifier (uuid, account name...) that a profile knows how to resolve.
    Id,
    /// A local / private-network app, e.g. `http://localhost:3000`.
    LocalUrl,
    /// A filesystem path (a static build, an export folder, a repo).
    Path,
    /// Anything else; left to profile resolvers.
    Custom,
}

/// Fully resolved target. Serialized into the report and exposed to prompts
/// and data-source templates as `target.*` (e.g. `{{ target.ids.store_id }}`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TargetContext {
    /// The raw `--target` input.
    pub input: String,
    pub kind: TargetKind,
    /// Human friendly name (store name, host...).
    pub display_name: String,
    /// Entry points for the experience taster, most important first.
    #[serde(default)]
    pub urls: Vec<String>,
    /// Hosts that belong to the target (used for data filtering and browser scoping).
    #[serde(default)]
    pub hosts: Vec<String>,
    /// Identifiers used by data sources, e.g. `store_id`, `account`, `posthog_project`.
    #[serde(default)]
    pub ids: BTreeMap<String, String>,
    /// Free-form attributes: `platform`, `industry`, `locale`, `currency`, `country`...
    #[serde(default)]
    pub attributes: BTreeMap<String, Value>,
    /// e.g. `production`, `staging`, `local`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<String>,
    /// Resolver names that contributed, in order.
    #[serde(default)]
    pub resolved_by: Vec<String>,
}

impl TargetContext {
    /// Classify a raw input and build a minimal context without any profile help.
    pub fn from_input(input: &str) -> Self {
        let trimmed = input.trim();
        let kind = classify(trimmed);
        let mut ctx = TargetContext {
            input: trimmed.to_string(),
            kind,
            display_name: trimmed.to_string(),
            urls: vec![],
            hosts: vec![],
            ids: BTreeMap::new(),
            attributes: BTreeMap::new(),
            environment: None,
            resolved_by: vec!["builtin".into()],
        };
        match kind {
            TargetKind::Url | TargetKind::LocalUrl => {
                ctx.urls.push(trimmed.to_string());
                if let Some(host) = host_of(trimmed) {
                    ctx.display_name = host.clone();
                    ctx.hosts.push(host);
                }
                if kind == TargetKind::LocalUrl {
                    ctx.environment = Some("local".into());
                }
            }
            TargetKind::Host => {
                ctx.urls.push(format!("https://{trimmed}"));
                ctx.hosts.push(trimmed.to_string());
            }
            TargetKind::Id => {
                ctx.ids.insert("id".into(), trimmed.to_string());
            }
            TargetKind::Path | TargetKind::Custom => {}
        }
        ctx
    }

    /// First browsable URL, if any.
    pub fn primary_url(&self) -> Option<&str> {
        self.urls.first().map(String::as_str)
    }

    /// Merge another (partial) context produced by a resolver. Non-empty fields win;
    /// maps are merged key by key; lists are extended without duplicates.
    pub fn merge(&mut self, other: TargetContext, resolver: &str) {
        if !other.display_name.is_empty() && other.display_name != other.input {
            self.display_name = other.display_name;
        }
        for u in other.urls {
            if !self.urls.contains(&u) {
                self.urls.push(u);
            }
        }
        for h in other.hosts {
            if !self.hosts.contains(&h) {
                self.hosts.push(h);
            }
        }
        self.ids.extend(other.ids);
        self.attributes.extend(other.attributes);
        if other.environment.is_some() {
            self.environment = other.environment;
        }
        self.resolved_by.push(resolver.to_string());
    }
}

fn classify(input: &str) -> TargetKind {
    let lower = input.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let host = host_of(input).unwrap_or_default();
        if is_local_host(&host) {
            TargetKind::LocalUrl
        } else {
            TargetKind::Url
        }
    } else if lower.starts_with("localhost") || lower.starts_with("127.0.0.1") {
        TargetKind::LocalUrl
    } else if input.starts_with('/') || input.starts_with("./") || input.starts_with("~/") {
        TargetKind::Path
    } else if looks_like_host(input) {
        TargetKind::Host
    } else if !input.is_empty() && !input.contains(char::is_whitespace) {
        TargetKind::Id
    } else {
        TargetKind::Custom
    }
}

fn looks_like_host(s: &str) -> bool {
    // a.b with only host characters and a TLD-ish suffix of letters
    if s.contains('/') || s.contains(' ') || !s.contains('.') {
        return false;
    }
    let host = s.split(':').next().unwrap_or(s);
    let labels: Vec<&str> = host.split('.').collect();
    labels.len() >= 2
        && labels
            .iter()
            .all(|l| !l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        && labels
            .last()
            .map(|t| t.chars().all(|c| c.is_ascii_alphabetic()) && t.len() >= 2)
            .unwrap_or(false)
}

fn is_local_host(host: &str) -> bool {
    host == "localhost"
        || host.ends_with(".localhost")
        || host.starts_with("127.")
        || host == "0.0.0.0"
        || host.starts_with("192.168.")
        || host.starts_with("10.")
        || host.ends_with(".local")
}

/// Extract the host from a URL-ish string without pulling a URL parser into core.
pub fn host_of(url: &str) -> Option<String> {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let host_port = rest.split(['/', '?', '#']).next()?;
    let host = host_port.rsplit('@').next()?.split(':').next()?;
    if host.is_empty() {
        None
    } else {
        Some(host.to_ascii_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_inputs() {
        assert_eq!(
            classify("https://www.americanas.com.br/checkout"),
            TargetKind::Url
        );
        assert_eq!(classify("www.americanas.com.br"), TargetKind::Host);
        assert_eq!(classify("http://localhost:3000"), TargetKind::LocalUrl);
        assert_eq!(classify("localhost:3000"), TargetKind::LocalUrl);
        assert_eq!(
            classify("6f1c2a9e-1d2b-4c3d-9e8f-0123456789ab"),
            TargetKind::Id
        );
        assert_eq!(classify("./dist"), TargetKind::Path);
    }

    #[test]
    fn builds_context_from_host() {
        let c = TargetContext::from_input("www.store.com");
        assert_eq!(c.urls, vec!["https://www.store.com"]);
        assert_eq!(c.hosts, vec!["www.store.com"]);
    }

    #[test]
    fn host_extraction() {
        assert_eq!(
            host_of("https://User@Shop.com:8080/a?b").as_deref(),
            Some("shop.com")
        );
    }
}
