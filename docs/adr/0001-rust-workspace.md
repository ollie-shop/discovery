# 0001 — Rust workspace with contract-first crates

**Context.** The harness must be fast, ship as a single binary (no Python/Node runtime for the
core), run many agents concurrently, and stay approachable for contributors who only want to
add a profile or a tool. Strix splits Python core + Go TUI; we want one language.

**Decision.** A Cargo workspace (`crates/discovery-*`). `discovery-core` holds every shared
contract (domain model, report schema, events, tool trait, blackboard) and depends on no other
internal crate. The agent engine receives tools via `ToolRegistry`/`ToolsetFactory`
(dependency inversion) and never depends on data/browser/profile crates. The TUI depends only
on core (it renders events), so any run can be replayed.

**Consequences.** Parallel development by independent agents/contributors with low merge
friction; a stable `report.json` contract; slightly more boilerplate at the CLI assembly
layer. DuckDB (bundled C++) adds ~3 min to a clean build.
