# Open core

```mermaid
graph LR
  subgraph Open source (Apache-2.0)
    H[Harness: CLI, TUI, engine, agents]
    M[Methodology + knowledge packs]
    DM[Canonical data model + adapters]
    SDK[Profile SDK: TOML, MCP, command, http]
    OP[Open profiles: generic, commerce, posthog, plausible, files, shopify, vtex, saas]
  end
  subgraph Private profiles
    OL[ollie profile]
    OLD[(Cross-store results,<br/>orders lake, events)]
    OLK[Private knowledge:<br/>components, design principles,<br/>what worked]
    OLX[Draft mode, experiments]
  end
  SDK --> OL
  OL --> OLD
  OL --> OLK
  OL --> OLX
  H --> SDK
```
