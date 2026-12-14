//! Knowledge packs: markdown files with YAML frontmatter (or Agent Skills folders) that
//! agents discover through a compact index and read on demand.
//!
//! ## Pack format
//!
//! ```markdown
//! ---
//! name: checkout-friction-heuristics      # unique id; a later pack with the same name overrides
//! description: >-                         # what it covers AND when to read it
//!   Heuristics for spotting friction in checkout forms. Read when tasting a checkout.
//! phases: [taste, hypothesize]            # or [all] (default)
//! roles: [taster, strategist]             # optional; default = every role
//! industries: [commerce]                  # default [any]
//! always: false                           # true = full text injected into matching system prompts
//! audience: public                        # public | private (alias: internal); private never ships in the OSS tree
//! priority: 10                            # higher first in indexes and ties (default 0)
//! tags: [checkout, forms]
//! ---
//! # Body in markdown…
//! ```
//!
//! Files **without** frontmatter are packs too: id = relative path without `.md`, description =
//! first heading. A directory containing `SKILL.md` is one pack (Agent Skills format) whose
//! sibling files are readable references (`knowledge_read {id, file}`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use discovery_core::tool::{Tool, ToolCtx, ToolError, ToolOutput, ToolSpec, parse_input};
use discovery_core::{KnowledgeProvider, Phase};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::diag::Diagnostic;
use crate::fsx::{Tree, join_rel};
use crate::manifest::Audience;

/// Packs whose frontmatter-less `README.md`-style files are documentation, not knowledge.
const DOC_FILES: &[&str] = &[
    "readme.md",
    "changelog.md",
    "license.md",
    "contributing.md",
    "agents.md",
    "claude.md",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackKind {
    /// A single markdown file.
    File,
    /// An Agent Skills folder (`SKILL.md` + references).
    Skill,
}

/// A knowledge pack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pack {
    pub id: String,
    pub description: String,
    /// Phase names or `all`.
    pub phases: Vec<String>,
    /// Empty = every role.
    pub roles: Vec<String>,
    /// `any` or industries such as `commerce`, `saas`.
    pub industries: Vec<String>,
    pub always: bool,
    pub audience: Audience,
    pub priority: i32,
    pub tags: Vec<String>,
    /// Markdown body without frontmatter (for skills: the body of `SKILL.md`).
    pub body: String,
    /// Where the pack was loaded from (for diagnostics and `knowledge show`).
    pub source: String,
    pub kind: PackKind,
    /// Skill reference files (relative path → text).
    pub files: BTreeMap<String, String>,
}

/// A markdown heading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    pub level: usize,
    pub title: String,
}

impl Pack {
    pub fn matches_role(&self, role: &str) -> bool {
        self.roles.is_empty()
            || self
                .roles
                .iter()
                .any(|r| r == "all" || r.eq_ignore_ascii_case(role))
    }

    pub fn matches_phase(&self, phase: Phase) -> bool {
        self.phases.is_empty()
            || self
                .phases
                .iter()
                .any(|p| p == "all" || Phase::parse(p).map(|x| x == phase).unwrap_or(false))
    }

    /// `industry = None` matches everything. `any` (an industry-agnostic profile) matches only
    /// industry-agnostic packs; another industry matches its own packs and agnostic ones.
    pub fn matches_industry(&self, industry: Option<&str>) -> bool {
        match industry {
            None => true,
            Some(ind) => {
                self.industries.is_empty()
                    || self
                        .industries
                        .iter()
                        .any(|i| i == "any" || i.eq_ignore_ascii_case(ind))
            }
        }
    }

    /// Headings of the body (outside code fences), in order.
    pub fn headings(&self) -> Vec<Heading> {
        scan_headings(&self.body)
            .into_iter()
            .map(|(_, h)| h)
            .collect()
    }

    /// The section whose heading matches `name` (case-insensitive; exact match preferred,
    /// then substring), from its heading to the next heading of the same or higher level.
    pub fn section(&self, name: &str) -> Option<String> {
        section_of(&self.body, name)
    }

