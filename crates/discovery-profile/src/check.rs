//! `discovery profiles validate`: static checks for a profile directory.

use std::collections::BTreeSet;
use std::path::Path;

use discovery_core::defs::FunnelDef;
use serde_json::Value;

use crate::diag::Diagnostic;
use crate::envx::check_template;
use crate::manifest::*;
use crate::profile::Profile;
use crate::search::{Located, ProfileSearch, disk_located};

const DATA_SOURCE_TYPES: &[&str] = &["files", "posthog", "plausible", "command", "mcp", "http"];
const FILE_FORMATS: &[&str] = &["csv", "json", "ndjson", "jsonl", "parquet"];
const DEVICES: &[&str] = &["mobile", "desktop", "tablet"];
const SECRET_KEYS: &[&str] = &[
    "key",
    "token",
    "secret",
    "password",
    "passwd",
    "authorization",
    "bearer",
];

/// Validate a profile directory (or its `profile.toml`), resolving `extends` with the standard
/// search order. Returns every problem found; an empty list means the profile is clean.
pub fn validate(path: impl AsRef<Path>) -> Vec<Diagnostic> {
    validate_with(path, &ProfileSearch::from_env())
}

/// [`validate`] with an explicit search configuration.
pub fn validate_with(path: impl AsRef<Path>, search: &ProfileSearch) -> Vec<Diagnostic> {
    let path = path.as_ref();
    match disk_located(path) {
        Some(loc) => validate_located(&loc, search).0,
        None => vec![not_a_profile_dir(path)],
    }
}

/// What [`validate_profile`] checked and found.
#[derive(Debug, Clone)]
pub struct Validation {
    /// The profile that was validated: its directory, or `builtin:profiles/<name>` for an
    /// embedded one. The argument itself when nothing was found.
    pub location: String,
    /// Every problem found; empty when the profile is clean.
    pub diagnostics: Vec<Diagnostic>,
    /// The resolved profile (`extends` merged), when it loads, for checks that live outside
    /// this crate.
    pub profile: Option<Profile>,
}

/// Validate a profile given by name or by path. A path to a profile directory (or its
/// `profile.toml`) is validated as it is; anything else is looked up by name the way
/// [`Profile::load`] does, so this checks the same profile `--profile` would load, builtins
/// included.
pub fn validate_profile(name_or_path: &str, search: &ProfileSearch) -> Validation {
    let path = Path::new(name_or_path);
    let loc = match disk_located(path) {
        Some(loc) => loc,
        None => match search.locate(name_or_path, None) {
            Ok(loc) => loc,
            Err(e) => {
                // An existing directory without `profile.toml` is a wrong path, not a name.
                let diag = if path.exists() {
                    not_a_profile_dir(path)
                } else {
                    Diagnostic::error(format!("{e:#}"), None)
                };
                return Validation {
                    location: name_or_path.to_string(),
                    diagnostics: vec![diag],
                    profile: None,
                };
            }
        },
    };
    let (diagnostics, profile) = validate_located(&loc, search);
    Validation {
        location: loc.root.display().to_string(),
        diagnostics,
        profile,
    }
}

fn not_a_profile_dir(path: &Path) -> Diagnostic {
    Diagnostic::error(
        "not a profile directory (no profile.toml found)",
        Some(path.display().to_string()),
    )
}

/// Validate a profile that has been found, on disk or embedded. Also returns the resolved
/// profile when it loads.
fn validate_located(loc: &Located, search: &ProfileSearch) -> (Vec<Diagnostic>, Option<Profile>) {
    let mut out = vec![];
    let file = loc.tree.describe("profile.toml");
    let Some(text) = loc.tree.read("profile.toml") else {
        out.push(Diagnostic::error("cannot read profile.toml", Some(file)));
        return (out, None);
    };
    let raw: toml::Value = match toml::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            out.push(Diagnostic::error(format!("invalid TOML: {e}"), Some(file)));
            return (out, None);
        }
    };
    let manifest: ProfileManifest = match toml::from_str(&text) {
        Ok(m) => m,
        Err(e) => {
            let mut msg = format!("invalid profile.toml: {e}");
            if e.to_string().contains("untagged enum") {
                msg.push_str(" (hint: [segmentation] entries must be a path to a TOML file or a complete inline table)");
            }
            out.push(Diagnostic::error(msg, Some(file)));
            return (out, None);
        }
    };

    // unknown keys
    if let (Ok(raw_json), Ok(parsed)) =
        (serde_json::to_value(&raw), serde_json::to_value(&manifest))
    {
        let mut unknown = vec![];
        unknown_keys(&raw_json, &parsed, String::new(), &mut unknown);
        for k in unknown {
            out.push(Diagnostic::warning(
                format!("unknown key `{k}` (typo? it is ignored)"),
                Some(file.clone()),
            ));
        }
    }

    check_identity(&manifest, loc, &file, &mut out);
    check_manifest(&manifest, &file, &mut out);

    match Profile::load_located(loc.clone(), search) {
        Err(e) => {
            out.push(Diagnostic::error(format!("{e:#}"), Some(file)));
            (out, None)
        }
        Ok(profile) => {
            out.extend(profile.warnings.iter().cloned());
            check_profile(&profile, loc, &file, &mut out);
            (out, Some(profile))
        }
    }
}

