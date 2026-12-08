# Knowledge packs

Open, reviewable markdown that gives `discovery` agents its method and domain heuristics. Packs carry the *modus operandi* (how to measure, account, segment, size, hypothesize, judge). They never carry data, merchant specifics or cross-store results; those live in private profiles.

This file has no frontmatter and is ignored as a pack.

## Format

One markdown file per pack, YAML frontmatter then body. The pack `name` is its path without `.md` (`core/sizing`).

```yaml
---
name: core/sizing               # unique id = path without .md
description: <when to read it, one or two sentences. Agents see this in the index>
phases: [data, hypothesize, judge]     # recon | data | taste | hypothesize | judge | prototype | draft | test | report | all
roles: [data_analyst, strategist, judge]   # optional: recon, data_analyst, taster, strategist, judge, prototyper, drafter, reporter
industries: [any]               # any | commerce | saas | web ... (see below)
always: false                   # true = full text injected into system prompts of matching roles (keep to <= 2 packs)
audience: public                # public | internal (see below)
priority: 80                    # higher sorts first in the index
tags: [sizing, prioritization]
---
```

`industries` filters what a run indexes and searches. A profile with `industry = "commerce"` sees the packs marked `commerce` and the ones marked `any`; a profile with `industry = "any"` (`generic`) sees only the `any` packs. Mark a pack `any` only when it holds for every kind of site.

Body: rules, checklists, formulas with units, worked fictional examples, anti-patterns. 300-1500 words per pack. Agents load packs on demand with `knowledge_search` / `knowledge_read`; only `always: true` packs are injected.

SKILL.md folders (Agent Skills layout) are accepted in private profiles, so an existing skill can be reused unchanged. Packs in this directory are plain markdown files: `knowledge_search` indexes only a skill's `SKILL.md`, not its reference files, so most of a skill-style pack can't be found by search.

## Audience markers

Every pack declares `audience` in frontmatter, and also carries one HTML comment under the frontmatter (invisible when rendered, travels with a copied file):

```markdown
<!-- audience: public — portable method, no merchant, store or data-source specifics -->
<!-- audience: internal — names merchants, stores, data sources or unfinished opinions; never publish -->
```

Three tests decide it, in order:
1. Does it name a merchant, store id, internal URL, data-source table, person, credential or revenue figure? **Internal, always.**
2. Is it a judgement we would defend to a customer, or an opinion still forming? Forming opinions stay internal until they settle.
3. Is it calibrated for someone who has no access to the author's team? Public packs decide, they do not say "ask the designer".

The split is per file. Keep cases and merchant specifics out of public packs; put them in a private profile pack that extends the public one.

Everything in this directory is `audience: public`. Examples use fictional stores ("Store A", "a pharmacy store") and made-up numbers. Generic platform names (VTEX, Shopify, PostHog, GA4) are fine when needed.

## Index

| Pack | Purpose |
|---|---|
| `core/methodology` (always) | The loop and the non-negotiables |
| `core/measurement-ruler` | KPI definition, traps catalog, checks, when verdicts are blocked |
| `core/gap-accounting` | Gap as N, reference choice, contribution tree, bug sizing, stop rule |
| `core/sizing` | Formulas, labels, low/central/high, arithmetic template, cost |
| `core/segmentation` | Fixed and free levels, navigation and confirmation, personas and flows |
| `core/hypothesis-writing` | Field contract, typing, good and bad examples |
| `core/validation-and-stats` | z, Wilson, lift CI, MDE, sample size, FDR, low-traffic strategy |
| `core/critic-checklist` (always, judge) | Independent critic procedure and checks, review marks |
| `core/synthetic-shoppers` | Robot-shopper protocol |
| `core/evidence-standards` | Evidence kinds, confidence, windows, citations |
| `commerce/checkout-ux-heuristics` | Checkout design principles and their cost |
| `commerce/checkout-journey` | The checkout journey: stages, what each settles and carries forward, cross-stage rules, the item shape |
| `commerce/checkout-journey/{cart,cart-items,identification,shipping,payment,confirmation}` | One pack per stage: what it must show, rules, states, items with defaults, signals and measures |
| `commerce/checkout-scenarios` | Flow-type matrix |
| `commerce/levers-economics` | Business levers, break-even, strategy format |
| `commerce/checkout-copy` | Microcopy craft |
| `core/design-judging-rubric` | Advisory rubric for drafted UI changes |
| `platform/{vtex,shopify}` | Recognising the platform during recon, and when to rerun with its profile; the deep platform packs stay in the `vtex` and `shopify` profiles |
| `saas/onboarding-heuristics` | Signup and activation |
| `web/performance-and-errors` | Core Web Vitals and JS errors as bugs |

## How profiles add or override packs

A profile (a directory with a TOML manifest, `extends`, and a `knowledge/` folder) can:
- **Add** packs with new names (`acme/store-registry`, `acme/returns-policy`). They appear in the index for matching roles and phases.
- **Override** a pack by reusing its `name` (the later profile in the `extends` chain wins). Use sparingly: prefer adding a pack that says "in this profile, `core/sizing` also applies X".
- **Inject** a private `always: true` pack for a role (for example merchant business rules for the strategist). Keep `always` packs short; they cost context on every call.
- Mark each pack `audience: internal` when it contains merchant, store or data-source specifics, and keep those profiles closed.

Profiles provide data adapters, dimensions, taxonomies, shopper profiles, implementation ladders and business rules; the method here stays the same.

## Contributing

- Cite the rule you apply by name; if you cannot name which requirement a change serves, it is a preference.
- A requirement nobody paid for is a preference in a costume: bring the case, fictionalized.
- State the exception with the rule. State the cost with the recommendation.
- No invented benchmarks ("converts 12% better"); name a public source or label it reasoning.
- Run a scrub check before merging: no merchant names, store ids, internal URLs, table names, people, revenue figures, quotes.
