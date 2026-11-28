# 0005 — Provider-agnostic LLM layer, BYO key, Claude Code headless provider

**Context.** Like strix, users bring their own model. Many target users already have Claude
Code but no API key.

**Decision.** `discovery-llm` defines a neutral message/tool model. Providers: `anthropic`
(raw HTTP Messages API: adaptive thinking, effort, prompt caching, refusal handling with
server-side fallbacks), `openai`-compatible (OpenAI, OpenRouter, DeepSeek, Groq, Gemini,
Ollama, LiteLLM), `claude-code` (`claude -p` headless with a text tool protocol; works with a
Claude Code login or `CLAUDE_CODE_OAUTH_TOKEN`), and `mock`/`demo` for offline runs. Model
specs are `provider/model`; default `anthropic/claude-opus-5-5` when a key exists.
Providers without native tool calling translate the text protocol internally, so the agent
loop is uniform.

**Consequences.** One loop, many backends. The `claude-code` provider is slower (process per
turn, no streaming) but zero-config.