fn check_identity(m: &ProfileManifest, loc: &Located, file: &str, out: &mut Vec<Diagnostic>) {
    let name = m.profile.name.trim();
    if name.is_empty() {
        out.push(Diagnostic::error(
            "[profile].name is required",
            Some(file.into()),
        ));
    } else {
        let valid = name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !valid {
            out.push(Diagnostic::warning(
                format!("profile name `{name}` should match [a-z0-9][a-z0-9_-]*"),
                Some(file.into()),
            ));
        }
        if name != loc.name {
            out.push(Diagnostic::warning(
                format!("[profile].name `{name}` differs from the directory name `{}` (`--profile` uses the directory name)", loc.name),
                Some(file.into()),
            ));
        }
    }
    if m.profile
        .description
        .as_deref()
        .map(str::trim)
        .unwrap_or("")
        .is_empty()
    {
        out.push(Diagnostic::warning(
            "[profile].description is empty",
            Some(file.into()),
        ));
    }
    if !loc.tree.is_file("README.md") {
        out.push(Diagnostic::info(
            "no README.md (document what this profile is for)",
            Some(loc.tree.describe("")),
        ));
    }
    if let Some(range) = &m.data.range
        && !valid_range(range)
    {
        out.push(Diagnostic::warning(
            format!(
                "[data].range `{range}` is not like `30d`, `12w`, `6m` or `2026-01-01..2026-02-01`"
            ),
            Some(file.into()),
        ));
    }
    if m.methodology.highlight_cap == Some(0) || m.methodology.taster_findings_cap == Some(0) {
        out.push(Diagnostic::warning(
            "methodology caps must be at least 1",
            Some(file.into()),
        ));
    }
}

fn valid_range(s: &str) -> bool {
    let s = s.trim();
    if let Some((a, b)) = s.split_once("..") {
        return looks_like_date(a) && looks_like_date(b);
    }
    let digits = s.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let unit = &s[digits.len()..];
    !digits.is_empty()
        && digits.chars().all(|c| c.is_ascii_digit())
        && matches!(unit, "d" | "w" | "m" | "y" | "h")
}

fn looks_like_date(s: &str) -> bool {
    let p: Vec<&str> = s.trim().split('-').collect();
    p.len() == 3
        && p.iter()
            .all(|x| !x.is_empty() && x.chars().all(|c| c.is_ascii_digit()))
}

