# 0008 — MCP (plus command/http/files) as the profile extension transport

**Context.** Profiles must plug proprietary systems without recompiling, in any language.

**Decision.** Profiles declare MCP servers (`[mcp.servers.*]`); their tools can be exposed
to agents (filtered by globs/roles) and bound to capabilities (target resolver, data source,
benchmarks, prototype, draft, experiment). Simpler bindings exist for `command` (stdout/file),
`http` and `files`. The harness itself is also an MCP server (`discovery mcp`) so Claude Code,
Codex and others can drive it.

**Consequences.** Existing MCP servers (PostHog, Grafana, warehouses) are reusable; closed
profiles ship a small private MCP server. Tool schemas from MCP flow straight to agents.
