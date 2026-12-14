//! Integration tests: every open profile parses and validates (CI guard), `extends` merge
//! semantics, embedded loading, data dirs, target resolution through profiles, validation.

use std::fs;
use std::path::{Path, PathBuf};

use discovery_core::capability::Capability;
use discovery_core::{KnowledgeProvider, Phase};
use discovery_profile::*;
use serde_json::json;

const OPEN_PROFILES: &[&str] = &["commerce", "generic", "saas", "shopify", "vtex"];

fn repo_profiles() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("profiles")
}

fn write(dir: &Path, rel: &str, content: &str) {
    let p = dir.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, content).unwrap();
}

fn search_in(dir: &Path) -> ProfileSearch {
    ProfileSearch::builtin_only().with_local_dir(dir)
}

// -- open profiles ------------------------------------------------------------------------------

#[test]
fn every_open_profile_dir_is_embedded_and_listed_here() {
    let mut on_disk: Vec<String> = fs::read_dir(repo_profiles())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.path().join("profile.toml").is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    on_disk.sort();
    assert_eq!(
        on_disk, OPEN_PROFILES,
        "add new open profiles to OPEN_PROFILES (and keep them valid)"
    );
    let embedded: Vec<&str> = builtin_profiles();
    assert_eq!(
        embedded, OPEN_PROFILES,
        "embedded profiles must match crates/discovery-profile/profiles/ (rebuild?)"
    );
}

#[test]
fn every_open_profile_loads_from_the_embedded_copy() {
    for name in OPEN_PROFILES {
        let p = Profile::load(name, &ProfileSearch::builtin_only())
            .unwrap_or_else(|e| panic!("{name}: {e:#}"));
        assert!(p.builtin, "{name}");
        assert_eq!(p.name(), *name);
        assert_eq!(
            p.audience(),
            Audience::Public,
            "open profiles must be public"
        );
        assert!(p.warnings.is_empty(), "{name}: {:?}", p.warnings);
        assert!(!p.description().is_empty(), "{name}");
        assert!(
            p.dimensions
                .iter()
                .any(|d| d.key == "device" && d.fixed && d.order == 1),
            "{name}"
        );
    }
}

#[test]
fn every_open_profile_validates_cleanly_from_disk() {
    let search = ProfileSearch::builtin_only().with_local_dir(repo_profiles());
    for name in OPEN_PROFILES {
        let diags = validate_with(repo_profiles().join(name), &search);
        let problems: Vec<String> = diags
            .iter()
            .filter(|d| d.severity != Severity::Info)
            .map(|d| d.to_string())
            .collect();
        assert!(problems.is_empty(), "{name}: {problems:#?}");
    }
}

#[test]
fn every_open_profile_validates_cleanly_by_name_from_the_binary() {
    for name in OPEN_PROFILES {
        let v = validate_profile(name, &ProfileSearch::builtin_only());
        assert_eq!(v.location, format!("builtin:profiles/{name}"));
        assert!(v.profile.is_some(), "{name}: {:#?}", v.diagnostics);
        let problems: Vec<String> = v
            .diagnostics
            .iter()
            .filter(|d| d.severity != Severity::Info)
            .map(|d| d.to_string())
            .collect();
        assert!(problems.is_empty(), "{name}: {problems:#?}");
    }
}

#[test]
fn validate_profile_by_name_finds_what_load_finds() {
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "commerce/profile.toml",
        "[profile]\nname = \"commerce\"\ndescription = \"local\"\nextends = [\"generic\"]\n",
    );
    let search = search_in(tmp.path());
    let v = validate_profile("commerce", &search);
    let local = fs::canonicalize(tmp.path().join("commerce")).unwrap();
    assert_eq!(v.location, local.display().to_string());
    assert_eq!(v.profile.unwrap().description(), "local");
}

#[test]
fn validate_profile_reports_a_missing_name_and_a_dir_without_manifest() {
    let tmp = tempfile::tempdir().unwrap();
    let search = search_in(tmp.path());
    let v = validate_profile("nope", &search);
    assert!(v.profile.is_none());
    let msg = v.diagnostics[0].to_string();
    assert!(msg.contains("profile `nope` not found"), "{msg}");

    fs::create_dir_all(tmp.path().join("empty")).unwrap();
    let dir = tmp.path().join("empty");
    let v = validate_profile(dir.to_str().unwrap(), &search);
    let msg = v.diagnostics[0].to_string();
    assert!(msg.contains("not a profile directory"), "{msg}");
}

#[test]
fn open_profiles_ship_no_private_knowledge_and_no_literal_secrets() {
    for name in OPEN_PROFILES {
        let p = Profile::load(name, &ProfileSearch::builtin_only()).unwrap();
        for pack in p.knowledge.packs() {
            assert_eq!(
                pack.audience,
                Audience::Public,
                "{name}: pack {} is private",
                pack.id
            );
        }
        for s in &p.data_sources {
            let text = s.to_string();
            for k in ["api_key", "project_id"] {
                if let Some(v) = s.get(k).and_then(|v| v.as_str()) {
                    assert!(
                        v.starts_with("${"),
                        "{name}: {k} must be an env reference, got {text}"
                    );
                }
            }
        }
    }
}

