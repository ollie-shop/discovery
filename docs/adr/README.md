# Architecture Decision Records

| # | Decision | Status |
|---|---|---|
| [0001](0001-rust-workspace.md) | Rust workspace with contract-first crates | Accepted |
| [0002](0002-open-core-profiles.md) | Open core; proprietary data and knowledge live in profiles | Accepted |
| [0003](0003-sizing-not-scores.md) | Size hypotheses in conversions/month; no invented scores | Accepted |
| [0004](0004-segment-first-playbook.md) | A fixed, phase-based "segment-first" playbook with agentic phases | Accepted |
| [0005](0005-provider-agnostic-llm.md) | Provider-agnostic LLM layer, BYO key, Claude Code headless provider | Accepted |
| [0006](0006-duckdb-canonical-model.md) | DuckDB workspace with a canonical, industry-agnostic data model | Accepted |
| [0007](0007-playwright-mcp-browser.md) | Browser via Playwright MCP, one isolated session per agent | Accepted |
| [0008](0008-mcp-as-extension-transport.md) | MCP (plus command/http/files) as the profile extension transport | Accepted |
| [0009](0009-events-and-blackboard.md) | Event stream + typed blackboard as the backbone | Accepted |
| [0010](0010-append-only-conversations.md) | Append-only agent conversations | Accepted |
| [0011](0011-knowledge-packs-markdown.md) | Knowledge packs as markdown with frontmatter, Agent-Skills compatible | Accepted |
| [0012](0012-vocabulary.md) | Vocabulary: "hypothesis", "segment", "profile" | Accepted |
| [0013](0013-crate-names.md) | Crate names: `discovery-ai` | Accepted |
| [0014](0014-builtin-content-in-profile-crate.md) | The built-in profiles and knowledge packs live in the profile crate | Accepted |
| [0015](0015-connectors-are-sources-not-profiles.md) | Built-in connectors are data sources, not profiles | Accepted |
| [0016](0016-profile-forbidden-entries-are-regexes.md) | Profile `forbidden` entries are regexes, matched without regard to case or accents | Proposed |
| [0017](0017-per-phase-time-and-cost.md) | `report.json` records time and cost per phase (schema `0.2`) | Proposed |
| [0018](0018-claude-code-safety-stops.md) | `claude-code` safety stops are refusals, not retried; stopped or unfinished shoppers are not counted as completed | Proposed |
| [0020](0020-profile-forbidden-fields.md) | Profile `forbidden_fields`: fields the transaction guard refuses to type into | Proposed |
| [0021](0021-observation-basis-and-blind-screenshots.md) | Models that can't view images are told so; observations record whether their screen was seen (schema `0.3`) | Proposed |

Template: Context → Decision → Consequences (→ Alternatives).