    /// Parse a markdown document into a pack. `default_id` is used when there is no `name`.
    /// Returns the pack and non-fatal warnings; `Err` for malformed frontmatter.
    pub fn from_markdown(
        text: &str,
        default_id: &str,
        source: &str,
    ) -> Result<(Pack, Vec<String>), String> {
        let mut warnings = vec![];
        let (fm, body) = match split_frontmatter(text)? {
            Some((yaml, body)) => {
                let fm: Frontmatter = serde_yaml_ng::from_str(yaml)
                    .map_err(|e| format!("invalid frontmatter: {e}"))?;
                (Some(fm), body.to_string())
            }
            None => (
                None,
                text.strip_prefix('\u{feff}').unwrap_or(text).to_string(),
            ),
        };
        let has_fm = fm.is_some();
        let fm = fm.unwrap_or_default();

        let id = fm
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| default_id.to_string());
        let description = fm
            .description
            .as_deref()
            .map(collapse_ws)
            .filter(|d| !d.is_empty())
            .or_else(|| first_heading(&body))
            .unwrap_or_default();
        if has_fm
            && fm
                .description
                .as_deref()
                .map(|d| d.trim().is_empty())
                .unwrap_or(true)
        {
            warnings.push(
                "frontmatter has no `description` (agents use it to decide when to read the pack)"
                    .into(),
            );
        }
        let mut phases = fm.phases.0;
        if phases.is_empty() {
            phases = vec!["all".into()];
        }
        for p in &phases {
            if p != "all" && Phase::parse(p).is_none() {
                warnings.push(format!("unknown phase `{p}` in `phases`"));
            }
        }
        let industries = if fm.industries.0.is_empty() {
            vec!["any".to_string()]
        } else {
            fm.industries.0
        };
        let audience = match fm
            .audience
            .as_deref()
            .map(str::trim)
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            None | Some("") | Some("public") => Audience::Public,
            Some("private") | Some("internal") => Audience::Private,
            Some(other) => {
                warnings.push(format!(
                    "unknown audience `{other}` (expected public|private|internal); treating as private"
                ));
                Audience::Private
            }
        };
        Ok((
            Pack {
                id,
                description,
                phases,
                roles: fm.roles.0,
                industries,
                always: fm.always.unwrap_or(false),
                audience,
                priority: fm
                    .priority
                    .unwrap_or(0)
                    .clamp(i32::MIN as i64, i32::MAX as i64) as i32,
                tags: fm.tags.0,
                body,
                source: source.to_string(),
                kind: PackKind::File,
                files: BTreeMap::new(),
            },
            warnings,
        ))
    }
}

#[derive(Debug, Default, Deserialize)]
struct Frontmatter {
    name: Option<String>,
    description: Option<String>,
    #[serde(default)]
    phases: StringList,
    #[serde(default)]
    roles: StringList,
    #[serde(default)]
    industries: StringList,
    #[serde(default)]
    tags: StringList,
    always: Option<bool>,
    audience: Option<String>,
    priority: Option<i64>,
}

/// A YAML string or list of strings.
#[derive(Debug, Default)]
struct StringList(Vec<String>);

impl<'de> Deserialize<'de> for StringList {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            Many(Vec<String>),
            One(String),
            Null(()),
        }
        Ok(StringList(
            match Repr::deserialize(d)? {
                Repr::Many(v) => v,
                Repr::One(s) => s.split(',').map(str::to_string).collect(),
                Repr::Null(()) => vec![],
            }
            .into_iter()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect(),
        ))
    }
}

/// Split `---\nyaml\n---\nbody`. `Ok(None)` = no frontmatter.
fn split_frontmatter(text: &str) -> Result<Option<(&str, &str)>, String> {
    let t = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Some(rest) = t.strip_prefix("---") else {
        return Ok(None);
    };
    let Some(rest) = rest
        .strip_prefix("\r\n")
        .or_else(|| rest.strip_prefix('\n'))
    else {
        return Ok(None);
    };
    let mut idx = 0;
    for line in rest.split_inclusive('\n') {
        let l = line.trim_end();
        if l == "---" || l == "..." {
            return Ok(Some((&rest[..idx], &rest[idx + line.len()..])));
        }
        idx += line.len();
    }
    Err("frontmatter is not terminated by a closing `---` line".into())
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn first_heading(body: &str) -> Option<String> {
    scan_headings(body)
        .into_iter()
        .map(|(_, h)| h.title)
        .next()
        .or_else(|| {
            body.lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .map(|l| truncate_chars(l, 200))
        })
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let cut: String = s.chars().take(max).collect();
        format!("{cut}…")
    }
}

/// `(line index, heading)` for every ATX heading outside code fences.
fn scan_headings(body: &str) -> Vec<(usize, Heading)> {
    let mut out = vec![];
    let mut fence: Option<String> = None;
    for (i, line) in body.lines().enumerate() {
        let t = line.trim_start();
        if let Some(f) = &fence {
            if t.starts_with(f.as_str()) {
                fence = None;
            }
            continue;
        }
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = Some(t.chars().take(3).collect());
            continue;
        }
        let level = t.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&level) && t[level..].starts_with(' ') {
            let title = t[level..].trim().trim_end_matches('#').trim().to_string();
            out.push((i, Heading { level, title }));
        }
    }
    out
}

