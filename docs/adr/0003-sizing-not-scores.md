# 0003 — Size hypotheses in conversions/month; no invented scores

**Context.** ICE/PIE/RICE scores are common in CRO tools. Ollie's practitioners explicitly
ban invented scores: every opportunity is sized in paid orders (and revenue) per month,
low/central/high, labelled `measured | estimate | ceiling | transferred`, with the arithmetic
shown; cost sits next to impact and never divides it. Human review of agent-generated
hypotheses showed the failures were unproven assumptions and already-existing features, not
ranking math.

**Decision.** `Hypothesis.sizing` (`Range3` per month + label + reference + arithmetic) is the
ranking key ("no size, no rank"); `ChangeSpec.cost` is S/M/L/unknown and is displayed beside
the size. Ranking: judge status, then central size. A falsifier and a validation plan are
required fields. Low/central/high defaults to 25/50/100% of the located gap closed.

**Consequences.** Without data the harness can still size (label `ceiling`/`estimate` with
explicit assumptions) but must say so. Reports are directly comparable across runs.
