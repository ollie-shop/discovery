# 0004 — A fixed, phase-based "segment-first" playbook with agentic phases

**Context.** Strix lets a root agent orchestrate freely. For discovery, quality depends on
following a method in order (ruler → gap → bugs → segments → mechanism → hypotheses →
critic); free-form orchestration skipped steps in practice and made outputs incomparable.

**Decision.** The engine runs fixed phases (`recon, data, taste, hypothesize, judge,
prototype, draft, report`); each phase runs one or more agents with role-specific prompts and
tool sets; agents communicate only through the typed blackboard. Tasters fan out in parallel
(one browser each). The judge never sees other agents' reasoning. Phases are skipped when a
capability is missing. Profiles tune prompts (addenda), taxonomies, ladder and caps.

**Consequences.** Predictable cost and structure, comparable reports, easy evaluation per
phase. Less emergent exploration — mitigated by giving each phase agent latitude within its
tools. A data-driven "playbook file" can generalize this later.