fn norm_title(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect::<String>()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn section_of(body: &str, name: &str) -> Option<String> {
    let want = norm_title(name.trim_start_matches('#'));
    if want.is_empty() {
        return None;
    }
    let heads = scan_headings(body);
    let pick = heads
        .iter()
        .position(|(_, h)| norm_title(&h.title) == want)
        .or_else(|| {
            heads
                .iter()
                .position(|(_, h)| norm_title(&h.title).contains(&want))
        })?;
    let (start, h) = &heads[pick];
    let end = heads[pick + 1..]
        .iter()
        .find(|(_, n)| n.level <= h.level)
        .map(|(i, _)| *i);
    let lines: Vec<&str> = body.lines().collect();
    let end = end.unwrap_or(lines.len());
    Some(lines[*start..end].join("\n").trim_end().to_string())
}

/// A search hit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PackSummary {
    pub id: String,
    pub description: String,
    pub score: f64,
    pub tags: Vec<String>,
    /// First body line that mentions a query term.
    pub snippet: Option<String>,
}

/// A set of packs with role/phase/industry filtering and BM25-style search.
#[derive(Debug, Clone, Default)]
pub struct KnowledgeBase {
    packs: Vec<Arc<Pack>>,
    industry: Option<String>,
    diagnostics: Vec<Diagnostic>,
}

impl KnowledgeBase {
    pub fn new() -> Self {
        Self::default()
    }

    /// Only the packs embedded in the binary (this crate's `knowledge/`).
    pub fn builtin() -> Self {
        let mut kb = KnowledgeBase::new();
        kb.add_tree(&Tree::builtin_knowledge(), "");
        kb
    }

    /// Filter indexes/search by industry. `None` = no filtering; `any` = industry-agnostic
    /// packs only (see [`Pack::matches_industry`]).
    pub fn with_industry(mut self, industry: Option<&str>) -> Self {
        self.set_industry(industry);
        self
    }

    pub fn set_industry(&mut self, industry: Option<&str>) {
        self.industry = industry
            .map(|i| i.trim().to_ascii_lowercase())
            .filter(|i| !i.is_empty());
    }

    pub fn industry(&self) -> Option<&str> {
        self.industry.as_deref()
    }

    /// Add or override (by id) a pack.
    pub fn add_pack(&mut self, pack: Pack) {
        match self.packs.iter().position(|p| p.id == pack.id) {
            Some(i) => self.packs[i] = Arc::new(pack),
            None => self.packs.push(Arc::new(pack)),
        }
    }