#[test]
fn commerce_profile_has_the_documented_shape() {
    let p = Profile::load("commerce", &ProfileSearch::builtin_only()).unwrap();
    assert_eq!(p.chain, vec!["generic", "commerce"]);
    let keys: Vec<&str> = p.dimensions.iter().map(|d| d.key.as_str()).collect();
    for k in [
        "device",
        "visitor_type",
        "browser",
        "channel",
        "landing_path",
        "ticket_band",
        "payment_method",
        "shipping_type",
        "has_coupon",
        "user_type",
    ] {
        assert!(keys.contains(&k), "dimension {k} missing in {keys:?}");
    }
    let browser = p.dimensions.iter().find(|d| d.key == "browser").unwrap();
    assert_eq!(
        (browser.fixed, browser.order, browser.top_n),
        (true, 3, Some(3))
    );
    let ids: Vec<String> = p.taxonomies.iter().map(|t| t.segment_id()).collect();
    for id in [
        "persona:new_visitor",
        "persona:returning_customer",
        "persona:promo_hunter",
        "persona:high_value_buyer",
        "persona:mobile_quick_buyer",
        "persona:researcher",
        "flow:pickup",
        "flow:delivery",
        "flow:mixed_shipping",
        "flow:single_item",
        "flow:multi_item",
        "flow:high_value_cart",
        "flow:high_value_item",
        "flow:subscription",
        "flow:scheduled_delivery",
    ] {
        assert!(ids.iter().any(|i| i == id), "{id} missing");
    }
    assert!(
        p.taxonomies
            .iter()
            .all(|t| t.falsifier.is_some() && t.rule.is_some())
    );
    let checkout = p.funnels.iter().find(|f| f.id == "checkout").unwrap();
    let steps: Vec<&str> = checkout.steps.iter().map(|s| s.key.as_str()).collect();
    assert_eq!(
        steps,
        vec![
            "cart",
            "identification",
            "shipping",
            "payment",
            "confirmation"
        ]
    );
    assert!(checkout.steps.last().unwrap().from_conversions);
    let ga4 = p.funnels.iter().find(|f| f.id == "ga4").unwrap();
    assert_eq!(
        ga4.steps.iter().map(|s| s.key.as_str()).collect::<Vec<_>>(),
        vec![
            "view_cart",
            "begin_checkout",
            "add_shipping_info",
            "add_payment_info",
            "purchase"
        ]
    );
    assert_eq!(
        p.methodology.ladder,
        vec!["config", "theme", "component", "backend", "platform"]
    );
    assert_eq!(p.methodology.owners, vec!["platform", "merchant", "config"]);
    assert_eq!(
        (
            p.methodology.highlight_cap,
            p.methodology.taster_findings_cap
        ),
        (3, 5)
    );
    // commerce shoppers override the generic ids rather than duplicating them
    assert_eq!(
        p.shoppers
            .iter()
            .filter(|s| s.id == "new_mobile_hurried")
            .count(),
        1
    );
    assert!(
        p.shoppers
            .iter()
            .find(|s| s.id == "new_mobile_hurried")
            .unwrap()
            .segments
            .contains(&"persona:new_visitor".to_string())
    );
    assert_eq!(
        p.capabilities.prototype.as_ref().unwrap().kind,
        BindingKind::Builtin
    );
    assert!(!p.browser.allow_transactions);
    assert!(
        p.browser
            .block_hosts
            .iter()
            .any(|h| h == "google-analytics.com")
    );
    assert!(p.browser.devices.contains(&"tablet".to_string()));
}

#[test]
fn generic_profile_defaults() {
    let p = Profile::load("generic", &ProfileSearch::builtin_only()).unwrap();
    assert_eq!(p.shoppers.len(), 3);
    assert_eq!(p.dimensions.len(), 5);
    assert_eq!(p.data_range(), Some("30d"));
    assert_eq!(p.industry(), "any");
    assert_eq!(
        (
            p.methodology.highlight_cap,
            p.methodology.taster_findings_cap
        ),
        (3, 5)
    );
}

#[test]
fn with_connector_adds_a_bare_source_unless_one_is_declared() {
    let p = Profile::load("vtex", &ProfileSearch::builtin_only())
        .unwrap()
        .with_connector("posthog");
    assert_eq!(
        p.data_sources,
        vec![json!({"type": "posthog", "id": "posthog"})]
    );
    assert_eq!(p.manifest.data.sources, p.data_sources);

    // Connectors with only `type` and `id` validate: every other key has a default.
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "bare/profile.toml",
        r#"[profile]
name = "bare"
extends = ["generic"]

[[data.sources]]
type = "posthog"
id = "posthog"

[[data.sources]]
type = "plausible"
id = "plausible"
"#,
    );
    let d = validate_with(tmp.path().join("bare"), &search_in(tmp.path()));
    assert!(d.iter().all(|d| !d.is_error()), "{d:?}");

    // A source of the same type declared by the profile wins, whatever its id.
    write(
        tmp.path(),
        "acme/profile.toml",
        r#"[profile]
name = "acme"
extends = ["commerce"]

[[data.sources]]
type = "posthog"
id = "ph"
project_id = "${ACME_POSTHOG_PROJECT}"
"#,
    );
    let p = Profile::load("acme", &search_in(tmp.path()))
        .unwrap()
        .with_connector("posthog");
    assert_eq!(p.data_sources.len(), 1);
    assert_eq!(p.data_sources[0]["id"], "ph");
    assert!(
        p.warnings
            .iter()
            .any(|w| w.to_string().contains("already declares a posthog source")),
        "{:?}",
        p.warnings
    );
}

#[test]
fn brief_reflects_the_profile() {
    let p = Profile::load("vtex", &ProfileSearch::builtin_only()).unwrap();
    let b = p.brief();
    assert_eq!(b.name, "vtex");
    assert_eq!(b.industry, "commerce");
    assert_eq!(b.chain, vec!["generic", "commerce", "vtex"]);
    assert_eq!(
        b.journey_steps,
        vec![
            "cart",
            "identification",
            "shipping",
            "payment",
            "confirmation"
        ]
    );
    assert!(
        b.capabilities.contains(&Capability::Prototype)
            && b.capabilities.contains(&Capability::Draft)
    );
    assert!(b.capabilities.contains(&Capability::TargetResolve));
    assert!(
        !b.capabilities.contains(&Capability::Data),
        "no data sources until --data"
    );
    assert!(b.prompt_addenda.contains_key("all") && b.prompt_addenda.contains_key("taster"));
    let with_data = p.with_data_dir(tempfile::tempdir().unwrap().path());
    assert!(
        with_data
            .brief()
            .capabilities
            .iter()
            .all(|c| *c != Capability::Data)
    );
}

