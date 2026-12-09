#!/usr/bin/env bash
# Classifies one issue or pull request against docs/product.md and prints the verdict as JSON
# (schema.json, plus the model and token usage).
#
# Usage: classify.sh issue|pr NUMBER
# Env:   REPO          owner/name
#        GH_TOKEN      a token that can read the repository's issues and pull requests
#        CLAUDE_TOKEN  a Claude API access token, sent as a Bearer token
#        VISION_DIR    the checkout whose docs/ the vision is read from (default: this repository)
#        MODEL, EFFORT (default: claude-opus-5-5, medium)
#        DRY_REQUEST=1 prints the request body instead of sending it
#
# The model gets no tools and no GitHub token: it reads the documents and the item, and returns
# JSON. The item is untrusted text; prompt.md tells the model to treat it as data.
set -euo pipefail

kind=${1:?usage: classify.sh issue|pr NUMBER}
number=${2:?usage: classify.sh issue|pr NUMBER}
: "${REPO:?set REPO}"
here=$(cd "$(dirname "$0")" && pwd)
root=${VISION_DIR:-$(cd "$here/../.." && pwd)}
model=${MODEL:-claude-opus-5-5}
effort=${EFFORT:-medium}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# A text field cut to a number of characters, saying so when it was cut.
# shellcheck disable=SC2016 # jq code, not shell
cut_jq='def cut($n): (. // "") | if length > $n then .[0:$n] + "\n[cut short: \(length - $n) more characters]" else . end;'

case "$kind" in
  issue)
    gh api "repos/$REPO/issues/$number" > "$work/item.json"
    if jq -e '.pull_request' "$work/item.json" > /dev/null; then
      echo "#$number is a pull request; use: classify.sh pr $number" >&2
      exit 2
    fi
    jq -r "$cut_jq"'
      "Issue #\(.number): \(.title)\nAuthor role: \(.author_association)\n" +
      "Labels: \([.labels[].name] | join(", ") | if . == "" then "none" else . end)\n\n" +
      (.body | cut(20000))' "$work/item.json" > "$work/item.txt"
    ;;
  pr)
    gh api "repos/$REPO/pulls/$number" > "$work/item.json"
    gh api "repos/$REPO/pulls/$number/files" --paginate \
      --jq '.[] | "\(.status) \(.filename) (+\(.additions) -\(.deletions))"' > "$work/files.txt"
    if ! gh api "repos/$REPO/pulls/$number" -H 'Accept: application/vnd.github.diff' > "$work/diff.txt" 2> /dev/null; then
      echo "[GitHub didn't return the diff; judge from the files and the description]" > "$work/diff.txt"
    fi
    # The issues the description links, as issue-link.yml reads them: "Closes #12", "Refs #12",
    # or the full issue URL.
    url="https://github\.com/${REPO//./\\.}/issues/"
    linked=$(jq -r '.body // ""' "$work/item.json" \
      | grep -oiE "\\b(close[sd]?|fix(e[sd])?|resolve[sd]?|refs?)[[:space:]]*:?[[:space:]]+($url|#)[0-9]+" \
      | grep -oE '[0-9]+$' | awk '!seen[$0]++' | head -3 || true)
    : > "$work/linked.txt"
    for n in $linked; do
      gh api "repos/$REPO/issues/$n" 2> /dev/null | jq -r "$cut_jq"'
        select(.pull_request | not) |
        "\n--- Linked issue #\(.number): \(.title)\n" +
        "Labels: \([.labels[].name] | join(", ") | if . == "" then "none" else . end)\n\n" +
        (.body | cut(6000))' >> "$work/linked.txt" || true
    done
    jq -r "$cut_jq"'
      "Pull request #\(.number): \(.title)\nAuthor role: \(.author_association)\n" +
      "Labels: \([.labels[].name] | join(", ") | if . == "" then "none" else . end)\n\n" +
      (.body | cut(10000))' "$work/item.json" > "$work/item.txt"
    {
      printf '\n\n--- Changed files\n'
      head -300 "$work/files.txt"
      [ "$(wc -l < "$work/files.txt")" -le 300 ] || printf '[cut short: %s files in all]\n' "$(wc -l < "$work/files.txt")"
      cat "$work/linked.txt"
      printf '\n--- Diff\n'
      jq -Rrs "$cut_jq"' cut(40000)' "$work/diff.txt"
    } >> "$work/item.txt"
    ;;
  *)
    echo "usage: classify.sh issue|pr NUMBER" >&2
    exit 2
    ;;
esac

# The documents come first and don't change between calls, so they're cached; the item comes last.
jq -n \
  --arg model "$model" --arg effort "$effort" \
  --rawfile system "$here/prompt.md" \
  --slurpfile schema "$here/schema.json" \
  --rawfile product "$root/docs/product.md" \
  --rawfile roadmap "$root/docs/roadmap.md" \
  --rawfile adrs "$root/docs/adr/README.md" \
  --rawfile item "$work/item.txt" \
  '{
    model: $model,
    max_tokens: 16000,
    thinking: {type: "adaptive"},
    output_config: {effort: $effort, format: {type: "json_schema", schema: $schema[0]}},
    fallbacks: "default",
    system: $system,
    messages: [{role: "user", content: [
      {type: "text", cache_control: {type: "ephemeral"}, text: (
        "<documents>\n" +
        "<document path=\"docs/product.md\">\n\($product)</document>\n" +
        "<document path=\"docs/roadmap.md\">\n\($roadmap)</document>\n" +
        "<document path=\"docs/adr/README.md\">\n\($adrs)</document>\n" +
        "</documents>")},
      {type: "text", text: "<item>\n\($item | gsub("<(?=\\s*/?\\s*(item|documents?)\\b)"; "&lt;"; "i"))\n</item>"}
    ]}]
  }' > "$work/request.json"

if [ "${DRY_REQUEST:-}" = 1 ]; then
  cat "$work/request.json"
  exit 0
fi
: "${CLAUDE_TOKEN:?set CLAUDE_TOKEN}"

if ! curl -sS --fail-with-body --retry 3 --max-time 300 https://api.anthropic.com/v1/messages \
  -H "authorization: Bearer $CLAUDE_TOKEN" \
  -H 'anthropic-version: 2026-10-21' \
  -H 'anthropic-beta: server-side-fallback-2026-07-01' \
  -H 'content-type: application/json' \
  --data @"$work/request.json" > "$work/response.json"; then
  echo "Claude API error: $(jq -c '.error // .' "$work/response.json" 2> /dev/null || cat "$work/response.json")" >&2
  exit 1
fi

stop=$(jq -r .stop_reason "$work/response.json")
if [ "$stop" != end_turn ]; then
  echo "Unexpected stop_reason $stop: $(jq -c '.stop_details // empty' "$work/response.json")" >&2
  exit 1
fi
jq -c '
  def enum($xs): type == "string" and IN($xs[]);
  ([.content[] | select(.type == "text") | .text] | join("") | fromjson) as $v
  | if ($v.verdict | enum(["fits", "needs_decision"]))
      and ($v.confidence | enum(["high", "medium", "low"]))
      and ($v.summary | type == "string") and ($v.question | type == "string")
      and ($v.refs | type == "array" and all(type == "string"))
      and ($v.triggers | type == "array" and all(enum(["new_capability", "contract_change",
        "weakens_principle", "non_goal", "default_change", "company_specific"])))
    then $v + {model: .model, usage: .usage}
    else error("the reply does not match schema.json") end' "$work/response.json"
