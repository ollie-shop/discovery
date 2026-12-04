---
name: saas/onboarding-heuristics
description: Heuristics and ruler for SaaS signup and onboarding discovery - activation as the KPI, funnel steps, segments and flow types, common friction and bugs, measurement traps, and sizing in activated accounts per month.
phases: [recon, data, taste, hypothesize]
roles: [recon, data_analyst, taster, strategist]
industries: [saas]
always: false
audience: public
priority: 50
tags: [saas, onboarding, activation, signup, heuristics]
---
<!-- audience: public — portable method, no product-specific content -->

# SaaS onboarding heuristics

The method is the same as for checkout (`core/methodology`); the conversion event and the funnel differ. Replace "paid order" with **activation**.

## Ruler

- **Numerator**: activated accounts: an account that reached the first-value event within N days of signup (define the event from the product: first project created, first teammate invited, first data connected). Not "signed up", not "verified email".
- **Denominator**: unique signups, unit **account** (not user; multi-user accounts and invited teammates inflate user counts).
- **Window**: whole weeks, mature days only (activation takes days to land), cohort by signup date.
- Funnel steps anchored on arrival: landing, signup form, verification, workspace setup, first-value event, habit (second session within 7 days). Retention at week 4 is the guardrail: activation without retention is a vanity gain.

## Segments

Fixed: device, new vs invited (a teammate joining an existing account is a different flow), top browsers, step. Free: acquisition source, plan, company size, role, signup method (password, social, SSO), region, time of day, sales-assisted vs self-serve. Flow types: self-serve, invited teammate, SSO/enterprise, import-from-another-tool, mobile-first signup.

## Common friction (each costs signups or activations)

- Fields beyond email and password before value; mandatory profile or company data up front. Ask progressively, after value.
- Email verification as a wall: the shopper-equivalent of forced login. Let people in, restrict sensitive actions until verified. A verification email that does not arrive is a **bug**, size it.
- Empty states with no next action; blank workspace instead of sample data or a template.
- Setup steps that look optional but gate the first-value event; checklist that does not show progress.
- Permission or SSO walls for invited users; invitation links that expire or land on the wrong account.
- Pricing or card request before value in a trial; unclear trial end.
- Slow first load, heavy setup wizards, errors in third-party integrations during connect (the most common silent failure: OAuth return paths and webhooks).
- Copy that describes features, not the first task; jargon.

## Traps

Bot and test signups (disposable domains, internal staff), email-verification and welcome-email events not firing, users vs accounts, invites counted as signups, timezone of cohort day, activation event instrumented in only one client (web vs mobile), survivorship (only activated users have rich data), pooled cohorts across pricing or onboarding changes (Simpson's paradox).

## Sizing

`lost = (activation_rate_ref - activation_rate_seg) x signups_seg x 30 / window_days`, labelled `ceiling` (best sibling: invited vs self-serve, mobile vs desktop) unless a control exists. Value: activated accounts x expected revenue per account x week-4 retention. See `core/sizing`. Low traffic is the norm: prefer `ship_and_monitor` with a placebo cohort (`core/validation-and-stats`).

## Taster missions

Sign up as a first-timer on a phone with a disposable test identity; as an invited teammate; as a returning user who lost the password; connect a data source and abandon; cancel and downgrade. Never enter real card data; block analytics; stop before billing. Record findings as in `core/synthetic-shoppers`.
