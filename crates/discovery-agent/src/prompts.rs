//! Role prompts: markdown templates embedded with `include_str!` and rendered with minijinja.
//!
//! Layout of a system prompt (stable content first, for prompt caching):
//! 1. `base.md` (shared operating rules) and `<role>.md`;
//! 2. knowledge packs flagged `always` for the role, then the knowledge index for role/phase;
//! 3. the profile brief, then profile addenda (`all`, then the role);
//! 4. the agent's tool names by category;
//! 5. per-run details: target, goal, data coverage.
//!
//! Per-agent details (board summary, shopper, hypothesis) go into the task message instead.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use discovery_core::brief::{KnowledgeProvider, ProfileBrief};
use discovery_core::{DataCoverage, Phase, TargetContext, ToolRegistry};
use minijinja::{Environment, UndefinedBehavior};
use serde_json::{Value, json};

pub const BASE: &str = include_str!("../prompts/base.md");
pub const RECON: &str = include_str!("../prompts/recon.md");
pub const DATA_ANALYST: &str = include_str!("../prompts/data_analyst.md");
pub const TASTER: &str = include_str!("../prompts/taster.md");
pub const STRATEGIST: &str = include_str!("../prompts/strategist.md");
pub const JUDGE: &str = include_str!("../prompts/judge.md");
pub const PROTOTYPER: &str = include_str!("../prompts/prototyper.md");
pub const DRAFTER: &str = include_str!("../prompts/drafter.md");
pub const REPORTER: &str = include_str!("../prompts/reporter.md");

/// Built-in roles.
pub const ROLES: [&str; 8] = [
    "recon",
    "data_analyst",
    "taster",
    "strategist",
    "judge",
    "prototyper",
    "drafter",
    "reporter",
];

/// Template source for a role.
pub fn role_template(role: &str) -> Option<&'static str> {
    Some(match role {
        "recon" => RECON,
        "data_analyst" => DATA_ANALYST,
        "taster" => TASTER,
        "strategist" => STRATEGIST,
        "judge" => JUDGE,
        "prototyper" => PROTOTYPER,
        "drafter" => DRAFTER,
        "reporter" => REPORTER,
        _ => return None,
    })
}

/// Render a template string with strict undefined behavior.
pub fn render(source: &str, ctx: &Value) -> anyhow::Result<String> {
    let mut env = Environment::new();
    env.set_undefined_behavior(UndefinedBehavior::Strict);
    Ok(env.render_str(source, minijinja::value::Serde(ctx))?)
}

/// Inputs of a system prompt.
pub struct PromptInputs<'a> {
    pub role: &'a str,
    pub phase: Phase,
    pub profile: &'a ProfileBrief,
    pub knowledge: &'a dyn KnowledgeProvider,
    pub target: &'a TargetContext,
    pub goal: Option<&'a str>,
    pub coverage: &'a DataCoverage,
    pub tools: &'a ToolRegistry,
    /// Whether the model can view images (the provider's `images` capability). Templates use it
    /// to stop asking a model that can't for visual judgement (ADR 0021).
    pub images: bool,
}

fn caps(profile: &ProfileBrief) -> (u32, u32) {
    let h = if profile.highlight_cap == 0 {
        3
    } else {
        profile.highlight_cap
    };
    let t = if profile.taster_findings_cap == 0 {
        5
    } else {
        profile.taster_findings_cap
    };
    (h, t)
}

/// Template variables shared by every role template.
pub fn template_context(role: &str, profile: &ProfileBrief, images: bool) -> Value {
    let (highlight_cap, taster_findings_cap) = caps(profile);
    json!({
        "role": role,
        "images": images,
        "highlight_cap": highlight_cap,
        "taster_findings_cap": taster_findings_cap,
        "currency": profile.currency.clone().unwrap_or_default(),
        "journey_steps": profile.journey_steps,
    })
}

