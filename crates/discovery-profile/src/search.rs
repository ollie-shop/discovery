//! Where profiles are found: explicit path → `./profiles/<name>` → `$DISCOVERY_PROFILE_PATH`
//! → `~/.config/discovery/profiles/<name>` → builtins embedded in the binary.

use std::path::{Path, PathBuf};

use anyhow::bail;
use serde::{Deserialize, Serialize};

use crate::fsx::{PROFILES, Tree};
use crate::manifest::ProfileManifest;

/// Locations searched when a profile is referenced by name.
#[derive(Debug, Clone)]
pub struct ProfileSearch {
    /// `./profiles` (repo-local profiles).
    pub local_dir: Option<PathBuf>,
    /// Entries of `$DISCOVERY_PROFILE_PATH` (colon-separated).
    pub env_paths: Vec<PathBuf>,
    /// `~/.config/discovery/profiles`.
    pub config_dir: Option<PathBuf>,
    /// Fall back to the profiles embedded in the binary.
    pub builtin: bool,
}

impl Default for ProfileSearch {
    /// Hermetic: builtins only (no filesystem lookups by name).
    fn default() -> Self {
        Self::builtin_only()
    }
}

impl ProfileSearch {
    pub fn builtin_only() -> Self {
        ProfileSearch {
            local_dir: None,
            env_paths: vec![],
            config_dir: None,
            builtin: true,
        }
    }

    /// The standard search order, from the process environment and current directory.
    pub fn from_env() -> Self {
        let local_dir = std::env::current_dir().ok().map(|d| d.join("profiles"));
        let env_paths = std::env::var_os("DISCOVERY_PROFILE_PATH")
            .map(|v| {
                std::env::split_paths(&v)
                    .filter(|p| !p.as_os_str().is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let config_base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| directories::BaseDirs::new().map(|b| b.home_dir().join(".config")));
        ProfileSearch {
            local_dir,
            env_paths,
            config_dir: config_base.map(|b| b.join("discovery").join("profiles")),
            builtin: true,
        }
    }

    pub fn with_local_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.local_dir = Some(dir.into());
        self
    }

    pub fn with_env_paths(mut self, dirs: Vec<PathBuf>) -> Self {
        self.env_paths = dirs;
        self
    }

    pub fn with_config_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.config_dir = Some(dir.into());
        self
    }

    fn named_dirs(&self) -> Vec<(Origin, PathBuf)> {
        let mut v = vec![];
        if let Some(d) = &self.local_dir {
            v.push((Origin::Local, d.clone()));
        }
        for p in &self.env_paths {
            v.push((Origin::EnvPath, p.clone()));
        }
        if let Some(d) = &self.config_dir {
            v.push((Origin::UserConfig, d.clone()));
        }
        v
    }

    /// Find a profile by name or path. `from` is the profile that references it through
    /// `extends` (its sibling directories are searched first and relative paths resolve
    /// against its root).
    pub(crate) fn locate(&self, spec: &str, from: Option<&Located>) -> anyhow::Result<Located> {
        let spec = spec.trim();
        if spec.is_empty() {
            bail!("empty profile name");
        }
        let pathlike = spec.starts_with('.')
            || spec.starts_with('~')
            || spec.contains('/')
            || spec.contains('\\')
            || Path::new(spec).is_absolute();
        let from_disk = from.filter(|f| !f.builtin);
        if pathlike {
            let p = expand_tilde(spec);
            let p = if p.is_relative() {
                match from_disk {
                    Some(f) => f.root.join(p),
                    None => std::env::current_dir().unwrap_or_default().join(p),
                }
            } else {
                p
            };
            return match disk_located(&p) {
                Some(l) => Ok(l),
                None => bail!(
                    "profile path `{spec}` not found (expected {}/profile.toml)",
                    p.display()
                ),
            };
        }
        let mut tried: Vec<String> = vec![];
        match from_disk {
            Some(f) => {
                if let Some(parent) = f.root.parent() {
                    let cand = parent.join(spec);
                    tried.push(cand.display().to_string());
                    if let Some(l) = disk_located(&cand) {
                        return Ok(l);
                    }
                }
            }
            None if from.is_none() => {
                // a directory named like the profile in the current directory
                let cand = Path::new(spec).to_path_buf();
                if cand.join("profile.toml").is_file()
                    && let Some(l) = disk_located(&cand)
                {
                    return Ok(l);
                }
            }
            None => {}
        }
        for (_, dir) in self.named_dirs() {
            let cand = dir.join(spec);
            tried.push(cand.display().to_string());
            if let Some(l) = disk_located(&cand) {
                return Ok(l);
            }
        }
        if self.builtin
            && let Some(l) = builtin_located(spec)
        {
            return Ok(l);
        }
        let builtins = builtin_profiles().join(", ");
        bail!(
            "profile `{spec}` not found. Searched: {}{}builtin profiles: [{builtins}]",
            tried.join(", "),
            if tried.is_empty() { "" } else { "; " }
        )
    }
}