    /// Load every pack found under a directory (or a single `.md` file) on disk.
    pub fn load_path(&mut self, path: &Path) {
        if path.is_file() {
            let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
                return;
            };
            self.add_tree(&Tree::Disk(dir.to_path_buf()), &name.to_string_lossy());
        } else {
            self.add_tree(&Tree::Disk(path.to_path_buf()), "");
        }
    }

    pub fn packs(&self) -> impl Iterator<Item = &Pack> {
        self.packs.iter().map(|p| p.as_ref())
    }

    /// The packs the industry filter lets into indexes and search.
    pub fn relevant_packs(&self) -> impl Iterator<Item = &Pack> {
        self.packs().filter(|p| self.relevant(p))
    }

    pub fn len(&self) -> usize {
        self.packs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.packs.is_empty()
    }

    pub fn get(&self, id: &str) -> Option<&Pack> {
        self.packs.iter().find(|p| p.id == id).map(|p| p.as_ref())
    }

    /// Problems found while loading (malformed frontmatter, unknown phases...).
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    // -- loading ----------------------------------------------------------------------

    pub(crate) fn add_tree(&mut self, tree: &Tree, rel: &str) {
        if tree.is_file(rel) {
            if rel.to_ascii_lowercase().ends_with(".md") {
                let stem = rel
                    .rsplit('/')
                    .next()
                    .unwrap_or(rel)
                    .trim_end_matches(".md");
                self.load_md_file(tree, rel, stem);
            }
        } else if tree.is_dir(rel) {
            self.scan_dir(tree, rel, rel);
        }
    }

    fn scan_dir(&mut self, tree: &Tree, dir: &str, root: &str) {
        if tree.is_file(&join_rel(dir, "SKILL.md")) {
            self.load_skill(tree, dir);
            return;
        }
        for c in tree.children(dir) {
            let p = join_rel(dir, &c.name);
            if c.is_dir {
                self.scan_dir(tree, &p, root);
            } else if c.name.to_ascii_lowercase().ends_with(".md") {
                let rel_to_root = p.strip_prefix(root).unwrap_or(&p).trim_start_matches('/');
                let id = rel_to_root
                    .trim_end_matches(".md")
                    .trim_end_matches(".MD")
                    .to_string();
                self.load_md_file(tree, &p, &id);
            }
        }
    }

    fn load_md_file(&mut self, tree: &Tree, rel: &str, default_id: &str) {
        let source = tree.describe(rel);
        let Some(text) = tree.read(rel) else {
            self.diagnostics.push(Diagnostic::error(
                "cannot read file as UTF-8 text",
                Some(source),
            ));
            return;
        };
        let file_name = rel.rsplit('/').next().unwrap_or(rel).to_ascii_lowercase();
        let has_frontmatter = matches!(split_frontmatter(&text), Ok(Some(_)) | Err(_));
        if !has_frontmatter && DOC_FILES.contains(&file_name.as_str()) {
            return;
        }
        match Pack::from_markdown(&text, default_id, &source) {
            Ok((pack, warns)) => {
                for w in warns {
                    self.diagnostics
                        .push(Diagnostic::warning(w, Some(source.clone())));
                }
                self.add_pack(pack);
            }
            Err(e) => {
                tracing::warn!(file = %source, "skipping knowledge pack: {e}");
                self.diagnostics.push(Diagnostic::error(e, Some(source)));
            }
        }
    }

    fn load_skill(&mut self, tree: &Tree, dir: &str) {
        let skill_rel = join_rel(dir, "SKILL.md");
        let source = tree.describe(&skill_rel);
        let Some(text) = tree.read(&skill_rel) else {
            self.diagnostics.push(Diagnostic::error(
                "cannot read SKILL.md as UTF-8 text",
                Some(source),
            ));
            return;
        };
        let default_id = dir
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty() && *s != ".")
            .unwrap_or("skill");
        let default_id = if default_id == "." || default_id.is_empty() {
            "skill".to_string()
        } else {
            default_id.to_string()
        };
        match Pack::from_markdown(&text, &default_id, &source) {
            Ok((mut pack, warns)) => {
                for w in warns {
                    self.diagnostics
                        .push(Diagnostic::warning(w, Some(source.clone())));
                }
                pack.kind = PackKind::Skill;
                for f in tree.walk_files(dir) {
                    let rel_in_skill = f
                        .strip_prefix(dir)
                        .unwrap_or(&f)
                        .trim_start_matches('/')
                        .to_string();
                    if rel_in_skill == "SKILL.md" || rel_in_skill.is_empty() {
                        continue;
                    }
                    if let Some(t) = tree.read(&f)
                        && t.len() <= MAX_FILE_BYTES
                    {
                        pack.files.insert(rel_in_skill, t);
                    }
                }
                self.add_pack(pack);
            }
            Err(e) => {
                tracing::warn!(file = %source, "skipping skill: {e}");
                self.diagnostics.push(Diagnostic::error(e, Some(source)));
            }
        }
    }

    // -- prompt integration -----------------------------------------------------------

    fn relevant(&self, p: &Pack) -> bool {
        p.matches_industry(self.industry.as_deref())
    }

    fn sorted<'a>(&'a self, mut v: Vec<&'a Pack>) -> Vec<&'a Pack> {
        v.sort_by(|a, b| b.priority.cmp(&a.priority).then_with(|| a.id.cmp(&b.id)));
        v
    }

    /// Compact `- id — description` index of the packs relevant to a role and phase.
    /// `always` packs are omitted (their text is already in the prompt).
    pub fn index_for(&self, role: &str, phase: Phase) -> String {
        let v: Vec<&Pack> = self
            .packs()
            .filter(|p| {
                !p.always && self.relevant(p) && p.matches_role(role) && p.matches_phase(phase)
            })
            .collect();
        self.sorted(v)
            .iter()
            .map(|p| format!("- {} — {}", p.id, truncate_chars(&p.description, 240)))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Full text of the `always` packs for a role, ready to append to a system prompt.
    pub fn always_for(&self, role: &str) -> String {
        let v: Vec<&Pack> = self
            .packs()
            .filter(|p| p.always && self.relevant(p) && p.matches_role(role))
            .collect();
        self.sorted(v)
            .iter()
            .map(|p| {
                format!(
                    "<knowledge id=\"{}\">\n{}\n</knowledge>",
                    p.id,
                    p.body.trim()
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    // -- search -----------------------------------------------------------------------

    /// BM25-style ranking over name (×5), tags (×3), description (×2) and body (×1).
    pub fn search(&self, query: &str, limit: usize) -> Vec<PackSummary> {
        let qtokens: Vec<String> = {
            let mut seen = HashSet::new();
            tokenize(query)
                .into_iter()
                .filter(|t| seen.insert(t.clone()))
                .collect()
        };
        if qtokens.is_empty() || limit == 0 {
            return vec![];
        }
        let docs: Vec<(&Pack, HashMap<String, f64>, f64)> = self
            .packs()
            .filter(|p| self.relevant(p))
            .map(|p| {
                let mut tf: HashMap<String, f64> = HashMap::new();
                let mut len = 0.0;
                let mut add = |text: &str, w: f64| {
                    for t in tokenize(text) {
                        *tf.entry(t).or_default() += w;
                        len += w;
                    }
                };
                add(&p.id, 5.0);
                add(&p.tags.join(" "), 3.0);
                add(&p.description, 2.0);
                add(&p.body, 1.0);
                (p, tf, len)
            })
            .collect();
        if docs.is_empty() {
            return vec![];
        }
        let n = docs.len() as f64;
        let avg = (docs.iter().map(|d| d.2).sum::<f64>() / n).max(1.0);
        let (k1, b) = (1.2, 0.75);
        let mut hits: Vec<(f64, &Pack)> = vec![];
        for (p, tf, len) in &docs {
            let mut score = 0.0;
            for t in &qtokens {
                let f = tf.get(t).copied().unwrap_or(0.0);
                if f == 0.0 {
                    continue;
                }
                let df = docs.iter().filter(|d| d.1.contains_key(t)).count() as f64;
                let idf = (1.0 + (n - df + 0.5) / (df + 0.5)).ln();
                score += idf * (f * (k1 + 1.0)) / (f + k1 * (1.0 - b + b * len / avg));
            }
            if score > 0.0 {
                hits.push((score, p));
            }
        }
        hits.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.1.priority.cmp(&a.1.priority))
                .then_with(|| a.1.id.cmp(&b.1.id))
        });
        hits.into_iter()
            .take(limit)
            .map(|(score, p)| PackSummary {
                id: p.id.clone(),
                description: truncate_chars(&p.description, 240),
                score: (score * 100.0).round() / 100.0,
                tags: p.tags.clone(),
                snippet: snippet(&p.body, &qtokens),
            })
            .collect()
    }
}

const MAX_FILE_BYTES: usize = 256 * 1024;

fn snippet(body: &str, qtokens: &[String]) -> Option<String> {
    body.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .find(|l| tokenize(l).iter().any(|t| qtokens.contains(t)))
        .map(|l| truncate_chars(l, 160))
}

const STOPWORDS: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "by", "for", "from", "how", "in", "is", "it", "of",
    "on", "or", "that", "the", "to", "was", "what", "when", "which", "with",
];

