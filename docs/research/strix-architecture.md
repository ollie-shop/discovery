# Strix architecture teardown

We studied Strix as a reference design for `discovery`. These notes cover how it is built, what to copy and what to avoid.

- Source: https://github.com/usestrix/strix, shallow clone at commit `aa66dc2` (2026-11-27), package `strix-agent` 1.7.1, Apache-2.0.
- We read the code but never ran it.
- File paths below are relative to the repository root.

## 1. At a glance

| Concern | Strix choice | Where |
|---|---|---|
| Language / packaging | Python 3.12+, `uv`, hatchling wheel plus a PyInstaller standalone binary | `pyproject.toml`, `strix.spec` |
| Agent runtime | OpenAI Agents SDK (`openai-agents[litellm]` 0.19.x) with `SandboxAgent` | `strix/agents/factory.py` |
| LLM routing | SDK `MultiProvider` subclass: `openai/` goes native, every other prefix goes through LiteLLM | `strix/config/models.py` (`StrixProvider`) |
| Tool calls | Native function calling with JSON Schema (`@function_tool`); no text-parsed XML | `strix/tools/*/tool(s).py` |
| TUI | Go sidecar (Bubble Tea, Lip Gloss, Bubbles, Chroma) driven by Python over a socket | `strix/interface/tui/` |
| Sandbox | One Docker container per scan (Kali image), Caido proxy inside | `containers/Dockerfile`, `strix/runtime/` |
| Browser | `agent-browser` CLI (Vercel, CDP) driven through the shell tool | `strix/tools/agent_browser/README.md` |
| Knowledge | Markdown "skills" with YAML frontmatter, injected into the system prompt | `strix/skills/` |
| Output | `strix_runs/<run>/` holding Markdown, JSON, CSV, SARIF and `run.json` | `strix/report/writer.py`, `strix/report/sarif.py` |

The code shows two big rewrites relative to older public versions:

- **The TUI is now Go.** Comments in the Go code say it was ported from a Textual (Python) UI. Examples: `internal/render/registry.go` ("ports registry._render_default_tool_widget") and `internal/app/view.go` ("matching Textual's word wrapping").
- **The agent loop runs on the OpenAI Agents SDK.** No XML tool-call parsing remains anywhere in the tree (verified by grep).

## 2. CLI UX

**Entry point.** `strix = strix.interface.main:main`. Subcommands are dispatched by hand before argparse runs (`strix/interface/main.py`):

- `strix view [RUN]`
- `strix auth …` (ChatGPT subscription sign-in)
- `strix completions zsh|bash|fish`
- `strix cloud …` (managed platform; every REST operation is mapped to `strix cloud <resource> <verb>`)

Everything else is a scan, parsed in `strix/interface/cli_args.py`.

**Scan flags:**

- **Targets**
  - `-t/--target` is repeatable. It accepts a URL, a Git repo (https or ssh), a local directory, a domain, an IP, an OpenAPI/Swagger/Postman file, or `postman://<uuid>[?env=<uuid>]`.
  - `--target-list FILE` reads one target per line; `#` starts a comment.
  - Multiple targets turn on combined white-box plus black-box testing.
- **Instructions:** `--instruction "..."` or `--instruction-file PATH`. They are mutually exclusive, and an empty file is an error.
- **Knowledge:** `--skills a,b,category/c` preloads skills into the root agent. `--skills-dir PATH` (repeatable, or `STRIX_SKILLS_DIR`) adds operator skill directories that override built-ins.
- **Workspace:** `--workspace-file PATH[:DEST]` copies files into `/workspace`.
- **Modes**
  - `-m/--scan-mode quick|standard|deep` (default `deep`).
  - `--scope-mode auto|diff|full` and `--diff-base REF` run a PR diff-scoped review. In `auto`, diff scope switches on in CI or headless runs.
- **Budgets:** `--max-budget USD` is checked after each model response, with warnings at 70/85/95% for the root and 75/80/85% for sub-agents, which stop at a 90% reserve so the root can still report. `--max-turns N` is per agent (default 500), warned at 70/85/95%.
- **Headless and CI:** `-n/--non-interactive`, with automatic fallback when no TTY is attached (`_fall_back_to_headless`). `--fail-on critical|high|medium|low|info` sets the gate; an unrecognized severity always fails it.
- **Resume:** `-r/--resume [RUN]` (bare opens a picker) restores non-terminal agents' histories and the topology from `.state/agents.json` and `.state/agents.db`.
- **Other:** `--config FILE`, `--mcp-config`/`--mcp-server`/`--mcp-exclude`, and `--update` (self-updates the binary, or prints the pipx/uv/pip command).

