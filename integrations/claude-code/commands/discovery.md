---
description: Run an experience discovery on a target (URL, host, store id or localhost app) and get segment-first, sized hypotheses
argument-hint: <target> [profile] [goal…]
---

# /discovery

Run the `discovery` harness on **$ARGUMENTS** and turn its report into a short, decision-ready
answer.

Parse the arguments: the first token is the **target** (a URL, a host like `www.store.com`, an
id the profile knows how to resolve, or a local app like `http://localhost:3000`). An
optional second token without spaces that matches a profile name (`generic`, `commerce`,
`saas`, `shopify`, `vtex`, or a private one such as `ollie`) is the **profile**; the rest is the
**goal** (free text, e.g. "why do mobile returning users drop at payment?"). If no profile is
given, use `commerce` for stores and `generic` otherwise. If the user mentions PostHog or
Plausible, add `--source posthog` or `--source plausible` (credentials come from the
environment).

## Steps

1. **Start the run.** Prefer the `discovery` MCP tools (`discovery_run`, then poll
   `discovery_status` every ~30–60 s). If the MCP server is not available, run the CLI in
   headless mode instead:
   `discovery run -t <target> -p <profile> -g "<goal>" -n` (it prints progress lines and the
   report path at the end). Don't interrupt a run that is making progress; runs take minutes.
2. **Read the report** with `discovery_report` (or open `report.json` / `report.md` from the
   run directory). `report.json` follows `discovery schema report`.
3. **Answer in this shape** (keep it tight):
   - The **recommended** hypothesis: title, who it targets (segment path), the If/then/because,
     size (low–central–high + unit + label), cost, how to validate it, and its falsifier.
   - At most two more highlights, then one line on what else is in the backlog.
   - Bugs and measurement issues separately ("fix these, they are not experiments").
   - What was **not** covered (from `coverage`) and data limits (`data_coverage.level`,
     failed measurement checks).
4. **Offer next steps**, without doing them unprompted: implement or prototype a hypothesis in
   this codebase (use the hypothesis `change.implementation_hints`, `change.surfaces` and the
   prototype files under `prototypes/<H-id>/`), record a human review mark
   (`discovery_review`: would_test / already_known / too_small / wrong), or re-run with a
   narrower goal.

## Rules

- Quote numbers with their units exactly as the report states them; never invent sizes.
- Keep "observed" and "inferred" apart when you summarize.
- Never ask the harness to complete purchases or enter real personal/payment data
  (`--allow-transactions` is off by default; keep it off).