fn tokenize(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.chars().count() >= 2)
        .map(|t| t.to_lowercase())
        .filter(|t| !STOPWORDS.contains(&t.as_str()))
        .map(|t| stem(&t))
        .collect()
}

/// Very light suffix stemming so "segments"/"segment" and "converting"/"convert" meet.
fn stem(t: &str) -> String {
    let n = t.chars().count();
    if n > 4 && t.ends_with("ies") {
        return format!("{}y", &t[..t.len() - 3]);
    }
    if n > 5 && t.ends_with("ing") {
        return t[..t.len() - 3].to_string();
    }
    if n > 4 && t.ends_with("ed") {
        return t[..t.len() - 2].to_string();
    }
    if n > 4
        && t.ends_with("es")
        && (t.ends_with("sses") || t.ends_with("shes") || t.ends_with("ches") || t.ends_with("xes"))
    {
        return t[..t.len() - 2].to_string();
    }
    if n > 3 && t.ends_with('s') && !t.ends_with("ss") {
        return t[..t.len() - 1].to_string();
    }
    t.to_string()
}

impl KnowledgeProvider for KnowledgeBase {
    fn index_for(&self, role: &str, phase: Phase) -> String {
        KnowledgeBase::index_for(self, role, phase)
    }
    fn always_for(&self, role: &str) -> String {
        KnowledgeBase::always_for(self, role)
    }
}

// -- tools ----------------------------------------------------------------------------

/// `knowledge_search` and `knowledge_read`.
pub fn knowledge_tools(kb: Arc<KnowledgeBase>) -> Vec<Arc<dyn Tool>> {
    vec![
        Arc::new(KnowledgeSearch { kb: kb.clone() }),
        Arc::new(KnowledgeRead { kb }),
    ]
}

struct KnowledgeSearch {
    kb: Arc<KnowledgeBase>,
}

