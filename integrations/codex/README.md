# discovery × Codex (and other MCP-capable agents)

## Codex CLI

Add the harness as an MCP server in `~/.codex/config.toml`:

```toml
[mcp_servers.discovery]
command = "discovery"
args = ["mcp"]
```

Then ask Codex: *"Use the discovery tools to analyze https://www.example-store.com with the
commerce profile and summarize the recommended hypothesis."*

Optionally add this to your project's `AGENTS.md` so Codex knows when to use it:

```markdown
## Experience discovery
For questions about conversion, friction, broken flows or A/B test ideas on our site, use the
`discovery` MCP tools (`discovery_run` → `discovery_status` → `discovery_report`). Read
`integrations/skills/discovery/SKILL.md` from the discovery repo for the methodology.
```

## Any MCP client (Cursor, Windsurf, Zed, Claude Desktop…)

```json
{ "mcpServers": { "discovery": { "command": "discovery", "args": ["mcp"] } } }
```

## Other harnesses without MCP

Run headless and read the JSON contract:

```bash
discovery run -t <target> -p <profile> -g "<goal>" -n --out ./runs
jq '.hypotheses[0]' runs/*/report.json
```

The skill at `integrations/skills/discovery/SKILL.md` follows the Agent Skills format and can
be dropped into any harness that supports skills (it also documents a "pilot" mode where the
host model applies the methodology with its own tools).
