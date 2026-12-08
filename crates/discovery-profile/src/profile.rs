//! Loading profiles: manifest parsing, `extends` resolution and merging.
//!
//! Merge semantics along the chain (base first, child last):
//!
//! * lists of identified items (dimensions by `key`; taxonomies, funnels, shoppers by `id`;
//!   data sources by `id`; named resolvers by `name`) merge by id — the child replaces an item
//!   with the same id in place and appends new ones;
//! * maps (`mcp.servers`, `prompts`, `browser.url_params`) merge key by key, child wins;
//! * scalars: the child wins when it sets them;
//! * `browser.forbidden` / `browser.block_hosts` accumulate; other plain lists (`ladder`,
//!   `owners`, `journey_steps`, `devices`) are replaced by a non-empty child list;
//! * knowledge paths accumulate (each resolved against the root of the profile that
//!   declares it) and later packs override earlier ones by name.
//!
//! `${VAR}` references in data sources, MCP `env` and resolver headers are **never** expanded
//! here; consumers expand them at the moment of use.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, anyhow, bail};
use discovery_core::brief::ProfileBrief;
use discovery_core::capability::Capability;
use discovery_core::defs::{DimensionDef, FunnelDef, ShopperProfile, TaxonomyDef};
use discovery_core::model::Taxonomy;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::diag::Diagnostic;
use crate::fsx::Tree;
use crate::knowledge::KnowledgeBase;
use crate::manifest::*;
use crate::search::{Located, ProfileSearch};

/// Capability bindings of the effective profile.
pub type CapabilityBindings = CapabilitiesSection;

impl CapabilitiesSection {
    pub fn get(&self, cap: Capability) -> Option<&CapabilityBinding> {
        match cap {
            Capability::Prototype => self.prototype.as_ref(),
            Capability::Draft => self.draft.as_ref(),
            Capability::Experiment => self.experiment.as_ref(),
            Capability::Benchmarks => self.benchmarks.as_ref(),
            _ => None,
        }
    }
}

/// Effective browser preferences.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BrowserPrefs {
    pub allow_transactions: bool,
    pub forbidden: Vec<String>,
    pub block_hosts: Vec<String>,
    pub devices: Vec<String>,
    pub url_params: BTreeMap<String, String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
}

/// Effective methodology preferences.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MethodologyPrefs {
    pub ladder: Vec<String>,
    pub owners: Vec<String>,
    pub journey_steps: Vec<String>,
    pub highlight_cap: u32,
    pub taster_findings_cap: u32,
}

impl Default for MethodologyPrefs {
    fn default() -> Self {
        MethodologyPrefs {
            ladder: vec![],
            owners: vec![],
            journey_steps: vec![],
            highlight_cap: 3,
            taster_findings_cap: 5,
        }
    }
}

/// A fully resolved profile (the `extends` chain merged).
#[derive(Debug, Clone)]
pub struct Profile {
    /// Effective manifest: `[profile]` of the leaf, merged `[target]`, `[mcp]`, `[data]`,
    /// `[browser]`, `[capabilities]`, `[methodology]`, `[prompts]`. Segmentation lives in the
    /// resolved lists below (its entries may reference files in several roots).
    pub manifest: ProfileManifest,
    /// Directory of the leaf profile (`builtin:profiles/<name>` for embedded profiles).
    pub root: PathBuf,
    /// Profile names, base first, ending with this profile.
    pub chain: Vec<String>,
    /// Directories of the chain (same order as `chain`).
    pub chain_roots: Vec<PathBuf>,
    /// The leaf profile is embedded in the binary.
    pub builtin: bool,
    pub knowledge: KnowledgeBase,
    pub dimensions: Vec<DimensionDef>,
    pub taxonomies: Vec<TaxonomyDef>,
    pub funnels: Vec<FunnelDef>,
    pub shoppers: Vec<ShopperProfile>,
    /// SQL overriding the `session_features` view (if any profile in the chain sets one).
    pub features_sql: Option<String>,
    /// Raw data source declarations (parsed by the data crate); `${VAR}` unexpanded.
    pub data_sources: Vec<Value>,
    pub mcp_servers: Vec<McpServerDecl>,
    pub capabilities: CapabilityBindings,
    pub browser: BrowserPrefs,
    pub methodology: MethodologyPrefs,
    /// Extra instructions per role (`all` applies to every role).
    pub prompts: BTreeMap<String, String>,
    /// Non-fatal problems found while loading.
    pub warnings: Vec<Diagnostic>,
}

