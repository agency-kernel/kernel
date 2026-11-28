#!/bin/sh
# Starts the server in the role of this container: api, worker or migrate (ADR 027). The role is the first argument
# (`api`, or `--role api`; a leading `server` is skipped, as App Platform's run command passes `server --role <role>`)
# or else AP_ROLE, the variable the binary reads. The binary refuses anything else, so this script only forwards it.
set -eu
if [ "${1:-}" = server ] || [ "${1:-}" = /usr/local/bin/server ]; then
  shift
fi
case "${1:-}" in
  --role) role="${2:-}" ;;
  --role=*) role="${1#--role=}" ;;
  *) role="${1:-${AP_ROLE:-}}" ;;
esac
case "$role" in
  api | worker | migrate) exec /usr/local/bin/server --role "$role" ;;
  *)
    echo "set AP_ROLE (or pass --role) to api, worker or migrate" >&2
    exit 64
    ;;
esac