#[tokio::test]
async fn vtex_and_shopify_resolve_targets() {
    let vtex = Profile::load("vtex", &ProfileSearch::builtin_only()).unwrap();
    let t = resolve_target("https://ws--acme.myvtex.com/", &vtex, None)
        .await
        .unwrap();
    assert_eq!(t.ids["vtex_account"], "acme");
    assert_eq!(t.attributes["platform"], "vtex");
    assert!(t.urls.iter().any(|u| u.ends_with("/checkout/#/cart")));
    let t = resolve_target("acme", &vtex, None).await.unwrap();
    assert_eq!(t.hosts, vec!["acme.myvtex.com"]);
    assert_eq!(t.ids["vtex_account"], "acme");
    let custom = resolve_target("www.somestore.com", &vtex, None)
        .await
        .unwrap();
    assert_eq!(custom.attributes["platform"], "vtex");
    assert!(!custom.ids.contains_key("vtex_account"));

    let shopify = Profile::load("shopify", &ProfileSearch::builtin_only()).unwrap();
    let t = resolve_target("acme-shop.myshopify.com", &shopify, None)
        .await
        .unwrap();
    assert_eq!(t.ids["shop"], "acme-shop");
    assert_eq!(t.attributes["platform"], "shopify");
    assert!(
        t.urls
            .iter()
            .any(|u| u == "https://acme-shop.myshopify.com/cart")
    );
    let t = resolve_target("acme-shop", &shopify, None).await.unwrap();
    assert_eq!(t.hosts, vec!["acme-shop.myshopify.com"]);
    assert_eq!(t.display_name, "acme-shop");
}

fn ids(kb: &KnowledgeBase) -> Vec<String> {
    kb.relevant_packs().map(|p| p.id.clone()).collect()
}

#[test]
fn industry_any_sees_only_industry_agnostic_packs() {
    let search = ProfileSearch::builtin_only();
    let generic = Profile::load("generic", &search).unwrap();
    let seen = ids(&generic.knowledge);
    assert!(
        seen.iter().all(|id| !id.starts_with("commerce/")
            && !id.starts_with("saas/")
            && !id.starts_with("platform/")),
        "{seen:?}"
    );
    assert!(seen.contains(&"core/methodology".to_string()), "{seen:?}");
    // with no profile, nothing is filtered
    assert!(ids(&KnowledgeBase::builtin()).contains(&"commerce/checkout-copy".to_string()));
    // a profile that omits `industry` gets the documented default, `any`
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "bare/profile.toml",
        "[profile]\nname=\"bare\"\n",
    );
    let bare = Profile::load("bare", &search_in(tmp.path())).unwrap();
    assert_eq!(bare.industry(), "any");
    let seen = ids(&bare.knowledge);
    assert!(
        seen.iter().all(|id| !id.starts_with("commerce/")),
        "{seen:?}"
    );
    assert!(seen.contains(&"core/methodology".to_string()), "{seen:?}");
    // a commerce profile still sees its packs next to the agnostic ones
    let commerce = ids(&Profile::load("commerce", &search).unwrap().knowledge);
    assert!(commerce.contains(&"commerce/checkout-copy".to_string()));
    assert!(commerce.contains(&"core/methodology".to_string()));
    assert!(!commerce.contains(&"saas/onboarding-heuristics".to_string()));
}

#[test]
fn the_design_rubric_reaches_every_prototyper() {
    for name in ["generic", "saas", "commerce", "vtex"] {
        let p = Profile::load(name, &ProfileSearch::builtin_only()).unwrap();
        let kp: &dyn KnowledgeProvider = &p.knowledge;
        assert!(
            kp.index_for("prototyper", Phase::Prototype)
                .contains("core/design-judging-rubric"),
            "{name}"
        );
    }
}

#[test]
fn platform_recognition_packs_reach_commerce_recon_once() {
    let search = ProfileSearch::builtin_only();
    for name in ["commerce", "vtex", "shopify"] {
        let p = Profile::load(name, &search).unwrap();
        let kp: &dyn KnowledgeProvider = &p.knowledge;
        let index = kp.index_for("recon", Phase::Recon);
        for pack in ["platform/vtex", "platform/shopify"] {
            assert!(index.contains(pack), "{name}: {index}");
        }
        let all: Vec<String> = p.knowledge.packs().map(|p| p.id.clone()).collect();
        let mut unique = all.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(all.len(), unique.len(), "{name}: duplicate pack ids");
    }
    // not for other industries
    for name in ["generic", "saas"] {
        let p = Profile::load(name, &search).unwrap();
        let kp: &dyn KnowledgeProvider = &p.knowledge;
        assert!(
            !kp.index_for("recon", Phase::Recon).contains("platform/"),
            "{name}"
        );
    }
    // the deep pack still comes first for a VTEX question in the vtex profile
    let vtex = Profile::load("vtex", &search).unwrap();
    assert_eq!(
        vtex.knowledge.search("orderForm checkout steps", 3)[0].id,
        "vtex-checkout-structure"
    );
}

#[test]
fn embedded_knowledge_is_available_and_profile_packs_are_indexed() {
    let p = Profile::load("vtex", &ProfileSearch::builtin_only()).unwrap();
    let pack = p
        .knowledge
        .get("vtex-checkout-structure")
        .expect("profile-local pack");
    assert_eq!(pack.audience, Audience::Public);
    let kp: &dyn KnowledgeProvider = &p.knowledge;
    assert!(
        kp.index_for("taster", Phase::Taste)
            .contains("vtex-checkout-structure")
    );
    // the shopify pack is not part of the vtex profile
    assert!(p.knowledge.get("shopify-checkout-structure").is_none());
    let hits = p.knowledge.search("orderForm checkout steps", 3);
    assert_eq!(hits[0].id, "vtex-checkout-structure");
    // builtin packs (written by the knowledge agent) must at least parse cleanly
    let builtin = KnowledgeBase::builtin();
    assert!(
        builtin.diagnostics().iter().all(|d| !d.is_error()),
        "{:?}",
        builtin.diagnostics()
    );
    assert!(
        builtin.packs().all(|k| k.audience == Audience::Public),
        "private pack in the OSS tree"
    );
}

