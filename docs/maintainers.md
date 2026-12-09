# Maintainer notes

How issues and pull requests move, and what to do if spam arrives. Contributors don't need this;
they follow [CONTRIBUTING.md](../CONTRIBUTING.md).

## Maintainers

Maintainers are the [`discovery-maintainers`](https://github.com/orgs/ollie-shop/teams/discovery-maintainers)
team, with the Maintain role on the repository. To add or remove one, change the team.

- **Reviews:** the team is the code owner of everything (`.github/CODEOWNERS`). GitHub assigns one
  member to each pull request, balancing the load, and never the author.
- **Approval:** `main` needs one approval from the team before merging, and new commits dismiss it.
  Maintainers can bypass the rule on a pull request when the other maintainer isn't available
  ("Merge without waiting for requirements to be met"); GitHub records each bypass on the pull
  request. Release and Dependabot pull requests need the approval or the bypass too.
- **Workflows from forks:** every workflow run on a pull request from an outside contributor waits
  until someone with write access clicks "Approve and run". Read the diff first, especially changes
  under `.github/`, `build.rs` or anything that runs at build or test time.

## Labels

| Label | Meaning |
| --- | --- |
| `accepted` | The change is wanted. Outside contributors may open a pull request for it. |
| `needs-issue` | Set by the `issue-link` workflow on pull requests that don't link an accepted issue. |
| `size:XS` … `size:XXL` | Set by the `pr-size` workflow: lines changed, not counting tests, fixtures or generated files (XS under 10, S under 30, M under 100, L under 500, XL under 1,000). Not set on bot pull requests. |
| `needs-product-decision` | Set by the `product-guard` workflow when an issue or pull request may need a product decision ([docs/product.md](product.md)). A maintainer removes it once decided. |
| `ready-for-review` | Set by the `ready-for-review` workflow on open pull requests a maintainer should review now: not a draft, no `needs-issue` or `needs-product-decision`, no conflict with the base branch, every check passed, each AI reviewer that reads it approved the latest commit (Greptile on people's pull requests, open-code-review on those from branches of this repository), and no review thread a person opened is still open; the reviewers' own threads don't count, since their approval covers them. Removed when that stops being true, such as after a new push. Dependabot's pull requests need only their checks and no open thread from a person; other bots' never get it, such as the release pull request. |
| `has-conflicts` | Set by the `ready-for-review` workflow on open pull requests that conflict with their base branch, re-checked after every push to `main`; removed once the author merges or rebases. Not set on bot pull requests, which their bots update. |
| `pre-release` | Must or should land before the public release. Tracked on the release project board. |
| `good first issue` | Small, well-scoped, and meant for people learning the codebase, not for AI. |

## Triage

- **Review queue:** open pull requests labelled `ready-for-review`
  (`is:pr is:open label:ready-for-review`). The label approves nothing; the review that counts is
  still a maintainer's. It follows a push or a review right away, and a resolved thread within
  30 minutes (resolving one starts no workflow); to update it now, run the
  `ready-for-review` workflow from the Actions tab. Its run summary says why each open pull request
  isn't ready.
- **Issues:** check that a bug reproduces, and that a profile or pack proposal fits the project.
  Label it `accepted`, or explain why not and close it.
- **Discussions:** turn ideas worth doing into issues labelled `accepted`, linking back to the
  discussion.
- **Pull requests labelled `needs-issue`:** point the author to an issue, or close the pull
  request. The workflow never closes anything itself.
- **Items labelled `needs-product-decision`:** answer the guard's question in the thread, then
  remove the label, and add `accepted` if the work goes ahead. If the decision changes the
  product, update [docs/product.md](product.md) in the same pull request or a follow-up. The
  guard reads each new issue and pull request with Claude, whoever opens it; to stop it, disable
  the `product-guard` workflow in the Actions tab. A pull request that changes `docs/product.md`
  or the guard shows its verdicts on a sample of past items in its `product-guard` run summary.
- Close contributions that break the [AI policy](../AI_POLICY.md) with a short note linking it.
  There is no need for a detailed review.

## Release board

Pre-release issues live on the organization project board, with the status
**Todo → In Progress → Acceptance → Done**:

- **In Progress:** someone is assigned and working on it.
- **Acceptance:** the pull request is merged. Someone other than the implementer checks the
  issue's "Done when" list on a real run, then moves it to Done.
- **Done:** moving an item here closes the issue.

Pull requests for these issues use `Refs #N`, so merging doesn't skip acceptance.

## Releases

Releases are automated with [release-plz](https://release-plz.dev) and
[cargo-dist](https://axodotdev.github.io/cargo-dist/) (`release-plz.toml`, `dist-workspace.toml`).

1. **Every push to `main`** updates one open release PR (`chore: release v…`, branch
   `release-plz-…`). It bumps the version of all nine crates together and adds a section to the
   root `CHANGELOG.md`, built from the titles of the PRs merged since the last release.
   CI-only or docs-only merges don't open one.
2. **Review the release PR:** it opens as a draft. Check the version, edit the changelog in the
   PR if it needs it, then mark it ready for review. Merging it is the release.
3. **On merge,** release-plz publishes the crates to crates.io and pushes the `v<version>` tag.
4. **The tag starts `release.yml`** (cargo-dist): binaries for macOS (arm64, x86_64), Linux
   (x86_64, arm64) and Windows (x64), the shell and PowerShell installers, checksums, and the
   GitHub release. DuckDB is compiled into each binary, so expect a long build.

The tag and the release PR are created through the `discovery-releaser` GitHub App, so they
trigger the other workflows (the default workflow token can't). Its client ID and private key are
the `RELEASE_APP_CLIENT_ID` variable and the `RELEASE_APP_PRIVATE_KEY` secret. Generate a new key
in the app's settings if one leaks. Publishing runs in the `release` environment, which only
`main` can deploy to. `release.yml` starts on any tag with a version number, so the `tags`
ruleset lets only `discovery-releaser` create, move or delete tags. If the app is ever broken,
an admin can switch the ruleset off to push a tag by hand.

`release.yml` is generated: change `dist-workspace.toml`, then run `dist generate`. Don't edit the
workflow by hand: every run starts by checking that it matches what dist would generate. For the
same reason Dependabot skips it and watches `.github/actions/dist-pins/action.yml` instead, a copy
of the pins in `[dist.github-action-commits]` that no workflow runs. When a Dependabot PR bumps an
action there, the `check` job fails until `dist-workspace.toml` has the same commit: copy it
there, run `dist generate` and push both files to the PR.

### Publishing to crates.io

The crates publish through crates.io [trusted publishing](https://crates.io/docs/trusted-publishing):
each of the nine crates trusts `ollie-shop/discovery`, workflow `release-plz.yml`, environment
`release`, and accepts nothing else ("only trusted publishing" is on). No crates.io token is
stored anywhere.

- **A new crate** can't be published this way the first time. Publish it once with a short-lived
  token (scope `publish-new`, that crate only), then add the trusted publisher and turn on
  "only trusted publishing" in its settings.
- **New crates are rate-limited:** crates.io creates at most five in a row, then one every 10
  minutes, and release-plz doesn't wait. If a release adds several, re-run the failed `release`
  job until it passes; published crates are skipped.

### Before launch

Only release candidates are out (crates.io and GitHub pre-releases). `cargo install discovery-ai`,
Homebrew and GitHub's `releases/latest` URLs skip pre-releases. The README "Install" section
already uses the `releases/latest` links, with an alpha warning that sends people to the newest
rc's install command, and its `cargo install` line takes the newest rc with `--version
'^0.1.0-rc'`. Nothing in it changes per rc.

- [ ] Add the Homebrew tap (`ollie-shop/homebrew-tap`, `installers` and `publish-jobs` in
      `dist-workspace.toml`).
- [x] Write the README "Install" section.
- [ ] Ship `0.1.0` by committing it on `main`, as below.
- [ ] In the README "Install" section, remove the alpha warning, drop `--version` from the
      `cargo install` line, and add Homebrew.

### Release candidates

There's no automation yet (#59). To cut one by hand, commit the pre-release version on `main`
(for example `0.2.0-rc.1` in `[workspace.package]`, with the internal dependency requirements
updated to match); the release PR then proposes it, and later `rc.2`, `rc.3`. Exit the same
way, by committing `0.2.0`; its changelog section only lists the changes since the last rc, so
merge the rc sections in the release PR before merging it. Don't run `release-plz set-version`
on `main`: it rewrites the last released changelog heading.

## If spam arrives

Nothing below is set up at launch: a young project gains more from being welcoming. Escalate in
this order, and only as far as needed:

1. Auto-close pull requests that stay `needs-issue` for 7 days.
2. Turn on [interaction limits](https://docs.github.com/en/communities/moderating-comments-and-conversations/limiting-interactions-in-your-repository)
   during a spike.
3. Adopt [vouch](https://github.com/mitchellh/vouch) for first-time contributors.
4. Restrict pull requests or issue creation to collaborators in the repository settings.
