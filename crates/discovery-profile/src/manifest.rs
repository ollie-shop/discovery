//! The `profile.toml` manifest: serde types + JSON Schema.
//!
//! Every field is optional / defaulted so that `extends` can tell "unset" from "set" and so
//! older binaries keep loading profiles that use newer keys (unknown keys are reported by
//! [`crate::validate`], not rejected). Serialization never skips fields: validation relies on
//! a parse → serialize round trip to detect unknown keys.

use std::collections::BTreeMap;

use discovery_core::defs::{DimensionDef, FunnelDef, ShopperProfile};
use discovery_core::model::Taxonomy;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Who may see a profile or knowledge pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Audience {
    /// Safe to publish in the open-source tree.
    #[default]
    Public,
    /// Proprietary: must never be mirrored into the OSS repository (`internal` is accepted as an alias).
    #[serde(alias = "internal")]
    Private,
}

impl Audience {
    pub fn as_str(&self) -> &'static str {
        match self {
            Audience::Public => "public",
            Audience::Private => "private",
        }
    }
}

/// `profile.toml`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ProfileManifest {
    pub profile: ProfileMeta,
    pub knowledge: KnowledgeSection,
    pub target: TargetSection,
    pub mcp: McpSection,
    pub data: DataSection,
    pub segmentation: SegmentationSection,
    pub browser: BrowserSection,
    pub capabilities: CapabilitiesSection,
    pub methodology: MethodologySection,
    /// Extra instructions per agent role (`recon`, `data_analyst`, `taster`, `strategist`,
    /// `judge`, `prototyper`, `drafter`, `reporter`); `all` applies to every role.
    pub prompts: BTreeMap<String, String>,
}

/// `[profile]` — identity and inheritance.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ProfileMeta {
    /// Profile name (should equal its directory name; used by `--profile`).
    pub name: String,
    pub version: Option<String>,
    pub description: Option<String>,
    /// Profiles to inherit from (names or relative paths), base first.
    pub extends: Vec<String>,
    /// `any` (default), `commerce`, `saas`, ... Filters knowledge packs by their `industries`.
    pub industry: Option<String>,
    /// ISO 4217 code, e.g. `BRL`.
    pub currency: Option<String>,
    /// BCP 47 tag, e.g. `pt-BR`.
    pub locale: Option<String>,
    /// `public` (default) or `private`.
    pub audience: Option<Audience>,
}

/// `[knowledge]` — markdown packs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct KnowledgeSection {
    /// Directories (or single `.md` files) relative to the profile root. Default: `["knowledge"]`
    /// when that directory exists. Paths accumulate along the `extends` chain.
    pub paths: Option<Vec<String>>,
    /// Include the harness' built-in knowledge packs (default `true`; child wins).
    pub include_builtin: Option<bool>,
}

/// `[target]` — how `--target` becomes a `TargetContext`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct TargetSection {
    /// Applied in order after the builtin classification; base profiles first.
    pub resolvers: Vec<ResolverDecl>,
}

/// One target resolver.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ResolverDecl {
    Pattern(PatternResolver),
    Command(CommandResolver),
    Mcp(McpResolver),
    Http(HttpResolver),
}

impl ResolverDecl {
    pub fn name(&self) -> Option<&str> {
        match self {
            ResolverDecl::Pattern(r) => r.name.as_deref(),
            ResolverDecl::Command(r) => r.name.as_deref(),
            ResolverDecl::Mcp(r) => r.name.as_deref(),
            ResolverDecl::Http(r) => r.name.as_deref(),
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            ResolverDecl::Pattern(_) => "pattern",
            ResolverDecl::Command(_) => "command",
            ResolverDecl::Mcp(_) => "mcp",
            ResolverDecl::Http(_) => "http",
        }
    }
}

/// What a pattern resolver matches its regex against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MatchOn {
    /// The raw `--target` input (default).
    #[default]
    Input,
    /// The first host known so far (`target.hosts[0]`).
    Host,
    /// The first URL known so far (`target.urls[0]`).
    Url,
}

/// Regex over the input; when it matches, `set` assigns fields of the target.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PatternResolver {
    /// Optional unique name (a child profile can override a base resolver with the same name).
    pub name: Option<String>,
    pub regex: String,
    #[serde(default)]
    pub on: MatchOn,
    /// Dotted path → minijinja template (or list / table of templates). Paths: `ids.<key>`,
    /// `attributes.<key>[.<sub>]`, `urls`, `hosts`, `display_name`, `environment`.
    /// Template variables: `input`, `captures` (`captures[1]`, `captures.name`), `target`.
    #[serde(default)]
    pub set: BTreeMap<String, Value>,
}