#[test]
fn json_schema_describes_the_manifest() {
    let s = profile_json_schema();
    let text = s.to_string();
    for k in [
        "profile",
        "knowledge",
        "target",
        "mcp",
        "data",
        "segmentation",
        "browser",
        "capabilities",
        "methodology",
        "prompts",
        "extends",
        "resolvers",
        "highlight_cap",
    ] {
        assert!(text.contains(&format!("\"{k}\"")), "schema lacks {k}");
    }
}

// -- extends semantics --------------------------------------------------------------------------

fn make_base(dir: &Path) {
    write(
        dir,
        "base/profile.toml",
        r##"
[profile]
name = "base"
description = "base profile"
industry = "commerce"
currency = "USD"
audience = "public"

[knowledge]
include_builtin = false

[[target.resolvers]]
type = "pattern"
name = "plat"
regex = "^x$"
[target.resolvers.set]
"attributes.platform" = "base"

[mcp.servers.reg]
command = "node"
args = ["base.js"]

[mcp.servers.other]
command = "keep"

[data]
range = "30d"
[[data.sources]]
type = "files"
id = "a"
table = "events"
path = "data/a.csv"
format = "csv"
[[data.sources]]
type = "posthog"
id = "ph"
project_id = "${PID}"
api_key = "${KEY}"

[segmentation]
dimensions = [
  { key = "device", label = "Device", expr = "device", fixed = true, order = 1 },
  { key = "channel", label = "Channel", expr = "channel" },
]
personas = "taxonomies/personas.toml"
funnels = ["taxonomies/funnels.toml"]
features_sql = "base_features.sql"

[browser]
allow_transactions = false
forbidden = ["pay now"]
forbidden_fields = ["cpf"]
block_hosts = ["a.com"]
devices = ["mobile"]
url_params = { a = "1", b = "1" }

[capabilities]
prototype = { type = "builtin" }
draft = { type = "builtin" }

[methodology]
ladder = ["a", "b"]
owners = ["x"]
highlight_cap = 4

[prompts]
all = "base all"
taster = "base taster"
"##,
    );
    write(
        dir,
        "base/base_features.sql",
        "CREATE VIEW session_features AS SELECT 1",
    );
    write(
        dir,
        "base/taxonomies/personas.toml",
        r#"
[[personas]]
id = "p1"
label = "P1 base"
rule = "device = 'mobile'"
falsifier = "f"
[[personas]]
id = "p2"
label = "P2 base"
falsifier = "f"
"#,
    );
    write(
        dir,
        "base/taxonomies/funnels.toml",
        r#"
[[funnels]]
id = "f1"
label = "F1"
[[funnels.steps]]
key = "a"
label = "A"
events = ["a"]
[[funnels.steps]]
key = "b"
label = "B"
from_conversions = true
"#,
    );
    write(
        dir,
        "base/knowledge/k.md",
        "---\nname: shared\ndescription: base version\n---\nbase body",
    );
    write(
        dir,
        "base/knowledge/only-base.md",
        "---\nname: only-base\ndescription: base only\n---\nx",
    );
}

fn make_child(dir: &Path) {
    write(
        dir,
        "child/profile.toml",
        r##"
[profile]
name = "child"
extends = ["base"]
currency = "EUR"

[[target.resolvers]]
type = "pattern"
name = "plat"
regex = "^x$"
[target.resolvers.set]
"attributes.platform" = "child"
[[target.resolvers]]
type = "command"
command = ["./resolve.sh", "{{ input }}"]

[mcp.servers.reg]
command = "node"
args = ["child.js"]
cwd = "srv"
expose = ["reg__*"]
roles = ["recon"]

[data]
[[data.sources]]
type = "files"
id = "a"
table = "events"
path = "data/child.csv"
format = "csv"
[[data.sources]]
type = "plausible"
id = "pl"
site_id = "x"
api_key = "${PL}"

[segmentation]
dimensions = [
  { key = "device", label = "Device (child)", expr = "lower(device)", fixed = true, order = 1 },
  { key = "plan", label = "Plan", expr = "plan" },
]
personas = [
  { id = "p1", label = "P1 child", falsifier = "g" },
  { id = "p3", label = "P3 child", falsifier = "g" },
]
shoppers = [{ id = "s1", label = "S1", device = "mobile", mission = "m" }]

[browser]
allow_transactions = true
forbidden = ["pay now", "buy"]
forbidden_fields = ["cpf", "rg"]
block_hosts = ["b.com"]
url_params = { b = "2", c = "3" }

[capabilities]
draft = { type = "webmcp", url_params = { draft = "1" } }

[methodology]
ladder = ["z"]
taster_findings_cap = 7

[prompts]
taster = "child taster"
strategist = "child strategist"
"##,
    );
    write(
        dir,
        "child/knowledge/k.md",
        "---\nname: shared\ndescription: child version\n---\nchild body",
    );
}