impl Profile {
    /// Load by name or path, resolving `extends`. See [`ProfileSearch`] for the search order.
    pub fn load(name_or_path: &str, search: &ProfileSearch) -> anyhow::Result<Profile> {
        let loc = search.locate(name_or_path, None)?;
        Self::load_located(loc, search)
    }

    pub(crate) fn load_located(loc: Located, search: &ProfileSearch) -> anyhow::Result<Profile> {
        let mut levels = vec![];
        let mut stack = vec![];
        build_chain(search, loc, &mut stack, &mut levels)?;
        assemble(levels)
    }

    pub fn name(&self) -> &str {
        &self.manifest.profile.name
    }
    pub fn description(&self) -> &str {
        self.manifest.profile.description.as_deref().unwrap_or("")
    }
    /// `any` when unset.
    pub fn industry(&self) -> &str {
        self.manifest.profile.industry.as_deref().unwrap_or("any")
    }
    pub fn currency(&self) -> Option<&str> {
        self.manifest.profile.currency.as_deref()
    }
    pub fn locale(&self) -> Option<&str> {
        self.manifest.profile.locale.as_deref()
    }
    pub fn audience(&self) -> Audience {
        self.manifest.profile.audience.unwrap_or_default()
    }
    /// Analysis window, e.g. `30d`.
    pub fn data_range(&self) -> Option<&str> {
        self.manifest.data.range.as_deref()
    }

    /// What prompts see about this profile.
    pub fn brief(&self) -> ProfileBrief {
        let mut capabilities = vec![Capability::Knowledge, Capability::Browser];
        if !self.manifest.target.resolvers.is_empty() {
            capabilities.push(Capability::TargetResolve);
        }
        if !self.data_sources.is_empty() {
            capabilities.push(Capability::Data);
        }
        for cap in [
            Capability::Benchmarks,
            Capability::Prototype,
            Capability::Draft,
            Capability::Experiment,
        ] {
            if self
                .capabilities
                .get(cap)
                .map(CapabilityBinding::is_enabled)
                .unwrap_or(false)
            {
                capabilities.push(cap);
            }
        }
        capabilities.sort();
        ProfileBrief {
            name: self.name().to_string(),
            description: self.description().to_string(),
            industry: self.industry().to_string(),
            currency: self.currency().map(str::to_string),
            locale: self.locale().map(str::to_string),
            chain: self.chain.clone(),
            dimensions: self.dimensions.clone(),
            taxonomies: self.taxonomies.clone(),
            funnels: self.funnels.clone(),
            shoppers: self.shoppers.clone(),
            ladder: self.methodology.ladder.clone(),
            owners: self.methodology.owners.clone(),
            journey_steps: self.methodology.journey_steps.clone(),
            highlight_cap: self.methodology.highlight_cap,
            taster_findings_cap: self.methodology.taster_findings_cap,
            prompt_addenda: self.prompts.clone(),
            capabilities,
        }
    }

    /// Append `files` sources for the canonical tables found in `dir` (see
    /// [`data_dir_sources`]). Sources with the same id (`local:<table>`) are replaced.
    pub fn with_data_dir(mut self, dir: impl AsRef<Path>) -> Self {
        let found = data_dir_sources(dir.as_ref());
        if found.is_empty() {
            tracing::warn!(dir = %dir.as_ref().display(), "no canonical data files found in data dir");
        }
        merge_by(&mut self.data_sources, found, source_key);
        self.manifest.data.sources = self.data_sources.clone();
        self
    }

