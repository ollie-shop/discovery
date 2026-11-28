# 0011 — Knowledge packs as markdown with frontmatter, Agent-Skills compatible

**Context.** The team's know-how already lives in markdown skills; strix uses markdown skill
files with frontmatter.

**Decision.** A knowledge pack is a markdown file with YAML frontmatter (`name`,
`description` saying when to read it, `phases`, `roles`, `industries`, `always`, `audience`,
`priority`, `tags`) or an Agent Skills folder (`SKILL.md` + references). Agents see a compact
index and load packs with `knowledge_search`/`knowledge_read`; a few `always` packs are
injected into system prompts. Profiles add or override packs by `name`.

**Consequences.** Existing Claude Code skills can be dropped into a profile unchanged;
knowledge stays reviewable as plain text.
