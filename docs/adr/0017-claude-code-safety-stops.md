# 0017 — `claude-code` safety stops are refusals, not retried; the CLI result goes to the transcript

**Status.** Proposed (2026-12-07). Refines ADR 0005, which added the `claude-code` provider.

**Context.** In a real run a taster answered "A safety classifier stopped my previous reply, and
I won't recreate it", called `finish`, and the taste phase reported "2/2 shoppers completed",
with no observation and no coverage entry for it (#40). The provider read only `stop_reason`,
`is_error`, the usage and the cost from the CLI's `--output-format json` result and dropped the
rest, so nobody could tell what had happened; the same gap left the 43,649 output tokens of #37
unexplained.

Claude Code 2.1.337 explains the reply. Its bundled code (read, not run) handles an API refusal
this way: it counts it in a `safety_stops` field of the result, withholds the stopped reply and
its unfinished tool calls, and continues once with a note to the model: "Your response above was
stopped by a safety classifier — this is not a tool or API error. The rest of it was withheld,
and tool calls in it that had not finished did not run. Do not produce that content again, even
reworded. Assume the stop was right. Tell the person that an automated safety check stopped the
response and don't guess why it happened." The model's answer to that note comes back as a normal
`end_turn` result with `is_error: false`. With the text tool protocol the CLI does not see the
`finish` in that answer as a tool call, so it reached the agent loop and ran. The CLI results
kept from other runs on 30 November to 2 December 2026 all carry `safety_stops: 0`; no result
with a stop has been seen yet.

**Decision.**
- A `claude-code` result with `safety_stops > 0` is a `StopReason::Refusal`. A result without the
  field, from an older CLI, is a refusal when its text contains "safety classifier stopped". The
  field wins when present: a result with `safety_stops: 0` is never a refusal because of its text.
- The existing refusal path applies: the turn's tool calls are dropped and the agent ends as
  `refused`, which already marks the run `partial`.
- The call is not retried. The CLI has already continued once after the stop, and its note asks
  the model to treat the stop as right and not to reproduce the content.
- A taster that ends `refused` gets a `skipped` coverage entry naming its transcript, and the taste
  summary says how many shoppers the provider stopped: "1/2 synthetic shoppers completed, 1
  stopped by the provider". The coverage entry and its status already exist, so `report.json`
  keeps its shape and `SCHEMA_VERSION` stays.
- `LlmResponse` gains an optional `raw` field for provider metadata, and the agent loop writes it
  to the transcript as one `llm_raw` line per call. `claude-code` fills it with the CLI result
  minus `result` (the reply, already in the transcript), `credential_expires_at` and
  `permission_denials` (denied tool inputs could hold anything); every other field is kept,
  including ones discovery does not read. It adds `wall_ms`, timed by the provider, and the
  `claude --version` line, read once per run.

**Consequences.**
- A stopped shopper shows as missing coverage instead of a clean visit, and its transcript holds
  the CLI's own account of the call: `safety_stops`, `terminal_reason`, `num_turns`, and the
  usage with `output_tokens_details.thinking_tokens`, which #37 needs.
- The detection relies on CLI behaviour read from its code, not documented. If a later CLI
  renames `safety_stops` or stops continuing after a stop, this ADR and the provider need review;
  the CLI version in each `llm_raw` line shows which behaviour a run had.
- The text fallback could flag a reply that quotes the sentence for another reason. Only CLIs
  without the field use it, and a shopper on a store has little reason to write it.
- `LlmResponse` is public in the published `discovery-ai-llm` crate: code outside the workspace
  that builds it with a struct literal must add `raw`.
- Not covered: the result of a call the CLI reports as an error (`is_error: true`) is still not
  kept, and a refusal by a non-taster agent still only marks the run `partial`.

**Alternatives.**
- Retry the call once, as #40 proposed. The CLI already continued once; a fresh call sends the
  same conversation again, which is what its note asks the model not to do, and the same input is
  likely to be stopped again.
- Retry every refusal in the agent loop: would also repeat deliberate refusals from the
  `anthropic` and `openai` providers, which stop today on the first one.
- Detect the stop by text only: depends on the model's wording, while the CLI counts the stop.
- Keep only a list of known CLI fields: smaller, but would have dropped `safety_stops`, the field
  this decision rests on.
