# 0019 — Models that can't view images are told so; observations record whether their screen was seen (schema `0.3`)

**Status.** Proposed (2026-12-10). Bumps the report schema to `0.3`.

**Context.** The `claude-code` provider cannot pass images, and neither can `openai` with the text
tool protocol; both report `images: false` in `ProviderCapabilities`. The agent loop answered every
screenshot from those providers, from the first one, with "[image omitted: image budget for this
conversation reached; refer to the evidence id instead]" (#40). The agents read "budget", took more
screenshots, and the prompts still asked them for visual judgement. One agent wrote "Screenshot
images were not visible to me (image budget reached)". Every layout claim in those runs (above the
fold, overlays, tap targets) came from page text and `browser_measure`, and one headline hypothesis
was contradicted by a screenshot nobody could read: the sticky CTA it said was missing existed.
Nothing in `report.json` told a reader which observations rested on a screen someone had seen.

**Decision.**
- The provider's `images` capability drives it; no new capability is added.
- When it is `false`, the agent loop replaces a tool's image with a text that says the model
  cannot view images, that the screenshot is still saved as evidence (its id is in the tool's
  text) and that `browser_snapshot` and `browser_measure` are the tools to judge the page with.
  The budget message stays for providers that can view images and have used `max_images`.
- The `taster`, `recon` and `drafter` prompts get an `images` template variable. When it is
  `false` they say the model cannot view screenshots, ask for layout to be judged with snapshot
  and measure, and ask the taster to say in `observed` what it measured and with which tool.
  Screenshots are still taken: experience findings still cite one, for the report's readers.
- `Observation` gets `basis: Option<ObservationBasis>`, `dom` or `visual`. The harness sets it in
  `record_observation`; the model has no field for it. Only observations of a screen get one:
  every `experience` observation, and a `technical` one that cites a screenshot or a page
  snapshot. A `technical` observation sized from error events, and every other kind (`data`,
  `benchmark`, `heuristic`, `qualitative`, `measurement`), gets none. A screen observation is
  `visual` when the provider can view images and it cites a screenshot evidence id, and `dom`
  otherwise.
- `report.md` gets a `Basis` column in the observations table, and every `experience`
  observation with `basis: dom` reads "(DOM only: layout not seen)" after its title. The agents
  see the same mark wherever the board lists observations by line (the board summary in the
  judge's task, `read_board` sections) and in the hypothesis brief of the prototyper and drafter;
  `read_board` by id returns the observation with its `basis`.
- `SCHEMA_VERSION` goes from `0.2` to `0.3`. The field is additive and skipped when absent, so
  `0.1` and `0.2` reports still parse; a test reads the committed `0.1` example report.

**Consequences.**
- A model without images learns at the first screenshot what it can use instead, and nothing
  reads like a limit it could wait out.
- A report reader can tell which experience findings were made without seeing the screen. The
  mark covers the whole observation, including ones that make no layout claim (a shipping price
  read from the page text): there is no guess about which sentences are about layout.
- `visual` means the model could view images and cited a screenshot, not that this image reached
  it: an agent past `max_images` (6) that cites a later screenshot still gets `visual`.
- Public types change: `Observation` in `discovery-core`, and `BoardConfig` and `PromptInputs` in
  `discovery-agent`. Code outside the workspace that builds them with a struct literal must add
  the new field, and `prompts::template_context` takes the `images` flag.
- The TUI does not show `basis`.
- Not covered: captioning screenshots with a vision-capable provider after the run, which #40
  lists as an option.

**Alternatives.**
- Let the model declare `basis`: a model that cannot view images could still say `visual`, which
  is the failure #40 reports.
- Let the model declare it and force `dom` when the provider has no images: with a vision
  provider the claim would go unchecked.
- Track which evidence reached the model as an image, and mark `visual` only for those: closes
  the `max_images` gap above, but the agent loop would have to record on the board what it
  delivered. Left for when that gap shows up in a run.
- A third value for observations that don't come from a screen (such as `data`): a category #40
  did not ask for, and old reports would still need a default.
- `dom` for every observation that isn't visual: `dom` would mean both "read from the page" and
  "not from a screen", and the report would mark data findings.
- Mark only the sentences that make layout claims, found by keywords (above the fold, sticky,
  overlay, tap target…): a word list misses some and flags others, and needs upkeep.
- Hide `browser_screenshot` from models that can't view images: the report's readers would lose
  the screenshots, and experience findings need one.
