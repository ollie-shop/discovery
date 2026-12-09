# 0017 — `report.json` records time and cost per phase

**Status.** Proposed (2026-12-07). Bumps the report schema to `0.2`.

**Context.** `run.usage` in `report.json` holds one total for the run, and `report.md` and the
end-of-run summary show only that total. To cut run time and cost (#9) we need to know which
phase spends it. Today the only way is to replay `events.jsonl` by hand and pair `phase_started`,
`phase_finished` and `usage` events. On the demo shop with `claude-code/claude-haiku-5-5`, doing so
showed that `data` and `taste` take about two thirds of a 32-minute run, not the reporter that
#9 suspected. Every later optimization needs the same before/after table, and the eval loop (#6)
needs time, tokens and cost per run in a form it can read.

**Decision.**
- `RunInfo` gets `phase_stats: Vec<PhaseStats>`, one entry per phase that started, in run order:
  `phase`, `started_at`, `finished_at`, `duration_ms`, `skipped` (the phase had nothing to do)
  and `usage`.
- The engine reads the run's usage total before and after each phase and stores the difference
  (`Usage::since`). Phases run one at a time, so the entries add up to `run.usage`; parallel agents
  inside a phase (tasters) are counted in their phase.
- `report.md` gets a "Time and cost by phase" table with a run total, and the headless summary
  and the TUI's RUN pane show each phase's cost next to its duration.
- `SCHEMA_VERSION` goes from `0.1` to `0.2`. The field is additive and skipped when empty, so
  `0.1` reports still parse.

**Consequences.**
- A run's cost profile is in the report itself; comparing two runs no longer needs their events.
- Durations cover the phases only. Data ingestion and profile resolution finish before
  `run.started_at`, so their time is excluded from the report.
- The TUI and the headless summary sum the usage of each phase's agents from the event stream, so
  they need no new event field. A view that lags can drop events; the TUI then takes the phase rows
  from the report's `phase_stats` once it reads the report.

**Alternatives.**
- *Carry the stats on the `phase_finished` event.* It would change the event contract for data
  the stream already has; the live views can derive it.
- *Key the usage meter by phase.* More bookkeeping in the meter for the same numbers, since phases
  never overlap.
- *No schema bump because the field is additive.* `AGENTS.md` asks for a bump on any report shape
  change, and consumers can use the version to know the field may be there.
