# 0007 — Browser via Playwright MCP, one isolated session per agent

**Context.** The taster needs reliable LLM-friendly browsing (accessibility snapshots, refs,
screenshots, device emulation). Writing a CDP driver with good snapshots is costly; strix
moved to a CLI browser driven through shell.

**Decision.** Use the Playwright MCP server (pinned version) over stdio through the same MCP
client used for profiles. Each taster gets its own isolated browser process so shoppers run in
parallel. The harness wraps raw MCP tools with its own tools to add a transaction guard,
evidence recording, analytics blocking and draft injection.

**Consequences.** Requires Node/npx at runtime (checked by `discovery doctor`). A native CDP
backend can be added behind the same `ToolsetFactory` later.

**Refined by [ADR 0019](0019-managed-browser-runtime.md)** (2026-12-09): sessions no longer use
`npx`. They run a pinned `playwright-core` on `node` from PATH (≥ 20) or on a pinned Node that
`discovery` downloads into its cache, so users don't install Node.
