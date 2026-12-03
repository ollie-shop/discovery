# Maintainer notes

How issues and pull requests move, and what to do if spam arrives. Contributors don't need this;
they follow [CONTRIBUTING.md](../CONTRIBUTING.md).

## Labels

| Label | Meaning |
| --- | --- |
| `accepted` | The change is wanted. Outside contributors may open a pull request for it. |
| `needs-issue` | Set by the `issue-link` workflow on pull requests that don't link an accepted issue. |
| `pre-release` | Must or should land before the public release. Tracked on the release project board. |
| `good first issue` | Small, well-scoped, and meant for people learning the codebase, not for AI. |

## Triage

- **Issues:** check that a bug reproduces, and that a profile or pack proposal fits the project.
  Label it `accepted`, or explain why not and close it.
- **Discussions:** turn ideas worth doing into issues labelled `accepted`, linking back to the
  discussion.
- **Pull requests labelled `needs-issue`:** point the author to an issue, or close the pull
  request. The workflow never closes anything itself.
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
`main` can deploy to.

`release.yml` is generated: change `dist-workspace.toml`, then run `dist generate`. Don't edit
the workflow by hand.

### Before launch

Don't merge the release PR yet: it is the `0.1.0` launch. Then:

- [ ] Add a crates.io token, as `CARGO_REGISTRY_TOKEN`, to the `release` environment. Until
      then, a merged release PR can't publish.
- [ ] Add the Homebrew tap (`ollie-shop/homebrew-tap`, `installers` and `publish-jobs` in
      `dist-workspace.toml`).
- [ ] Write the README "Install" section, and tidy the `0.1.0` changelog in the release PR.
- [ ] After the first publish, switch to crates.io trusted publishing (`id-token: write` on the
      release job) and delete the token.

### Release candidates

There's no automation yet (#59). To cut one by hand, commit the pre-release version on `main`
(for example `0.2.0-rc.1` in `[workspace.package]`, with the internal dependency requirements
updated to match); the release PR then proposes it, and later `rc.2`, `rc.3`. Exit the same
way, by committing `0.2.0`. Don't run `release-plz set-version` on `main`: it rewrites the last
released changelog heading.

## If spam arrives

Nothing below is set up at launch: a young project gains more from being welcoming. Escalate in
this order, and only as far as needed:

1. Auto-close pull requests that stay `needs-issue` for 7 days.
2. Turn on [interaction limits](https://docs.github.com/en/communities/moderating-comments-and-conversations/limiting-interactions-in-your-repository)
   during a spike.
3. Adopt [vouch](https://github.com/mitchellh/vouch) for first-time contributors.
4. Restrict pull requests or issue creation to collaborators in the repository settings.
