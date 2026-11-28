# 0010 — Append-only agent conversations

**Context.** Recent Claude models validate replayed thinking blocks against history
(preserved thinking) and prompt caching depends on a stable prefix. Strix-style trimming of
old screenshots/tool outputs edits history.

**Decision.** Agent transcripts are strictly append-only. Instead of trimming: truncate large
tool outputs at creation time (full text saved to disk), cap the number of images per agent
(later screenshots return evidence ids only), put warnings in new messages, and keep agents
short-lived (one task per agent; phases hand over via the blackboard).

**Consequences.** Better cache hit rates and no thinking-validation errors; very long tasks
must be split into more agents.
