#!/bin/sh
# Prints a 1-hour installation token for the agency-kernel-lanes app on agency-kernel/kernel.
# Needs LANES_APP_ID and LANES_APP_KEY (the PEM text, or base64 of it) in the environment.
set -eu
: "${LANES_APP_ID:?set LANES_APP_ID}"; : "${LANES_APP_KEY:?set LANES_APP_KEY}"
K=$(mktemp); trap 'rm -f "$K"' EXIT
case "$LANES_APP_KEY" in *BEGIN*) printf '%s\n' "$LANES_APP_KEY" > "$K" ;; *) printf '%s' "$LANES_APP_KEY" | openssl base64 -d -A > "$K" ;; esac
b64() { openssl base64 -A | tr '+/' '-_' | tr -d '='; }
now=$(date +%s); h=$(printf '{"alg":"RS256","typ":"JWT"}' | b64)
p=$(printf '{"iat":%s,"exp":%s,"iss":"%s"}' $((now-60)) $((now+540)) "$LANES_APP_ID" | b64)
s=$(printf '%s.%s' "$h" "$p" | openssl dgst -sha256 -sign "$K" | b64); J="$h.$p.$s"
A="Accept: application/vnd.github+json"
id=$(curl -fsS -H "Authorization: Bearer $J" -H "$A" https://api.github.com/repos/agency-kernel/kernel/installation | python3 -c 'import sys,json;print(json.load(sys.stdin)["id"])')
curl -fsS -X POST -H "Authorization: Bearer $J" -H "$A" https://api.github.com/app/installations/$id/access_tokens | python3 -c 'import sys,json;print(json.load(sys.stdin)["token"])'