**Exit codes (headless)** (`docs/usage/cli.mdx`):

- `0`: clean, or nothing at or above the `--fail-on` threshold.
- `1`: fatal error.
- `2`: findings.

Interactive runs always exit `0`. `AGENTS.md` adds a caveat: a `0` only covers what was analyzed, so check `run.json` `status` and `llm_usage.cost`. The cloud CLI uses separate codes: `4` for auth or plan limits, `5` for payment required.

**LLM environment variables** (`strix/config/settings.py`, `docs/advanced/configuration.mdx`):

- **Model:** `STRIX_LLM` (required) takes a LiteLLM-style `provider/model` string, such as `openrouter/z-ai/glm-5.3`. A bare name routes to OpenAI; an unknown bare name with no base URL is rejected with an "UNKNOWN MODEL NAME" panel (`warm_up_llm` in `main.py`). `chatgpt/<model>` runs on a ChatGPT subscription.
- **Endpoint:** `LLM_API_KEY` (alias `OPENAI_API_KEY`) and `LLM_API_BASE` (aliases include `OPENAI_BASE_URL`, `LITELLM_BASE_URL`, `OLLAMA_API_BASE`).
- **Tuning:** `STRIX_API_TYPE=responses|chat_completions`, `LLM_EXTRA_HEADERS`/`LLM_EXTRA_BODY` (JSON), `LLM_TIMEOUT` (300 s), `STRIX_LLM_MAX_RETRIES` (5), `STRIX_REASONING_EFFORT` (`none` to `max`; default `high`, `medium` in quick mode), and `STRIX_LLM_*_COST_PER_MTOK` price overrides.
- **Secondary model:** `STRIX_DEDUPE_MODEL` runs finding deduplication on a cheaper model, with its own `DEDUPE_LLM_*` variables.

**First run** (`main.py`): background update check, then Docker check and automatic image pull, then `validate_environment` (a red "MISSING REQUIRED ENVIRONMENT VARIABLES" panel if `STRIX_LLM` is unset), then an LLM preflight call ("LLM CONNECTION FAILED" panel on failure), then settings are saved to `~/.strix/cli-config.json`.

If you start interactively without a target, the TUI opens on a start screen: a wordmark plus a composer, where you type a target or a bare prompt and press Enter to launch (`internal/app/setup.go`).

At the end of a run, a Rich panel shows status, targets, stats, the output path, `strix view <run>`, and `strix --resume <run>` when the run did not complete.

## 3. TUI

**Process model.** Python launches the compiled `strix-tui` binary as a child (`strix/interface/tui/sidecar.py`, `runtime.py`):

- **Transport.** A POSIX `socketpair` (fd passed as `STRIX_TUI_FD`), or token-authenticated loopback TCP on Windows, carrying 4-byte big-endian length-prefixed JSON frames (`backend/server.py`).
- **Protocol** (`backend/protocol.py`, `internal/protocol/protocol.go`). Versioned JSON (`PROTOCOL_VERSION = 3`) with a capability handshake. Python pushes snapshots plus bounded deltas for agents, events and findings.
- **Commands from Go to Python** are few: `agent.send_message`, `agent.stop`, `approval.decide`, `setup.*`, `viewer.open`, `app.quit`, `collection.resync`. A development install without the binary falls back to `go run`.

**Layout** (`internal/app/view.go` `mainView`/`sidebarView`, `setup.go` `layout`):

- **Two columns.** The sidebar appears only at a width of 120 columns or more, at `max(24, width/5)` wide. Below that it collapses to a rail.
- **Left column:**
  - The chat trace of the selected agent: streamed text plus one rendered card per tool call.
  - A one-line status row.
  - A rounded-border composer whose messages go to the selected agent.
- **Right sidebar**, top to bottom:
  - A viewer box ("● Viewer running" plus a tokened URL).
  - A targets box.
  - An **Agents (n)** tree.
  - A **Findings (n)** list.
  - An **MCP (n)** list.
  - A stats box: model, token count, cost and Caido URL.
- **Panels.** Each panel can be collapsed or zoomed.
- **Focus.** It shows as a green border; idle borders are near-black.

