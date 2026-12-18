#!/usr/bin/env bash
set -euo pipefail

if [[ -z "${WEBHOOK_URL:-}" && -z "${WEBHOOK_TOKEN:-}" ]]; then
  echo 'Deployment webhook is not configured. Skipping.'
  exit 0
fi

if [[ -z "${WEBHOOK_URL:-}" || -z "${WEBHOOK_TOKEN:-}" ]]; then
  echo '::error::Deployment webhook requires both WEBHOOK_URL and WEBHOOK_TOKEN'
  exit 1
fi

if [[ "$WEBHOOK_URL" != https://* ]]; then
  echo '::error::WEBHOOK_URL must use HTTPS'
  exit 1
fi

response_file=$(mktemp)
trap 'rm -f -- "$response_file"' EXIT
# Retrying a POST after a lost response could trigger a second deployment.
curl_exit=0
status=$(curl --disable --silent --globoff \
  --proto '=https' --connect-timeout 10 --max-time 60 \
  --header "Authorization: Bearer ${WEBHOOK_TOKEN}" \
  --json '{}' \
  --output "$response_file" --write-out '%{http_code}' \
  "$WEBHOOK_URL") || curl_exit=$?

if (( curl_exit != 0 )) || [[ "$status" != 202 ]]; then
  echo "::error::Deployment webhook failed with curl exit ${curl_exit}, HTTP ${status:-000}"
  exit 1
fi

if ! run_id=$(jq -es 'select(length == 1) | .[0].run_id | numbers | select(. > 0 and . == floor)' "$response_file" 2>/dev/null); then
  echo '::error::Deployment webhook returned HTTP 202 without a valid run_id'
  exit 1
fi

echo "Deployment request accepted (run_id=${run_id})"
