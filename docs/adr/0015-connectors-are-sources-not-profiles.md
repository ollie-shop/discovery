# 0015 — Built-in connectors are data sources, not profiles

**Status.** Accepted (2026-12-05). Refines ADR 0002: a profile can still declare data sources,
but the open profiles describe experiences only.

**Context.** A profile describes the kind of experience being analysed: taxonomies, personas,
funnels, knowledge, target resolution and browsing rules. Three open profiles described where the
data comes from instead: `posthog` (extending `commerce`), `plausible` (extending `generic`) and
`files` (extending `commerce` and declaring nothing, since `--data DIR` adds the file sources).
A run takes one profile and `extends` is a single chain, so the two questions were tied
together. A VTEX store on PostHog had no built-in profile, a SaaS product on PostHog got
checkout funnels, and a store on Plausible lost the commerce taxonomies (#92).

**Decision.**
- The PostHog and Plausible connectors work with only `type` (and `id` in a profile): credentials
  default to environment variables (`POSTHOG_PROJECT_ID`, `POSTHOG_PERSONAL_API_KEY`,
  `POSTHOG_HOST`, `PLAUSIBLE_API_KEY`), PostHog's filter to the target's hosts and its property
  allow-list to the one the `posthog` profile carried, Plausible's site to the target's first
  host.
- `--source <connector>` (and `sources` in the MCP `discovery_run` tool) adds a connector with
  its defaults to any profile. A source of the same type declared by the profile wins.
- The `posthog`, `plausible` and `files` profiles are removed, without aliases: the project is
  alpha, and after 0.1.0 profile names are something people script against.

**Consequences.**
- Data and experience combine freely: `-p vtex --source posthog`, `-p saas --source posthog`,
  `-p commerce --data ./export`.
- `-p files`, `-p posthog` and `-p plausible` stop working; the error lists the profiles that
  exist.
- A PostHog source without `filter` now reads only the target's hosts instead of the whole
  project; `filter = ""` restores the old behaviour, and a target without hosts makes the source
  fail instead of reading everything. A source without `property_allowlist` now fetches the
  default list instead of no extra properties.

**Alternatives.**
- Let `-p` take several profiles (`-p vtex,posthog`): merging already works, but data sources
  would still pose as profiles, and `posthog` would have to stop extending `commerce` anyway.
- Keep the profiles as deprecated aliases for a release: few people run the release candidates,
  and the error already points to the profiles that exist.