#[derive(Deserialize)]
struct SearchInput {
    query: String,
    #[serde(default)]
    limit: Option<usize>,
}

#[async_trait]
impl Tool for KnowledgeSearch {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "knowledge_search".into(),
            description: "Search the knowledge packs (methodology, heuristics, platform notes). Call it BEFORE \
                inventing a method or when a topic from the index looks relevant but you are unsure which pack \
                covers it; then read the best hit with knowledge_read. Returns pack ids with descriptions."
                .into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "query": {"type": "string", "description": "Keywords, e.g. 'checkout form friction mobile'."},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 20, "description": "Max results (default 5)."}
                },
                "required": ["query"]
            }),
            read_only: true,
            category: "knowledge".into(),
        }
    }

    async fn call(&self, _ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
        let input: SearchInput = parse_input(input)?;
        let limit = input.limit.unwrap_or(5).clamp(1, 20);
        let hits = self.kb.search(&input.query, limit);
        if hits.is_empty() {
            return Ok(ToolOutput::text(format!(
                "No knowledge packs match {:?}. Try other keywords or read one listed in your knowledge index.",
                input.query
            )));
        }
        let mut out = String::new();
        for h in &hits {
            out.push_str(&format!("- {} — {}\n", h.id, h.description));
            if let Some(s) = &h.snippet {
                out.push_str(&format!("    …{s}\n"));
            }
        }
        out.push_str("\nRead one with knowledge_read {id}.");
        Ok(ToolOutput::text(out).with_summary(format!(
            "{} pack(s) for {:?}",
            hits.len(),
            input.query
        )))
    }
}

struct KnowledgeRead {
    kb: Arc<KnowledgeBase>,
}

#[derive(Deserialize)]
struct ReadInput {
    id: String,
    #[serde(default)]
    section: Option<String>,
    #[serde(default)]
    file: Option<String>,
}

const MAX_READ_CHARS: usize = 40_000;

