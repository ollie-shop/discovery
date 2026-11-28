# 0009 — Event stream + typed blackboard as the backbone

**Context.** The TUI, logs, replays, MCP status and the report need one consistent view of a
run; agents must share findings without passing free text around.

**Decision.** Every observable change is a `RunEvent` on a broadcast `EventBus`, persisted to
`events.jsonl`. Findings are typed artifacts on a `Blackboard` (segments, evidence,
observations, hypotheses, ruler, gap, coverage); every write emits `ArtifactRecorded`.

**Consequences.** `discovery replay` works for any run; the TUI is a pure reducer; reports are
assembled deterministically from the blackboard.
