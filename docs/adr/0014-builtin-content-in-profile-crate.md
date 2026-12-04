# 0014 — The built-in profiles and knowledge packs live in the profile crate

**Status.** Accepted (2026-12-04). Supersedes ADR 0013's note on symlinks.

**Context.** `discovery-ai-profile` embeds the open profiles and knowledge packs in the binary
(`include_dir!`), so they are part of what each release ships. ADR 0013 kept them at the top
level (`profiles/`, `knowledge/`) and reached them through symlinks inside the crate. release-plz
decides which crates changed from the commits under each crate's directory, and Git records a
symlink as a link: an edit to a pack or a profile touched no crate. After #80, a feature that
only added packs, the release PR job found every crate "already up to date" and opened no
release PR (#84). The symlinks also broke links on GitHub, which shows a symlinked folder as a
one-line file, and needed a `build.rs` fallback for checkouts without symlinks.

**Decision.** `profiles/` and `knowledge/` move into `crates/discovery-profile/` as real
folders, with no symlinks. `build.rs` and `include_dir!` read only the crate's own folders.

**Consequences.**
- A change to a pack or a profile is a change to `discovery-ai-profile`, so release-plz
  releases it like any other change.
- Contributors edit `crates/discovery-profile/{profiles,knowledge}`; docs, Greptile scopes and
  tests point there. The top level no longer shows them.
- From the repository root, `-p <name>` resolves to the embedded copy instead of
  `./profiles/<name>`. `cargo run` rebuilds when they change, so edits still take effect.

**Alternatives.**
- Keep the top-level folders and make release-plz see them: we found no option to count paths
  outside a crate's directory.
- Real folders in the crate plus top-level symlinks for convenience: GitHub can't browse or link
  through them, so contributors would meet two paths, one of them broken on the web.