/// Build the full system prompt for a role.
pub fn system_prompt(inp: &PromptInputs<'_>) -> anyhow::Result<String> {
    let ctx = template_context(inp.role, inp.profile, inp.images);
    let mut out = render(BASE, &ctx)?;
    out.push('\n');
    match role_template(inp.role) {
        Some(t) => out.push_str(&render(t, &ctx)?),
        None => {
            let _ = writeln!(out, "# Role: {}\n\nFollow your task.", inp.role);
        }
    }

    let always = inp.knowledge.always_for(inp.role);
    if !always.trim().is_empty() {
        out.push_str("\n# Knowledge (always loaded)\n\n");
        out.push_str(always.trim());
        out.push('\n');
    }
    let index = inp.knowledge.index_for(inp.role, inp.phase);
    if !index.trim().is_empty() {
        out.push_str(
            "\n# Knowledge index\n\nRead a pack with the knowledge tools when it is relevant.\n\n",
        );
        out.push_str(index.trim());
        out.push('\n');
    }

    out.push_str(&profile_section(inp.profile));

    for key in ["all", inp.role] {
        if let Some(a) = inp.profile.prompt_addenda.get(key)
            && !a.trim().is_empty()
        {
            let _ = write!(out, "\n# Profile instructions ({key})\n\n{}\n", a.trim());
        }
    }

    out.push_str(&tools_section(inp.tools));
    out.push_str(&run_section(inp.target, inp.goal, inp.coverage));
    Ok(out)
}

fn profile_section(p: &ProfileBrief) -> String {
    let mut s = String::from("\n# Profile\n\n");
    let name = if p.name.is_empty() {
        "generic"
    } else {
        p.name.as_str()
    };
    let _ = writeln!(
        s,
        "- Profile: {name}{}",
        if p.chain.is_empty() {
            String::new()
        } else {
            format!(" (chain: {})", p.chain.join(" → "))
        }
    );
    if !p.description.is_empty() {
        let _ = writeln!(s, "- Description: {}", p.description);
    }
    if !p.industry.is_empty() {
        let _ = writeln!(s, "- Industry: {}", p.industry);
    }
    if let Some(c) = &p.currency {
        let _ = writeln!(s, "- Currency: {c}");
    }
    if let Some(l) = &p.locale {
        let _ = writeln!(s, "- Locale: {l}");
    }
    if !p.journey_steps.is_empty() {
        let _ = writeln!(s, "- Journey steps: {}", p.journey_steps.join(" → "));
    }
    if !p.ladder.is_empty() {
        let _ = writeln!(
            s,
            "- Implementation ladder (cheapest first): {}",
            p.ladder.join(" → ")
        );
    }
    if !p.owners.is_empty() {
        let _ = writeln!(s, "- Owners: {}", p.owners.join(", "));
    }
    if !p.dimensions.is_empty() {
        let mut dims = p.dimensions.clone();
        dims.sort_by_key(|d| (!d.fixed, d.order));
        let list: Vec<String> = dims
            .iter()
            .map(|d| {
                format!(
                    "{} ({}{})",
                    d.key,
                    if d.fixed { "fixed" } else { "free" },
                    d.top_n.map(|n| format!(", top {n}")).unwrap_or_default()
                )
            })
            .collect();
        let _ = writeln!(s, "- Dimensions: {}", list.join(", "));
    }
    if !p.taxonomies.is_empty() {
        s.push_str("- Segment candidates (must be sized on data before they matter):\n");
        for t in &p.taxonomies {
            let signals = if t.signals.is_empty() {
                String::new()
            } else {
                format!(" — signals: {}", t.signals.join("; "))
            };
            let _ = writeln!(s, "  - `{}` {}{}", t.segment_id(), t.label, signals);
        }
    }
    if !p.funnels.is_empty() {
        for f in &p.funnels {
            let steps: Vec<&str> = f.steps.iter().map(|x| x.key.as_str()).collect();
            let _ = writeln!(s, "- Funnel `{}` ({}): {}", f.id, f.unit, steps.join(" → "));
        }
    }
    s
}

fn tools_section(tools: &ToolRegistry) -> String {
    let mut by_cat: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for spec in tools.specs() {
        let cat = if spec.category.is_empty() {
            "other".to_string()
        } else {
            spec.category
        };
        by_cat.entry(cat).or_default().push(spec.name);
    }
    let mut s = String::from("\n# Your tools\n\n");
    for (cat, names) in by_cat {
        let _ = writeln!(s, "- {cat}: {}", names.join(", "));
    }
    s
}

