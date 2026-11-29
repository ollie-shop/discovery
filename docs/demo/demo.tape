# The demo at the top of the README: a replay of the real run in
# examples/reports/demo-shop-haiku (claude-haiku-5-5 through Claude Code, 37 minutes,
# $0.70). Record it with `sh docs/demo/record.sh` from the repo root: it writes
# target/demo-raw.gif, then compresses it into docs/demo.gif.
Output target/demo-raw.gif

Set Shell zsh
Set FontSize 14
Set Width 1280
Set Height 760
Set Padding 18
Set WindowBar Colorful
Set TypingSpeed 35ms

# vhs starts zsh without its startup files, so set up what ~/.zshrc would.
Hide
Type `setopt interactivecomments; PROMPT='%F{cyan}~/shop%f $ '`
Enter
Type `export PATH="$PWD/target/release:$PATH" DISCOVERY_CONFIG=/nonexistent/config.toml`
Enter
Type "clear"
Enter
Sleep 500ms
Show

Type "# a real 37-minute run on the demo shop (claude-haiku-5-5 via Claude Code), replayed"
Sleep 300ms
Enter
Type "discovery replay examples/reports/demo-shop-haiku --speed 10"
Sleep 400ms
Enter

# Recon → data → synthetic shopper → hypotheses → judge → report, then the summary.
Sleep 21s
Sleep 5s
Type "q"
Sleep 1s