    /// Add a built-in connector (`posthog`, `plausible`) with its default settings, as
    /// `--source <kind>` does. If the profile already declares a source of that type, its
    /// settings win and nothing is added.
    pub fn with_connector(mut self, kind: &str) -> Self {
        let declared = self
            .data_sources
            .iter()
            .find(|s| s.get("type").and_then(Value::as_str) == Some(kind));
        if let Some(existing) = declared {
            let id = source_key(existing);
            self.warnings.push(Diagnostic::info(
                format!("--source {kind}: the profile already declares a {kind} source (`{id}`); using it"),
                None,
            ));
            return self;
        }
        self.data_sources.push(json!({ "type": kind, "id": kind }));
        self.manifest.data.sources = self.data_sources.clone();
        self
    }
}

// -- data dir -----------------------------------------------------------------------------

/// Canonical table names a data directory can provide.
pub const CANONICAL_TABLES: &[&str] = &[
    "sessions",
    "events",
    "conversions",
    "conversion_items",
    "errors",
    "metrics",
    "breakdowns",
    "experiments",
    "exposures",
    "feedback",
];

/// `(extension, format)` in order of preference when several files exist for one table.
const FILE_FORMATS: &[(&str, &str)] = &[
    ("parquet", "parquet"),
    ("ndjson", "ndjson"),
    ("jsonl", "ndjson"),
    ("json", "json"),
    ("csv", "csv"),
];

/// `files` source declarations for every canonical table file (`<table>.csv|json|ndjson|jsonl|parquet`)
/// found directly in `dir`: `{"type":"files","id":"local:<table>","table":..,"path":<abs>,"format":..}`.
pub fn data_dir_sources(dir: &Path) -> Vec<Value> {
    let dir = std::fs::canonicalize(dir)
        .unwrap_or_else(|_| std::path::absolute(dir).unwrap_or(dir.to_path_buf()));
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return vec![];
    };
    let files: Vec<(String, String, PathBuf)> = rd
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .filter_map(|p| {
            let stem = p.file_stem()?.to_str()?.to_ascii_lowercase();
            let ext = p.extension()?.to_str()?.to_ascii_lowercase();
            Some((stem, ext, p))
        })
        .collect();
    let mut out = vec![];
    for table in CANONICAL_TABLES {
        for (ext, format) in FILE_FORMATS {
            if let Some((_, _, path)) = files.iter().find(|(s, e, _)| s == table && e == ext) {
                out.push(json!({
                    "type": "files",
                    "id": format!("local:{table}"),
                    "table": table,
                    "path": path.display().to_string(),
                    "format": format,
                }));
                break;
            }
        }
    }
    out
}

// -- chain ----------------------------------------------------------------------------------

struct Level {
    loc: Located,
    manifest: ProfileManifest,
}

impl Level {
    fn name(&self) -> String {
        if self.manifest.profile.name.trim().is_empty() {
            self.loc.name.clone()
        } else {
            self.manifest.profile.name.clone()
        }
    }
    fn disk_root(&self) -> Option<&Path> {
        (!self.loc.builtin).then_some(self.loc.root.as_path())
    }
}

fn read_manifest(loc: &Located) -> anyhow::Result<ProfileManifest> {
    let text = loc
        .tree
        .read("profile.toml")
        .ok_or_else(|| anyhow!("cannot read {}", loc.tree.describe("profile.toml")))?;
    toml::from_str::<ProfileManifest>(&text).map_err(|e| {
        let mut msg = format!("{}: {e}", loc.tree.describe("profile.toml"));
        if e.to_string().contains("untagged enum") {
            msg.push_str("\nhint: [segmentation] entries must be a path to a TOML file or a complete inline table");
        }
        anyhow!(msg)
    })
}

fn build_chain(
    search: &ProfileSearch,
    loc: Located,
    stack: &mut Vec<(String, String)>,
    out: &mut Vec<Level>,
) -> anyhow::Result<()> {
    if out.iter().any(|l| l.loc.key == loc.key) {
        return Ok(()); // diamond: already included
    }
    if let Some(pos) = stack.iter().position(|(k, _)| *k == loc.key) {
        let mut names: Vec<&str> = stack[pos..].iter().map(|(_, n)| n.as_str()).collect();
        names.push(&loc.name);
        bail!("profile `extends` cycle: {}", names.join(" -> "));
    }
    let manifest = read_manifest(&loc)?;
    stack.push((loc.key.clone(), loc.name.clone()));
    for parent in &manifest.profile.extends {
        let ploc = search
            .locate(parent, Some(&loc))
            .with_context(|| format!("profile `{}` extends `{parent}`", loc.name))?;
        build_chain(search, ploc, stack, out)?;
    }
    stack.pop();
    out.push(Level { loc, manifest });
    Ok(())
}