#[async_trait]
impl Tool for KnowledgeRead {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "knowledge_read".into(),
            description: "Read a knowledge pack by id (from your knowledge index or knowledge_search) when its \
                description says it applies to what you are doing now. Pass `section` (a heading) to read just \
                one part of a long pack, or `file` to read a reference file shipped with a skill-style pack."
                .into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "id": {"type": "string", "description": "Pack id, e.g. 'segment-first-method'."},
                    "section": {"type": "string", "description": "Heading text of the section to read (optional)."},
                    "file": {"type": "string", "description": "Reference file inside a skill pack (optional)."}
                },
                "required": ["id"]
            }),
            read_only: true,
            category: "knowledge".into(),
        }
    }

    async fn call(&self, _ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
        let input: ReadInput = parse_input(input)?;
        let Some(pack) = self.kb.get(&input.id) else {
            let near: Vec<String> = self
                .kb
                .search(&input.id, 5)
                .into_iter()
                .map(|h| h.id)
                .collect();
            let hint = if near.is_empty() {
                String::new()
            } else {
                format!(" Did you mean: {}?", near.join(", "))
            };
            return Err(ToolError::invalid(format!(
                "unknown knowledge pack `{}`.{hint}",
                input.id
            )));
        };
        let mut text = match &input.file {
            Some(f) => {
                let key = f.trim_start_matches("./");
                match pack.files.get(key) {
                    Some(t) => t.clone(),
                    None => {
                        let files: Vec<&String> = pack.files.keys().collect();
                        return Err(ToolError::invalid(format!(
                            "pack `{}` has no file `{f}`. Files: {}",
                            pack.id,
                            if files.is_empty() {
                                "(none)".into()
                            } else {
                                files
                                    .iter()
                                    .map(|s| s.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            }
                        )));
                    }
                }
            }
            None => pack.body.clone(),
        };
        if let Some(sec) = &input.section {
            match section_of(&text, sec) {
                Some(s) => text = s,
                None => {
                    let heads: Vec<String> = scan_headings(&text)
                        .into_iter()
                        .map(|(_, h)| h.title)
                        .collect();
                    return Err(ToolError::invalid(format!(
                        "no section matching `{sec}` in `{}`. Sections: {}",
                        pack.id,
                        if heads.is_empty() {
                            "(none)".into()
                        } else {
                            heads.join(" | ")
                        }
                    )));
                }
            }
        }
        let total = text.chars().count();
        if total > MAX_READ_CHARS {
            let heads: Vec<String> = scan_headings(&text)
                .into_iter()
                .map(|(_, h)| h.title)
                .collect();
            let cut: String = text.chars().take(MAX_READ_CHARS).collect();
            text = format!(
                "{cut}\n\n[truncated {} of {total} chars — call again with `section` to read a specific part. Sections: {}]",
                total - MAX_READ_CHARS,
                heads.join(" | ")
            );
        } else if input.section.is_none() && input.file.is_none() && !pack.files.is_empty() {
            text.push_str(&format!(
                "\n\n[reference files: {} — read with knowledge_read {{id, file}}]",
                pack.files.keys().cloned().collect::<Vec<_>>().join(", ")
            ));
        }
        Ok(ToolOutput::text(text).with_summary(format!("read {}", pack.id)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kb_from(files: &[(&str, &str)]) -> KnowledgeBase {
        let dir = tempfile::tempdir().unwrap();
        for (p, c) in files {
            let path = dir.path().join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, c).unwrap();
        }
        let mut kb = KnowledgeBase::new();
        kb.load_path(dir.path());
        kb
    }

    const PACK_A: &str = "---\nname: checkout-friction\ndescription: Heuristics for friction in checkout forms. Read when tasting a checkout.\nphases: [taste, hypothesize]\nroles: [taster]\nindustries: [commerce]\ntags: [checkout, forms]\npriority: 5\n---\n# Checkout friction\n\nAddress forms with too many fields lose mobile shoppers.\n\n## Coupons\nA visible coupon field invites promo hunters to leave.\n";
    const PACK_B: &str = "---\nname: always-on\ndescription: Principles every agent follows.\nalways: true\nroles: [taster, strategist]\n---\nNever claim a cause you did not observe.\n";

    #[test]
    fn frontmatter_defaults_and_fields() {
        let (p, w) =
            Pack::from_markdown("---\nname: x\ndescription: d\n---\nbody", "id", "src").unwrap();
        assert_eq!(p.id, "x");
        assert_eq!(p.phases, vec!["all"]);
        assert_eq!(p.industries, vec!["any"]);
        assert!(p.roles.is_empty() && !p.always && p.priority == 0);
        assert!(w.is_empty());
        let (p, _) = Pack::from_markdown(PACK_A, "id", "src").unwrap();
        assert_eq!(p.phases, vec!["taste", "hypothesize"]);
        assert_eq!(p.priority, 5);
        assert!(p.matches_phase(Phase::Taste) && !p.matches_phase(Phase::Data));
        assert!(p.matches_role("taster") && !p.matches_role("judge"));
        assert!(Pack::from_markdown("---\nname: x\nno closing", "id", "s").is_err());
    }

    #[test]
    fn internal_is_an_alias_of_private() {
        let (p, w) = Pack::from_markdown(
            "---\nname: x\ndescription: d\naudience: internal\n---\nb",
            "x",
            "s",
        )
        .unwrap();
        assert_eq!(p.audience, Audience::Private);
        assert!(w.is_empty());
    }

    #[test]
    fn files_without_frontmatter_get_id_from_path() {
        let kb = kb_from(&[
            ("checkout/principles.md", "# Checkout principles\n\ntext"),
            ("README.md", "# docs only"),
        ]);
        let p = kb.get("checkout/principles").expect("pack");
        assert_eq!(p.description, "Checkout principles");
        assert_eq!(kb.len(), 1, "README.md without frontmatter is not a pack");
    }

    #[test]
    fn skill_folder_is_one_pack_with_references() {
        let kb = kb_from(&[
            (
                "my-skill/SKILL.md",
                "---\nname: my-skill\ndescription: A skill. Read when testing skills.\n---\n# Skill\nSee references/a.md",
            ),
            ("my-skill/references/a.md", "# Ref A\nDetails."),
            ("other.md", "---\nname: other\ndescription: o\n---\nx"),
        ]);
        assert_eq!(kb.len(), 2);
        let p = kb.get("my-skill").unwrap();
        assert_eq!(p.kind, PackKind::Skill);
        assert_eq!(
            p.files.get("references/a.md").map(String::as_str),
            Some("# Ref A\nDetails.")
        );
    }

    #[test]
    fn later_packs_override_by_name() {
        let mut kb = KnowledgeBase::new();
        let (a, _) =
            Pack::from_markdown("---\nname: p\ndescription: first\n---\none", "p", "a").unwrap();
        let (b, _) =
            Pack::from_markdown("---\nname: p\ndescription: second\n---\ntwo", "p", "b").unwrap();
        kb.add_pack(a);
        kb.add_pack(b);
        assert_eq!(kb.len(), 1);
        assert_eq!(kb.get("p").unwrap().description, "second");
    }

    #[test]
    fn index_and_always_filter_by_role_phase_industry() {
        let kb = kb_from(&[("a.md", PACK_A), ("b.md", PACK_B)]).with_industry(Some("commerce"));
        let idx = kb.index_for("taster", Phase::Taste);
        assert!(idx.contains("- checkout-friction — Heuristics for friction"));
        assert!(!idx.contains("always-on"), "always packs are not indexed");
        assert_eq!(kb.index_for("taster", Phase::Data), "");
        assert_eq!(kb.index_for("judge", Phase::Taste), "");
        assert!(kb.always_for("taster").contains("Never claim a cause"));
        assert_eq!(kb.always_for("judge"), "");
        let saas = kb_from(&[("a.md", PACK_A)]).with_industry(Some("saas"));
        assert_eq!(
            saas.index_for("taster", Phase::Taste),
            "",
            "industry mismatch hides the pack"
        );
    }

    #[test]
    fn search_ranks_name_and_description_hits_first() {
        let kb = kb_from(&[
            ("a.md", PACK_A),
            (
                "b.md",
                "---\nname: pricing-notes\ndescription: Notes on price anchoring.\n---\nMentions checkout once in the body.",
            ),
            (
                "c.md",
                "---\nname: unrelated\ndescription: Something else\n---\nnothing",
            ),
        ]);
        let hits = kb.search("checkout friction forms", 5);
        assert_eq!(hits[0].id, "checkout-friction");
        assert!(hits.iter().all(|h| h.id != "unrelated"));
        assert!(kb.search("segments", 3).is_empty());
        assert!(
            !kb.search("coupon fields", 3).is_empty(),
            "body terms are searchable"
        );
        // light stemming
        assert_eq!(kb.search("coupons", 1)[0].id, "checkout-friction");
    }

    #[test]
    fn sections_are_extracted_by_heading() {
        let (p, _) = Pack::from_markdown(PACK_A, "x", "s").unwrap();
        assert_eq!(p.headings().len(), 2);
        let s = p.section("coupons").unwrap();
        assert!(
            s.starts_with("## Coupons")
                && s.contains("promo hunters")
                && !s.contains("Address forms")
        );
        assert!(p.section("missing").is_none());
        // fenced '#' lines are not headings
        let (q, _) = Pack::from_markdown("# T\n```\n# not a heading\n```\n", "q", "s").unwrap();
        assert_eq!(q.headings().len(), 1);
    }

    fn test_ctx() -> ToolCtx {
        use discovery_core::blackboard::Blackboard;
        use discovery_core::event::EventBus;
        use discovery_core::run::{RunContext, RunPaths};
        use discovery_core::target::TargetContext;
        let events = EventBus::new(16);
        ToolCtx {
            run: RunContext {
                run_id: "t".into(),
                paths: RunPaths::new(std::env::temp_dir().join("discovery-profile-test")),
                target: TargetContext::from_input("example.com"),
                profile: "test".into(),
                events: events.clone(),
                blackboard: Arc::new(Blackboard::new(events)),
                cancel: tokio_util::sync::CancellationToken::new(),
                settings: Arc::new(json!({})),
            },
            agent_id: "a".into(),
            phase: Phase::Taste,
        }
    }

    #[tokio::test]
    async fn tools_search_and_read() {
        let kb = Arc::new(kb_from(&[
            ("a.md", PACK_A),
            (
                "sk/SKILL.md",
                "---\nname: sk\ndescription: skill\n---\n# Sk\nbody",
            ),
            ("sk/ref.md", "# Ref\nref text"),
        ]));
        let tools = knowledge_tools(kb);
        let names: Vec<String> = tools.iter().map(|t| t.spec().name).collect();
        assert_eq!(names, vec!["knowledge_search", "knowledge_read"]);
        assert!(
            tools
                .iter()
                .all(|t| t.spec().read_only && t.spec().category == "knowledge")
        );
        let ctx = test_ctx();
        let out = tools[0]
            .call(&ctx, json!({"query": "checkout forms"}))
            .await
            .unwrap();
        assert!(out.text_content().contains("checkout-friction"));
        let out = tools[1]
            .call(
                &ctx,
                json!({"id": "checkout-friction", "section": "Coupons"}),
            )
            .await
            .unwrap();
        assert!(out.text_content().contains("promo hunters"));
        let out = tools[1]
            .call(&ctx, json!({"id": "sk", "file": "ref.md"}))
            .await
            .unwrap();
        assert!(out.text_content().contains("ref text"));
        let err = tools[1]
            .call(&ctx, json!({"id": "chekout-friction"}))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("unknown knowledge pack"));
        let err = tools[1]
            .call(&ctx, json!({"id": "checkout-friction", "bogus": 1}))
            .await;
        assert!(err.is_ok(), "unknown fields are ignored");
    }
}
