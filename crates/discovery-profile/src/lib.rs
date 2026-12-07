//! # discovery-profile
//!
//! Profiles are the open-source extension lever of the `discovery` harness: a directory with a
//! TOML manifest, markdown knowledge, taxonomies and optional MCP servers / commands that plugs
//! data sources, knowledge, target resolution, prototyping, draft mode and experiments into the
//! harness **without recompiling**. See `docs/profiles.md`.
//!
//! * [`Profile::load`] — find (path → `./profiles` → `$DISCOVERY_PROFILE_PATH` →
//!   `~/.config/discovery/profiles` → embedded builtins), parse and merge an `extends` chain.
//! * [`KnowledgeBase`] — markdown packs with frontmatter; implements
//!   [`discovery_core::KnowledgeProvider`]; [`knowledge_tools`] exposes `knowledge_search` /
//!   `knowledge_read`.
//! * [`resolve_target`] — `--target` → [`discovery_core::TargetContext`] via the profile's
//!   resolvers (pattern, command, MCP, HTTP).
//! * [`validate`], [`validate_profile`], [`scaffold_profile`], [`profile_json_schema`],
//!   [`list_profiles`], [`builtin_profiles`].

mod check;
mod diag;
pub mod envx;
mod fsx;
mod knowledge;
mod manifest;
mod profile;
mod resolve;
mod scaffold;
mod search;

pub use check::{Validation, validate, validate_profile, validate_with};
pub use diag::{Diagnostic, Severity};
pub use knowledge::{Heading, KnowledgeBase, Pack, PackKind, PackSummary, knowledge_tools};
pub use manifest::{
    Audience, BindingKind, BrowserSection, CapabilitiesSection, CapabilityBinding, CommandResolver,
    DataSection, Entry, EntryList, HttpResolver, KnowledgeSection, MatchOn, McpResolver,
    McpSection, McpServerDecl, McpServerSpec, MethodologySection, PatternResolver, ProfileManifest,
    ProfileMeta, ResolverDecl, SegmentationSection, TargetSection, TaxonomyEntry,
    profile_json_schema,
};
pub use profile::{
    BrowserPrefs, CANONICAL_TABLES, CapabilityBindings, MethodologyPrefs, Profile, data_dir_sources,
};
pub use resolve::{ResolverBackend, patch_from_value, resolve_target, resolve_with};
pub use scaffold::scaffold_profile;
pub use search::{Origin, ProfileInfo, ProfileSearch, builtin_profiles, list_profiles};