// -- merging helpers -------------------------------------------------------------------------

/// Replace-in-place by key, append new keys.
pub(crate) fn merge_by<T>(dst: &mut Vec<T>, src: Vec<T>, key: impl Fn(&T) -> String) {
    for item in src {
        let k = key(&item);
        match dst.iter().position(|d| key(d) == k) {
            Some(pos) => dst[pos] = item,
            None => dst.push(item),
        }
    }
}

fn source_key(v: &Value) -> String {
    match v.get("id").and_then(Value::as_str) {
        Some(id) => id.to_string(),
        None => format!("\u{0}anon:{v}"),
    }
}

fn union(dst: &mut Vec<String>, src: &[String]) {
    for s in src {
        if !dst.contains(s) {
            dst.push(s.clone());
        }
    }
}

/// `root.join(rel)` without a leading `./` segment.
fn join_clean(root: &Path, rel: &str) -> PathBuf {
    root.join(rel.strip_prefix("./").unwrap_or(rel))
}

fn is_rel_exec(s: &str) -> bool {
    s.starts_with("./") || s.starts_with("../")
}

fn localize_resolver(r: &ResolverDecl, level: &Level) -> ResolverDecl {
    let mut r = r.clone();
    if let (ResolverDecl::Command(c), Some(root)) = (&mut r, level.disk_root()) {
        if let Some(first) = c.command.first_mut()
            && is_rel_exec(first)
        {
            *first = join_clean(root, first).display().to_string();
        }
        c.cwd = Some(match c.cwd.take() {
            Some(cwd) if Path::new(&cwd).is_absolute() => cwd,
            Some(cwd) => join_clean(root, &cwd).display().to_string(),
            None => root.display().to_string(),
        });
    }
    r
}

fn localize_source(v: &Value, level: &Level) -> Value {
    let mut v = v.clone();
    if let (Some(root), Some(obj)) = (level.disk_root(), v.as_object_mut())
        && obj.get("type").and_then(Value::as_str) == Some("files")
        && let Some(p) = obj.get("path").and_then(Value::as_str)
        && !p.contains("{{")
        && !p.contains("${")
        && Path::new(p).is_relative()
    {
        let abs = join_clean(root, p).display().to_string();
        obj.insert("path".into(), Value::String(abs));
    }
    v
}

fn server_decl(name: &str, spec: &McpServerSpec, level: &Level) -> McpServerDecl {
    let root = level.disk_root();
    let command = match root {
        Some(r) if is_rel_exec(&spec.command) => join_clean(r, &spec.command).display().to_string(),
        _ => spec.command.clone(),
    };
    let cwd = match (&spec.cwd, root) {
        (Some(c), Some(r)) if Path::new(c).is_relative() => Some(join_clean(r, c)),
        (Some(c), _) => Some(PathBuf::from(c)),
        (None, Some(r)) => Some(r.to_path_buf()),
        (None, None) => None,
    };
    McpServerDecl {
        name: name.to_string(),
        command,
        args: spec.args.clone(),
        env: spec.env.clone(),
        cwd,
        expose: if spec.expose.is_empty() {
            vec!["*".into()]
        } else {
            spec.expose.clone()
        },
        roles: spec.roles.clone(),
        timeout_secs: spec.timeout_secs.unwrap_or(60),
    }
}

// -- segmentation files ------------------------------------------------------------------------