/// Checks that need only the manifest of this profile.
fn check_manifest(m: &ProfileManifest, file: &str, out: &mut Vec<Diagnostic>) {
    for (i, r) in m.target.resolvers.iter().enumerate() {
        let at = format!("{file}#target.resolvers[{i}]");
        match r {
            ResolverDecl::Pattern(p) => {
                if let Err(e) = regex::Regex::new(&p.regex) {
                    out.push(Diagnostic::error(
                        format!("invalid regex {:?}: {e}", p.regex),
                        Some(at.clone()),
                    ));
                }
                if p.set.is_empty() {
                    out.push(Diagnostic::warning(
                        "pattern resolver has an empty `set`",
                        Some(at.clone()),
                    ));
                }
                for (k, v) in &p.set {
                    let root = k.split('.').next().unwrap_or("");
                    if ![
                        "ids",
                        "attributes",
                        "urls",
                        "hosts",
                        "display_name",
                        "environment",
                    ]
                    .contains(&root)
                    {
                        out.push(Diagnostic::error(
                            format!("`set` key `{k}`: root must be ids, attributes, urls, hosts, display_name or environment"),
                            Some(at.clone()),
                        ));
                    }
                    check_templates_in(v, &format!("set.{k}"), &at, out);
                }
            }
            ResolverDecl::Command(c) => {
                if c.command.is_empty() {
                    out.push(Diagnostic::error(
                        "command resolver needs a non-empty `command` array",
                        Some(at.clone()),
                    ));
                }
                for a in &c.command {
                    check_templates_in(&Value::String(a.clone()), "command", &at, out);
                }
            }
            ResolverDecl::Mcp(r) => {
                if r.server.is_empty() || r.tool.is_empty() {
                    out.push(Diagnostic::error(
                        "mcp resolver needs `server` and `tool`",
                        Some(at.clone()),
                    ));
                }
                check_templates_in(&r.args, "args", &at, out);
            }
            ResolverDecl::Http(h) => {
                if h.url.trim().is_empty() {
                    out.push(Diagnostic::error(
                        "http resolver needs a `url`",
                        Some(at.clone()),
                    ));
                }
                check_templates_in(&Value::String(h.url.clone()), "url", &at, out);
                for (k, v) in &h.headers {
                    check_templates_in(
                        &Value::String(v.clone()),
                        &format!("headers.{k}"),
                        &at,
                        out,
                    );
                    check_literal_secret(k, &Value::String(v.clone()), &at, out);
                }
            }
        }
    }
    for (name, s) in &m.mcp.servers {
        let at = format!("{file}#mcp.servers.{name}");
        if s.command.trim().is_empty() {
            out.push(Diagnostic::error(
                "mcp server needs a `command`",
                Some(at.clone()),
            ));
        }
        for (k, v) in &s.env {
            check_literal_secret(k, &Value::String(v.clone()), &at, out);
        }
    }
    for (cap, b) in [
        ("prototype", &m.capabilities.prototype),
        ("draft", &m.capabilities.draft),
        ("experiment", &m.capabilities.experiment),
        ("benchmarks", &m.capabilities.benchmarks),
    ] {
        let Some(b) = b else { continue };
        let at = format!("{file}#capabilities.{cap}");
        match b.kind {
            BindingKind::Mcp if b.server.is_none() || b.tool.is_none() => {
                out.push(Diagnostic::error(
                    "`type = \"mcp\"` needs `server` and `tool`",
                    Some(at),
                ));
            }
            BindingKind::Command if b.command.as_ref().map(Vec::is_empty).unwrap_or(true) => {
                out.push(Diagnostic::error(
                    "`type = \"command\"` needs a `command` array",
                    Some(at),
                ));
            }
            BindingKind::Webmcp if cap != "draft" => {
                out.push(Diagnostic::warning(
                    "`webmcp` is only meaningful for `draft`",
                    Some(at),
                ));
            }
            _ => {}
        }
    }
    for (i, s) in m.data.sources.iter().enumerate() {
        check_source(s, &format!("{file}#data.sources[{i}]"), out);
    }
}

fn check_source(s: &Value, at: &str, out: &mut Vec<Diagnostic>) {
    let Some(o) = s.as_object() else {
        out.push(Diagnostic::error(
            "data source must be a table",
            Some(at.into()),
        ));
        return;
    };
    let get = |k: &str| o.get(k).and_then(Value::as_str).filter(|v| !v.is_empty());
    let Some(ty) = get("type") else {
        out.push(Diagnostic::error(
            "data source needs a `type`",
            Some(at.into()),
        ));
        return;
    };
    if get("id").is_none() {
        out.push(Diagnostic::error(
            "data source needs an `id`",
            Some(at.into()),
        ));
    }
    let need = |keys: &[&str], out: &mut Vec<Diagnostic>| {
        for k in keys {
            if !o.contains_key(*k) {
                out.push(Diagnostic::error(
                    format!("`{ty}` source needs `{k}`"),
                    Some(at.into()),
                ));
            }
        }
    };
    match ty {
        "files" => {
            need(&["table", "path", "format"], out);
            if let Some(f) = get("format")
                && !FILE_FORMATS.contains(&f)
            {
                out.push(Diagnostic::error(
                    format!("unknown file format `{f}` (csv|json|ndjson|parquet)"),
                    Some(at.into()),
                ));
            }
        }
        // Built-in connectors: every key has a default (credentials from the environment,
        // the site from the target).
        "posthog" | "plausible" => {}
        "command" => need(&["command", "table", "format"], out),
        "mcp" => need(&["server", "tool", "table"], out),
        "http" => need(&["url", "table"], out),
        other => out.push(Diagnostic::info(
            format!(
                "source type `{other}` is not one of {} (needs a custom adapter)",
                DATA_SOURCE_TYPES.join(", ")
            ),
            Some(at.into()),
        )),
    }
    scan_secrets(s, at, out);
}

