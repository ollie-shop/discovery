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

## If spam arrives

Nothing below is set up at launch: a young project gains more from being welcoming. Escalate in
this order, and only as far as needed:

1. Auto-close pull requests that stay `needs-issue` for 7 days.
2. Turn on [interaction limits](https://docs.github.com/en/communities/moderating-comments-and-conversations/limiting-interactions-in-your-repository)
   during a spike.
3. Adopt [vouch](https://github.com/mitchellh/vouch) for first-time contributors.
4. Restrict pull requests or issue creation to collaborators in the repository settings.
