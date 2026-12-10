//! Unpacking `.tar.gz` archives without letting an entry land outside the target folder.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use tar::EntryType;

use super::RuntimeError;

/// `path` as a plain relative path (only normal components; `.` dropped), or `None` when it is
/// absolute, has a drive prefix or climbs with `..`.
pub(crate) fn safe_relative(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// Resolve a symlink at `entry` (relative to the archive root) pointing to `target`, lexically.
/// Returns the paths the resolution passes through on the way (each prefix that more
/// components follow), or `None` when the target is absolute or climbs above the root.
///
/// Lexical resolution is only sound when none of those paths is itself a symlink: the caller
/// checks that against the links unpacked before, and refuses a later link at any of them.
pub(crate) fn link_walk(entry: &Path, target: &Path) -> Option<Vec<PathBuf>> {
    if target.is_absolute() || target.has_root() {
        return None;
    }
    let mut at: PathBuf = entry
        .parent()
        .map(|p| {
            p.components()
                .filter(|c| matches!(c, Component::Normal(_)))
                .collect()
        })
        .unwrap_or_default();
    let parts: Vec<Component<'_>> = target.components().collect();
    let mut passed = vec![];
    for (i, c) in parts.iter().enumerate() {
        match c {
            Component::Normal(n) => {
                at.push(n);
                if i + 1 < parts.len() {
                    passed.push(at.clone());
                }
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if !at.pop() {
                    return None;
                }
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(passed)
}

/// Whether a symlink at `entry` pointing to `target` stays inside the root, ignoring other
/// links (see [`link_walk`]).
#[cfg(test)]
pub(crate) fn link_stays_inside(entry: &Path, target: &Path) -> bool {
    link_walk(entry, target).is_some()
}

/// Unpack `archive` (gzip-compressed tar) into `dest`, which must exist. Refuses absolute paths,
/// `..`, symlinks pointing outside `dest` or resolving through another symlink, entries
/// written through a symlink, hard links and
/// special files. On error `dest` may hold part of the archive: the caller extracts into a
/// staging folder and discards it.
pub(crate) fn extract_tar_gz(archive: &Path, dest: &Path) -> Result<(), RuntimeError> {
    let bad = |what: String| RuntimeError::Archive(format!("{}: {what}", archive.display()));
    let file = std::fs::File::open(archive).map_err(|e| RuntimeError::io(archive, e))?;
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
    tar.set_overwrite(false);
    let mut links: HashSet<PathBuf> = HashSet::new();
    // Paths some link target resolves through: none of them may become a link later.
    let mut passed: HashSet<PathBuf> = HashSet::new();
    let entries = tar.entries().map_err(|e| bad(e.to_string()))?;
    for entry in entries {
        let mut entry = entry.map_err(|e| bad(e.to_string()))?;
        let raw = entry.path().map_err(|e| bad(e.to_string()))?.into_owned();
        let Some(rel) = safe_relative(&raw) else {
            return Err(bad(format!("entry `{}` escapes the folder", raw.display())));
        };
        if rel.ancestors().any(|a| links.contains(a)) {
            return Err(bad(format!(
                "entry `{}` goes through a symlink",
                raw.display()
            )));
        }
        match entry.header().entry_type() {
            EntryType::Regular | EntryType::Continuous | EntryType::Directory => {}
            EntryType::Symlink => {
                let target = entry
                    .link_name()
                    .map_err(|e| bad(e.to_string()))?
                    .ok_or_else(|| bad(format!("symlink `{}` has no target", raw.display())))?;
                let Some(walk) = link_walk(&rel, &target) else {
                    return Err(bad(format!(
                        "symlink `{}` points outside the folder (`{}`)",
                        raw.display(),
                        target.display()
                    )));
                };
                if walk.iter().any(|p| links.contains(p)) || passed.contains(&rel) {
                    return Err(bad(format!(
                        "symlink `{}` resolves through another symlink (`{}`)",
                        raw.display(),
                        target.display()
                    )));
                }
                passed.extend(walk);
                links.insert(rel.clone());
            }
            other => {
                return Err(bad(format!(
                    "entry `{}` has unsupported type {other:?}",
                    raw.display()
                )));
            }
        }
        let unpacked = entry.unpack_in(dest).map_err(|e| bad(e.to_string()))?;
        if !unpacked {
            return Err(bad(format!("entry `{}` was refused", raw.display())));
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Build a `.tar.gz` in memory. Entries: (path, kind) where kind is `File(bytes)`,
    /// `Dir` or `Link(target)`. Paths are written raw, so tests can plant `..` or `/abs`.
    pub(crate) enum Item<'a> {
        File(&'a [u8]),
        Dir,
        Link(&'a str),
    }

    pub(crate) fn tar_gz(items: &[(&str, Item<'_>)]) -> Vec<u8> {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut b = tar::Builder::new(gz);
        for (path, item) in items {
            let mut h = tar::Header::new_gnu();
            // Write the name bytes directly: `set_path` refuses `..`, which tests need.
            let name = path.as_bytes();
            {
                let gnu = h.as_gnu_mut().expect("gnu header");
                gnu.name[..name.len()].copy_from_slice(name);
            }
            match item {
                Item::File(data) => {
                    h.set_entry_type(EntryType::Regular);
                    h.set_size(data.len() as u64);
                    h.set_mode(0o755);
                    h.set_cksum();
                    b.append(&h, *data).unwrap();
                }
                Item::Dir => {
                    h.set_entry_type(EntryType::Directory);
                    h.set_size(0);
                    h.set_mode(0o755);
                    h.set_cksum();
                    b.append(&h, std::io::empty()).unwrap();
                }
                Item::Link(target) => {
                    h.set_entry_type(EntryType::Symlink);
                    h.set_size(0);
                    h.set_mode(0o777);
                    {
                        let gnu = h.as_gnu_mut().expect("gnu header");
                        gnu.linkname[..target.len()].copy_from_slice(target.as_bytes());
                    }
                    h.set_cksum();
                    b.append(&h, std::io::empty()).unwrap();
                }
            }
        }
        b.into_inner().unwrap().finish().unwrap()
    }

    fn extract(items: &[(&str, Item<'_>)]) -> (tempfile::TempDir, Result<(), RuntimeError>) {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("a.tar.gz");
        std::fs::write(&archive, tar_gz(items)).unwrap();
        let dest = dir.path().join("out");
        std::fs::create_dir(&dest).unwrap();
        let r = extract_tar_gz(&archive, &dest);
        (dir, r)
    }

    #[test]
    fn relative_paths_and_link_targets() {
        assert_eq!(
            safe_relative(Path::new("./pkg/lib/x.js")),
            Some(PathBuf::from("pkg/lib/x.js"))
        );
        assert!(safe_relative(Path::new("../x")).is_none());
        assert!(safe_relative(Path::new("pkg/../../x")).is_none());
        assert!(safe_relative(Path::new("/etc/passwd")).is_none());
        assert!(safe_relative(Path::new(".")).is_none());
        let npm = Path::new("node/bin/npm");
        assert!(link_stays_inside(
            npm,
            Path::new("../lib/node_modules/npm/bin/npm-cli.js")
        ));
        assert!(link_stays_inside(npm, Path::new("../../x")));
        assert!(!link_stays_inside(npm, Path::new("../../../x")));
        assert!(!link_stays_inside(npm, Path::new("/usr/bin/node")));
    }

    #[test]
    fn extracts_files_dirs_and_inner_links() {
        let (dir, r) = extract(&[
            ("node/", Item::Dir),
            ("node/bin/", Item::Dir),
            ("node/lib/cli.js", Item::File(b"console.log(1)")),
            ("node/bin/node", Item::File(b"#!bin")),
            ("node/bin/npm", Item::Link("../lib/cli.js")),
        ]);
        r.unwrap();
        let out = dir.path().join("out/node");
        assert_eq!(
            std::fs::read(out.join("bin/npm")).unwrap(),
            b"console.log(1)"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(out.join("bin/node"))
                .unwrap()
                .permissions()
                .mode();
            assert!(mode & 0o111 != 0, "executable bit kept: {mode:o}");
        }
    }

    #[test]
    fn refuses_entries_that_escape() {
        for (items, why) in [
            (vec![("../evil", Item::File(b"x"))], "escapes"),
            (vec![("/tmp/evil", Item::File(b"x"))], "escapes"),
            (vec![("a/../../evil", Item::File(b"x"))], "escapes"),
            (vec![("a/link", Item::Link("../../etc"))], "points outside"),
            (vec![("a/link", Item::Link("/etc"))], "points outside"),
            (
                vec![
                    ("a/link", Item::Link(".")),
                    ("a/link/evil", Item::File(b"x")),
                ],
                "through a symlink",
            ),
            // The target goes through an earlier link: lexically `a/b`, on disk above the root.
            (
                vec![
                    ("a/b/l1", Item::Link("../..")),
                    ("x/l2", Item::Link("../a/b/l1/..")),
                ],
                "through another symlink",
            ),
            // The same, with the link the target goes through unpacked second.
            (
                vec![
                    ("x/l2", Item::Link("../a/b/l1/..")),
                    ("a/b/l1", Item::Link("../..")),
                ],
                "through another symlink",
            ),
        ] {
            let (dir, r) = extract(&items);
            let err = r.expect_err(why).to_string();
            assert!(err.contains(why), "{why}: {err}");
            assert!(!dir.path().join("evil").exists());
            assert!(!dir.path().parent().unwrap().join("evil").exists());
        }
    }
}
