# 0012 — Vocabulary: "hypothesis", "segment", "profile"

**Status.** Proposed — needs a product decision.

**Context.** Internally the team says hypotheses, personas, clusters, flows. Ollie's public
Discovery AI page deliberately avoids those words and talks about shopper *profiles*,
*signals*, *steps*, *drop-off*, *rules*, *reasons* and *tests*.

**Decision (for now).** The open-source harness uses practitioner vocabulary in its contract
(`hypothesis`, `segment`, `observation`, `evidence`) because its users are practitioners and
agents. "Profile" means a harness extension profile (not a shopper profile); synthetic
shoppers are `ShopperProfile`. Marketing copy can map: hypothesis → "rule with a reason and a
test ready to run".

**Open question.** Rename `profile` (harness extension) to `pack`/`connector` to avoid
clashing with Ollie's "shopper profile" language?