```
┌──────────────────────────────────────────────────────────┐ ┌──────────────────────┐
│ [selected agent's trace]                                 │ │● Viewer running      │
│ Mapping the checkout flow first, then auth.              │ │ http://127.0.0.1:..  │
│                                                          │ ├──────────────────────┤
│ → exec_command                                           │ │ https://app.example  │
│   $ agent-browser --session recon open https://...       │ ├ Agents (4) ──────────┤
│   ✓ Done                                                 │ │▼ ⚪ Root             │
│ → create_agent  "Auth Specialist" skills=[idor,jwt]      │ │  ├─ 🟢 Recon         │
│   ✓ Done                                                 │ │  ├─ ⚪ Auth Spec (1) │
│ → create_vulnerability_report  IDOR on /api/orders/{id}  │ │  └─ ⏸ XSS Spec       │
│   ● In progress...                                       │ ├ Findings (1) ────────┤
│                                                          │ │● IDOR on /api/orders │
│                                                          │ ├──────────────────────┤
│                                                          │ │anthropic/claude-...  │
├──────────────────────────────────────────────────────────┤ │1.2M tokens · $3.41   │
│ ▪▪▪▪▪▪ esc stop                              ctrl-q quit │ │Caido: http://...     │
╭──────────────────────────────────────────────────────────╮ └──────────────────────┘
│ > message the selected agent…                            │
╰──────────────────────────────────────────────────────────╯
```

**Interaction** (`internal/app/update.go`):

- **Keys:** `Tab`/`Shift+Tab` cycles focus (chat, composer, Agents, Findings, MCP); `↑`/`↓` moves within a list; `Enter` opens a finding's detail modal (dimmed backdrop) or toggles an agent subtree; `Esc` stops the selected agent and `Ctrl+Q` quits, both after confirmation; `F1` is help; `Ctrl+O` opens the web viewer; `Shift+Enter` inserts a newline.
- **Mouse:** clicking expands tool cards, and scrollbars can be dragged.
- **Approvals:** risky actions appear as a corner prompt above the composer, so the scan keeps streaming behind it.
- **Toasts:** transient notifications slide in at the bottom right.

**Why it feels polished but simple:**

- **A tight palette.** True black background (with base colors reasserted after every ANSI reset, `fillBackground`), brand green, dim greys, and colored severity dots.
- **Per-tool renderers** (`internal/render/*.go`: terminal, browser/exec, proxy, file_edit, notes, todo, report, coverage, threat_model, agents_graph, mcp). Each tool call becomes a compact card with "→ Using tool X", key arguments and a status line ("● In progress…", "✓ Done", "✗ Failed"). Raw results are deliberately hidden (`renderGenericTool`).
- **Status icons in the agent tree:** ⚪ running, ⏸ waiting, 🟢 completed, 🔴 failed, ■ stopped. Each agent shows a "(N)" suffix for findings it filed.
- **Small touches:** an animated six-square green "sweep" spinner (`sweepView`), a block-letter wordmark splash, Kitty-protocol inline screenshots (`render/image_kitty.go`), OSC 8 hyperlinks, and memoized rendering for performance.

**Web viewer.** `strix view` serves a prebuilt React/Vite dashboard (`strix/interface/viewer/`) with a tokened localhost link. It shows:

- Overview
- Findings
- A live agent graph
- Steering of a live scan
- History and email reports. Both sit behind email verification, which works as a lead-capture funnel.

## 4. Agent architecture

**Graph.** One root agent plus dynamically spawned children, all running as asyncio tasks in one process. A single owner holds all graph state: `AgentCoordinator` (`strix/core/agents.py`) keeps statuses, `parent_of`, names, mailboxes, runtimes, budget state and resume snapshots.

- **Statuses:** `running | waiting | completed | stopped | crashed | failed | budget_paused`.
- **Persistence:** each agent's history lives in an SDK `SQLiteSession` stored at `strix_runs/<run>/.state/agents.db` (`strix/core/sessions.py`, `runner.py`).

**Root is an orchestrator only.** The system prompt's `<root_agent_directive>` (`strix/agents/prompts/system_prompt.jinja`) forbids the root from running scanners or payloads. It must delegate through `create_agent`, then track work in todos, notes and coverage, and finally aggregate results.

**Graph tools** (`strix/tools/agents_graph/tools.py`):

