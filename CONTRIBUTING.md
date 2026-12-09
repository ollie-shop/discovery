# Contributing

Thanks for helping make experience discovery better for everyone.

Please read the [AI policy](AI_POLICY.md) and the [code of conduct](CODE_OF_CONDUCT.md). Report
security problems privately, as described in [SECURITY.md](SECURITY.md).

## How to contribute

1. **Search first**: the [issues](https://github.com/ollie-shop/discovery/issues) and
   [discussions](https://github.com/ollie-shop/discovery/discussions).
2. **Open an issue or a discussion:**
   - **A bug:** open an issue with the bug form. Reproduce it yourself first.
   - **A new profile or knowledge pack:** open an issue with the profile form.
   - **Anything else, such as an idea, a feature or a question:** start a
     [discussion](https://github.com/ollie-shop/discovery/discussions). Maintainers turn
     accepted ideas into issues.
3. **Wait for `accepted`.** A maintainer labels the issue `accepted`, or assigns it to you,
   once the change is wanted. This saves you from writing code we can't merge. Ideas are
   weighed against [docs/product.md](docs/product.md); its last section lists the changes that
   need a product decision first.
4. **Open a pull request that links the issue**, with `Closes #<number>` in the description.
   Every pull request links an issue, including small fixes; for a typo, a one-line issue is
   enough. A check labels pull requests without one `needs-issue`.

Maintainers and collaborators follow the same flow, but don't need the `accepted` label.

## Pull requests

- Fill in every section of the template, including **AI assistance**. Write the description
  yourself, briefly. Pull requests are squash-merged, so the title and description become the
  commit on `main`: use a [conventional](https://www.conventionalcommits.org) title such as
  `fix(browser): …` or `docs: …`. The `PR title` check enforces it, because the changelog is
  built from these titles: `feat`, `fix` and `perf` appear in it, and a `!` after the type
  (`feat!: …`) marks a breaking change.
- **`Closes` or `Refs`:** use `Closes #N` when merging should close the issue. Issues labelled
  `pre-release` go through an acceptance check after merge (someone other than the author
  checks the issue's "Done when" list on a real run), so link those with `Refs #N` instead.
- Keep pull requests to one issue. Commits inside the branch can be as small as you like.
- Dependabot and release bots are exempt from the issue rule.
- **Review:** two AI reviewers read each pull request when it opens and again when new commits
  are pushed. They comment on the lines they flag and approve the latest commit when nothing is
  left to fix. Neither resolves its own threads.
  [Greptile](https://www.greptile.com) follows `.greptile/` and `AGENTS.md`; ask it for another
  pass with a comment saying `@greptileai review`.
  [open-code-review](https://github.com/alibaba/open-code-review) follows `REVIEW.md` and
  `.opencodereview/rule.json`, and runs on pull requests from branches in this repository, not
  from forks. It approves once none of its comments above low severity is still open, not
  counting those whose lines changed; if you resolve the last one without pushing, re-run its
  `open-code-review` check to get the approval. Fix what they get right, reply when they're
  wrong, and resolve the thread either way. Their comments and approvals are advice. Once every
  check passes, each reviewer that reads the pull request has approved its latest commit, and no
  thread a person opened is still open, a workflow labels the pull request `ready-for-review`,
  and a maintainer, assigned automatically, does the review that counts.
- **Conflicts:** a pull request that conflicts with `main` is labelled `has-conflicts`. Merge or
  rebase `main` into your branch; the label comes off on its own.

## Ways to contribute

- **Profiles:** a platform (VTEX, Shopify, Salesforce Commerce, WooCommerce…), an analytics
  source (GA4, Amplitude, Mixpanel…) or an industry (SaaS, travel, marketplaces). Start with
  `discovery profiles new <name>` and read [docs/profiles.md](docs/profiles.md).
- **Knowledge packs:** methodology, heuristics, scenario matrices, copy guides. Markdown with
  frontmatter; see [knowledge/README.md](crates/discovery-profile/knowledge/README.md). Keep them actionable for an agent:
  rules, checklists, formulas with units, worked (fictional) examples.
- **Data sources:** adapters into the [canonical data model](docs/data-model.md).
- **Harness:** engine, tools, TUI, providers. Read [docs/architecture.md](docs/architecture.md)
  and the [ADRs](docs/adr) first.

Issues labelled `good first issue` are for people learning the codebase; please don't solve
them mostly with AI.

## Ground rules

- `main` is protected: open a pull request from a branch. The CI check must pass to merge.
- `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings` and
  `cargo test --workspace` must pass.
- `discovery-core` is the shared contract: changing a public type is a breaking change for
  every crate and for `report.json` consumers. Bump `SCHEMA_VERSION` and add an ADR.
- Never commit secrets, real customer data, PII or proprietary merchant information. Use the
  synthetic generator (`discovery data synth`) and fictional examples.
- New behavior needs a test. Check agent-facing changes with an offline run (`-m mock/demo`)
  and, if possible, one real-model run. Paste real output; never describe a run you didn't do.

## Development quick start

```bash
cargo build
cargo run -- doctor
python3 -m http.server 8765 -d examples/demo-shop &
cargo run -- -t http://localhost:8765 -p commerce --data examples/datasets/demo-shop -m mock/demo
DISCOVERY_BROWSER_TESTS=1 cargo test -p discovery-ai-browser --test e2e_demo_shop -- --ignored
```

The default build compiles DuckDB from C++ source (a few minutes, once). For faster builds,
link DuckDB's prebuilt library instead, as CI does:
`DUCKDB_DOWNLOAD_LIB=1 cargo test --workspace --no-default-features`.

Changed the TUI? Re-record the README GIF with `sh docs/demo/record.sh` (needs
[vhs](https://github.com/charmbracelet/vhs) and ffmpeg). It replays a committed run, so no model
or browser is needed.

## License

By contributing you agree that your contributions are licensed under the Apache-2.0 license.
