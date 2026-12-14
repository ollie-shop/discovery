# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0-rc.4](https://github.com/ollie-shop/discovery/compare/v0.1.0-rc.3...v0.1.0-rc.4) - 2026-12-14

### Added

- *(cli)* test a profile against real data without a model ([#148](https://github.com/ollie-shop/discovery/pull/148))
- *(profile)* let a profile forbid typing into fields (`forbidden_fields`) ([#146](https://github.com/ollie-shop/discovery/pull/146))
- *(cli)* validate a profile by name as well as by path ([#112](https://github.com/ollie-shop/discovery/pull/112))
- record time and cost per phase in report.json (schema 0.2) ([#111](https://github.com/ollie-shop/discovery/pull/111))
- *(tui)* use Ollie violet as accent, keep green for success ([#79](https://github.com/ollie-shop/discovery/pull/79))

### Changed

- *(llm)* keep one claude-code process per agent ([#123](https://github.com/ollie-shop/discovery/pull/123))

### Documentation

- add product.md, the product vision both reviewers check against ([#135](https://github.com/ollie-shop/discovery/pull/135))
- install from the latest release, with an alpha warning ([#118](https://github.com/ollie-shop/discovery/pull/118))

### Fixed

- run-output papercuts from real runs ([#119](https://github.com/ollie-shop/discovery/pull/119))
- *(browser)* treat profile forbidden entries as regexes and fail closed on bad ones ([#105](https://github.com/ollie-shop/discovery/pull/105))
- make the test suite pass on Windows ([#114](https://github.com/ollie-shop/discovery/pull/114))
- count claude-code safety stops and unfinished shoppers as not completed, and keep the CLI result in transcripts ([#115](https://github.com/ollie-shop/discovery/pull/115))
- *(data)* page PostHog queries by keyset instead of OFFSET ([#127](https://github.com/ollie-shop/discovery/pull/127))
- *(browser)* start Playwright MCP with an absolute session directory ([#121](https://github.com/ollie-shop/discovery/pull/121))
- *(profile)* stop false ruler fails from blocking verdicts in commerce runs ([#120](https://github.com/ollie-shop/discovery/pull/120))

## [0.1.0-rc.3](https://github.com/ollie-shop/discovery/compare/v0.1.0-rc.2...v0.1.0-rc.3) - 2026-12-06

### Added

- [**breaking**] replace the posthog, plausible and files profiles with --source ([#93](https://github.com/ollie-shop/discovery/pull/93))
- *(profile)* add [segmentation] primary_funnel ([#103](https://github.com/ollie-shop/discovery/pull/103))

### Documentation

- lead the README with the release installers ([#104](https://github.com/ollie-shop/discovery/pull/104))

### Fixed

- stop misleading profile authors: columns docs, rows_pointer check, epoch units ([#102](https://github.com/ollie-shop/discovery/pull/102))

## [0.1.0-rc.2](https://github.com/ollie-shop/discovery/compare/v0.1.0-rc.1...v0.1.0-rc.2) - 2026-12-04

### Added

- add the checkout journey knowledge pack ([#80](https://github.com/ollie-shop/discovery/pull/80))

### Fixed

- move the built-in profiles and knowledge packs into the profile crate ([#85](https://github.com/ollie-shop/discovery/pull/85))

## [0.1.0-rc.1](https://github.com/ollie-shop/discovery/releases/tag/v0.1.0-rc.1) - 2026-12-03

First release candidate. discovery is alpha: expect breaking changes before 0.1.0.

### Added

- `discovery` CLI and TUI: run (live or headless), replay, report, review, profiles, knowledge, data, schema, doctor and an MCP server
- Open profiles (generic, commerce, shopify, vtex, saas, posthog, plausible, files) and knowledge packs
- LLM providers: Anthropic, OpenAI-compatible and Claude Code, plus a mock for offline demos
- Browsing through Playwright MCP, with host-gated WebMCP drafts and secret-safe request headers
- The alpha label in the README, CLI, TUI and report ([#57](https://github.com/ollie-shop/discovery/pull/57))

### Documentation

- Methodology, architecture, ADRs, integrations and the README demo
- Contribution rules, AI policy, issue forms and PR template ([#54](https://github.com/ollie-shop/discovery/pull/54))