/// A profile directory that has been found (on disk or embedded).
#[derive(Debug, Clone)]
pub(crate) struct Located {
    pub name: String,
    pub tree: Tree,
    /// Real directory for disk profiles; `builtin:profiles/<name>` for embedded ones.
    pub root: PathBuf,
    pub builtin: bool,
    /// Identity used for cycle / duplicate detection.
    pub key: String,
}

fn expand_tilde(s: &str) -> PathBuf {
    if let Some(rest) = s.strip_prefix("~/")
        && let Some(b) = directories::BaseDirs::new()
    {
        return b.home_dir().join(rest);
    }
    PathBuf::from(s)
}

pub(crate) fn disk_located(path: &Path) -> Option<Located> {
    // Absolute first: the parent of a bare `profile.toml` is empty.
    let path = &std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let root = if path.is_file()
        && path
            .file_name()
            .map(|n| n == "profile.toml")
            .unwrap_or(false)
    {
        path.parent()?.to_path_buf()
    } else if path.join("profile.toml").is_file() {
        path.to_path_buf()
    } else {
        return None;
    };
    let root = std::fs::canonicalize(&root).unwrap_or(root);
    let name = root.file_name()?.to_string_lossy().into_owned();
    Some(Located {
        name,
        key: root.display().to_string(),
        tree: Tree::Disk(root.clone()),
        root,
        builtin: false,
    })
}

fn builtin_located(name: &str) -> Option<Located> {
    let tree = Tree::builtin_profile(name)?;
    if !tree.is_file("profile.toml") {
        return None;
    }
    let root = PathBuf::from(format!("builtin:profiles/{name}"));
    Some(Located {
        name: name.to_string(),
        key: root.display().to_string(),
        tree,
        root,
        builtin: true,
    })
}

/// Names of the profiles embedded in the binary (directories of this crate's `profiles/`).
pub fn builtin_profiles() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = PROFILES
        .dirs()
        .filter(|d| d.get_file(d.path().join("profile.toml")).is_some())
        .filter_map(|d| d.path().file_name().and_then(|n| n.to_str()))
        .collect();
    v.sort_unstable();
    v
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Local,
    EnvPath,
    UserConfig,
    Builtin,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileInfo {
    pub name: String,
    pub description: String,
    pub extends: Vec<String>,
    pub origin: Origin,
    /// Directory (or `builtin:profiles/<name>`).
    pub path: String,
    /// Hidden by an earlier entry of the search order with the same name.
    pub shadowed: bool,
}

/// Every profile visible through `search`, in search order (first one wins by name).
pub fn list_profiles(search: &ProfileSearch) -> Vec<ProfileInfo> {
    let mut out: Vec<ProfileInfo> = vec![];
    let mut push = |name: String, loc: &Located, origin: Origin| {
        let manifest: Option<ProfileManifest> = loc
            .tree
            .read("profile.toml")
            .and_then(|t| toml::from_str(&t).ok());
        let shadowed = out.iter().any(|p| p.name == name);
        out.push(ProfileInfo {
            description: manifest
                .as_ref()
                .and_then(|m| m.profile.description.clone())
                .unwrap_or_else(|| {
                    if manifest.is_some() {
                        String::new()
                    } else {
                        "(invalid profile.toml)".into()
                    }
                }),
            extends: manifest
                .as_ref()
                .map(|m| m.profile.extends.clone())
                .unwrap_or_default(),
            name,
            origin,
            path: loc.root.display().to_string(),
            shadowed,
        });
    };
    for (origin, dir) in search.named_dirs() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut names: Vec<String> = rd
            .filter_map(Result::ok)
            .filter(|e| e.path().is_dir())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| !n.starts_with('.'))
            .collect();
        names.sort();
        for n in names {
            if let Some(loc) = disk_located(&dir.join(&n)) {
                push(n, &loc, origin);
            }
        }
    }
    if search.builtin {
        for n in builtin_profiles() {
            if let Some(loc) = builtin_located(n) {
                push(n.to_string(), &loc, Origin::Builtin);
            }
        }
    }
    out
}