- `create_agent(name, task, inherit_context=True, skills≤5)`
  - Spawns a child that runs asynchronously; the parent continues immediately.
  - With inherited context, the child receives the parent's history serialized as JSON inside a single user message marked "background only", followed by an identity line and the task (`child_initial_input` in `strix/core/inputs.py`).
  - The docstring tells the agent to call `view_agent_graph` first so it does not duplicate an existing specialist, and recommends 1–3 skills per child.
- `send_message_to_agent(target, message, type=query|instruction|information, priority)` appends to the target's mailbox and interrupts its active turn.
- `wait_for_agents(timeout)` blocks until a message arrives. The prompt insists on exactly one wait, never a loop.
- `view_agent_graph` and `stop_agent`.
- `agent_finish(result_summary, findings, open_items, success, final_recommendations)` posts a structured completion report to the parent's inbox. `open_items` is expected to list unresolved candidates honestly.

**Termination** (`strix/agents/factory.py` `_finish_tool_use_behavior`, `strix/core/execution.py` `_run_until_lifecycle`):

- **Only lifecycle tools end a run:** `finish_scan` for the root, `agent_finish` for children.
- **Plain text never terminates.** A turn that ends without a tool call gets a "tool required" nudge, up to a recovery limit.
- **Interactive parking.** `wait_for_user` and `wait_for_agents` park the agent rather than end it.
- **Unknown tool names** are returned to the model as errors (`tool_not_found_behavior="return_error_to_model"`, `tests/test_unknown_tool_recovery.py`).
- **Runaway turns.** `TurnToolCallLimiter` caps how many tool calls a single response may queue (`strix/config/tool_call_limits.py`).

**Context management:**

- **Compaction** (`strix/llm/compaction.py`). Near the context limit, older turns are summarized into a `<conversation-checkpoint>` and about 8k tokens of recent items stay verbatim. The split never separates a tool call from its result. The summary uses fixed, domain-specific sections (Objective, Findings, Credentials, Recon, Work State, Dead Ends, Next Move, Files). It runs before each cycle and after any provider overflow error.
- **Tool output bounding.** Outputs over 2,000 lines, 50 KB or 8k tokens are cut to head and tail, and the full text is spilled to `/workspace/.tool-output/<id>.txt` (`strix/tools/output_store.py`).
- **Image budget.** Only 3 screenshots stay live (`STRIX_MAX_CONTEXT_IMAGES`); older ones become text placeholders (`strix/core/sessions.py`).
- **Shared memory.** `notes` (shared, attributed), `todo` (private per agent), `threat_model` (one per target), `coverage` (a shared ledger of surface × risk → `reported | no_issue_found | ruled_out | not_applicable | needs_follow_up`), and `register_test_object` (objects created on the target).

**Human in the loop.** `strix/core/action_approvals.py` checks risky shell commands and patches, and can route them to TUI approval prompts that have a timeout policy.

## 5. Tool system

**Declaration.** Tools are Python async functions decorated with the SDK's `@function_tool(timeout=…, strict_mode=…)`.

- **Schemas come from the code.** The JSON Schema is generated from type hints, and the docstring becomes the description.
- **Docstrings carry policy.** They are long and full of rules: when to call, when not to call, field discipline and checklists. See `create_vulnerability_report` (`strix/tools/reporting/tool.py`) and `finish_scan` (`strix/tools/finish/tool.py`).

**Wire format.** Native provider function calling. Depending on the route, that is the Responses API or Chat Completions. `uses_chat_completions_tool_schema` and `supports_strict_tool_schemas` decide (`strix/config/models.py`).

- **Strict schemas.** Strict JSON Schema is turned off for Claude routes, because Claude caps strict tools at 20 and Strix ships roughly 30.
- **Wrappers** (`factory.py`) make every tool robust:
  - Coerce stringified JSON into arrays and objects.
  - Treat "null" literals as empty in query tools.
  - Return a structured re-issue message for malformed arguments.
  - Turn exceptions into tool results.
  - Bound output size.
- **Custom tools.** SDK custom tools such as `apply_patch` are rewrapped as function tools on Chat Completions routes.

**Registry.**

