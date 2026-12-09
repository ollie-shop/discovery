# 0018 — `claude-code` safety stops are refusals, not retried; stopped or unfinished shoppers are not counted as completed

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

A second run (`claude-code/claude-haiku-5-5` on the demo shop) showed the same reply without a
`finish`: "My last reply got cut off by a safety check, so I'm not going to rephrase or resend
that part." The taster ended as `ended_without_finish`, recorded nothing, and was still counted:
"3/3 synthetic shoppers completed". That call read about twice the cached input of the calls
before it, which fits a stopped request plus the continuation; its CLI result was not kept.

**Decision.**
- A `claude-code` result with `safety_stops > 0` is a `StopReason::Refusal`. A result without the
  field, from an older CLI, is a refusal when its text opens with "safety classifier stopped"
  (within its first 32 bytes, as in "A safety classifier stopped my previous reply"). The field
  wins when present: a result with `safety_stops: 0` is never a refusal because of its text. Both
  ways the provider calls the CLI, one process per call and one session per agent (#123), read
  the result the same way.
- The existing refusal path applies: the turn's tool calls are dropped and the agent ends as
  `refused`, which already marks the run `partial`.
- The call is not retried. The CLI has already continued once after the stop, and its note asks
  the model to treat the stop as right and not to reproduce the content.
- A taster that ends `refused` gets a `skipped` coverage entry naming its transcript, and the taste
  summary says how many shoppers the provider stopped: "1/2 synthetic shoppers completed, 1
  stopped by the provider". The coverage entry and its status already exist, so `report.json`
  keeps its shape and `SCHEMA_VERSION` stays.
- A taster that ends `ended_without_finish` is not counted as completed either, whatever the
  provider: the summary adds "1 ended without finish". When it recorded no observation and no
  coverage entry, it also gets a `skipped` coverage entry naming its transcript; when it recorded
  something, that stays in the report and no `skipped` entry is added. This holds even when a stop
  goes undetected, as with an older CLI and a reply worded differently from the text fallback.
- `LlmResponse` gains an optional `raw` field for provider metadata, and the agent loop writes it
  to the transcript as one `llm_raw` line per call. `claude-code` fills it with a list of known
  CLI result fields (`cli_result`: `type`, `subtype`, `is_error`, `stop_reason`,
  `terminal_reason`, `num_turns`, `safety_stops`, `duration_ms`, `duration_api_ms`, `ttft_ms`,
  `total_cost_usd`, `usage`, `modelUsage`) and the names, without values, of every other field
  (`cli_unknown_keys`), so the reply, session ids, the login's expiry, denied tool calls and any
  field a later CLI adds stay out of the transcript, while a new field still shows up by name. It
  adds `wall_ms`, timed by the provider, and the `claude --version` line, read once per run, in
  both call modes.

**Consequences.**
- A stopped shopper shows as missing coverage instead of a clean visit, and its transcript holds
  the CLI's own account of the call: `safety_stops`, `terminal_reason`, `num_turns`, and the
  usage with `output_tokens_details.thinking_tokens`, which #37 needs.
- The detection relies on CLI behaviour read from its code, not documented. If a later CLI
  renames `safety_stops` or stops continuing after a stop, this ADR and the provider need review;
  the CLI version in each `llm_raw` line shows which behaviour a run had.
- The text fallback could flag a reply that opens with the sentence for another reason. Only
  CLIs without the field use it, and a reply that quotes it further in is not flagged. It is not
  limited to replies without tool calls: the stopped shopper of #40 wrote the sentence and called
  `finish` in the same reply. It also misses paraphrases ("cut off by a safety check"); the `ended_without_finish` rule covers a
  stopped shopper that does not call `finish`, one that does is still missed.
- `max_turns` tasters still count as completed: they walked until the turn limit and usually
  recorded something. `OutcomeStatus::is_success` is unchanged; only the taste count reads the
  status directly.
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
- Keep every CLI field except a few known ones (the first version of this change): would have
  shown `safety_stops` with its value, but would also write any field a later CLI adds, such as
  account or path data, to transcripts people share. Listing unknown field names gives the same
  early warning without the values.
- Keep only the known fields, without the unknown names: would have hidden `safety_stops`, the
  field this decision rests on, until someone read the CLI's code.
