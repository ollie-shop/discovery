# 0002 — Open core; proprietary data and knowledge live in profiles

**Context.** Ollie wants authority in experience optimization by open-sourcing its modus
operandi, while its moat is data (cross-merchant results, what worked, component catalog,
design principles) and platform integration (draft mode, experiments).

**Decision.** The harness, integration SDK, canonical data model, methodology and generic
knowledge are Apache-2.0. A **profile** is a directory (TOML + markdown + optional MCP
servers/commands) that binds capabilities: target resolution, data sources, knowledge,
benchmarks, prototype, draft, experiment. Profiles can `extend` others. Closed profiles (e.g.
`ollie`) live in private repos and ship private knowledge packs plus an MCP server that
serves proprietary data; nothing proprietary is compiled into the binary.

**Consequences.** Community profiles (VTEX, Shopify, custom) are first-class; the Ollie
profile is "best in breed" because of its data, not because the harness is crippled. Private
knowledge uses `audience: private` frontmatter so mirroring rules are explicit.

**Alternatives.** Feature-flagged closed modules in the binary (rejected: forks/licensing
complexity); SaaS-only (rejected: no authority from OSS).