#[test]
fn extends_merges_by_id_maps_and_scalars() {
    let tmp = tempfile::tempdir().unwrap();
    make_base(tmp.path());
    make_child(tmp.path());
    let p = Profile::load("child", &search_in(tmp.path())).unwrap();

    assert_eq!(p.chain, vec!["base", "child"]);
    assert_eq!(p.name(), "child");
    // scalars: child wins when set, base otherwise
    assert_eq!(p.currency(), Some("EUR"));
    assert_eq!(p.industry(), "commerce");
    assert_eq!(p.description(), "base profile");
    assert_eq!(p.data_range(), Some("30d"));

    // dimensions merge by key, in base order, child overrides in place
    let dims: Vec<(&str, &str)> = p
        .dimensions
        .iter()
        .map(|d| (d.key.as_str(), d.expr.as_str()))
        .collect();
    assert_eq!(
        dims,
        vec![
            ("device", "lower(device)"),
            ("channel", "channel"),
            ("plan", "plan")
        ]
    );
    assert_eq!(p.dimensions[0].label, "Device (child)");

    // taxonomies merge by segment id
    let tax: Vec<(String, String)> = p
        .taxonomies
        .iter()
        .map(|t| (t.segment_id(), t.label.clone()))
        .collect();
    assert_eq!(
        tax,
        vec![
            ("persona:p1".to_string(), "P1 child".to_string()),
            ("persona:p2".to_string(), "P2 base".to_string()),
            ("persona:p3".to_string(), "P3 child".to_string()),
        ]
    );
    assert_eq!(p.funnels.len(), 1);
    assert_eq!(p.shoppers.len(), 1);
    assert_eq!(
        p.features_sql.as_deref(),
        Some("CREATE VIEW session_features AS SELECT 1")
    );

    // data sources merge by id; paths are made absolute against the declaring profile
    let ids: Vec<&str> = p
        .data_sources
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["a", "ph", "pl"]);
    // Compare path components, not strings: on Windows the path is `\\?\C:\…\child\data\child.csv`.
    let data_path = Path::new(p.data_sources[0]["path"].as_str().unwrap());
    assert!(data_path.ends_with("child/data/child.csv"), "{data_path:?}");
    assert!(data_path.is_absolute());
    assert_eq!(
        p.data_sources[1]["project_id"], "${PID}",
        "secrets stay raw"
    );

    // mcp servers: map merge, child replaces same name
    assert_eq!(p.mcp_servers.len(), 2);
    let reg = p.mcp_servers.iter().find(|s| s.name == "reg").unwrap();
    assert_eq!(reg.args, vec!["child.js"]);
    assert_eq!(reg.expose, vec!["reg__*"]);
    assert_eq!(reg.roles, vec!["recon"]);
    assert!(reg.cwd.as_ref().unwrap().ends_with("child/srv"));
    let other = p.mcp_servers.iter().find(|s| s.name == "other").unwrap();
    assert_eq!(other.expose, vec!["*"]);
    assert_eq!(other.timeout_secs, 60);
    assert!(
        other.cwd.as_ref().unwrap().ends_with("base"),
        "default cwd = declaring profile root"
    );

    // resolvers: named override in place, unnamed append; command paths localized
    assert_eq!(p.manifest.target.resolvers.len(), 2);
    match &p.manifest.target.resolvers[0] {
        ResolverDecl::Pattern(r) => assert_eq!(r.set["attributes.platform"], json!("child")),
        other => panic!("{other:?}"),
    }
    match &p.manifest.target.resolvers[1] {
        ResolverDecl::Command(c) => {
            let script = Path::new(&c.command[0]);
            assert!(
                script.ends_with("child/resolve.sh") && script.is_absolute(),
                "{script:?}"
            );
            assert!(c.cwd.as_deref().unwrap().ends_with("child"));
        }
        other => panic!("{other:?}"),
    }

    // browser: scalar child wins, lists accumulate, maps merge, devices inherit
    assert!(p.browser.allow_transactions);
    assert_eq!(p.browser.forbidden, vec!["pay now", "buy"]);
    assert_eq!(p.browser.forbidden_fields, vec!["cpf", "rg"]);
    assert_eq!(p.browser.block_hosts, vec!["a.com", "b.com"]);
    assert_eq!(p.browser.devices, vec!["mobile"]);
    assert_eq!(p.browser.url_params["a"], "1");
    assert_eq!(p.browser.url_params["b"], "2");
    assert_eq!(p.browser.url_params["c"], "3");

    // capabilities: per key
    assert_eq!(
        p.capabilities.prototype.as_ref().unwrap().kind,
        BindingKind::Builtin
    );
    assert_eq!(
        p.capabilities.draft.as_ref().unwrap().kind,
        BindingKind::Webmcp
    );

    // methodology
    assert_eq!(p.methodology.ladder, vec!["z"]);
    assert_eq!(p.methodology.owners, vec!["x"]);
    assert_eq!(
        (
            p.methodology.highlight_cap,
            p.methodology.taster_findings_cap
        ),
        (4, 7)
    );

    // prompts: map merge
    assert_eq!(p.prompts["all"], "base all");
    assert_eq!(p.prompts["taster"], "child taster");
    assert_eq!(p.prompts["strategist"], "child strategist");

    // knowledge: include_builtin=false inherited; same name overridden by the child; paths accumulate
    assert_eq!(
        p.knowledge.get("shared").unwrap().description,
        "child version"
    );
    assert!(p.knowledge.get("only-base").is_some());
    assert_eq!(p.knowledge.len(), 2);
}

#[test]
fn extends_cycles_and_missing_parents_are_errors() {
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "a/profile.toml",
        "[profile]\nname=\"a\"\nextends=[\"b\"]\n",
    );
    write(
        tmp.path(),
        "b/profile.toml",
        "[profile]\nname=\"b\"\nextends=[\"a\"]\n",
    );
    write(
        tmp.path(),
        "c/profile.toml",
        "[profile]\nname=\"c\"\nextends=[\"nope\"]\n",
    );
    let err = Profile::load("a", &search_in(tmp.path()))
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("cycle") && err.contains("a -> b -> a"),
        "{err}"
    );
    let err = format!(
        "{:#}",
        Profile::load("c", &search_in(tmp.path())).unwrap_err()
    );
    assert!(err.contains("not found") && err.contains("nope"), "{err}");
    let err = Profile::load("does-not-exist", &search_in(tmp.path()))
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("not found") && err.contains("generic"),
        "lists builtins: {err}"
    );
}

fn funnel_ids(p: &Profile) -> Vec<&str> {
    p.funnels.iter().map(|f| f.id.as_str()).collect()
}

