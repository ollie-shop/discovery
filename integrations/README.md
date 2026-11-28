# Integrations

| Path | What |
|---|---|
| `claude-code/` | Claude Code plugin: `/discovery`, `/discovery-implement`, the `discovery` skill and the MCP server config. Install with `/plugin marketplace add ollie-shop/discovery` then `/plugin install discovery@discovery`. |
| `skills/discovery/SKILL.md` | Harness-agnostic Agent Skill (delegate mode + pilot mode). |
| `codex/` | Codex CLI / generic MCP client configuration. |

All of them talk to the same thing: the `discovery` binary (`discovery mcp` exposes the
harness as an MCP server over stdio; `discovery run -n` is the headless CLI).