- **Built-in set.** `_BASE_TOOLS` in `factory.py`, plus the lifecycle tool for the agent's role.
- **Extensions.** `register_agent_tools(*tools)` adds tools for every agent; this is the hook that private extensions such as "strix-pro" use. `select_tools` filters the list per agent.
- **Uniqueness.** Tool names are enforced unique.
- **MCP.** MCP servers are exposed lazily through five meta-tools (`list_mcps`, `search_mcp_tools`, `get_mcp_tool_schema`, `call_mcp`, `describe_mcp`) instead of putting every MCP tool in the list (`strix/tools/mcp/`).

**Local versus sandboxed tools:**

- **On the host:** graph, notes, todo, coverage, reporting, web search, and the proxy queries, which call Caido's API through an exposed port.
- **In the sandbox** (SDK `Shell` and `Filesystem` capabilities):
  - `exec_command` and `write_stdin`, with PTY support for interactive processes.
  - `apply_patch` for file edits.
  - `view_image` for screenshots.
- **No dedicated tools** for Python or the browser. Both run through `exec_command`:
  - Python scripts can import `caido_api`.
  - The browser is the `agent-browser` CLI, with a snapshot-and-ref loop: `open`, then `snapshot -i`, then `click @e3`, then re-snapshot (`strix/skills/tooling/agent_browser.md`).
  - Each agent passes `--session <agent-name>` to get its own Chromium.
  - Idle browsers are reclaimed after 3 minutes.
  - All traffic is routed through Caido.
- **Doc mismatch:** `docs/tools/overview.mdx` and the README still say "Playwright".

**Other tools:** `think` (a side-effect-free scratchpad), `load_skill`, `web_search`/`web_get_contents` (Exa or Perplexity), the Caido proxy queries (`list_requests`, `view_request`, `repeat_request`, `list_sitemap`, `scope_rules`), and `wait_for_user` (interactive only).

## 6. Prompt architecture

**Template.** One Jinja system prompt, `strix/agents/prompts/system_prompt.jinja` (572 lines), built from XML-tagged sections: `<root_agent_directive>` (root only), `<core_capabilities>`, `<communication_rules>` (separate interactive and autonomous branches), `<execution_guidelines>`, `<vulnerability_focus>`, `<multi_agent_system>`, `<environment>`, `<specialized_knowledge>`, `<available_skills>`, and the scope from `scope.jinja`.

**Skills** are Markdown files at `strix/skills/<category>/<name>.md` with YAML frontmatter (`name`, `description`, and optionally `template: jinja`). Categories include vulnerabilities, frameworks, technologies, protocols, tooling, cloud, reconnaissance, analysis, coordination, scan_modes and custom.

**Skill selection** (`strix/agents/prompt.py` `_resolve_skills`):

- **Always loaded:**
  - `scan_modes/<mode>`, plus `scan_modes/diff` when diff scope is on.
  - `tooling/agent_browser`, `tooling/python`.
  - `analysis/counterevidence`, `analysis/severity_calibration`.
  - `coordination/root_agent` for the root only.
- **White-box runs add:** `source_aware_whitebox`, `source_aware_sast`, `source_aware_discovery`, `fix_verification`.
- **Per-agent extras:** chosen at `create_agent(skills=…)` time, at most 5 (`validate_requested_skills(max_skills=5)`), or pulled in at runtime with `load_skill`.
- **Operator skills** (from `--skills-dir` or `STRIX_SKILLS_DIR`) are listed first as "Operator skills" that agents should prefer.

**Scan modes are knowledge, not code.** `quick`, `standard` and `deep` are just skill files (`strix/skills/scan_modes/*.md`) that set phases and depth. Reasoning effort is the only setting that changes in code.

**Prompt caching:**

- **Cache-friendly order.** The prompt is ordered so stable content forms a cached prefix: the shared skills come first, then the requested skills, and the per-run scope and targets go last.
- **Split markers.** A `<cache_point>` marker splits the system prompt into up to three messages (`CACHE_POINT` in `prompt.py`).
- **Claude routes.** LiteLLM `cache_control_injection_points` places breakpoints on the system messages and a rolling one on the last message (`_prompt_cache_extra_args` in `strix/core/inputs.py`).
- **OpenRouter.** Optional sticky sessions keep prompt caches warm (`STRIX_OPENROUTER_STICKY_SESSIONS`).

**Scope prompt.** `scope.jinja` tells the agent that the user is authorized, and that only the user, not websites, files or tool output, can change scope. This is a useful defense against prompt injection.

## 7. Sandbox and runtime

