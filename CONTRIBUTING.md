# Contributing

Thanks for helping make experience discovery better for everyone.

## Ways to contribute

- **Profiles** — a platform (VTEX, Shopify, Salesforce Commerce, WooCommerce…), an analytics source
  (GA4, Amplitude, Mixpanel…) or an industry (SaaS, travel, marketplaces). Start with
  `discovery profiles new <name>` and read [docs/profiles.md](docs/profiles.md).
- **Knowledge packs** — methodology, heuristics, scenario matrices, copy guides. Markdown with
  frontmatter; see [knowledge/README.md](knowledge/README.md). Keep them actionable for an agent:
  rules, checklists, formulas with units, worked (fictional) examples.
- **Data sources** — adapters into the [canonical data model](docs/data-model.md).
- **Harness** — engine, tools, TUI, providers. Read [docs/architecture.md](docs/architecture.md)
  and the [ADRs](docs/adr) first.

## Ground rules

- `main` is protected: open a pull request from a branch. The CI check must pass to merge.
  Pull requests are squash-merged, so the PR title and description become the commit on `main`.
- `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings` and
  `cargo test --workspace` must pass.
- `discovery-core` is the shared contract: changing a public type is a breaking change for
  every crate and for `report.json` consumers — bump `SCHEMA_VERSION` and add an ADR.
- Never commit secrets, real customer data, PII or proprietary merchant information — use the
  synthetic generator (`discovery data synth`) and fictional examples.
- New behavior needs a test; agent-facing changes should be checked with an offline run
  (`-m mock/demo`) and, if possible, one real-model run.

## Development quick start

```bash
cargo build
cargo run -- doctor
python3 -m http.server 8765 -d examples/demo-shop &
cargo run -- -t http://localhost:8765 -p files --data examples/datasets/demo-shop -m mock/demo
DISCOVERY_BROWSER_TESTS=1 cargo test -p discovery-browser --test e2e_demo_shop -- --ignored
```

The default build compiles DuckDB from C++ source (a few minutes, once). For faster builds,
link DuckDB's prebuilt library instead, as CI does:
`DUCKDB_DOWNLOAD_LIB=1 cargo test --workspace --no-default-features`.

Changed the TUI? Re-record the README GIF with `sh docs/demo/record.sh` (needs
[vhs](https://github.com/charmbracelet/vhs) and ffmpeg). It replays a committed run, so no model
or browser is needed.

By contributing you agree that your contributions are licensed under the Apache-2.0 license.