#[test]
fn each_open_profile_puts_its_primary_funnel_first() {
    for (name, primary) in [
        ("generic", "web"),
        ("commerce", "checkout"),
        ("shopify", "checkout"),
        ("vtex", "checkout"),
        ("saas", "signup"),
    ] {
        let p = Profile::load(name, &ProfileSearch::builtin_only()).unwrap();
        assert_eq!(p.funnels[0].id, primary, "{name}: {:?}", funnel_ids(&p));
        assert_eq!(p.brief().funnels[0].id, primary, "{name}");
    }
    let commerce = Profile::load("commerce", &ProfileSearch::builtin_only()).unwrap();
    assert_eq!(funnel_ids(&commerce), ["checkout", "web", "ga4"]);
    assert_eq!(
        commerce.manifest.segmentation.primary_funnel.as_deref(),
        Some("checkout")
    );
}

#[test]
fn a_child_profile_can_change_the_primary_funnel() {
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "child/profile.toml",
        "[profile]\nname=\"child\"\nextends=[\"commerce\"]\n[segmentation]\nprimary_funnel=\"ga4\"\n",
    );
    let p = Profile::load("child", &search_in(tmp.path())).unwrap();
    assert_eq!(funnel_ids(&p), ["ga4", "web", "checkout"]);
}

#[test]
fn an_unknown_primary_funnel_fails_loading_and_validation() {
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "typo/profile.toml",
        "[profile]\nname=\"typo\"\ndescription=\"d\"\nextends=[\"commerce\"]\n[segmentation]\nprimary_funnel=\"chekout\"\n",
    );
    let search = search_in(tmp.path());
    let err = format!("{:#}", Profile::load("typo", &search).unwrap_err());
    assert!(
        err.contains("primary_funnel `chekout`") && err.contains("web, checkout, ga4"),
        "{err}"
    );
    let errors: Vec<String> = validate_with(tmp.path().join("typo"), &search)
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.to_string())
        .collect();
    assert!(
        errors
            .iter()
            .any(|e| e.contains("primary_funnel `chekout`")),
        "{errors:?}"
    );
}

#[test]
fn forbidden_patterns_the_guard_cannot_use_fail_loading_and_validation() {
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "g/profile.toml",
        r#"[profile]
name = "g"
description = "d"
extends = ["commerce"]

[browser]
forbidden = ["finalizar (a )?compra", "pagar (agora", "(compra)?", "re:\\bcpf\\b"]
"#,
    );
    let search = search_in(tmp.path());
    let err = format!("{:#}", Profile::load("g", &search).unwrap_err());
    assert!(
        err.contains("\"pagar (agora\" is not a valid regex")
            && err.contains("\"(compra)?\" matches empty text")
            && !err.contains("finalizar")
            && !err.contains("cpf"),
        "{err}"
    );
    let errors: Vec<String> = validate_with(tmp.path().join("g"), &search)
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.to_string())
        .collect();
    assert!(
        errors.iter().any(|e| e.contains("[browser] forbidden")),
        "{errors:?}"
    );
}

#[test]
fn forbidden_fields_the_guard_cannot_use_fail_loading_and_validation() {
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "g/profile.toml",
        r#"[profile]
name = "g"
description = "d"
extends = ["commerce"]

[browser]
forbidden_fields = ["\\bcpf\\b", "documento (", "(rg)?"]
"#,
    );
    let search = search_in(tmp.path());
    let err = format!("{:#}", Profile::load("g", &search).unwrap_err());
    assert!(
        err.contains("[browser] forbidden_fields:")
            && err.contains("\"documento (\" is not a valid regex")
            && err.contains("\"(rg)?\" matches empty text and would block every field typed into")
            && !err.contains("cpf")
            && !err.contains("[browser] forbidden:"),
        "{err}"
    );
    let errors: Vec<String> = validate_with(tmp.path().join("g"), &search)
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.to_string())
        .collect();
    assert!(
        errors
            .iter()
            .any(|e| e.contains("[browser] forbidden_fields")),
        "{errors:?}"
    );
}

#[test]
fn diamond_extends_includes_each_profile_once() {
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "root/profile.toml",
        "[profile]\nname=\"root\"\n",
    );
    write(
        tmp.path(),
        "l/profile.toml",
        "[profile]\nname=\"l\"\nextends=[\"root\"]\n",
    );
    write(
        tmp.path(),
        "r/profile.toml",
        "[profile]\nname=\"r\"\nextends=[\"root\"]\n",
    );
    write(
        tmp.path(),
        "leaf/profile.toml",
        "[profile]\nname=\"leaf\"\nextends=[\"l\", \"r\"]\n",
    );
    let p = Profile::load("leaf", &search_in(tmp.path())).unwrap();
    assert_eq!(p.chain, vec!["root", "l", "r", "leaf"]);
}

#[test]
fn search_order_path_then_local_then_env_then_config_then_builtin() {
    let tmp = tempfile::tempdir().unwrap();
    let (local, env_dir, cfg) = (
        tmp.path().join("local"),
        tmp.path().join("env"),
        tmp.path().join("cfg"),
    );
    for (d, desc) in [(&local, "local"), (&env_dir, "env"), (&cfg, "cfg")] {
        write(
            d,
            "dup/profile.toml",
            &format!("[profile]\nname=\"dup\"\ndescription=\"{desc}\"\n"),
        );
    }
    write(
        &env_dir,
        "only-env/profile.toml",
        "[profile]\nname=\"only-env\"\ndescription=\"env\"\n",
    );
    write(
        &cfg,
        "generic/profile.toml",
        "[profile]\nname=\"generic\"\ndescription=\"user override\"\n",
    );
    let s = ProfileSearch::builtin_only()
        .with_local_dir(&local)
        .with_env_paths(vec![env_dir.clone()])
        .with_config_dir(&cfg);
    assert_eq!(Profile::load("dup", &s).unwrap().description(), "local");
    assert_eq!(Profile::load("only-env", &s).unwrap().description(), "env");
    assert_eq!(
        Profile::load("generic", &s).unwrap().description(),
        "user override",
        "config dir beats builtin"
    );
    assert!(Profile::load("commerce", &s).unwrap().builtin);
    // explicit path beats everything
    let explicit = Profile::load(cfg.join("dup").to_str().unwrap(), &s).unwrap();
    assert_eq!(explicit.description(), "cfg");
    // list: first wins, others shadowed
    let listed = list_profiles(&s);
    let dups: Vec<&ProfileInfo> = listed.iter().filter(|p| p.name == "dup").collect();
    assert_eq!(dups.len(), 3);
    assert!(!dups[0].shadowed && dups[1].shadowed && dups[2].shadowed);
    assert!(
        listed.iter().any(|p| p.name == "vtex"
            && p.origin == Origin::Builtin
            && p.extends == vec!["commerce"])
    );
}

