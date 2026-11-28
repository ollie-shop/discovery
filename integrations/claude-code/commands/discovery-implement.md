---
description: Implement (or prototype) a hypothesis from a discovery report in the current codebase
argument-hint: <H-id> [run id or path, default latest]
---

# /discovery-implement

Implement hypothesis **$ARGUMENTS** from a `discovery` report in this repository.

1. Load the report: `discovery_report` (MCP) with the run id, or read
   `.discovery/runs/<run>/report.json` (default: the most recent run). Find the hypothesis
   by id and read: `statement`, `segments` / `segment_path`, `change` (summary, details,
   `current_state`, `surfaces`, `level`, `owner`, `implementation_hints`, `cost`),
   `validation` (primary KPI, guardrails, audience, prediction), `prototype` files under
   `prototypes/<H-id>/`, and `draft` before/after screenshots if any.
2. If `kind` is `bug` or `measurement`, implement it as a fix (no experiment wrapper), with a
   regression test where possible.
3. Otherwise implement the change **behind an experiment or feature flag** scoped to the
   hypothesis audience (the segments), so it can be A/B tested as the `validation` plan says.
   Reuse the project's existing flag/experiment mechanism; if none exists, propose one and
   ask before adding dependencies.
4. Keep the change minimal and local to the listed surfaces. Do not alter guardrail metrics'
   instrumentation; make sure the primary KPI events still fire.
5. Finish with: what changed, how to preview it, how the experiment targets the segment, and
   which metric/guardrails to watch. Suggest recording the outcome later with
   `discovery_review`.
