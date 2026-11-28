# Run sequence

```mermaid
sequenceDiagram
  participant U as User / agent
  participant C as CLI
  participant P as Profile
  participant D as DuckDB workspace
  participant E as Engine
  participant B as Blackboard
  participant T as TUI / events.jsonl
  U->>C: discovery -t www.store.com -p commerce -g "goal"
  C->>P: load profile (+extends), knowledge, taxonomies
  C->>P: resolve target (pattern / command / mcp / http)
  C->>C: start profile MCP servers
  C->>D: ingest data sources → canonical tables, PII scrub, coverage
  C->>E: run_engine(config, tools, browser factory, LLM)
  E->>B: recon notes, context check
  E->>B: ruler, segments, gap N, bugs, data observations (data analyst)
  par synthetic shoppers
    E->>B: experience observations + screenshots (taster 1..N)
  end
  E->>B: sized hypotheses (strategist)
  E->>B: verdicts (independent judge)
  E->>B: prototypes, drafts (top K)
  E-->>T: every step as RunEvent
  E->>C: Report (ranked, recommended)
  C->>U: report.json + report.md
```
