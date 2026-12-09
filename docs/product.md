# Product

What discovery is for, what it promises, and what it doesn't do. A pull request or issue that
adds something this page doesn't cover, or goes against a principle or a non-goal below, needs a
maintainer's decision before the work starts. The decisions behind it are in the
[ADRs](adr/README.md); what comes next is in the [roadmap](roadmap.md).

## What discovery is

An open-source harness for experience discovery, run with your own model. Point it at a
checkout, a storefront or any web app, by host, id or localhost: it reads the data, browses like
real shoppers, and hands you segment-targeted, sized, falsifiable hypotheses in a versioned
`report.json`, ready for a test, a human or another agent.

It encodes a method that small changes aimed at specific segments, tested fast, beat one
change for everyone. A run is the analysis, by default:

- **Data:** cluster users, find drop-offs, broken flows and trends, from any source mapped to
  one data model.
- **Experience taster:** synthetic shoppers open the app and try the flows.
- **Hypothesize and judge:** propose sized hypotheses; an independent critic judges them.

Modules that a profile or a single run turns on
([#10](https://github.com/ollie-shop/discovery/issues/10)):

- **Prototype:** a recipe, CSS, JS or code sketch for each hypothesis.
- **Draft:** apply the change at runtime, with no deploy, and show it before and after.
- **Test (planned):** launch an A/B test through the platform and read the KPIs.

Implementing the change that wins is handed to a person or a coding agent (`/discovery-implement`
in the Claude Code plugin).

## Who it's for

Launch personas are being settled in [#16](https://github.com/ollie-shop/discovery/issues/16).
The current proposal:

- **Developers in Claude Code**, vibe coders included, through the plugin and the MCP server.
- **Conversion analysts who bring their own data**: files, PostHog, GA4.
- **Profile authors and platform partners**, through a frozen contract and good profile docs.

Later: agencies (batch runs, run diffs) and designers (a run viewer).

## Principles

Each one is a test for a change: a change that weakens one needs a decision and usually an ADR.

1. **Segment first.** A hypothesis targets a segment, never "the store": a fixed dimension
   (device, new or returning, checkout step) or a flow named by what shoppers do (tried a
   coupon, pickup only, a high-value cart), sized on the target's own data. Named groups only
   suggest where to cut; discovery never invents a persona to fill a gap (ADR 0004,
   [#18](https://github.com/ollie-shop/discovery/issues/18)).
2. **Small changes, tested fast.** discovery looks for changes a team can draft and test
   quickly: a UI fix, a removed friction, an optimization, a small feature.
3. **Sized, not scored.** Impact is a size in orders per month, low–central–high, with its label
   (`measured`, `estimate`, `ceiling`, `transferred`) and the arithmetic shown. No invented
   scores such as ICE or PIE. Cost sits next to impact and never divides it (ADR 0003).
4. **Falsifiable and typed.** Every item has a kind (bug, measurement, loss, experience,
   strategy, lever), a falsifier, a validation plan written before cutting the data, and a check
   of what already exists. A bug is a fix, not a hypothesis.
5. **Measure before judging.** The ruler (numerator, denominator, unit, window) and its trap
   checks come first; a failed check blocks verdicts. A gap is decomposed into missing orders,
   bugs first, and "no cause" is a valid residual.
6. **An independent judge.** What a run proposes is judged by a separate critic, not by the
   agent that proposed it. Ranking is the verdict, then the central size.
7. **Leads, not results.** A hypothesis is not a finding, and discovery never presents an
   expected uplift as an outcome. People's review marks (would test, already known, too small,
   wrong) are part of the contract, to calibrate it.
8. **Safe on real stores.** Browsing is read-only: the transaction guard is on by default and
   fails closed, so a run never places an order, pays, signs up or logs in. Drafts change
   nothing on the store.
9. **Private data stays out.** No secrets, raw customer rows or personal data in prompts,
   fixtures, logs or reports. Source connectors allowlist the events and properties that enter
   a run.
10. **A fixed playbook.** Phases run in a set order, so runs follow the method and reports are
    comparable. Not a free-form agent that invents its own process (ADR 0004).
11. **Extensible by profiles.** The profile interfaces are the main open-source lever: target
    resolution, knowledge, conventions, taxonomies, prototyping, draft and test. Industry lives
    in the profile, so the core isn't commerce-only. A profile describes the experience and a
    source brings the data, and any two combine (ADR 0015).
12. **Any model, any source.** Bring your own model: providers are interchangeable (ADR 0005).
    Data lands in one canonical model where every table is optional, and the analysis adapts to
    what's there (ADR 0006).
13. **Open core.** The harness, the method, the data model, the open profiles and the knowledge
    packs are Apache-2.0. The data is not: anything specific to one company, such as merchant
    names, store ids, private schemas, closed knowledge or internal process, lives in a private
    profile (ADR 0002).
14. **Built for agents too.** `report.json` is a contract another agent acts on, versioned by
    `SCHEMA_VERSION`; changing its shape needs a version bump and an ADR. The CLI and TUI serve
    people; the MCP server, the plugin and the skill serve agents.

## Non-goals

- **Deploying changes.** Drafts run at runtime and tests go through the platform; the change
  that wins is implemented by the team or its coding agent, not deployed by discovery.
- **Scores and promised uplifts.** No opaque scores, and no case-study results presented as what
  a store should expect.
- **Being an analytics or data platform.** It reads a store's data from its sources for a run,
  on the user's machine; it isn't where that data is collected or stored.
- **Completing transactions on real stores**, under any setting that's on by default.
- **Company-specific content in this repository.** Private profiles carry it.
- **A free-form autonomous agent.** The playbook is the product; custom phase graphs come later,
  as data in profiles.
- **One platform in the core.** A store platform, analytics vendor or model provider plugs in
  through a profile, a source or a provider, never as a special case in the core crates.

## When a change needs a product decision

Ask in an issue, and wait for the `accepted` label, before building:

- A new user-facing capability: a command, a phase, an output, a source type or an integration
  that the roadmap doesn't list.
- A change to the shape of `report.json`, the hypothesis contract or the events.
- Anything that weakens a principle above: a score, a hypothesis without a size or a falsifier,
  a judge that can be skipped, a browser that can complete a transaction, raw rows reaching a
  model, a platform hardwired into the core.
- A default that changes what a run does or costs: the default model, which phases run, how many
  shoppers.
- Content tied to one company (its names, stores, data or process) anywhere in this repository,
  or a platform, vendor or market special-cased in the core crates. An open profile for a
  platform (`shopify`, `vtex`) and a knowledge pack that says which market it applies to are
  fine.

These don't need one: bug fixes, tests, documentation, refactors, performance work, and
additions that follow an existing pattern (a knowledge pack that passes its audience tests, a
source adapter for the canonical model, a provider preset).