/// Runs a command that prints a `TargetContext` JSON patch on stdout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CommandResolver {
    pub name: Option<String>,
    /// argv; each element is a minijinja template (`{{ input }}`). A relative program starting
    /// with `./` is resolved against the profile root.
    pub command: Vec<String>,
    pub cwd: Option<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    pub timeout_secs: Option<u64>,
}

/// Calls an MCP tool (declared under `[mcp.servers]`) and merges its JSON result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct McpResolver {
    pub name: Option<String>,
    pub server: String,
    pub tool: String,
    /// Tool arguments; strings are minijinja templates.
    #[serde(default)]
    pub args: Value,
    /// JSON pointer into the result selecting the patch (default: the whole result).
    pub pointer: Option<String>,
}

/// Calls an HTTP endpoint and merges its JSON result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HttpResolver {
    pub name: Option<String>,
    /// Template + `${ENV}` expansion at use time.
    pub url: String,
    /// `GET` (default) or `POST`.
    pub method: Option<String>,
    /// Header values support templates and `${ENV}` (secrets stay out of the manifest).
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// JSON body for `POST` (strings are templates).
    pub body: Option<Value>,
    /// JSON pointer into the response selecting the patch (default: whole body).
    pub pointer: Option<String>,
    pub timeout_secs: Option<u64>,
}

/// `[mcp]`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct McpSection {
    pub servers: BTreeMap<String, McpServerSpec>,
}

/// `[mcp.servers.<name>]` — a stdio MCP server the CLI starts for this profile.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct McpServerSpec {
    pub command: String,
    pub args: Vec<String>,
    /// Values may use `${VAR}` / `${VAR:-default}`; expanded when the server starts.
    pub env: BTreeMap<String, String>,
    /// Relative paths resolve against the profile root. Default: the profile root.
    pub cwd: Option<String>,
    /// Globs over the server's tool names that are exposed to agents (default `["*"]`).
    pub expose: Vec<String>,
    /// Agent roles that receive these tools (empty = every role).
    pub roles: Vec<String>,
    pub timeout_secs: Option<u64>,
}

/// A resolved MCP server declaration (the CLI converts it to its integration config).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct McpServerDecl {
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// Raw values: `${VAR}` references are expanded by the consumer at start time.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub cwd: Option<std::path::PathBuf>,
    /// Globs over tool names (default `["*"]`).
    #[serde(default = "default_expose")]
    pub expose: Vec<String>,
    /// Empty = every role.
    #[serde(default)]
    pub roles: Vec<String>,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
}

fn default_expose() -> Vec<String> {
    vec!["*".into()]
}

fn default_timeout() -> u64 {
    60
}

/// `[data]`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct DataSection {
    /// Analysis window, e.g. `30d`, `12w`, `6m`, or `2026-01-01..2026-02-01`.
    pub range: Option<String>,
    /// Raw source declarations (`type`, `id`, ...); parsed by the data crate. Merged by `id`.
    pub sources: Vec<Value>,
}

/// A reference to definitions: a path to a TOML file or an inline table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Entry<T> {
    Path(String),
    Inline(T),
}

/// One path, or a list of paths / inline tables.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum EntryList<T> {
    One(String),
    Many(Vec<Entry<T>>),
}

impl<T> Default for EntryList<T> {
    fn default() -> Self {
        EntryList::Many(vec![])
    }
}

impl<T> EntryList<T> {
    pub fn entries(&self) -> Vec<&Entry<T>> {
        match self {
            EntryList::One(_) => vec![],
            EntryList::Many(v) => v.iter().collect(),
        }
    }
    pub fn is_empty(&self) -> bool {
        match self {
            EntryList::One(_) => false,
            EntryList::Many(v) => v.is_empty(),
        }
    }
}

/// A persona or flow definition as written in profiles (the `taxonomy` is implied by the
/// section: `personas` or `flows`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TaxonomyEntry {
    pub id: String,
    /// Override the implied taxonomy (`persona`, `flow`, `cluster`, `dimension`).
    pub taxonomy: Option<Taxonomy>,
    pub label: String,
    #[serde(default)]
    pub description: String,
    /// SQL boolean predicate over `session_features` (omit = heuristic only).
    pub rule: Option<String>,
    #[serde(default)]
    pub signals: Vec<String>,
    /// What would prove this segment definition wrong.
    pub falsifier: Option<String>,
}

