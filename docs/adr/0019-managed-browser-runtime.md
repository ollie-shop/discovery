# 0019 — The browser runs a pinned `playwright-core` on system or managed Node, not `npx`

**Status.** Proposed (2026-12-09). Refines ADR 0007, which chose Playwright MCP and left Node to
the user.

**Context.** Every browser session (recon, synthetic shoppers, drafter) ran
`npx -y @playwright/mcp@0.0.85` (#143). Users had to install Node themselves, `npx -y` fetched
the package from npm at run time (which fails behind proxies or when npm is down), and a run
without Node still ended `completed` with 0/3 shoppers. `discovery doctor` asked for Node ≥ 18,
while the Playwright we run needs ≥ 20.

`@playwright/mcp`'s `cli.js` is a wrapper of about ten lines around
`playwright-core/lib/coreBundle`'s `tools.decorateMCPCommand`. `playwright-core` ships the same
server as `lib/entry/mcp.js`, has no dependencies (about 14 MB unpacked, a 3.2 MB tarball) and
declares `engines.node >= 20`. Playwright's old public driver zips (Node + package) are gone:
the URLs we tried (`playwright.azureedge.net` and `cdn.playwright.dev`, `builds/driver/`) return 404, so Node comes from nodejs.org and the package from registry.npmjs.org.

**Decision.**

- *Launcher order.* `browser.command` when set, as today. Otherwise `node` on PATH when it is
  20 or later. Otherwise Node 24.24.0 (an LTS line), downloaded into the cache. The last two run
  our cached `playwright-core` 1.65.2 (`node …/lib/entry/mcp.js`), never `npx` and never a
  Playwright the user installed, so tool names, flags and the snapshot format are the pinned ones.
- *Pins in the binary.* `runtime/pins.rs` holds the Node version and the SHA-256 of its download
  for each release target (from the release's `SHASUMS256.txt`), and the `playwright-core`
  version and its npm `integrity` (SHA-512). The targets are those `dist-workspace.toml` builds:
  macOS and Linux on arm64 and x64 get the `.tar.gz`, Windows x64 gets the standalone
  `win-x64/node.exe` that nodejs.org publishes with its own hash. That needs no zip reader: the
  only archive crates are `flate2` and `tar`, already in the tree as build dependencies of
  `libduckdb-sys`, now runtime dependencies of `discovery-browser`.
- *Install.* Download into a staging folder inside the cache, check the hash, and only then
  unpack. Unpacking refuses absolute paths, `..`, symlinks that point outside the folder, entries
  written through a symlink, hard links and special files. The complete folder is renamed into
  place (`node-v24.24.0-darwin-arm64/`, `playwright-core-1.65.2/`), so a crash never leaves a
  runtime that looks installed; a staging folder older than an hour is removed on the next
  install. The cache is the platform cache folder (`directories`):
  `~/Library/Caches/shop.ollie.discovery/runtime` on macOS, `~/.cache/discovery/runtime` on
  Linux, `%LOCALAPPDATA%\ollie\discovery\cache\runtime` on Windows. One install runs at a time
  in a process; across processes the rename decides and the loser keeps the winner's folder.
- *When it downloads.* `discovery` (TUI or `-n`) installs the runtime before the run starts and
  shows progress on stderr; `doctor` does too, so the first run does not wait. Sessions started
  any other way (the MCP server) install on first use and log progress as run events. If the
  runtime cannot start, the run warns, says what to install and skips browsing, as it did when
  `npx` was missing.
- *Turning downloads off.* `[browser] auto_download = false` in `config.toml`, or
  `DISCOVERY_BROWSER_AUTO_DOWNLOAD=0`. A missing piece is then an error naming it: "Install
  Node.js 20 or later … or run `discovery browser install`". It is a machine setting, so it lives
  in the user's config, not in profiles, which describe a target and are shared.
- *Chrome.* Sessions keep using the installed Google Chrome (`--browser chrome`). Without it,
  `discovery browser install` runs `playwright-core`'s own installer for its Chromium and
  headless shell (about 150 MB, `PLAYWRIGHT_BROWSERS_PATH=<cache>/ms-playwright`), and sessions
  then use `--browser chromium`. That command is explicit, never automatic, and it also installs
  Node and `playwright-core` even with automatic downloads off. `--with-deps` adds Chromium's
  Linux system libraries.

**Choosing the `playwright-core` version.** `@playwright/mcp@0.0.85`, which we ran until now,
depends on `playwright-core@1.66.0-alpha-2026-11-09`. We compared it with that alpha's
`lib/entry/mcp.js` and with the stable 1.65.2, on Node 26.12.1, using the flags our sessions
pass (`--isolated --headless --browser chrome --output-dir … --image-responses allow
--no-webmcp`):

| | `@playwright/mcp@0.0.85` (baseline) | 1.66 alpha `mcp.js` | 1.65.2 `mcp.js` |
|---|---|---|---|
| `--help` (176 lines) | — | identical | identical |
| `tools/list` (25 tools, names and schemas) | — | identical | identical |
| `serverInfo` | `Playwright 1.66.0-alpha…` | identical | `Playwright 1.65.2` |
| navigate, snapshot, evaluate, screenshot, click on a stale ref, press key, resize, snapshot with boxes, on the demo shop | — | identical except log-file timestamps | identical except log-file timestamps |

A full demo run (`-m mock/demo`, demo shop) on 1.65.2 gave 3/3 shoppers completed and 8
screenshots (recon 1, shoppers 3, drafter 4), on system Node 26.12.1 and on the managed Node
24.24.0 alike, and the browser end-to-end test (`DISCOVERY_BROWSER_TESTS=1`) passed. We pin the
stable 1.65.2: it behaves the same as what we ran, and a stable release is the better base for a
pin users cannot change. Bumping it is #32's business, with the same comparison.

**Consequences.** Users install nothing for the browser beyond Chrome (or run
`discovery browser install`). The first run downloads about 3 MB (`playwright-core`) when Node
20+ is on PATH, or about 50 MB more for Node. The run itself no longer calls `npx` or the npm
registry. `BrowserConfig::playwright_version` is gone: the version is the compiled pin.
`browser.command` still runs anything, for people who need a different Playwright. Node and
`playwright-core` security fixes reach users only through a `discovery` release that bumps the
pins.

**Alternatives.** Keep `npx` and only check Node ≥ 20 (still needs the user's Node and npm at run
time). Download `@playwright/mcp` plus its dependencies (the wrapper adds nothing we use, and
it pulls the full `playwright` package). Bundle Node and Playwright into the release archives
(about 55 MB more per target for every user, browser or not). A native CDP backend (roadmap,
Later) removes Node altogether, but means writing the snapshots Playwright gives us today; the
`ToolsetFactory` boundary still allows it.