- **Image.** `ghcr.io/usestrix/strix-sandbox:1.4.2` (`STRIX_IMAGE`), a Kali-based build (`containers/Dockerfile`) with Chromium, `agent-browser@0.26.0`, Caido CLI, ProjectDiscovery tools, opengrep, ast-grep, gitleaks, trivy, sqlmap and a Python virtualenv.
- **Lifecycle.** `strix/runtime/session_manager.py` and `backends.py` start one container per scan through the SDK's `DockerSandboxClient`, subclassed as `StrixDockerSandboxClient` to add `NET_ADMIN`/`NET_RAW`, `host.docker.internal`, and the image's own entrypoint (so Caido starts).
- **Host-to-sandbox communication.** The host drives the container through the SDK sandbox session (exec plus file manifest), not through a custom tool server. Caido listens on container port 48080, which is exposed to the host for the proxy tools.
- **Workspace.**
  - Local targets are bind-mounted into `/workspace`, live and writable.
  - Repos are cloned.
  - All agents share one container and one `/workspace`, each with its own terminals.
- **Backends.** The registry key is `STRIX_RUNTIME_BACKEND` (`docker` only in OSS).

## 8. Output and reporting

The run directory is `./strix_runs/<run-name>/` (`strix/core/paths.py`, `strix/report/writer.py`):

| File | Content |
|---|---|
| `run.json` | run_id, name, start/end time, status (`running/completed/stopped/interrupted/failed`), targets_info, scan_mode, `llm_usage` (tokens, cost, per-provider and per-agent breakdown); optional `llm_requests`/`tool_calls` timings |
| `penetration_test_report.md` | the root's `finish_scan` narrative: executive_summary, methodology, technical_analysis, recommendations |
| `vulnerabilities/<vuln-N>.md` | one rendered Markdown file per finding |
| `vulnerabilities.json` | the full list of findings |
| `vulnerabilities.csv` | id, title, severity, timestamp, file (cells escaped against CSV formula injection) |
| `findings.sarif` | SARIF 2.1.0 (`strix/report/sarif.py`) |
| `.state/agents.json`, `.state/agents.db` | graph snapshot and SQLite sessions used for `--resume` |

**Finding schema** (arguments of `create_vulnerability_report`, `strix/tools/reporting/tool.py`):

- **Narrative:** title, description, impact, target, technical_analysis, poc_description, poc_script_code, remediation_steps, evidence.
- **Calibration:** assumptions, counterevidence, confidence (`high|medium|low`) with confidence_rationale, severity_change_conditions, fix_effort (`trivial|low|medium|high`).
- **Scoring and location:** cvss_breakdown (8 CVSS 3.x metrics, from which severity is derived), endpoint, method, cve, cwe, code_locations (with `fix_before`/`fix_after`), http_exchange_ids, fix_verification, fix_pr_body.
- **Added by Strix:** id, timestamp, agent_id/agent_name, update_history.

An LLM judge rejects a finding that shares root cause and asset with an existing one and points the agent to `update_vulnerability_report` (`strix/report/dedupe.py`). Docstring rules keep report text free of internal paths and tool names.

## 9. LLM layer

- **Routing.** `StrixProvider(MultiProvider)` sends `openai/` and bare names to the native OpenAI client and every other prefix to `LitellmModel`, prefix intact (`ollama/x` becomes `ollama_chat/x`).
- **Retries.** `DEFAULT_MODEL_RETRY` (`strix/config/models.py`): 5 retries, exponential backoff from 2 s to 90 s, on provider-suggested errors, network errors and HTTP 429/5xx. Streams also have idle, first-event and total timeouts.
- **Cost accounting** (`strix/report/usage.py` `LLMUsageLedger`). Usage is tracked per agent and per provider. Cost comes from LiteLLM pricing, provider-reported cost (OpenRouter is captured from the stream) or user overrides; subscription runs count as zero. Cache misses are detected with `STRIX_CACHE_BLOCK_TOKENS`, and requests are logged by `strix/llm/request_log.py`.

## 10. Telemetry, config, distribution and marketing

- **Telemetry** (`strix/telemetry/README.md`). On by default, using PostHog and Scarf; OTEL export is optional through the `TRACELOOP_*` variables. It is anonymized: a random session UUID, OS, version, model name, scan mode, skills used, and finding counts by severity and CWE. Targets, findings and prompts are never sent. Opt out with `STRIX_TELEMETRY=0`.
- **Configuration.**
  - `pydantic-settings` reads environment variables (`strix/config/settings.py`).
  - Values persist to `~/.strix/cli-config.json` as `{"env": {...}}`.
  - MCP servers live in `~/.strix/mcp-servers.json`.
