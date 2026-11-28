# Crates

```mermaid
graph TD
  cli[discovery-cli<br/>bin, assembly, MCP server] --> tui[discovery-tui]
  cli --> agent[discovery-agent<br/>loop + playbook engine]
  cli --> profile[discovery-profile<br/>profiles, knowledge, target]
  cli --> data[discovery-data<br/>DuckDB model, sources, stats]
  cli --> browser[discovery-browser<br/>Playwright MCP, guard, draft]
  cli --> integ[discovery-integrations<br/>MCP client, command, http]
  cli --> llm[discovery-llm<br/>anthropic, openai, claude-code, mock]
  agent --> llm
  browser --> integ
  tui --> core
  agent --> core
  profile --> core
  data --> core
  browser --> core
  integ --> core
  llm --> core
  core[discovery-core<br/>model, report, events, tools, blackboard]
```
