# 0012 — Vocabulary: "hypothesis", "segment", "profile"

**Status.** Accepted (2026-11-29).

**Context.** Internally the team says hypotheses, personas, clusters, flows. Ollie's public
Discovery AI page deliberately avoids those words and talks about shopper *profiles*,
*signals*, *steps*, *drop-off*, *rules*, *reasons* and *tests*.

**Decision.** The open-source harness uses practitioner vocabulary in its contract
(`hypothesis`, `segment`, `observation`, `evidence`) because its users are practitioners and
agents. "Profile" means a harness extension profile (not a shopper profile); synthetic
shoppers are `ShopperProfile`. Marketing copy can map: hypothesis → "rule with a reason and a
test ready to run".

**Not renamed.** `profile` (harness extension) stays. Marketing copy, not the contract, does
the mapping to "shopper profile" language.