/// `[segmentation]` — each value is a path to a TOML file (with `[[dimensions]]`,
/// `[[personas]]`, `[[flows]]`, `[[funnels]]` or `[[shoppers]]` tables), a list of paths, a
/// list of inline tables, or a mix.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct SegmentationSection {
    pub dimensions: EntryList<DimensionDef>,
    pub personas: EntryList<TaxonomyEntry>,
    pub flows: EntryList<TaxonomyEntry>,
    pub funnels: EntryList<FunnelDef>,
    /// Funnel id the data tools use when none is named (child wins). Without it, the first
    /// funnel of the chain, which is usually the base profile's.
    pub primary_funnel: Option<String>,
    pub shoppers: EntryList<ShopperProfile>,
    /// Optional SQL overriding the `session_features` view, or a path to a `.sql` file.
    pub features_sql: Option<String>,
}

/// `[browser]` — safety and emulation preferences for the experience taster.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct BrowserSection {
    /// Let the browser complete real transactions (default `false`).
    pub allow_transactions: Option<bool>,
    /// Case- and accent-insensitive regexes over the text of what is clicked or submitted
    /// (element text, aria-label, the agent's description, submit buttons, draft tool names).
    /// The transaction guard refuses those clicks. Field labels and URLs are not checked.
    /// Accumulates along `extends`.
    pub forbidden: Vec<String>,
    /// Case- and accent-insensitive regexes over the descriptors of a field typed into (the
    /// agent's description, label, name, id, placeholder, autocomplete, aria-label, title,
    /// data-testid, current value). The transaction guard refuses to type into a match, as it
    /// does for payment fields. Empty by default. Accumulates along `extends`.
    pub forbidden_fields: Vec<String>,
    /// Hosts whose requests are blocked while tasting (analytics, ads). Accumulates.
    pub block_hosts: Vec<String>,
    /// Device presets, e.g. `mobile`, `desktop`, `tablet` (child wins).
    pub devices: Vec<String>,
    /// Query parameters appended to every navigated URL (e.g. to flag synthetic traffic).
    pub url_params: BTreeMap<String, String>,
    /// Request headers sent to the target's hosts only (child wins per key), e.g.
    /// `x-vercel-protection-bypass = "${VERCEL_AUTOMATION_BYPASS_SECRET}"` for preview
    /// deployments. Write secrets as a whole-value `${VAR}`: the browser reads them from the
    /// environment and they never land in run files. Unset variable = header dropped.
    pub headers: BTreeMap<String, String>,
}

/// How a capability is fulfilled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BindingKind {
    /// The harness' default (open source) implementation.
    Builtin,
    /// A tool of an MCP server declared under `[mcp.servers]`.
    Mcp,
    /// A local command.
    Command,
    /// WebMCP tools exposed by the page itself (draft mode).
    Webmcp,
    /// Explicitly disabled.
    None,
}

/// Binding of one capability.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CapabilityBinding {
    #[serde(rename = "type")]
    pub kind: BindingKind,
    pub server: Option<String>,
    pub tool: Option<String>,
    pub command: Option<Vec<String>>,
    #[serde(default)]
    pub url_params: BTreeMap<String, String>,
    /// `webmcp` draft only: host patterns where the page's draft mode arms (`*.vercel.app`,
    /// `localhost`). On other targets drafting falls back to CSS/JS injection. Empty = any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
}

impl CapabilityBinding {
    pub fn builtin() -> Self {
        CapabilityBinding {
            kind: BindingKind::Builtin,
            server: None,
            tool: None,
            command: None,
            url_params: BTreeMap::new(),
            hosts: vec![],
        }
    }
    /// `true` unless the binding is `none`.
    pub fn is_enabled(&self) -> bool {
        self.kind != BindingKind::None
    }
}

/// `[capabilities]`. Unset = inherit from the parent (no parent = capability not provided).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct CapabilitiesSection {
    pub prototype: Option<CapabilityBinding>,
    pub draft: Option<CapabilityBinding>,
    pub experiment: Option<CapabilityBinding>,
    pub benchmarks: Option<CapabilityBinding>,
}

/// `[methodology]`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct MethodologySection {
    /// Implementation ladder, cheapest first (child replaces when non-empty).
    pub ladder: Vec<String>,
    /// Who can act on a change (child replaces when non-empty).
    pub owners: Vec<String>,
    /// Ordered journey step keys (child replaces when non-empty).
    pub journey_steps: Vec<String>,
    /// Max highlighted findings in summaries (default 3).
    pub highlight_cap: Option<u32>,
    /// Max findings per synthetic shopper (default 5).
    pub taster_findings_cap: Option<u32>,
}

/// JSON Schema of `profile.toml` (for editors and `discovery schema profile`).
pub fn profile_json_schema() -> Value {
    let schema = schemars::schema_for!(ProfileManifest);
    serde_json::to_value(&schema).unwrap_or(Value::Null)
}
