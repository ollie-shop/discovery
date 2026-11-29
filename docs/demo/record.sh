#!/bin/sh
# Records docs/demo.gif with vhs (https://github.com/charmbracelet/vhs) by replaying the
# committed run in examples/reports/demo-shop-haiku. No model, browser or network needed.
# Run from the repo root:
#   sh docs/demo/record.sh
set -eu
command -v vhs >/dev/null || { echo "vhs not found: brew install vhs" >&2; exit 1; }
cargo build --release --quiet -p discovery-cli
vhs docs/demo/demo.tape
# The activity pane scrolls on most frames, so vhs' GIF is ~10 MB: drop to 8 fps and a
# 48-colour palette from whole frames (fewer colours mute the accents), with frame differencing.
ffmpeg -v error -y -i target/demo-raw.gif -vf \
  "fps=8,split[a][b];[a]palettegen=max_colors=48:stats_mode=full[p];[b][p]paletteuse=dither=none:diff_mode=rectangle" \
  docs/demo.gif
ls -lh docs/demo.gif