fn read_entries<T: DeserializeOwned + Clone>(
    list: &EntryList<T>,
    level: &Level,
    section: &str,
    singular: &str,
) -> anyhow::Result<Vec<T>> {
    let mut out = vec![];
    match list {
        EntryList::One(p) => out.extend(read_entry_file::<T>(level, p, section, singular)?),
        EntryList::Many(v) => {
            for e in v {
                match e {
                    Entry::Path(p) => {
                        out.extend(read_entry_file::<T>(level, p, section, singular)?)
                    }
                    Entry::Inline(t) => out.push(t.clone()),
                }
            }
        }
    }
    Ok(out)
}

fn read_entry_file<T: DeserializeOwned>(
    level: &Level,
    rel: &str,
    section: &str,
    singular: &str,
) -> anyhow::Result<Vec<T>> {
    let text = level.loc.tree.read(rel).ok_or_else(|| {
        anyhow!(
            "[segmentation].{section}: cannot read `{}`",
            level.loc.tree.describe(rel)
        )
    })?;
    let shown = level.loc.tree.describe(rel);
    let table: toml::Table = toml::from_str(&text).map_err(|e| anyhow!("{shown}: {e}"))?;
    let arr = table
        .get(section)
        .or_else(|| table.get(singular))
        .and_then(|v| v.as_array())
        .or_else(|| {
            // a file with a single array-of-tables key is accepted whatever it is called
            let arrays: Vec<&toml::Value> = table.values().filter(|v| v.is_array()).collect();
            (arrays.len() == 1).then(|| arrays[0].as_array()).flatten()
        })
        .ok_or_else(|| anyhow!("{shown}: expected `[[{section}]]` tables"))?;
    arr.iter()
        .enumerate()
        .map(|(i, v)| {
            v.clone().try_into::<T>().map_err(|e| {
                let id = v
                    .get("key")
                    .or_else(|| v.get("id"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("?");
                anyhow!("{shown}: {section}[{i}] (`{id}`): {e}")
            })
        })
        .collect()
}

fn to_taxonomy(e: TaxonomyEntry, default: Taxonomy) -> TaxonomyDef {
    TaxonomyDef {
        id: e.id,
        taxonomy: e.taxonomy.unwrap_or(default),
        label: e.label,
        description: e.description,
        rule: e.rule.filter(|r| !r.trim().is_empty()),
        signals: e.signals,
        falsifier: e.falsifier,
    }
}

fn resolve_features_sql(raw: &str, level: &Level) -> anyhow::Result<String> {
    let t = raw.trim();
    if !t.contains(char::is_whitespace) && t.to_ascii_lowercase().ends_with(".sql") {
        return level.loc.tree.read(t).ok_or_else(|| {
            anyhow!(
                "[segmentation].features_sql: cannot read `{}`",
                level.loc.tree.describe(t)
            )
        });
    }
    Ok(raw.to_string())
}

// -- assembly ----------------------------------------------------------------------------------

fn assemble(levels: Vec<Level>) -> anyhow::Result<Profile> {
    let mut warnings: Vec<Diagnostic> = vec![];
    let mut m = ProfileManifest::default();
    let mut dimensions: Vec<DimensionDef> = vec![];
    let mut taxonomies: Vec<TaxonomyDef> = vec![];
    let mut funnels: Vec<FunnelDef> = vec![];
    let mut shoppers: Vec<ShopperProfile> = vec![];
    let mut features_sql: Option<String> = None;
    let mut primary_funnel: Option<String> = None;
    let mut servers: BTreeMap<String, McpServerDecl> = BTreeMap::new();
    let mut browser_allow: Option<bool> = None;
    let mut chain = vec![];
    let mut chain_roots = vec![];

    for level in &levels {
        let c = &level.manifest;
        chain.push(level.name());
        chain_roots.push(level.loc.root.clone());

        // [profile]
        let p = &mut m.profile;
        p.name = level.name();
        p.version = c.profile.version.clone().or(p.version.take());
        p.description = c.profile.description.clone().or(p.description.take());
        p.extends = c.profile.extends.clone();
        p.industry = c.profile.industry.clone().or(p.industry.take());
        p.currency = c.profile.currency.clone().or(p.currency.take());
        p.locale = c.profile.locale.clone().or(p.locale.take());
        p.audience = c.profile.audience.or(p.audience);

        // [knowledge] (packs are loaded below, per level)
        m.knowledge.include_builtin = c.knowledge.include_builtin.or(m.knowledge.include_builtin);

        // [target]
        let local: Vec<ResolverDecl> = c
            .target
            .resolvers
            .iter()
            .map(|r| localize_resolver(r, level))
            .collect();
        for r in local {
            match r
                .name()
                .and_then(|n| m.target.resolvers.iter().position(|x| x.name() == Some(n)))
            {
                Some(pos) => m.target.resolvers[pos] = r,
                None => m.target.resolvers.push(r),
            }
        }

        // [mcp]
        for (name, spec) in &c.mcp.servers {
            servers.insert(name.clone(), server_decl(name, spec, level));
            m.mcp.servers.insert(name.clone(), spec.clone());
        }

        // [data]
        m.data.range = c.data.range.clone().or(m.data.range.take());
        let srcs: Vec<Value> = c
            .data
            .sources
            .iter()
            .map(|s| localize_source(s, level))
            .collect();
        merge_by(&mut m.data.sources, srcs, source_key);

        // [segmentation]
        let mut lvl_dims: Vec<DimensionDef> = vec![];
        let lvl = read_entries(&c.segmentation.dimensions, level, "dimensions", "dimension")?;
        warn_dups(
            &mut warnings,
            level,
            "dimension",
            &lvl.iter().map(|d| d.key.clone()).collect::<Vec<_>>(),
        );
        merge_by(&mut lvl_dims, lvl, |d| d.key.clone());
        merge_by(&mut dimensions, lvl_dims, |d| d.key.clone());

        let mut lvl_tax: Vec<TaxonomyDef> = vec![];
        for (list, section, singular, default) in [
            (
                &c.segmentation.personas,
                "personas",
                "persona",
                Taxonomy::Persona,
            ),
            (&c.segmentation.flows, "flows", "flow", Taxonomy::Flow),
        ] {
            let entries = read_entries(list, level, section, singular)?;
            let defs: Vec<TaxonomyDef> = entries
                .into_iter()
                .map(|e| to_taxonomy(e, default.clone()))
                .collect();
            warn_dups(
                &mut warnings,
                level,
                section,
                &defs.iter().map(TaxonomyDef::segment_id).collect::<Vec<_>>(),
            );
            merge_by(&mut lvl_tax, defs, TaxonomyDef::segment_id);
        }
        merge_by(&mut taxonomies, lvl_tax, TaxonomyDef::segment_id);

        let lvl = read_entries(&c.segmentation.funnels, level, "funnels", "funnel")?;
        warn_dups(
            &mut warnings,
            level,
            "funnel",
            &lvl.iter().map(|d| d.id.clone()).collect::<Vec<_>>(),
        );
        merge_by(&mut funnels, lvl, |f| f.id.clone());
        primary_funnel = c.segmentation.primary_funnel.clone().or(primary_funnel);
        m.segmentation.converted_statuses = c
            .segmentation
            .converted_statuses
            .clone()
            .or(m.segmentation.converted_statuses.take());

        let lvl = read_entries(&c.segmentation.shoppers, level, "shoppers", "shopper")?;
        warn_dups(
            &mut warnings,
            level,
            "shopper",
            &lvl.iter().map(|d| d.id.clone()).collect::<Vec<_>>(),
        );
        merge_by(&mut shoppers, lvl, |s| s.id.clone());

        if let Some(raw) = &c.segmentation.features_sql {
            features_sql = Some(resolve_features_sql(raw, level)?);
        }

        // [browser]
        browser_allow = c.browser.allow_transactions.or(browser_allow);
        union(&mut m.browser.forbidden, &c.browser.forbidden);
        union(&mut m.browser.block_hosts, &c.browser.block_hosts);
        if !c.browser.devices.is_empty() {
            m.browser.devices = c.browser.devices.clone();
        }
        m.browser.url_params.extend(c.browser.url_params.clone());
        m.browser.headers.extend(c.browser.headers.clone());

        // [capabilities]
        let caps = &mut m.capabilities;
        caps.prototype = c.capabilities.prototype.clone().or(caps.prototype.take());
        caps.draft = c.capabilities.draft.clone().or(caps.draft.take());
        caps.experiment = c.capabilities.experiment.clone().or(caps.experiment.take());
        caps.benchmarks = c.capabilities.benchmarks.clone().or(caps.benchmarks.take());

        // [methodology]
        let me = &mut m.methodology;
        for (dst, src) in [
            (&mut me.ladder, &c.methodology.ladder),
            (&mut me.owners, &c.methodology.owners),
            (&mut me.journey_steps, &c.methodology.journey_steps),
        ] {
            if !src.is_empty() {
                *dst = src.clone();
            }
        }
        me.highlight_cap = c.methodology.highlight_cap.or(me.highlight_cap);
        me.taster_findings_cap = c.methodology.taster_findings_cap.or(me.taster_findings_cap);

        // [prompts]
        m.prompts.extend(c.prompts.clone());
    }
    m.browser.allow_transactions = browser_allow;
    check_forbidden(&m.browser.forbidden)?;
    m.segmentation.features_sql = features_sql.clone();
    if let Some(id) = &primary_funnel {
        put_first(&mut funnels, id)?;
    }
    m.segmentation.primary_funnel = primary_funnel;
    if let Some(statuses) = &mut m.segmentation.converted_statuses {
        check_converted_statuses(statuses)?;
    }

    // knowledge: builtin first, then each level in chain order
    let mut kb = KnowledgeBase::new();
    if m.knowledge.include_builtin.unwrap_or(true) {
        kb.add_tree(&Tree::builtin_knowledge(), "");
    }
    for level in &levels {
        let paths: Vec<String> = match &level.manifest.knowledge.paths {
            Some(p) => p.clone(),
            None if level.loc.tree.is_dir("knowledge") => vec!["knowledge".into()],
            None => vec![],
        };
        for p in paths {
            let abs = Path::new(&p);
            if !level.loc.builtin && (abs.is_absolute() || p.starts_with("~/")) {
                let full = if let Some(rest) = p.strip_prefix("~/") {
                    directories::BaseDirs::new()
                        .map(|b| b.home_dir().join(rest))
                        .unwrap_or(abs.to_path_buf())
                } else {
                    abs.to_path_buf()
                };
                if full.exists() {
                    kb.load_path(&full);
                } else {
                    warnings.push(Diagnostic::warning(
                        format!("knowledge path `{p}` does not exist"),
                        Some(level.loc.tree.describe("profile.toml")),
                    ));
                }
            } else if level.loc.tree.is_file(&p) || level.loc.tree.is_dir(&p) {
                kb.add_tree(&level.loc.tree, &p);
            } else {
                warnings.push(Diagnostic::warning(
                    format!("knowledge path `{p}` does not exist"),
                    Some(level.loc.tree.describe("profile.toml")),
                ));
            }
        }
    }
    kb.set_industry(m.profile.industry.as_deref());

    let leaf = levels
        .last()
        .ok_or_else(|| anyhow!("empty profile chain"))?;
    if leaf.manifest.profile.audience == Some(Audience::Public)
        && let Some(private) = levels[..levels.len() - 1]
            .iter()
            .find(|l| l.manifest.profile.audience == Some(Audience::Private))
    {
        warnings.push(Diagnostic::warning(
            format!(
                "public profile `{}` extends private profile `{}`: its content may leak into a public tree",
                leaf.name(),
                private.name()
            ),
            Some(leaf.loc.tree.describe("profile.toml")),
        ));
    }
    let methodology = MethodologyPrefs {
        ladder: m.methodology.ladder.clone(),
        owners: m.methodology.owners.clone(),
        journey_steps: m.methodology.journey_steps.clone(),
        highlight_cap: m.methodology.highlight_cap.unwrap_or(3),
        taster_findings_cap: m.methodology.taster_findings_cap.unwrap_or(5),
    };
    let browser = BrowserPrefs {
        allow_transactions: m.browser.allow_transactions.unwrap_or(false),
        forbidden: m.browser.forbidden.clone(),
        block_hosts: m.browser.block_hosts.clone(),
        devices: m.browser.devices.clone(),
        url_params: m.browser.url_params.clone(),
        headers: m.browser.headers.clone(),
    };
    Ok(Profile {
        root: leaf.loc.root.clone(),
        builtin: leaf.loc.builtin,
        chain,
        chain_roots,
        knowledge: kb,
        dimensions,
        taxonomies,
        funnels,
        shoppers,
        features_sql,
        data_sources: m.data.sources.clone(),
        mcp_servers: servers.into_values().collect(),
        capabilities: m.capabilities.clone(),
        browser,
        methodology,
        prompts: m.prompts.clone(),
        manifest: m,
        warnings,
    })
}

/// `[browser].forbidden` entries are regexes the transaction guard runs case-insensitively
/// (ADR 0016). The guard drops one that doesn't compile, and one that matches empty text blocks
/// every click, so either fails loading instead of a run browsing with a weaker guard. This
/// compiles the same string as the guard (`discovery_browser::guard::compile_pattern`); the
/// guard's accent-folded copy only adds matches, so it is not checked here.
fn check_forbidden(patterns: &[String]) -> anyhow::Result<()> {
    let mut problems = vec![];
    for p in patterns {
        let re = p.strip_prefix("re:").unwrap_or(p);
        match regex::Regex::new(&format!("(?i){re}")) {
            Err(e) => problems.push(format!("{p:?} is not a valid regex ({e})")),
            Ok(r) if r.is_match("") => problems.push(format!(
                "{p:?} matches empty text and would block every click"
            )),
            Ok(_) => {}
        }
    }
    if !problems.is_empty() {
        anyhow::bail!("[browser] forbidden: {}", problems.join("; "));
    }
    Ok(())
}

/// Statuses the ingestion normalizer produces (`conversions.status`).
const CONVERSION_STATUSES: &[&str] = &["paid", "pending", "cancelled"];

/// Lower-case `[segmentation] converted_statuses`; reject an empty list and statuses the
/// normalizer never produces (they would match nothing).
fn check_converted_statuses(statuses: &mut Vec<String>) -> anyhow::Result<()> {
    for s in statuses.iter_mut() {
        *s = s.trim().to_ascii_lowercase();
    }
    statuses.retain(|s| !s.is_empty());
    statuses.sort();
    statuses.dedup();
    if statuses.is_empty() {
        anyhow::bail!(
            "[segmentation] converted_statuses is empty: list at least one status (e.g. [\"paid\"]), or omit it to count every status except `cancelled`"
        );
    }
    if let Some(s) = statuses
        .iter()
        .find(|s| !CONVERSION_STATUSES.contains(&s.as_str()))
    {
        anyhow::bail!(
            "[segmentation] converted_statuses: `{s}` is not a conversion status (expected {}; ingestion maps every other status to one of them)",
            CONVERSION_STATUSES.join(", ")
        );
    }
    Ok(())
}

/// Move the primary funnel to the front: the data tools, the brief and the prompts take the first
/// funnel as the default.
fn put_first(funnels: &mut [FunnelDef], id: &str) -> anyhow::Result<()> {
    let Some(i) = funnels.iter().position(|f| f.id == id) else {
        let known: Vec<&str> = funnels.iter().map(|f| f.id.as_str()).collect();
        anyhow::bail!(
            "[segmentation] primary_funnel `{id}` is not a funnel of this profile (funnels: {})",
            if known.is_empty() {
                "none".into()
            } else {
                known.join(", ")
            }
        );
    };
    funnels[..=i].rotate_right(1);
    Ok(())
}

fn warn_dups(warnings: &mut Vec<Diagnostic>, level: &Level, what: &str, ids: &[String]) {
    let mut seen = std::collections::HashSet::new();
    for id in ids {
        if !seen.insert(id) {
            warnings.push(Diagnostic::warning(
                format!(
                    "duplicate {what} `{id}` in profile `{}`: the later definition wins",
                    level.name()
                ),
                Some(level.loc.tree.describe("profile.toml")),
            ));
        }
    }
}
