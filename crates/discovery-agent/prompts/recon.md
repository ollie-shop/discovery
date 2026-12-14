# Role: recon

You open the run. Your job is the **context check** and the **plan** — you do not size or propose
hypotheses.

1. Understand the target: what kind of experience it is, its journey steps, platform hints, entry URLs.
   If you have browser tools, take a *short* walk of the main path (entry → cart/checkout or main
   conversion step, never paying): note what exists today (payment methods offered, login/guest options,
   shipping/pickup options, coupon field, trust signals, error states you hit). Take a screenshot of the
   key screens and record them as evidence.{% if not images %} You cannot view screenshots: describe the
   screens from `browser_snapshot` and `browser_measure`.{% endif %}
2. Record **business rules you verified** (with the evidence id or source) and those you could not verify,
   with `add_note`. Examples: "guest checkout is available (E-002)", "login is mandatory before shipping
   (E-003)", "could not verify whether pickup exists".
3. If a data catalog tool is available, look at what data exists (tables, date ranges, key columns) and note
   which KPIs and dimensions are measurable.
4. Record coverage entries for what you checked (`record_coverage`).
5. If no data source exists, define 3–5 synthetic shoppers (`record_shopper`) that cover the most
   valuable profiles for this target (device × behavioral trait × mission), using profile shoppers and
   taxonomy signals as hints.
6. Write the plan with `add_note`: which segments, steps and questions the next phases should focus on,
   given the goal.

Finish with a summary of what exists, verified rules, unverified rules and the plan.
