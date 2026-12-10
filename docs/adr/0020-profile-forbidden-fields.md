# 0020 — Profile `forbidden_fields`: fields the transaction guard refuses to type into

**Status.** Proposed (2026-12-10). Extends ADR 0016, whose matching rule it reuses.

**Context.** The transaction guard checks typing against a built-in list of payment fields (card
number, CVV, expiry, card holder) and refuses any text that looks like a card number. A profile
could not add to that list. Its `forbidden` entries are checked against what is clicked, so an
entry like `\bcpf\b` blocked clicking a "CPF" label and still let the agent type into the field
(#39). A store profile had no way to say "never type into this field".

**Decision.**
- A profile's `[browser].forbidden_fields` lists regexes for fields the guard refuses to type
  into. They are matched as ADR 0016 describes: case- and accent-insensitive, against the text with
  and without its punctuation; a leading `re:` is accepted and ignored. The list accumulates along
  `extends`.
- They are checked when `browser_type` is called, against the same texts as the payment-field
  list: the agent's description of the field, and its label, `name`, `id`, `placeholder`,
  `autocomplete`, aria-label, title, `data-testid` and current value, or its snapshot line when the
  field can't be read. The text being typed is not matched against them.
- The list is separate from the payment-field list (`BrowserConfig::forbidden_field_patterns`),
  so the refusal tells the agent this run forbids the field instead of calling it a payment
  field, and asks it to record what the field asks for as an observation. The refusal names the
  pattern that matched, not the text: that text can be the field's current value, such as a
  prefilled e-mail, and the refusal goes to the model and the transcript.
- It is empty by default, and the open profiles add nothing to it. Brazilian checkouts ask for a
  CPF before shipping; blocking it in `generic` would stop those journeys, and card data is
  already covered by the built-in list.
- It fails closed like `forbidden`: an entry that does not compile or matches empty text (it would
  block every field) fails loading, and `discovery profiles validate` reports it under
  `[browser] forbidden_fields`. The guard also fails closed on its own, for a `BrowserConfig` built
  without a profile: an entry it can't parse blocks all typing, since the field it was meant to
  protect can't be told apart from the others.
- `allow_transactions` lifts it, as it lifts the rest of the guard.

**Consequences.**
- A store profile can keep the agent out of a field it names, such as a tax id. It can't keep it
  out of fields in general: #38 proposes input modes (`none`, `search_only`) for that.
- A field the guard can't describe, with no label, name, placeholder or aria-label matching an
  entry and a vague description from the agent, is not caught. A label linked by
  `aria-labelledby` is not read, for payment fields either.
- `browser_select` is not checked, so an option in a `<select>` can still be chosen.

**Alternatives.**
- Add profile entries to the payment-field list: one list, but the refusal would call a CPF field
  a payment field and give advice about the payment step.
- Check `forbidden` entries against fields as well: an entry written for a button
  (`\bconfirmar\b`) would also block fields such as "Confirmar e-mail", and an author could not
  block a button without the field or the reverse.
- Block CPF and other identity documents in `generic`: stops Brazilian checkout journeys for every
  run, including the ones on test stores that need them.
- Only an input mode (#38): covers runs that should type nothing, not a profile that allows typing
  but not into one field.
