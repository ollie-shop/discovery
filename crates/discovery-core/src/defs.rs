//! Declarative definitions shared by profiles, the data engine and the agents.
//! They are plain serde types so profiles can write them in TOML.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::model::Taxonomy;

/// A segmentation dimension evaluated over the `session_features` view.
///
/// The default playbook walks **fixed** levels in order (device → visitor type → browser →
/// funnel step) and then **free** levels (payment, ticket band, coupon, shipping type…).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DimensionDef {
    /// Key, e.g. `device`, `visitor_type`, `browser`, `ticket_band`, `shipping_type`.
    pub key: String,
    pub label: String,
    /// SQL expression over `session_features` producing the dimension value.
    pub expr: String,
    /// Fixed levels are always walked in order; free levels on demand.
    #[serde(default)]
    pub fixed: bool,
    /// Order among fixed levels.
    #[serde(default)]
    pub order: u32,
    /// Keep only the top-N values (e.g. top-3 browsers), rest = `other`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_n: Option<u32>,
}

/// A named rule-based segment (persona or flow type) — a *candidate generator*: it only
/// becomes interesting when it is sized.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TaxonomyDef {
    /// Short id without prefix, e.g. `promo_hunter`, `pickup`.
    pub id: String,
    pub taxonomy: Taxonomy,
    pub label: String,
    #[serde(default)]
    pub description: String,
    /// SQL boolean predicate over `session_features`. May use `{{ p90("col") }}`-style
    /// macros documented in the data model. `None` = heuristic only (no data rule).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    /// Signals the taster can use to role-play this segment without data.
    #[serde(default)]
    pub signals: Vec<String>,
    /// What would prove this segment definition wrong.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub falsifier: Option<String>,
}

impl TaxonomyDef {
    pub fn segment_id(&self) -> String {
        let prefix = match &self.taxonomy {
            Taxonomy::Dimension => "dimension".to_string(),
            Taxonomy::Persona => "persona".to_string(),
            Taxonomy::Flow => "flow".to_string(),
            Taxonomy::Cluster => "cluster".to_string(),
            Taxonomy::Custom(s) => s.clone(),
        };
        format!("{prefix}:{}", self.id)
    }
}

/// One funnel step and how to recognize it in `events`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FunnelStep {
    /// Step key, e.g. `cart`, `shipping`, `payment`, `purchase`.
    pub key: String,
    pub label: String,
    /// Match `events.name` exactly (any of).
    #[serde(default)]
    pub events: Vec<String>,
    /// Match `events.step` (any of).
    #[serde(default)]
    pub steps: Vec<String>,
    /// Regex on `events.path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_regex: Option<String>,
    /// Use the `conversions` table instead of events for this step (final step).
    #[serde(default)]
    pub from_conversions: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FunnelDef {
    pub id: String,
    pub label: String,
    /// Counting unit: `session` (default) or `visitor`.
    #[serde(default = "default_unit")]
    pub unit: String,
    pub steps: Vec<FunnelStep>,
}

fn default_unit() -> String {
    "session".into()
}

/// A synthetic shopper for the experience taster: who, on what device, with which
/// behavioral trait and which mission. Sampled from real distributions when data exists.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ShopperProfile {
    pub id: String,
    pub label: String,
    /// `mobile` | `desktop` | `tablet`.
    pub device: String,
    /// Behavioral traits: `hurried`, `detail_checker`, `distrustful`, `price_sensitive`,
    /// `first_timer`, `loyal`…
    #[serde(default)]
    pub traits: Vec<String>,
    /// Segment ids this shopper represents.
    #[serde(default)]
    pub segments: Vec<String>,
    /// What the shopper tries to accomplish, e.g. "buy 2 items and pick up in store".
    pub mission: String,
    /// Optional context: cart band, payment preference, coupon, location (never real PII).
    #[serde(default)]
    pub context: std::collections::BTreeMap<String, String>,
    /// Share of traffic this shopper represents (0..1), when sampled from data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share: Option<f64>,
}
