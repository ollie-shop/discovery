# 0013 — Crate names: `discovery-ai`

**Status.** Accepted (2026-12-02). The note on symlinks is superseded by ADR 0014.

**Context.** The binary is `discovery`, but the `discovery` crate on crates.io is an unrelated
DNS/VLAN service-discovery library. `cargo install` needs every crate the CLI depends on to be
published too, so all nine workspace crates need names on crates.io. By crates.io convention,
`X-cli` is the command-line tool for crate `X`, so `discovery-cli`, `discovery-core` and the
rest would read as parts of that library.

**Decision.**
- The CLI crate is `discovery-ai`: `cargo install discovery-ai` installs the `discovery`
  binary. The libraries are `discovery-ai-core`, `-llm`, `-integrations`, `-data`, `-browser`,
  `-profile`, `-agent` and `-tui`. It matches the product page (`homepage`).
- Library names stay `discovery_core` and so on (`[lib] name`), and the workspace dependency
  keys keep the short names (`package = "discovery-ai-…"`), so no code changes. Directories
  keep their short names too.
- The built-in `profiles/` and `knowledge/` stay at the top level, where contributors find
  them. `discovery-profile` embeds them through symlinks inside the crate, which
  `cargo package` follows; a checkout without symlinks falls back to the top-level paths
  (`build.rs`).
- CI runs `cargo publish --workspace --dry-run` so packaging can't regress.
- Nothing is published before the repository is public: publishing uploads the source.

**Consequences.** `-p` selections use the new names (`cargo test -p discovery-ai-data`).
Renaming a published crate later is costly (a new name plus a deprecation notice), so these
names are meant to last.
