# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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
