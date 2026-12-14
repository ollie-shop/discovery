---
name: core/design-judging-rubric
description: Rubric for judging a proposed or drafted UI change, with a functional gate (fails, does not score) plus six pillars (typography, hierarchy and action, layout and spacing, color and contrast, consistency, states and feedback), anchors, a blind pairwise judge prompt and JSON output. Advisory only.
phases: [judge, prototype, draft]
roles: [judge, prototyper]
industries: [any]
always: false
audience: public
priority: 40
tags: [rubric, design, judge, prototype, advisory]
---
<!-- audience: public — portable rubric, no merchant specifics -->

# Design judging rubric (advisory)

Use this to judge a **drafted or prototyped UI change** (before/after screenshots, a sketch, a preview), and as a self-check for the prototyper. It does not rank hypotheses (size does) and it does not predict conversion. It answers: is this change well made and does it break anything?

**Freeze rule:** keep the rubric stable across rounds so scores remain comparable. A change to pillars or anchors gets a new version and applies only to later rounds; never rescore closed rounds.

## Gate 0: functional (report, do not score)

A variant failing here loses on a functional defect, recorded separately from design (mixing them makes verdicts incomparable).

- [ ] All mandatory content from the brief is present (in a checkout: items, consistent totals across steps, payment methods; specified error states).
- [ ] Declared interactions work (switching an option switches its panel, collapsibles open and close, the form validates).
- [ ] No layout break at 360 px and 1280 px (no horizontal overflow).
- [ ] Links and buttons go where they say; labels do not contradict their destination.

Interaction defects are only claimed from a transcript; with none, write "no transcript" instead of guessing. This gate becomes deterministic tests over time.

## The six pillars (1-10 each, anchors at 2 / 5 / 8 / 10)

| Key | Look at | Anchors |
|---|---|---|
| `typography` | at least 3 distinct levels; body at least 14 px on mobile, inputs at least 16 px; weights with roles; tabular digits for numbers and prices; line-height 1.4-1.6 | 2 one size, illegible; 5 a scale without roles; 8 consistent scale; 10 type carries the hierarchy alone |
| `hierarchy_action` | the step's primary action is the strongest element above the fold (squint test: in 5 s, is the next step obvious?); one primary per page; summary does not compete; reachable on mobile | 2 CTA lost; 5 visible but competing; 8 CTA dominates; 10 the flow guides the eye |
| `layout_spacing` | spacing on a 4/8 px scale; groups separated (in a checkout: identification, address, shipping, payment); one alignment axis; touch targets at least 44 px; comfortable density | 2 random or cramped; 5 groups, irregular rhythm; 8 consistent, right air; 10 impeccable rhythm |
| `color_contrast` | semantic roles stable (primary = action, error = error, success = confirmation); WCAG AA: 4.5:1 text, 3:1 large text and components; error never color-only; lean palette | 2 decorative, fails contrast; 5 roles ok, AA fails on small text; 8 AA passes, clear semantics; 10 palette with intent |
| `consistency` | buttons, fields, radii, shadows, icons identical across steps; same progress indicator; uniform microcopy; same vocabulary | 2 each step looks like a different site; 5 deviations; 8 minimal deviations; 10 a design system is perceptible |
| `states_feedback` | errors anchored to the field (border, icon, directing text); visible focus on everything interactive; distinct disabled and loading states; dynamic changes announced (aria-live for totals, role alert for errors) | 2 errors loose, focus invisible; 5 errors ok, rest partial; 8 every state present; 10 states guide recovery |

Machine-checkable today: contrast (fully), no horizontal overflow at 360 px, visible focus, touch targets, spacing scale, computed-token diffs across steps. Automate these and keep human eyes for the rest. Traps when automating: modern color syntaxes need parsing, `:focus-visible` does not resolve via computed style, and empty selector scopes produce vacuous passes.

## Extra checks for a drafted change (from the design bar)

- **Appearance predicts consequence**; no control looks like another that does something different.
- **Remove work, not information**: nothing a decision depends on is hidden or occluded (a modal must not cover the price while choosing the price).
- **Every state designed**: loading, empty, error, partial, disabled, focus.
- **Restraint**: when copying a reference, reorder, re-token and re-word; do not re-architect. Moving a control between steps is a redesign, not a copy. Carry the rule, not the value: re-derive each value from the target's own context.
- **Scope of change**: the draft changes only what the hypothesis touches. Unrelated changes are a defect.
- **Real content**: longest realistic values (four-line address, 90-character product name, 40 items).
- **Before/after screenshots** at the same viewport, with the segment's conditions (device, and in commerce the branch from `commerce/checkout-scenarios`).

## Judge protocol

1. Inputs per pair: before and after (or variants A and B) at the same viewport, the brief (mandatory content), and an interaction transcript when available. Provenance is hidden; order is randomized; never reveal which variant came from where or any earlier score.
2. Step 1: functional flags per variant (not scored).
3. Step 2: pillar scores, each with **one sentence of concrete visible evidence** (no sentence: the score is invalid). Do not average, weight or total.
4. Step 3: pairwise winner (`A`, `B`, `tie`) by design pillars only, naming the deciding pillar.
5. The judge model must differ from the model that generated the change (self-preference bias); record it. Any prompt change is a new judge version needing recalibration.

```json
{
  "advisory": true, "rubric_version": "v0", "judge_model": "<id>", "step": "payment", "viewport": 360,
  "functional_flags": {"A": ["no transcript"], "B": []},
  "scores": {"A": {"typography": 7, "hierarchy_action": 6, "layout_spacing": 8, "color_contrast": 9,
                    "consistency": 7, "states_feedback": 5,
                    "evidence": {"typography": "labels and body share 14 px, step title is the only cue", "...": "..."}}},
  "pairwise_design": [{"pair": "AxB", "winner": "A", "why": "primary action dominates (hierarchy_action)"}],
  "ranking_design": ["A", "B"], "notes": "2-3 sentences on the most striking differences"
}
```

Validate on ingest: every key present, integer scores 1-10, one non-empty evidence string per pillar, a flags entry per variant, `ranking_design` a permutation of labels, nothing outside the JSON.

## Authority

**Advisory, zero.** Human-versus-LLM pairwise agreement on design is low; the bar for acting alone is at least 80% on a held-out set, graded blind, with pairwise comparison preferred over absolute scoring and a paired reference. Until then the judge advises and a human signs. Per-pillar weights, judge ensembles and unpaired judging are not authorized.
