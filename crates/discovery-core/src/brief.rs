//! What agents get to know about the active profile, without depending on the profile crate.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::capability::Capability;
use crate::defs::{DimensionDef, FunnelDef, ShopperProfile, TaxonomyDef};
use crate::run::Phase;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProfileBrief {
    pub name: String,
    pub description: String,
    /// e.g. `commerce`, `saas`, `any`.
    pub industry: String,
    pub currency: Option<String>,
    pub locale: Option<String>,
    /// Profile chain, base first (e.g. `generic → commerce → ollie`).
    pub chain: Vec<String>,
    pub dimensions: Vec<DimensionDef>,
    pub taxonomies: Vec<TaxonomyDef>,
    pub funnels: Vec<FunnelDef>,
    pub shoppers: Vec<ShopperProfile>,
    /// Implementation ladder, cheapest first (e.g. config → theme → component → function → platform).
    pub ladder: Vec<String>,
    /// Who can act on a change (e.g. platform, merchant, config).
    pub owners: Vec<String>,
    /// Journey step keys in order (e.g. cart, identification, shipping, payment, confirmation).
    pub journey_steps: Vec<String>,
    /// Max highlighted findings in summaries (default 3).
    pub highlight_cap: u32,
    /// Max findings per synthetic shopper (default 5).
    pub taster_findings_cap: u32,
    /// Extra instructions per role (`all` applies to every role).
    pub prompt_addenda: BTreeMap<String, String>,
    pub capabilities: Vec<Capability>,
}

/// Knowledge access for prompts (implemented by the profile crate's KnowledgeBase).
pub trait KnowledgeProvider: Send + Sync {
    /// Compact index (id + one-line description) of packs relevant to a role/phase.
    fn index_for(&self, role: &str, phase: Phase) -> String;
    /// Full text of packs flagged `always` for this role (injected into the system prompt).
    fn always_for(&self, role: &str) -> String;
}

/// Empty knowledge provider (tests).
pub struct NoKnowledge;

impl KnowledgeProvider for NoKnowledge {
    fn index_for(&self, _role: &str, _phase: Phase) -> String {
        String::new()
    }
    fn always_for(&self, _role: &str) -> String {
        String::new()
    }
}
