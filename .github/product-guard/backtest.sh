#!/usr/bin/env bash
# Classifies a sample of past issues and pull requests with classify.sh, four at a time, and
# prints a markdown table of the verdicts with the tokens and cost. Exits 1 if any item failed.
#
# Usage: backtest.sh issue:49 pr:112 …   (same env as classify.sh)
set -euo pipefail

: "${REPO:?set REPO}"
here=$(cd "$(dirname "$0")" && pwd)
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT

export HERE=$here OUT=$out
# shellcheck disable=SC2016 # expanded by the inner shell
printf '%s\n' "$@" | xargs -P 4 -n 1 sh -c '
  kind=${1%%:*} number=${1#*:}
  "$HERE/classify.sh" "$kind" "$number" > "$OUT/$kind-$number.json" 2> "$OUT/$kind-$number.err" || true
' sh

echo "### Product guard backtest"
echo
echo "| Item | Verdict | Confidence | Why | Question, or what it proposes |"
echo "| --- | --- | --- | --- | --- |"
failed=0
for entry in "$@"; do
  kind=${entry%%:*} number=${entry#*:}
  link="[#$number](https://github.com/$REPO/$([ "$kind" = pr ] && echo pull || echo issues)/$number)"
  if [ -s "$out/$kind-$number.json" ]; then
    jq -r --arg link "$link" '
      def cell: tostring | gsub("[\n|]"; " ");
      "| \($link) | \(.verdict) | \(.confidence) | \(.triggers | join(", ") | cell) | \(
        if .verdict == "needs_decision" then .question else .summary end | cell) |"' \
      "$out/$kind-$number.json"
  else
    failed=$((failed + 1))
    echo "| $link | error | | | $(tr '\n|' '  ' < "$out/$kind-$number.err" | cut -c1-300) |"
  fi
done

# Claude Opus 5.5: $4 per million input tokens, $5 for 5-minute cache writes, $0.20 for cache
# reads, $20 for output (thinking included).
# Only the items that succeeded: a failed one leaves an empty file.
find "$out" -name '*.json' -size +0 -exec cat {} + | jq -rs '
  map(.usage) | {
    input: (map(.input_tokens // 0) | add // 0),
    write: (map(.cache_creation_input_tokens // 0) | add // 0),
    read: (map(.cache_read_input_tokens // 0) | add // 0),
    output: (map(.output_tokens // 0) | add // 0),
    n: length }
  | "\n\(.n) items: \(.input) input, \(.write) cache-write, \(.read) cache-read and \(.output) output tokens, about $\(
      ((.input * 4 + .write * 5 + .read * 0.2 + .output * 20) / 1e6 * 100 | round) / 100) (Opus 5.5 prices)."'
[ "$failed" -eq 0 ] || { echo; echo "$failed item(s) failed."; exit 1; }