#[test]
fn a_disk_profile_can_extend_an_embedded_one() {
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "acme/profile.toml",
        "[profile]\nname=\"acme\"\nextends=[\"vtex\"]\ncurrency=\"BRL\"\n[segmentation]\npersonas=[{id=\"vip\", label=\"VIP\", falsifier=\"x\", rule=\"cart_value > 1000\"}]\n",
    );
    write(
        tmp.path(),
        "acme/knowledge/acme.md",
        "---\nname: acme-notes\ndescription: acme specifics\n---\nbody",
    );
    let p = Profile::load("acme", &search_in(tmp.path())).unwrap();
    assert_eq!(p.chain, vec!["generic", "commerce", "vtex", "acme"]);
    assert!(!p.builtin);
    assert_eq!(p.currency(), Some("BRL"));
    assert!(p.taxonomies.iter().any(|t| t.segment_id() == "persona:vip"));
    assert!(
        p.taxonomies
            .iter()
            .any(|t| t.segment_id() == "persona:promo_hunter")
    );
    assert!(p.knowledge.get("acme-notes").is_some());
    assert!(
        p.knowledge.get("vtex-checkout-structure").is_some(),
        "embedded parent knowledge is inherited"
    );
    assert!(
        p.manifest
            .target
            .resolvers
            .iter()
            .any(|r| r.name() == Some("vtex-platform"))
    );
}

#[test]
fn relative_extends_paths_and_siblings() {
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "shared/base/profile.toml",
        "[profile]\nname=\"base\"\ncurrency=\"JPY\"\n",
    );
    write(
        tmp.path(),
        "shared/mid/profile.toml",
        "[profile]\nname=\"mid\"\nextends=[\"base\"]\n",
    );
    write(
        tmp.path(),
        "shared/leaf/profile.toml",
        "[profile]\nname=\"leaf\"\nextends=[\"../base\", \"mid\"]\n",
    );
    let p = Profile::load(
        tmp.path().join("shared/leaf").to_str().unwrap(),
        &ProfileSearch::builtin_only(),
    )
    .unwrap();
    assert_eq!(p.chain, vec!["base", "mid", "leaf"]);
    assert_eq!(p.currency(), Some("JPY"));
}

// -- data dir -------------------------------------------------------------------------------------

#[test]
fn with_data_dir_appends_canonical_files_sources() {
    let tmp = tempfile::tempdir().unwrap();
    for f in [
        "sessions.csv",
        "events.ndjson",
        "conversions.parquet",
        "conversions.csv",
        "errors.json",
        "notes.txt",
        "other.csv",
        "feedback.jsonl",
    ] {
        fs::write(tmp.path().join(f), "").unwrap();
    }
    fs::create_dir(tmp.path().join("nested")).unwrap();
    fs::write(tmp.path().join("nested/metrics.csv"), "").unwrap();
    let p = Profile::load("commerce", &ProfileSearch::builtin_only()).unwrap();
    assert!(p.data_sources.is_empty());
    let p = p.with_data_dir(tmp.path());
    let by_id = |id: &str| p.data_sources.iter().find(|s| s["id"] == id).cloned();
    let abs = std::fs::canonicalize(tmp.path()).unwrap();
    let sessions = by_id("local:sessions").unwrap();
    assert_eq!(sessions["type"], "files");
    assert_eq!(sessions["table"], "sessions");
    assert_eq!(sessions["format"], "csv");
    assert_eq!(
        sessions["path"],
        abs.join("sessions.csv").display().to_string()
    );
    assert_eq!(by_id("local:events").unwrap()["format"], "ndjson");
    assert_eq!(
        by_id("local:conversions").unwrap()["format"],
        "parquet",
        "parquet preferred"
    );
    assert_eq!(by_id("local:errors").unwrap()["format"], "json");
    assert_eq!(by_id("local:feedback").unwrap()["format"], "ndjson");
    assert!(by_id("local:metrics").is_none() && by_id("local:other").is_none());
    assert_eq!(p.data_sources.len(), 5);
    // idempotent: same ids are replaced, not duplicated
    let again = p.with_data_dir(tmp.path());
    assert_eq!(again.data_sources.len(), 5);
    assert!(again.brief().capabilities.contains(&Capability::Data));
    assert_eq!(again.manifest.data.sources.len(), 5);
}

// -- validate ---------------------------------------------------------------------------------------