fn scan_secrets(v: &Value, at: &str, out: &mut Vec<Diagnostic>) {
    match v {
        Value::Object(o) => {
            for (k, x) in o {
                check_literal_secret(k, x, at, out);
                scan_secrets(x, at, out);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| scan_secrets(x, at, out)),
        _ => {}
    }
}

fn check_literal_secret(key: &str, v: &Value, at: &str, out: &mut Vec<Diagnostic>) {
    let lk = key.to_ascii_lowercase();
    if !SECRET_KEYS.iter().any(|s| lk.contains(s)) {
        return;
    }
    if let Value::String(s) = v
        && !s.trim().is_empty()
        && !s.contains("${")
        && !s.contains("{{")
    {
        out.push(Diagnostic::warning(
            format!("`{key}` looks like a literal secret; reference an environment variable instead, e.g. \"${{{}}}\"", key.to_ascii_uppercase().replace(['-', '.'], "_")),
            Some(at.into()),
        ));
    }
}

fn check_templates_in(v: &Value, what: &str, at: &str, out: &mut Vec<Diagnostic>) {
    match v {
        Value::String(s) => {
            if let Err(e) = check_template(s) {
                out.push(Diagnostic::error(
                    format!("template error in {what}: {e}"),
                    Some(at.into()),
                ));
            }
        }
        Value::Array(a) => a.iter().for_each(|x| check_templates_in(x, what, at, out)),
        Value::Object(o) => o
            .values()
            .for_each(|x| check_templates_in(x, what, at, out)),
        _ => {}
    }
}

/// Checks over the resolved profile.
fn check_profile(p: &Profile, loc: &Located, file: &str, out: &mut Vec<Diagnostic>) {
    let servers: BTreeSet<&str> = p.mcp_servers.iter().map(|s| s.name.as_str()).collect();
    for r in &p.manifest.target.resolvers {
        if let ResolverDecl::Mcp(m) = r
            && !servers.contains(m.server.as_str())
        {
            out.push(Diagnostic::error(
                format!("mcp resolver references server `{}` which is not declared under [mcp.servers] (nor inherited)", m.server),
                Some(file.into()),
            ));
        }
    }
    for (cap, b) in [
        ("prototype", &p.capabilities.prototype),
        ("draft", &p.capabilities.draft),
        ("experiment", &p.capabilities.experiment),
        ("benchmarks", &p.capabilities.benchmarks),
    ] {
        if let Some(b) = b
            && b.kind == BindingKind::Mcp
            && let Some(s) = &b.server
            && !servers.contains(s.as_str())
        {
            out.push(Diagnostic::error(
                format!("capability `{cap}` references MCP server `{s}` which is not declared"),
                Some(file.into()),
            ));
        }
    }
    for s in &p.data_sources {
        if s.get("type").and_then(Value::as_str) == Some("mcp")
            && let Some(sv) = s.get("server").and_then(Value::as_str)
            && !servers.contains(sv)
        {
            out.push(Diagnostic::error(
                format!(
                    "data source `{}` references MCP server `{sv}` which is not declared",
                    s.get("id").and_then(Value::as_str).unwrap_or("?")
                ),
                Some(file.into()),
            ));
        }
    }

    // segmentation
    let mut orders = BTreeSet::new();
    for d in &p.dimensions {
        if d.expr.trim().is_empty() {
            out.push(Diagnostic::error(
                format!("dimension `{}` has an empty `expr`", d.key),
                Some(file.into()),
            ));
        } else if let Some(e) = sql_sanity(&d.expr) {
            out.push(Diagnostic::error(
                format!("dimension `{}`: {e}", d.key),
                Some(file.into()),
            ));
        }
        if d.fixed && !orders.insert(d.order) {
            out.push(Diagnostic::warning(
                format!("fixed dimension `{}` reuses order {}", d.key, d.order),
                Some(file.into()),
            ));
        }
    }
    for t in &p.taxonomies {
        match &t.rule {
            Some(r) => {
                if let Some(e) = sql_sanity(r) {
                    out.push(Diagnostic::error(
                        format!("{}: rule {e}", t.segment_id()),
                        Some(file.into()),
                    ));
                }
            }
            None => out.push(Diagnostic::info(
                format!(
                    "{} has no `rule` (heuristic only: sized only by the taster)",
                    t.segment_id()
                ),
                Some(file.into()),
            )),
        }
        if t.falsifier
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty()
        {
            out.push(Diagnostic::warning(
                format!(
                    "{} has no `falsifier` (what would prove this segment wrong?)",
                    t.segment_id()
                ),
                Some(file.into()),
            ));
        }
    }
    for f in &p.funnels {
        check_funnel(f, file, out);
    }
    let seg_ids: BTreeSet<String> = p.taxonomies.iter().map(|t| t.segment_id()).collect();
    for s in &p.shoppers {
        if !DEVICES.contains(&s.device.as_str()) {
            out.push(Diagnostic::warning(
                format!(
                    "shopper `{}`: device `{}` is not one of mobile|desktop|tablet",
                    s.id, s.device
                ),
                Some(file.into()),
            ));
        }
        for seg in &s.segments {
            let prefixed = seg.starts_with("persona:") || seg.starts_with("flow:");
            if prefixed && !seg_ids.contains(seg) {
                out.push(Diagnostic::warning(
                    format!("shopper `{}` references unknown segment `{seg}`", s.id),
                    Some(file.into()),
                ));
            }
        }
    }

    // knowledge defined by this profile
    let own = loc.tree.describe("");
    for d in p.knowledge.diagnostics() {
        if d.path
            .as_deref()
            .map(|x| x.starts_with(&own))
            .unwrap_or(false)
        {
            out.push(d.clone());
        }
    }
    if p.audience() == Audience::Public {
        for k in p.knowledge.packs() {
            if k.audience == Audience::Private && k.source.starts_with(&own) {
                out.push(Diagnostic::warning(
                    format!("public profile ships private knowledge pack `{}`", k.id),
                    Some(k.source.clone()),
                ));
            }
        }
    }
}

fn check_funnel(f: &FunnelDef, file: &str, out: &mut Vec<Diagnostic>) {
    if f.steps.len() < 2 {
        out.push(Diagnostic::warning(
            format!("funnel `{}` has fewer than 2 steps", f.id),
            Some(file.into()),
        ));
    }
    let mut keys = BTreeSet::new();
    for s in &f.steps {
        if !keys.insert(&s.key) {
            out.push(Diagnostic::error(
                format!("funnel `{}`: duplicate step `{}`", f.id, s.key),
                Some(file.into()),
            ));
        }
        if s.events.is_empty()
            && s.steps.is_empty()
            && s.path_regex.is_none()
            && !s.from_conversions
        {
            out.push(Diagnostic::error(
                format!("funnel `{}` step `{}` matches nothing (set events, steps, path_regex or from_conversions)", f.id, s.key),
                Some(file.into()),
            ));
        }
        if let Some(re) = &s.path_regex
            && let Err(e) = regex::Regex::new(re)
        {
            out.push(Diagnostic::error(
                format!(
                    "funnel `{}` step `{}`: invalid path_regex: {e}",
                    f.id, s.key
                ),
                Some(file.into()),
            ));
        }
    }
}

/// Cheap lexical check of a SQL fragment: balanced parentheses/quotes, no statement separator.
pub(crate) fn sql_sanity(sql: &str) -> Option<String> {
    let mut depth: i32 = 0;
    let mut quote: Option<char> = None;
    for c in sql.chars() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
            }
            None => match c {
                '\'' | '"' => quote = Some(c),
                '(' => depth += 1,
                ')' => depth -= 1,
                ';' => return Some("contains `;` (a fragment must be a single expression)".into()),
                _ => {}
            },
        }
        if depth < 0 {
            return Some("has an unmatched `)`".into());
        }
    }
    if quote.is_some() {
        return Some("has an unterminated quote".into());
    }
    if depth != 0 {
        return Some("has an unmatched `(`".into());
    }
    None
}

fn unknown_keys(raw: &Value, parsed: &Value, path: String, out: &mut Vec<String>) {
    match (raw, parsed) {
        (Value::Object(r), Value::Object(p)) => {
            for (k, rv) in r {
                let here = if path.is_empty() {
                    k.clone()
                } else {
                    format!("{path}.{k}")
                };
                match p.get(k) {
                    None => out.push(here),
                    Some(pv) => unknown_keys(rv, pv, here, out),
                }
            }
        }
        (Value::Array(r), Value::Array(p)) => {
            for (i, (rv, pv)) in r.iter().zip(p).enumerate() {
                unknown_keys(rv, pv, format!("{path}[{i}]"), out);
            }
        }
        _ => {}
    }
}
