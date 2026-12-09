# Architecture

`discovery` is an open-source harness that analyzes a digital experience (a checkout, a
storefront, a SaaS signup, any web app) through **data** and **browsing**, and produces
**segment-targeted, sized, falsifiable hypotheses** in a machine-readable report that a
downstream implementation agent (or a human) can act on.

It is to experience optimization what [strix](https://github.com/usestrix/strix) is to
pentesting: a CLI + TUI, your own LLM key, specialized agents, extensible knowledge, and
structured findings.

> Status: v0.1 (MVP). This document is the source of truth for crate boundaries and
> contracts. ADRs in [`docs/adr/`](adr/) record why.

---

## 1. Principles

1. **Methodology is the product.** The default playbook encodes a proven discovery loop
   (see [methodology.md](methodology.md)): fix the measurement ruler → turn the gap into N
   missing conversions → bugs first → segment contributions → mechanisms (data + synthetic
   shoppers) → sized hypotheses → independent critic → prototype/draft.
2. **Segment-first, never one-size-fits-all.** Every observation and hypothesis targets
   segments (dimensions, personas, flow types, clusters).
3. **No size, no rank.** Hypotheses are sized low/central/high in conversions per month with
   an explicit label (`measured | estimate | ceiling | transferred`) and arithmetic. No
   invented scores. Cost sits next to impact and never divides it.
4. **Falsifiable and honest.** Each hypothesis carries a falsifier and a validation plan
   written before cutting data. Observed vs inferred are separate fields. "No cause" is a
   valid result.
5. **Open core.** The harness, the integration SDK, the data model and the methodology are
   open source (Apache-2.0). Data and proprietary knowledge live in **profiles**, which can
   be closed source (e.g. the Ollie profile).
6. **Everything is an event.** The TUI, logs, replays and the MCP server all consume the
   same event stream.
7. **Provider-agnostic.** Bring your own LLM (Anthropic, OpenAI-compatible, Claude Code
   headless). Tools are plain JSON-schema functions.
8. **Safe by default.** Read-only data access, no PII in prompts or outputs, the browser
   never completes a transaction unless explicitly allowed.

---

## 2. The run, end to end

```text
discovery -t <target> -p <profile> [-g "goal"] [--phases ...]

 ┌────────────┐   ┌───────────────┐   ┌──────────────┐   ┌─────────────────────────────────┐
 │ load config│──▶│ load profile  │──▶│ resolve      │──▶│ start integrations (MCP servers)│
 └────────────┘   │ (+extends)    │   │ target       │   └─────────────────────────────────┘
                  └───────────────┘   └──────────────┘                   │
                                                                         ▼
 ┌───────────────────────────────────────────────────────────────────────────────────────┐
 │ ingest data → DuckDB workspace (canonical tables) → coverage level                     │
 └───────────────────────────────────────────────────────────────────────────────────────┘
                                                                         │
                                                                         ▼
 ┌──────────────────────────── Engine (segment-first playbook) ─────────────────────────┐
 │ recon ─▶ data ─▶ taste (N synthetic shoppers in parallel) ─▶ hypothesize ─▶ judge     │
 │                                                       ─▶ prototype (top K) ─▶ draft    │
 │ agents write typed artifacts to the Blackboard; every step emits RunEvents            │
 └──────────────────────────────────────────────────────────────────────────────────────┘
                                                                         │
                                       ┌─────────────────────────────────┼───────────────┐
                                       ▼                                 ▼               ▼
                               report.json (contract)            report.md        events.jsonl
```

### Phases (default playbook)

| Phase | Agent role(s) | Needs | Produces |
|---|---|---|---|
| `recon` | `recon` (1) | browser (optional), data catalog | target notes, context check (what already exists, business rules), plan |
| `data` | `data_analyst` (1) | data | measurement ruler, segments (dimension tree + taxonomies + clusters), gap account (N), bug sizing, data observations, coverage |
| `taste` | `taster` (N, parallel, one browser session each) | browser | experience observations with screenshots (≤5 findings per shopper), coverage |
| `hypothesize` | `strategist` (1) | board | hypotheses: typed (bug/loss/experience/strategy/lever/measurement), sized, falsifiable, with validation plan |
| `judge` | `judge` (1) | board (not transcripts) | verdicts + checks; harness ranks by central size and picks one recommended |
| `prototype` | `prototyper` (top K) | prototype capability | CSS/JS/HTML sketch/component/draft-manifest/recipe files |
| `draft` | `drafter` (per prototype) | browser + draft capability | before/after screenshots, `DraftResult` |
| `test` | — | experiment capability | (future) launch + read experiments |
| `report` | `reporter` (1) + code | board | executive summary; report.json / report.md |

Phases are skipped automatically when their capability is unavailable (e.g. no data source
→ `data` is skipped and the run is "heuristic + experience only", `DataLevel::None`).

---

## 3. Crates

```text
                      ┌──────────────────┐
                      │  discovery-cli   │  bin `discovery`: clap, config, app assembly,
                      │                  │  headless printer, MCP server (`discovery mcp`)
                      └───┬───┬───┬───┬──┘
         ┌────────────────┘   │   │   └──────────────────┐
         ▼                    ▼   ▼                      ▼
 ┌───────────────┐  ┌──────────────┐ ┌──────────────┐ ┌───────────────┐
 │ discovery-tui │  │discovery-    │ │discovery-    │ │discovery-     │
 │ (ratatui)     │  │agent (engine)│ │profile       │ │data (DuckDB)  │
 └──────┬────────┘  └──────┬───────┘ └──────┬───────┘ └──────┬────────┘
        │                  ▼                │                │
        │          ┌──────────────┐         │   ┌────────────┴─────┐
        │          │discovery-llm │         │   │discovery-browser │
        │          └──────┬───────┘         │   └────────┬─────────┘
        │                 │                 ▼            ▼
        │                 │          ┌──────────────────────────┐
        │                 │          │ discovery-integrations   │ MCP client, command,
        │                 │          │                          │ http, templating
        │                 │          └────────────┬─────────────┘
        ▼                 ▼                       ▼
 ┌──────────────────────────────────────────────────────────────┐
 │ discovery-core: model, report, events, tool contract, board │
 └──────────────────────────────────────────────────────────────┘
```

Rules:
- `discovery-core` depends on nothing internal. Every crate depends on core.
- `discovery-agent` **does not** depend on data/browser/profile. It receives tools as
  `ToolRegistry`s and factories (dependency inversion). The CLI assembles them.
- `discovery-tui` depends only on core (renders `EventEnvelope`s) → it can replay any run.
- Profiles never require recompiling the harness: they are directories (TOML + markdown +
  optional MCP servers / commands).

### 3.1 `discovery-core` (done — see source)

- `target::{TargetContext, TargetKind}` — `TargetContext::from_input` classifies `--target`.
- `model::*` — ruler, segments, gap account, coverage, evidence, observations, hypotheses.
- `defs::*` — `DimensionDef`, `TaxonomyDef`, `FunnelDef`/`FunnelStep`, `ShopperProfile`.
- `report::{Report, RunInfo, DataCoverage, DataLevel}` — the output contract (`SCHEMA_VERSION`).
- `event::{EventBus, RunEvent, EventEnvelope, AgentInfo, AgentStatus}` + JSONL writer/reader.
- `tool::{Tool, ToolSpec, ToolOutput, ToolContent, ToolCtx, ToolError, ToolRegistry, parse_input}`.
- `blackboard::Blackboard` — typed shared state; every write emits `ArtifactRecorded`.
- `run::{RunContext, RunPaths, Phase, new_run_id}`.
- `capability::Capability`.

### 3.2 `discovery-llm`

```rust
pub trait LlmProvider: Send + Sync {
    fn id(&self) -> &str;
    fn capabilities(&self) -> ProviderCapabilities;      // native_tools, images, streaming
    async fn complete(&self, req: LlmRequest, on_event: Option<StreamSink<'_>>)
        -> Result<LlmResponse, LlmError>;
}
pub struct ModelSpec { pub provider: String, pub model: String }   // "anthropic/claude-opus-5-5"
pub fn parse_model_spec(s: &str) -> Result<ModelSpec, LlmError>;
pub fn provider_from_spec(spec: &ModelSpec, cfg: &LlmConfig) -> Result<Arc<dyn LlmProvider>, LlmError>;
pub struct LlmConfig { pub api_key: Option<String>, pub auth_token: Option<String>, pub base_url: Option<String>,
                       pub timeout_secs: u64, pub max_retries: u32, pub extra_headers: BTreeMap<String,String> }
pub fn default_model() -> String;   // resolution: DISCOVERY_MODEL → ANTHROPIC_API_KEY ⇒ anthropic/claude-opus-5-5 → claude CLI on PATH ⇒ claude-code/claude-opus-5-5
pub mod text_tools;   // text tool-call protocol for providers without native tools
pub mod pricing;      // per-model $ estimates → Usage.cost_usd
pub fn register_provider(key: &str, f: ProviderOverride);   // e.g. "mock/demo" → discovery_agent::demo::DemoProvider
```

Providers:
- **anthropic** — raw HTTP Messages API (`anthropic-version: 2026-10-21`), SSE streaming,
  adaptive thinking (no `budget_tokens`, no `temperature`), `output_config.effort`,
  prompt caching (top-level `cache_control` + system breakpoint), thinking blocks kept as
  `ContentBlock::Opaque` and replayed verbatim, `stop_reason: refusal` handled (never run
  tools from a refused turn), `tool_choice: auto` only (forced tool choice 400s on current
  models), retries with backoff on 429/5xx/overloaded.
- **openai** — Chat Completions compatible (`/v1/chat/completions`), presets for `openai`,
  `openrouter`, `deepseek`, `ollama`, `groq`, `gemini` (OpenAI-compat endpoint), `litellm`.
- **claude-code** — runs `claude -p` headless (`--tools "" --system-prompt-file … --model …
  --no-session-persistence`) and uses the text tool protocol. Each agent keeps one process for
  its conversation (`--input-format stream-json --output-format stream-json`): the first call
  sends the transcript, later calls only the new turn. `DISCOVERY_CLAUDE_CODE_SESSIONS=0` runs
  one stateless process per call instead. Lets anyone with a Claude Code login (or
  `CLAUDE_CODE_OAUTH_TOKEN` from `claude setup-token`) run discovery without an API key.
- **mock** — scripted responses (JSON file or inline) for tests and demos.

Text tool protocol (`text_tools`): tools are rendered into the system prompt; the model
replies with `<tool_call>{"name": "...", "input": {...}}</tool_call>` blocks (one or many);
results come back as `<tool_result name="..." id="...">…</tool_result>` in a user message.

### 3.3 `discovery-integrations`

```rust
pub struct McpServerConfig { pub name: String, pub command: String, pub args: Vec<String>,
    pub env: BTreeMap<String,String>, pub cwd: Option<PathBuf>, pub expose: Vec<String> /*globs*/,
    pub roles: Vec<String>, pub timeout_secs: u64 }
pub struct McpManager;   // Clone (Arc inside)
impl McpManager {
    pub async fn start(configs: &[McpServerConfig]) -> anyhow::Result<Self>;   // failures → warnings, not fatal
    pub fn servers(&self) -> Vec<String>;
    pub async fn list_tools(&self, server: &str) -> anyhow::Result<Vec<McpToolInfo>>;
    pub async fn call(&self, server: &str, tool: &str, args: Value) -> anyhow::Result<McpCallResult>;
    pub async fn core_tools(&self, server: &str, category: &str) -> anyhow::Result<Vec<Arc<dyn Tool>>>; // name = "<server>__<tool>", filtered by `expose`
    pub async fn shutdown(&self);
}
pub struct McpCallResult { pub content: Vec<ToolContent>, pub structured: Option<Value>, pub is_error: bool }

pub mod command { pub async fn run(spec: &CommandSpec) -> anyhow::Result<CommandOutput>; } // timeout, env, cwd, stdin
pub mod template {
    pub fn render(tpl: &str, ctx: &Value) -> anyhow::Result<String>;   // minijinja, strict undefined
    pub fn expand_env(s: &str) -> anyhow::Result<String>;              // ${VAR} and ${VAR:-default}
    pub fn render_value(v: &Value, ctx: &Value) -> anyhow::Result<Value>; // recursively renders strings
}
pub mod http { pub async fn request(spec: &HttpSpec) -> anyhow::Result<HttpResponse>; }
```

### 3.4 `discovery-data`

The canonical data model lives in DuckDB (`<run>/data/workspace.duckdb`). See
[data-model.md](data-model.md) for every table and column.

```rust
pub struct DataWorkspace;   // Send + Sync (Mutex<duckdb::Connection> inside)
impl DataWorkspace {
    pub fn open(path: &Path) -> anyhow::Result<Self>;
    pub fn in_memory() -> anyhow::Result<Self>;
    pub fn ingest_file(&self, table: &str, path: &Path, format: FileFormat, columns: &BTreeMap<String,String>, source_id: &str) -> anyhow::Result<IngestReport>;
    pub fn ingest_rows(&self, table: &str, rows: &[Value], source_id: &str) -> anyhow::Result<IngestReport>;
    pub fn finalize(&self, spec: &FeatureSpec) -> anyhow::Result<()>;     // derive sessions from events if missing, build session_features view
    pub fn coverage(&self) -> anyhow::Result<DataCoverage>;
    pub fn query(&self, sql: &str, limit: usize) -> anyhow::Result<QueryResult>;   // read-only guard
}
pub mod sources {   // adapters: files, posthog, plausible, command, mcp, http
    pub async fn ingest_all(sources: &[Value], ctx: &SourceContext<'_>, ws: &DataWorkspace) -> Vec<SourceOutcome>;
    pub struct SourceContext<'a> { pub target: &'a TargetContext, pub range: DateRange, pub mcp: Option<&'a McpManager>, pub cache_dir: PathBuf }
}
pub mod segment { /* dimensions, taxonomy rules, k-means clusters → Vec<Segment> */ }
pub mod funnel  { /* FunnelDef → per-step counts, conversion, drop-off, by segment */ }
pub mod stats   { /* two-proportion z, Wilson CI, ratio CI, MDE / sample size, Benjamini–Hochberg, funnel log-split */ }
pub mod synth   { /* synthetic commerce dataset generator with planted issues */ }
pub mod pii     { /* ingestion-time PII scrubber */ }
pub fn data_tools(ws: Arc<DataWorkspace>, cfg: DataToolsConfig) -> Vec<Arc<dyn Tool>>;
pub struct DataToolsConfig { pub dimensions: Vec<DimensionDef>, pub taxonomies: Vec<TaxonomyDef>, pub funnels: Vec<FunnelDef>, pub currency: Option<String> }
```

Data tools (category `data`): `data_catalog`, `data_query`, `data_funnel`,
`data_segment_tree`, `data_segments` (taxonomy rules), `data_clusters`, `data_compare`
(two cohorts: z, CI), `data_sample_size`, `data_timeseries`, `data_shopper_profiles`
(sample synthetic shopper profiles from real distributions).

### 3.5 `discovery-browser`

```rust
pub struct BrowserConfig { pub backend: BackendKind /*PlaywrightMcp*/, pub command: Option<Vec<String>>,
    pub auto_download: bool, pub cache_dir: Option<PathBuf>, pub headless: bool, pub allow_transactions: bool, pub forbidden_patterns: Vec<String>,
    pub block_hosts: Vec<String>, pub allowed_hosts: Vec<String>, pub default_device: String,
    pub draft: DraftMode /* Inject | WebMcp { url_params } | Disabled */ }
pub struct BrowserFactory;   // implements core::tool::ToolsetFactory
impl BrowserFactory { pub fn new(cfg: BrowserConfig) -> Self;
    pub async fn launcher(&self, progress: &dyn Progress) -> Result<Arc<Launcher>, RuntimeError>;
    pub async fn check(&self, progress: &dyn Progress) -> Vec<CheckLine>; }
```

`runtime` picks what runs the server (ADR 0019): `browser.command` if set, else the pinned
`playwright-core`'s `lib/entry/mcp.js` on `node` from PATH (≥ 20) or on a pinned Node downloaded
into the cache, with hashes compiled into the binary. Each `create()` starts an isolated browser
session (Playwright MCP over stdio via `discovery-integrations`, `--isolated`), returning a `ToolRegistry` with:
`browser_navigate`, `browser_snapshot`, `browser_click`, `browser_type`, `browser_select`,
`browser_press_key`, `browser_back`, `browser_wait`, `browser_set_device`,
`browser_screenshot` (records `Evidence`), `browser_console`, `browser_network`,
`browser_measure` (read-only JS: timings, element boxes), and draft tools
`draft_apply` / `draft_reset` (CSS/JS injection, or WebMCP calls such as Ollie's
`push_component`). A **transaction guard** blocks clicks/typing that would place orders or
enter payment data unless `allow_transactions`.

### 3.6 `discovery-profile`

See [profiles.md](profiles.md) for the manifest format.

```rust
pub struct Profile { pub manifest: ProfileManifest, pub root: PathBuf, pub chain: Vec<String>,
    pub knowledge: KnowledgeBase, pub dimensions: Vec<DimensionDef>, pub taxonomies: Vec<TaxonomyDef>,
    pub funnels: Vec<FunnelDef>, pub shoppers: Vec<ShopperProfile>, pub data_sources: Vec<Value>,
    pub mcp_servers: Vec<McpServerConfig>, pub capabilities: CapabilityBindings,
    pub browser: BrowserPrefs, pub methodology: MethodologyPrefs, pub prompts: BTreeMap<String,String> }
impl Profile {
    pub fn load(name_or_path: &str, search: &ProfileSearch) -> anyhow::Result<Profile>;   // resolves `extends`
    pub fn brief(&self) -> ProfileBrief;   // what prompts see
}
pub fn builtin_profiles() -> Vec<&'static str>;          // embedded via include_dir
pub struct KnowledgeBase; // markdown packs (frontmatter) + SKILL.md folders
impl KnowledgeBase { pub fn index_for(&self, role: &str, phase: Phase) -> String; pub fn always_for(&self, role: &str) -> String;
                     pub fn search(&self, q: &str, limit: usize) -> Vec<PackSummary>; pub fn get(&self, id: &str) -> Option<&Pack>; }
pub fn knowledge_tools(kb: Arc<KnowledgeBase>) -> Vec<Arc<dyn Tool>>;   // knowledge_search, knowledge_read
pub async fn resolve_target(input: &str, profile: &Profile, mcp: Option<&McpManager>) -> anyhow::Result<TargetContext>;
```

### 3.7 `discovery-agent`

```rust
pub struct AgentSpec { pub role: String, pub name: String, pub phase: Phase, pub system: String,
    pub task: String, pub tools: ToolRegistry, pub max_turns: u32, pub effort: Option<Effort>, pub parent: Option<AgentId> }
pub async fn run_agent(spec: AgentSpec, rt: &AgentRuntime) -> AgentOutcome;  // loop, retries, events, transcripts
pub struct AgentRuntime { pub llm, pub model, pub run, pub max_tokens, pub usage: UsageMeter, pub budget_usd, pub retry, pub max_images, pub max_tool_output_chars, pub stream_deltas }
impl AgentRuntime { pub fn new(llm: Arc<dyn LlmProvider>, model: impl Into<String>, run: RunContext) -> Self; }

pub struct EngineConfig { pub phases: Vec<Phase>, pub goal: Option<String>, pub effort: Option<Effort>,
    pub max_turns: u32, pub max_parallel: usize, pub tasters: usize, pub top_k: usize, pub budget_usd: Option<f64> }
pub struct EngineDeps { pub runtime: AgentRuntime, pub profile: ProfileBrief /* discovery_core::brief */, pub knowledge_provider: Arc<dyn KnowledgeProvider>,
    pub knowledge: ToolRegistry, pub data: Option<ToolRegistry>, pub profile_tools: ToolRegistry,
    pub browser: Option<Arc<dyn ToolsetFactory>>, pub coverage: DataCoverage }
pub async fn run_engine(cfg: EngineConfig, deps: EngineDeps) -> anyhow::Result<Report>;
pub fn board_tools() -> Vec<Arc<dyn Tool>>;   // record_*, propose_hypothesis, judge_hypothesis, read_board, add_note, finish
pub mod prompts;   // markdown templates (include_str!) rendered with minijinja; profile addenda appended
pub mod report;    // Report assembly, ranking, report.md rendering
```

The agent loop: system + task → LLM → execute tool calls (read-only tools in parallel) →
append results → repeat until the agent calls `finish` (plain-text turns get one nudge),
`max_turns`, budget, or cancellation. Warnings at 70/85/95% of turns/budget. Oversized tool
output is truncated with the full text saved under `transcripts/`. Because history is
append-only (ADR 0010), each agent carries at most 6 images; later screenshots return their
evidence id only.

### 3.8 `discovery-tui`

```rust
pub async fn run_live(rx: broadcast::Receiver<EventEnvelope>, ctl: TuiControl) -> anyhow::Result<TuiExit>;
pub async fn run_replay(events: Vec<EventEnvelope>, speed: f32) -> anyhow::Result<()>;
pub struct TuiControl { pub cancel: CancellationToken, pub title: String }
```

Layout (strix-inspired, single language, no web view required):

```text
╭ discovery ▸ www.store.com ▸ profile ollie ▸ claude-opus-5-5 ──────── 00:12:31 ▸ $1.84 ▸ 412k tok ╮
│ RUN                       │ ACTIVITY · Taster · promo hunter · mobile        │ FINDINGS               │
│ ✔ recon                   │ → browser_navigate  /cart                ✓ 1.2s  │ RULER  2 kpis · 1 warn │
│ ✔ data   analyst          │ → browser_snapshot                       ✓       │ GAP    N = 412 ord/mo  │
│ ◐ taste                   │   The coupon field is collapsed behind a link…   │  bugs 31% · seg 52%    │
│   ◐ promo hunter · mobile │ → browser_screenshot  E-014              ✓       │ SEGMENTS 9             │
│   ✔ returning · desktop   │ → record_observation  O-007              ✓       │ OBS      14            │
│ ○ hypothesize             │                                                  │ HYPOTHESES             │
│ ○ judge                   │                                                  │ ★H-003 410–1.2k/mo · M │
╰ ↑↓ agents · tab focus · enter open · f findings · r report · esc cancel · q quit ──────────────────╯
```

### 3.9 `discovery-cli`

Binary `discovery`. Modules: `config` (`~/.config/discovery/config.toml` + env + flags),
`app` (assembly: profile → target → MCP → data → tools → engine), `commands`, `headless`
(plain progress printer for `-n` / CI), `mcp_server` (`discovery mcp`: expose the harness
to Claude Code, Codex, any MCP client).

```text
discovery -t <target> [-p profile] [-g goal]          # = discovery run …
discovery run -t <t> [-p p] [-g goal] [--phases recon,data,taste,hypothesize,judge,prototype,draft]
              [-m provider/model] [--effort high] [--data DIR] [--range 30d] [--tasters 3]
              [--top-k 3] [--max-turns 60] [--budget-usd 20] [-n] [--out .discovery/runs]
              [--allow-transactions] [--headed]
discovery replay [RUN|latest] [--speed 4]
discovery report [RUN|latest] [--format md|json]
discovery review [RUN|latest]                         # human marks: would_test/already_known/too_small/wrong
discovery profiles list | show P | validate P | new NAME   # P: a profile name or path
discovery knowledge list | show ID | search Q
discovery data synth --out DIR | import DIR | query RUN "SQL"
discovery schema report|profile
discovery doctor                                      # LLM, claude CLI, node + playwright-core, browser
discovery browser install [--with-deps]               # runtime now; Chromium if Chrome is missing
discovery mcp                                         # MCP server over stdio
```

Exit codes: `0` completed, `1` error, `2` completed with accepted hypotheses above
`--fail-on` threshold (CI gating, optional), `130` cancelled.

---

## 4. Contracts between crates (summary)

| From → To | Contract |
|---|---|
| anything → agents | `discovery_core::Tool` (+ `ToolRegistry`), `ToolsetFactory` for per-agent sessions |
| agents → LLM | `discovery_llm::LlmProvider` |
| agents/tools → state | `discovery_core::Blackboard` (typed artifacts) |
| everything → UI/logs | `discovery_core::EventBus` (`RunEvent`) |
| profile → data | `data.sources` as raw JSON values parsed by `discovery_data::sources` |
| profile → integrations | `McpServerConfig` |
| harness → downstream agents | `report.json` (`discovery_core::Report`, JSON Schema via `discovery schema report`) |

## 5. Run directory

```text
.discovery/runs/<YYYYMMDD-HHMMSS>-<slug>/
  events.jsonl  report.json  report.md  blackboard.json  run.json
  data/workspace.duckdb   evidence/   prototypes/<H-id>/   transcripts/<agent>.jsonl
```

## 6. Safety

- Data: read-only adapters; query budgets (`--maximum_bytes_billed` for BigQuery commands,
  row caps); ingestion-time PII scrubber drops columns like `email`, `cpf`, `phone`,
  `name`, `address`, `document` and masks emails in free text.
- Browser: transaction guard (forbidden button texts, payment fields), analytics hosts
  blocked by default during tasting, isolated profile per agent, no credentials stored.
- LLM: no secrets in prompts; profile env values are never rendered into prompts.
- Outputs: reports contain aggregates and evidence excerpts only.
