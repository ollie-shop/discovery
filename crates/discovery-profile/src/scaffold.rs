//! `discovery profiles new`: write a minimal, valid profile directory.

use std::path::{Path, PathBuf};

use anyhow::{Context, bail};

/// Create profile `name` in `dir` (the profile directory itself, e.g. `./profiles/acme`).
/// `extends` defaults to `["generic"]` when empty. Returns the files written.
/// Refuses to overwrite an existing `profile.toml`.
pub fn scaffold_profile(
    dir: &Path,
    name: &str,
    extends: &[String],
) -> anyhow::Result<Vec<PathBuf>> {
    let valid = name
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !valid {
        bail!("invalid profile name `{name}`: use letters, digits, `-` and `_`");
    }
    if dir.join("profile.toml").exists() {
        bail!("{} already exists", dir.join("profile.toml").display());
    }
    let extends: Vec<String> = if extends.is_empty() {
        vec!["generic".into()]
    } else {
        extends.to_vec()
    };
    let industry = if extends
        .iter()
        .any(|e| ["commerce", "shopify", "vtex"].contains(&e.as_str()))
    {
        "commerce"
    } else {
        "any"
    };
    let extends_toml = extends
        .iter()
        .map(|e| format!("{e:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    let files: Vec<(&str, String)> = vec![
        ("profile.toml", profile_toml(name, &extends_toml, industry)),
        ("taxonomies/personas.toml", PERSONAS.to_string()),
        (
            "knowledge/notes.md",
            format!(
                "---\nname: {name}-notes\ndescription: >-\n  What is specific about {name}: business rules, platform quirks, past findings. Read at the\n  start of a run to avoid re-discovering what the team already knows.\nphases: [recon, taste, hypothesize]\ntags: [{name}]\n---\n# {name} notes\n\n- Replace this file with what an analyst should know before touching this experience.\n"
            ),
        ),
        (
            "README.md",
            format!(
                "# Profile `{name}`\n\nExtends: {}\n\nRun it with `discovery -t <target> -p {name}`.\nValidate with `discovery profiles validate .`.\n",
                extends.join(", ")
            ),
        ),
    ];
    let mut written = vec![];
    for (rel, content) in files {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        std::fs::write(&path, content).with_context(|| format!("writing {}", path.display()))?;
        written.push(path);
    }
    Ok(written)
}

fn profile_toml(name: &str, extends: &str, industry: &str) -> String {
    format!(
        r##"# Profile manifest. Reference: docs/profiles.md
[profile]
name = "{name}"
version = "0.1.0"
description = "TODO: one sentence on what this profile adds"
extends = [{extends}]
industry = "{industry}"
# currency = "USD"
# locale = "en-US"
# audience = "public"        # "private" for proprietary profiles

[knowledge]
paths = ["knowledge"]        # markdown packs with frontmatter
# include_builtin = true

# How `--target` becomes a TargetContext (urls, hosts, ids, attributes).
# [[target.resolvers]]
# type = "pattern"
# regex = '^(?P<account>[a-z0-9-]+)\.example\.com$'
# [target.resolvers.set]
# "ids.account" = "{{{{ captures.account }}}}"
# "attributes.platform" = "custom"

# Proprietary data and tools can come from an MCP server shipped with the profile.
# [mcp.servers.registry]
# command = "node"
# args = ["mcp/server.js"]
# env = {{ REGISTRY_TOKEN = "${{REGISTRY_TOKEN}}" }}   # expanded when the server starts, never at load
# expose = ["registry__*"]
# roles = ["recon", "data_analyst"]

[data]
range = "30d"
# [[data.sources]]
# type = "files"
# id = "orders"
# table = "conversions"
# path = "data/orders.csv"
# format = "csv"

[segmentation]
# personas = ["taxonomies/personas.toml"]
# flows = ["taxonomies/flows.toml"]
# dimensions = ["taxonomies/dimensions.toml"]
# funnels = ["taxonomies/funnels.toml"]
# primary_funnel = "checkout"   # the funnel the data tools use by default
# converted_statuses = ["paid"] # statuses that count as converted (default: all but cancelled)
# shoppers = ["taxonomies/shoppers.toml"]

# [browser]
# allow_transactions = false
# forbidden = ["place order"]
# url_params = {{ synthetic = "1" }}

# [capabilities]
# prototype = {{ type = "builtin" }}
# draft = {{ type = "webmcp", url_params = {{ draft = "1" }} }}

# [methodology]
# ladder = ["config", "theme", "component", "backend", "platform"]
# owners = ["platform", "merchant", "config"]

[prompts]
# all = "Context every agent should know about this profile."
# strategist = "Prefer levers the merchant can ship without engineering."
"##
    )
}

const PERSONAS: &str = r#"# Example persona file. Reference it from profile.toml:
#   [segmentation]
#   personas = ["taxonomies/personas.toml"]
#
# A persona is a candidate generator: it only becomes interesting once sized.
# `rule` is a SQL predicate over the `session_features` view; omit it for a heuristic-only persona.

[[personas]]
id = "example_mobile_shopper"
label = "Mobile shopper"
description = "Sessions on a phone."
rule = "lower(device) = 'mobile'"
signals = ["thumb-driven navigation", "short sessions"]
falsifier = "Mobile sessions convert like desktop once cart value is controlled for."
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::validate_with;
    use crate::search::ProfileSearch;

    #[test]
    fn scaffold_is_valid_and_loads() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("acme");
        let files = scaffold_profile(&dir, "acme", &["commerce".into()]).unwrap();
        assert_eq!(files.len(), 4);
        let diags = validate_with(&dir, &ProfileSearch::builtin_only());
        let bad: Vec<_> = diags
            .iter()
            .filter(|d| d.severity != crate::diag::Severity::Info)
            .collect();
        assert!(bad.is_empty(), "{bad:?}");
        let p =
            crate::profile::Profile::load(dir.to_str().unwrap(), &ProfileSearch::builtin_only())
                .unwrap();
        assert_eq!(p.chain, vec!["generic", "commerce", "acme"]);
        assert!(p.knowledge.get("acme-notes").is_some());
        assert!(
            scaffold_profile(&dir, "acme", &[]).is_err(),
            "never overwrites"
        );
        assert!(scaffold_profile(&tmp.path().join("x"), "bad name", &[]).is_err());
    }
}