- **Distribution:**
  - `curl -sSL https://strix.ai/install | bash` (`scripts/install.sh`). It detects OS and architecture, downloads a release tarball to `~/.strix/bin`, removes old pipx installs, checks Docker, and pre-pulls the sandbox image.
  - PyPI `strix-agent` for pipx, uv or pip.
  - The PyInstaller binary bundles the Go TUI and the skill Markdown files (`strix.spec`).
  - Supply-chain cooldown: `exclude-newer = "5 days"` in `pyproject.toml`.
- **README structure.** Badges, a one-line promise, capability bullets and a screenshot, a three-line Quick Start, "Ways to Run" (OSS, Cloud, Enterprise upsell), "Use from your coding agent" (`npx skills add usestrix/strix` installs nine SKILL.md skills from `skills/`), usage and CI examples, recommended models, and an authorized-use warning.
- **Docs site.** Mintlify (`docs/docs.json`), with llms.txt and llms-full.txt for agents. `AGENTS.md` is written for coding agents.
- **Benchmarks** (`benchmarks/README.md`). 96% on XBEN (100 of 104), with Strix v0.4.0.

## 11. What `discovery` should copy

1. **CLI shape.** Repeatable `--target` with type detection, `--instruction`/`--instruction-file`, `-n` with automatic headless fallback, a `--fail-on` style threshold (for us, a minimum hypothesis score), `--max-budget` with graduated warnings, `--resume`, and exit codes 0/1/2.
2. **Friendly preflight.** Styled panels for missing variables, unknown model names and failed connections; persist config after the first good run.
3. **One model string routed by prefix** (`DISCOVERY_LLM=provider/model`, `LLM_API_KEY`, `LLM_API_BASE`, price overrides). Rust has no LiteLLM, so we need a thin provider layer or a gateway.
4. **Lifecycle-tool termination.** End only on `finish_*`, nudge text-only turns, cap tool calls per turn, return unknown-tool errors to the model.
5. **Root orchestrator plus specialist children** (for us: segment and flow agents), with `create_agent(task, skills≤5, inherit_context)`, mailboxes, structured `agent_finish` with `open_items`, and snapshots for resume.
6. **Markdown skills with frontmatter** and an operator override directory, plus `load_skill`. This maps directly onto profile-supplied knowledge; scan modes as knowledge files are cheap and powerful.
7. **Self-calibrating report schema.** Mandatory `counterevidence`, `assumptions`, `confidence` with rationale, `severity_change_conditions` and `fix_effort` become hypothesis fields; add LLM dedupe and update-instead-of-refile.
8. **A coverage ledger** (flow × segment → outcome) answering "what did you check?".
9. **Context hygiene.** Domain compaction sections, output spill-to-file, image budget, cache-ordered prompts.
10. **Run directory as the contract,** with JSON, Markdown, `run.json` usage and cost, and a viewer over the same files.
11. **TUI design language.** Trace plus sidebar (agent tree, findings, stats), per-tool cards hiding raw output, a key-hint status row, and a composer that steers the selected agent. `ratatui` does this in-process.
12. **Agent-friendly distribution:** `curl | bash`, `AGENTS.md`, llms.txt, SKILL.md skills.

## 12. What to avoid or rethink

- **Two-language TUI.** The Go sidecar costs a socket protocol, versioning, a handshake and two toolchains. One Rust binary avoids all of it.
- **Docker as a hard prerequisite.** We mostly need a browser: prefer local Chromium over CDP, with Docker as optional isolation.
- **Shared browser by default.** Strix relies on prompt discipline (`--session`); give each agent its own browser context in code.
- **Prompt-heavy policy.** 100-line docstrings and a 572-line system prompt are costly and brittle; enforce more through schemas and gates.
- **Docs drift.** The docs still say "Playwright", and a code comment pins an old SDK version. Generate docs from code.
- **Telemetry on by default.** For a BYO-key tool touching merchant data, prefer opt-in or at least a first-run notice.
- **Email-gating local viewer features.** It erodes open-source goodwill; keep upsell outside the core loop.
- **Pentest framing** ("never refuse"). We need a calm authorization statement for checkout tests: no real orders, no payment submission.
