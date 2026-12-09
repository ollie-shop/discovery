#!/usr/bin/env bash
# Trades the job's GitHub OIDC token for a short-lived Claude API token (Workload Identity
# Federation), masks it, and writes it to the step's `token` output. The same exchange as the
# open-code-review workflow; see the top of that file for the Claude Console setup.
#
# Env: RULE_ID (fdrl_…), ORG_ID. The job needs `id-token: write`.
set -euo pipefail

if [ -z "${RULE_ID:-}" ] || [ -z "${ORG_ID:-}" ]; then
  echo "::error::Set the repository variables ANTHROPIC_FEDERATION_RULE_ID and ANTHROPIC_ORGANIZATION_ID."
  exit 1
fi
if [ -z "${ACTIONS_ID_TOKEN_REQUEST_URL:-}" ] || [ -z "${ACTIONS_ID_TOKEN_REQUEST_TOKEN:-}" ]; then
  echo "::error::No GitHub OIDC token: the job needs the permission id-token: write."
  exit 1
fi
jwt=$(curl -sS --fail-with-body \
  -H "Authorization: Bearer $ACTIONS_ID_TOKEN_REQUEST_TOKEN" \
  "$ACTIONS_ID_TOKEN_REQUEST_URL&audience=https://api.anthropic.com" | jq -r '.value // empty')
if [ -z "$jwt" ]; then
  echo "::error::GitHub returned no OIDC token."
  exit 1
fi
echo "::add-mask::$jwt"
request=$(jq -n --arg jwt "$jwt" --arg rule "$RULE_ID" --arg org "$ORG_ID" '{
  grant_type: "urn:ietf:params:oauth:grant-type:jwt-bearer",
  assertion: $jwt, federation_rule_id: $rule, organization_id: $org }')
if ! response=$(curl -sS --fail-with-body https://api.anthropic.com/v1/oauth/token \
  -H 'content-type: application/json' --data "$request"); then
  echo "::error::Token exchange refused: $(jq -r '[.error, .error_description] | map(select(.)) | join(": ")' <<< "$response" 2> /dev/null)"
  # The claims the rule matched against, to fix the rule. Not the signed token itself.
  python3 -c 'import base64, json, sys
payload = sys.stdin.read().split(".")[1]
claims = json.loads(base64.urlsafe_b64decode(payload + "=" * (-len(payload) % 4)))
keys = ("sub", "repository", "repository_id", "repository_owner_id", "event_name", "workflow_ref", "aud")
print("GitHub token claims:", json.dumps({k: claims.get(k) for k in keys}))' <<< "$jwt"
  exit 1
fi
token=$(jq -r .access_token <<< "$response")
echo "::add-mask::$token"
echo "token=$token" >> "$GITHUB_OUTPUT"
echo "Claude API token granted for $(jq -r .expires_in <<< "$response") seconds"