fn run_section(target: &TargetContext, goal: Option<&str>, coverage: &DataCoverage) -> String {
    let mut s = String::from("\n# This run\n\n");
    let _ = writeln!(
        s,
        "- Target: {} (input `{}`, kind {:?})",
        target.display_name, target.input, target.kind
    );
    if !target.urls.is_empty() {
        let _ = writeln!(s, "- Entry URLs: {}", target.urls.join(", "));
    }
    if !target.hosts.is_empty() {
        let _ = writeln!(s, "- Hosts: {}", target.hosts.join(", "));
    }
    if let Some(env) = &target.environment {
        let _ = writeln!(s, "- Environment: {env}");
    }
    if !target.attributes.is_empty() {
        let attrs: Vec<String> = target
            .attributes
            .iter()
            .map(|(k, v)| {
                format!(
                    "{k}={}",
                    v.as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| v.to_string())
                )
            })
            .collect();
        let _ = writeln!(s, "- Attributes: {}", attrs.join(", "));
    }
    let _ = writeln!(
        s,
        "- Goal: {}",
        goal.filter(|g| !g.trim().is_empty()).unwrap_or(
            "find where the experience loses conversions, for whom, and what to change first"
        )
    );
    let _ = writeln!(s, "- Data level: {:?}", coverage.level);
    for (name, t) in &coverage.tables {
        let range = match (t.min_ts, t.max_ts) {
            (Some(a), Some(b)) => format!(", {}..{}", a.format("%Y-%m-%d"), b.format("%Y-%m-%d")),
            _ => String::new(),
        };
        let _ = writeln!(s, "  - table `{name}`: {} rows{range}", t.rows);
    }
    for w in &coverage.warnings {
        let _ = writeln!(s, "  - ⚠ {w}");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use discovery_core::NoKnowledge;

    #[test]
    fn every_role_renders() {
        let profile = ProfileBrief {
            currency: Some("USD".into()),
            prompt_addenda: [
                ("all".to_string(), "ALL-ADDENDUM".to_string()),
                ("judge".to_string(), "JUDGE-ADDENDUM".to_string()),
            ]
            .into_iter()
            .collect(),
            ..Default::default()
        };
        let target = TargetContext::from_input("https://shop.example.com/cart");
        let tools = crate::BoardToolkit::default().registry();
        for role in ROLES {
            let p = system_prompt(&PromptInputs {
                role,
                phase: Phase::Recon,
                profile: &profile,
                knowledge: &NoKnowledge,
                target: &target,
                goal: Some("lift mobile conversion"),
                coverage: &DataCoverage::default(),
                tools: &tools,
                images: true,
            })
            .unwrap();
            assert!(p.contains(&format!("Your role: **{role}**")));
            assert!(p.contains("ALL-ADDENDUM"));
            assert_eq!(p.contains("JUDGE-ADDENDUM"), role == "judge");
            assert!(p.contains("shop.example.com"));
            assert!(p.find("# Operating rules").unwrap() < p.find("# This run").unwrap());
        }
    }

    #[test]
    fn browsing_roles_are_told_when_the_model_cannot_view_screenshots() {
        let profile = ProfileBrief::default();
        let target = TargetContext::from_input("https://shop.example.com/cart");
        let tools = crate::BoardToolkit::default().registry();
        let render = |role, images| {
            system_prompt(&PromptInputs {
                role,
                phase: Phase::Taste,
                profile: &profile,
                knowledge: &NoKnowledge,
                target: &target,
                goal: None,
                coverage: &DataCoverage::default(),
                tools: &tools,
                images,
            })
            .unwrap()
        };
        for role in ["taster", "recon", "drafter"] {
            let blind = render(role, false);
            assert!(blind.contains("cannot view"), "{role}: {blind}");
            assert!(blind.contains("`browser_measure`"), "{role}");
            assert!(!render(role, true).contains("cannot view"), "{role}");
        }
    }
}
