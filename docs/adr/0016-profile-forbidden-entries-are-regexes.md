# 0016 — Profile `forbidden` entries are regexes, matched without regard to case or accents

**Status.** Proposed (2026-12-07). Refines ADR 0007, which wraps the browser tools with the
transaction guard.

**Context.** `docs/profiles.md` and `BrowserSection.forbidden` said a profile's
`[browser].forbidden` holds case-insensitive regexes, and the open profiles are written that way
(`place (your )?order`, `n[uú]mero do cart[aã]o`). The guard treated an entry as a regex only if
it started with `re:`; anything else was normalized (lowercase, accents stripped, punctuation to
spaces) and matched as literal words, and `app.rs` passed profile entries through unchanged. So
every entry with a group, an anchor, `\b` or a character class never fired, in the `generic`
profile that every profile extends as well (#39). Running the regexes over the normalized text
alone is not enough either: normalization drops what some of them match on, so `\bpagar r\$`
would miss "Pagar R$ 10" and `gerar código` would miss "Gerar codigo".

**Decision.**
- Every profile entry is a regex. A leading `re:` is accepted and ignored.
  `BrowserConfig::forbidden_patterns` keeps its two forms for callers of the browser crate:
  plain text matches whole words, `re:` is a regex.
- Regexes are case-insensitive and accent-insensitive. The pattern as written runs against the
  text lowercased, lowercased with accents folded, and normalized; a copy of the pattern with its
  accented letters folded outside `[...]` runs against the two folded forms. A match on any
  blocks. The pattern as written is the one that must compile, so profile loading checks exactly
  what the guard runs; the folded copy only adds matches and is skipped if folding breaks it.
- The entries are checked against what is clicked or pressed with Enter or Space (the agent's
  description of the element, its visible text, aria-label and value, its snapshot line), the
  submit buttons of a form typed into with `submit`, and draft tool names. They are not checked
  against field labels or URLs.
- The guard fails closed: a profile fails to load when an entry does not compile, which the guard
  would otherwise drop with only a log line, or matches empty text, which would block every
  click. A run stops before browsing, and `discovery profiles validate` reports the error, as it
  does for an unknown `primary_funnel`.

**Consequences.**
- The `generic` entries with groups or accents start blocking, among them `confirm (the
  )?purchase`, `complete (the )?purchase`, `n[uú]mero do cart[aã]o` and `c[oó]digo de
  seguran[cç]a`. Entries made only of words block what they blocked before.
- Character classes are not folded, so a class lists the plain letter itself: `[oó]` matches
  "codigo", `[ó]` alone does not.
- A regex matches inside words, so `buy` also blocks "Buyer reviews". Profile authors write `\b`
  where they mean a whole word, as `\bcvv\b` already does.
- Profiles that already prefixed their entries with `re:` keep working.
- An entry for a field label, such as `\bcpf\b`, blocks clicking the label but not typing into
  the field: typing is checked against the built-in payment-field list only. A separate list for
  fields is left for later.

**Alternatives.**
- Keep the word semantics and correct the docs: the open profiles, and the private ones written
  from the same docs, would all have to be rewritten, and profile authors would need a second
  syntax for anything beyond fixed phrases.
- Match the regexes against the normalized text only, as #39 first proposed: misses currency
  signs, underscores and accented patterns, shown above.
- Normalize the pattern the way the text is normalized: turning punctuation into spaces breaks
  regex syntax (`\$`, `[_ -]`, `(?:`).
- Fold the accents of the whole pattern and run only that: folding a range's ends can make it
  invalid (`[Ü-ç]` becomes `[u-c]`), so a pattern that loads could still be dropped by the
  guard, and uppercase accented letters were missed (found in review).
- Have `profiles validate` check each entry against an example label: the TOML has no field for
  examples, so this needs a format change; the two checks above need none.
- Report a bad entry only in `profiles validate` and let the run go on without it: a run started
  without validating would browse with a weaker guard than its profile asks for.