#[test]
fn validate_reports_problems() {
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "broken/profile.toml",
        r##"
[profile]
name = "other-name"
extnds = ["generic"]
extends = ["generic"]

[data]
range = "soon"
[[data.sources]]
type = "files"
id = "x"
table = "events"
path = "a.csv"
format = "xls"
[[data.sources]]
type = "posthog"
id = "ph"
project_id = "1"
api_key = "phx_literal_secret_value"

[[target.resolvers]]
type = "pattern"
regex = "("
[target.resolvers.set]
"secrets.x" = "{{ broken"

[[target.resolvers]]
type = "mcp"
server = "ghost"
tool = "t"

[segmentation]
dimensions = [{ key = "bad", label = "Bad", expr = "lower(device", fixed = true, order = 1 }]
personas = [{ id = "p", label = "P", rule = "device = 'x", falsifier = "f" }]
funnels = [{ id = "f", label = "F", steps = [{ key = "a", label = "A" }] }]
shoppers = [{ id = "s", label = "S", device = "watch", mission = "m", segments = ["persona:missing"] }]

[capabilities]
prototype = { type = "mcp" }
"##,
    );
    let diags = validate_with(tmp.path().join("broken"), &ProfileSearch::builtin_only());
    let text: Vec<String> = diags.iter().map(|d| d.to_string()).collect();
    let has = |needle: &str| text.iter().any(|t| t.contains(needle));
    assert!(has("unknown key `profile.extnds`"), "{text:#?}");
    assert!(has("differs from the directory name"), "{text:#?}");
    assert!(has("[data].range"), "{text:#?}");
    assert!(has("unknown file format `xls`"), "{text:#?}");
    assert!(has("literal secret"), "{text:#?}");
    assert!(has("invalid regex"), "{text:#?}");
    assert!(has("root must be"), "{text:#?}");
    assert!(has("template error"), "{text:#?}");
    assert!(has("`ghost` which is not declared"), "{text:#?}");
    assert!(has("unmatched `(`") || has("unterminated"), "{text:#?}");
    assert!(has("matches nothing"), "{text:#?}");
    assert!(has("device `watch`"), "{text:#?}");
    assert!(has("unknown segment `persona:missing`"), "{text:#?}");
    assert!(has("needs `server` and `tool`"), "{text:#?}");
    assert!(diags.iter().any(Diagnostic::is_error));
}

#[test]
fn validate_flags_missing_files_cycles_and_bad_toml() {
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "nofile/profile.toml",
        "[profile]\nname=\"nofile\"\ndescription=\"d\"\n[segmentation]\npersonas=[\"taxonomies/missing.toml\"]\n",
    );
    write(tmp.path(), "badtoml/profile.toml", "[profile\nname=");
    write(
        tmp.path(),
        "badshape/profile.toml",
        "[profile]\nname=\"badshape\"\n[segmentation]\ndimensions=[{ key = \"k\" }]\n",
    );
    write(
        tmp.path(),
        "cyc/profile.toml",
        "[profile]\nname=\"cyc\"\nextends=[\"cyc\"]\n",
    );
    let s = ProfileSearch::builtin_only().with_local_dir(tmp.path());
    let errs = |name: &str| -> String {
        validate_with(tmp.path().join(name), &s)
            .iter()
            .filter(|d| d.is_error())
            .map(|d| d.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert!(errs("nofile").contains("cannot read"), "{}", errs("nofile"));
    assert!(errs("badtoml").contains("invalid TOML"));
    assert!(
        errs("badshape").contains("segmentation") || errs("badshape").contains("invalid"),
        "{}",
        errs("badshape")
    );
    assert!(errs("cyc").contains("cycle"));
    assert!(
        validate_with(tmp.path().join("missing-dir"), &s)
            .iter()
            .any(Diagnostic::is_error)
    );
}

#[test]
fn validate_warns_when_a_public_profile_ships_private_knowledge() {
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "p/profile.toml",
        "[profile]\nname=\"p\"\ndescription=\"d\"\n",
    );
    write(tmp.path(), "p/README.md", "# p");
    write(
        tmp.path(),
        "p/knowledge/secret.md",
        "---\nname: secret\ndescription: internal\naudience: private\n---\nbody",
    );
    let diags = validate_with(tmp.path().join("p"), &ProfileSearch::builtin_only());
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("private knowledge pack `secret`")),
        "{diags:?}"
    );
}

#[test]
fn skill_folders_in_profile_knowledge_are_one_pack() {
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "p/profile.toml",
        "[profile]\nname=\"p\"\n[knowledge]\ninclude_builtin=false\n",
    );
    write(
        tmp.path(),
        "p/knowledge/my-skill/SKILL.md",
        "---\nname: my-skill\ndescription: Skill. Read when needed.\n---\n# Skill\nsee refs",
    );
    write(tmp.path(), "p/knowledge/my-skill/refs/a.md", "# A");
    let p = Profile::load("p", &search_in(tmp.path())).unwrap();
    assert_eq!(p.knowledge.len(), 1);
    assert_eq!(p.knowledge.get("my-skill").unwrap().kind, PackKind::Skill);
}

#[test]
fn public_profile_extending_a_private_one_warns() {
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "priv/profile.toml",
        "[profile]\nname=\"priv\"\naudience=\"private\"\n",
    );
    write(
        tmp.path(),
        "pub/profile.toml",
        "[profile]\nname=\"pub\"\nextends=[\"priv\"]\naudience=\"public\"\n",
    );
    write(
        tmp.path(),
        "inherits/profile.toml",
        "[profile]\nname=\"inherits\"\nextends=[\"priv\"]\n",
    );
    let p = Profile::load("pub", &search_in(tmp.path())).unwrap();
    assert!(
        p.warnings
            .iter()
            .any(|d| d.message.contains("extends private profile `priv`")),
        "{:?}",
        p.warnings
    );
    let p = Profile::load("inherits", &search_in(tmp.path())).unwrap();
    assert_eq!(
        p.audience(),
        Audience::Private,
        "audience is inherited when unset"
    );
    assert!(p.warnings.is_empty());
}

#[test]
fn http_sources_validate_without_rows_pointer() {
    let tmp = tempfile::tempdir().unwrap();
    write(
        tmp.path(),
        "api/profile.toml",
        r#"[profile]
name = "api"
description = "http source without rows_pointer"
extends = ["generic"]

[[data.sources]]
type = "http"
id = "kpis"
url = "https://api.example.com/kpis"
table = "metrics"
"#,
    );
    let d = validate_with(tmp.path().join("api"), &search_in(tmp.path()));
    assert!(d.iter().all(|d| !d.is_error()), "{d:?}");
}
