//! A tiny read-only "virtual tree" so profiles and knowledge packs load the same way from
//! disk and from the directories embedded in the binary (`include_dir!`).

use std::path::{Component, Path, PathBuf};

use include_dir::{Dir, DirEntry};

/// `profiles/` of the repository, embedded at compile time. `build.rs` picks the path: the
/// crate's own `profiles` (a symlink in the repository, a real copy in the published crate), or
/// the top-level directory when the checkout has no symlinks.
#[cfg(not(builtin_from_workspace))]
pub(crate) static PROFILES: Dir<'static> =
    include_dir::include_dir!("$CARGO_MANIFEST_DIR/profiles");
#[cfg(builtin_from_workspace)]
pub(crate) static PROFILES: Dir<'static> =
    include_dir::include_dir!("$CARGO_MANIFEST_DIR/../../profiles");
/// `knowledge/` of the repository, embedded at compile time (same rules as [`PROFILES`]).
#[cfg(not(builtin_from_workspace))]
pub(crate) static KNOWLEDGE: Dir<'static> =
    include_dir::include_dir!("$CARGO_MANIFEST_DIR/knowledge");
#[cfg(builtin_from_workspace)]
pub(crate) static KNOWLEDGE: Dir<'static> =
    include_dir::include_dir!("$CARGO_MANIFEST_DIR/../../knowledge");

#[derive(Clone)]
pub(crate) enum Tree {
    Disk(PathBuf),
    /// `label` is used in diagnostics, e.g. `builtin:profiles/vtex`.
    Embedded {
        dir: &'static Dir<'static>,
        label: String,
    },
}

impl std::fmt::Debug for Tree {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Tree::Disk(p) => write!(f, "Tree::Disk({})", p.display()),
            Tree::Embedded { label, .. } => write!(f, "Tree::Embedded({label})"),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Child {
    pub name: String,
    pub is_dir: bool,
}

fn normalize(rel: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for c in Path::new(rel).components() {
        match c {
            Component::CurDir => {}
            Component::Normal(s) => out.push(s),
            // Embedded trees never escape; disk trees handle `..` natively (see `disk_path`).
            _ => return None,
        }
    }
    Some(out)
}

impl Tree {
    fn disk_path(root: &Path, rel: &str) -> PathBuf {
        if rel.is_empty() || rel == "." {
            root.to_path_buf()
        } else {
            root.join(rel)
        }
    }

    fn emb_dir(d: &'static Dir<'static>, rel: &str) -> Option<&'static Dir<'static>> {
        let rel = normalize(rel)?;
        if rel.as_os_str().is_empty() {
            Some(d)
        } else {
            d.get_dir(d.path().join(rel))
        }
    }

    fn emb_file(
        d: &'static Dir<'static>,
        rel: &str,
    ) -> Option<&'static include_dir::File<'static>> {
        let rel = normalize(rel)?;
        d.get_file(d.path().join(rel))
    }

    pub fn read(&self, rel: &str) -> Option<String> {
        match self {
            Tree::Disk(root) => std::fs::read_to_string(Self::disk_path(root, rel)).ok(),
            Tree::Embedded { dir: d, .. } => Self::emb_file(d, rel)
                .and_then(|f| f.contents_utf8())
                .map(str::to_string),
        }
    }

    pub fn is_file(&self, rel: &str) -> bool {
        match self {
            Tree::Disk(root) => Self::disk_path(root, rel).is_file(),
            Tree::Embedded { dir: d, .. } => Self::emb_file(d, rel).is_some(),
        }
    }

    pub fn is_dir(&self, rel: &str) -> bool {
        match self {
            Tree::Disk(root) => Self::disk_path(root, rel).is_dir(),
            Tree::Embedded { dir: d, .. } => Self::emb_dir(d, rel).is_some(),
        }
    }

    /// Direct children, sorted by name; hidden entries are skipped.
    pub fn children(&self, rel: &str) -> Vec<Child> {
        let mut out: Vec<Child> = match self {
            Tree::Disk(root) => match std::fs::read_dir(Self::disk_path(root, rel)) {
                Ok(rd) => rd
                    .filter_map(Result::ok)
                    .map(|e| Child {
                        name: e.file_name().to_string_lossy().into_owned(),
                        is_dir: e.path().is_dir(),
                    })
                    .collect(),
                Err(_) => vec![],
            },
            Tree::Embedded { dir: d, .. } => match Self::emb_dir(d, rel) {
                Some(dir) => dir
                    .entries()
                    .iter()
                    .map(|e| Child {
                        name: e
                            .path()
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        is_dir: matches!(e, DirEntry::Dir(_)),
                    })
                    .collect(),
                None => vec![],
            },
        };
        out.retain(|c| !c.name.starts_with('.'));
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    /// All files below `rel` (recursive, sorted, hidden skipped) as paths relative to the tree root.
    pub fn walk_files(&self, rel: &str) -> Vec<String> {
        let mut out = vec![];
        let base = join_rel("", rel);
        self.walk_into(&base, &mut out);
        out
    }

    fn walk_into(&self, rel: &str, out: &mut Vec<String>) {
        for c in self.children(rel) {
            let p = join_rel(rel, &c.name);
            if c.is_dir {
                self.walk_into(&p, out);
            } else {
                out.push(p);
            }
        }
    }

    /// Human readable location for diagnostics, e.g. `/home/me/profiles/acme/knowledge/a.md`
    /// or `builtin:profiles/vtex/knowledge/a.md`.
    pub fn describe(&self, rel: &str) -> String {
        match self {
            Tree::Disk(root) => Self::disk_path(root, rel).display().to_string(),
            Tree::Embedded { label, .. } => {
                if rel.is_empty() {
                    label.clone()
                } else {
                    format!("{label}/{rel}")
                }
            }
        }
    }

    /// The embedded `knowledge/` tree.
    pub fn builtin_knowledge() -> Tree {
        Tree::Embedded {
            dir: &KNOWLEDGE,
            label: "builtin:knowledge".into(),
        }
    }

    /// An embedded profile directory by name.
    pub fn builtin_profile(name: &str) -> Option<Tree> {
        if name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') {
            return None;
        }
        let dir = PROFILES.get_dir(name)?;
        Some(Tree::Embedded {
            dir,
            label: format!("builtin:profiles/{name}"),
        })
    }
}

/// Join two relative tree paths with `/` (no leading slash).
pub(crate) fn join_rel(a: &str, b: &str) -> String {
    let a = a.trim_matches('/');
    let b = b.trim_start_matches("./").trim_matches('/');
    match (a.is_empty() || a == ".", b.is_empty() || b == ".") {
        (true, true) => String::new(),
        (true, false) => b.to_string(),
        (false, true) => a.to_string(),
        (false, false) => format!("{a}/{b}"),
    }
}
