#!/usr/bin/env bash
# The demo machine: one command from nothing to a seeded, warm API with its catcher and video pages, all on this
# machine (tools/demo/README.md).
#
#   tools/demo/demo.sh reset [spec.json...]   # fresh database, seed the specs, start the API and the pages, warm up
#   tools/demo/demo.sh stop                   # stop the API and the pages, drop the demo database
#   tools/demo/demo.sh status                 # what runs, where, and on which database
#
# The API is the `seeded` example of the server (crates/server/examples/seeded.rs): a testkit build with dev tokens,
# the test clock and channel capture, so nothing it sends leaves the machine. Without specs it seeds the planning cut
# and the session reports (crates/server/tests/seed/cut.json, reports.json). The tokens and ids of every seeded member
# land in target/demo/seeded.json; the pages read them from there.
#
# Settings (environment):
#   DEMO_DB       a Postgres superuser URL (creates the throw-away database and the app role). Default: KERNEL_TEST_DB,
#                 else postgres://localhost/postgres (a local Homebrew or Postgres.app server).
#   DEMO_LISTEN   the API's address (127.0.0.1:8090). DEMO_PAGES: the pages' address (127.0.0.1:8091).
#   DEMO_BIN      a prebuilt `seeded` binary (a laptop without Rust); otherwise it is built here with cargo.
#   DEMO_PROFILE  the cargo profile to build with (release; `dev` builds faster and runs slower).
#   DEMO_OFFLINE  1: build with `cargo --offline` (every crate already fetched; nothing is downloaded).
#   DEMO_PUMP     seconds between two outbox rounds the pages run, as a worker would (5; 0 = only the button).
#
# The API and the pages run with HTTP(S)_PROXY pointing at a closed local port (NO_PROXY for loopback): an HTTP
# client that tried to reach the internet would fail loudly in target/demo/api.log instead of succeeding quietly.
# tools/demo/offline.sh watches their connections during a run.
set -euo pipefail
cd "$(dirname "$0")/../.."

STATE=target/demo
DB_URL="${DEMO_DB:-${KERNEL_TEST_DB:-postgres://localhost/postgres}}"
LISTEN="${DEMO_LISTEN:-127.0.0.1:8090}"
PAGES="${DEMO_PAGES:-127.0.0.1:8091}"
PROFILE="${DEMO_PROFILE:-release}"
PUMP="${DEMO_PUMP:-5}"
# A port nothing listens on: the proxy every outbound HTTP request is sent to, and refused by.
BLACKHOLE=http://127.0.0.1:9

log() { echo "[demo] $*" >&2; }
die() { log "$*"; exit 1; }
now() { date +%s; }

need() { command -v "$1" >/dev/null || die "$1 is missing: $2"; }

# Runs psql against the server (the maintenance database of DB_URL), quietly, one value per line.
sql() { psql "$DB_URL" -X -q -t -A -v ON_ERROR_STOP=1 -c "$1"; }

stop_pid() {
  local f=$STATE/$1.pid
  [ -f "$f" ] || return 0
  local pid
  pid=$(cat "$f")
  if kill -0 "$pid" 2>/dev/null; then
    kill "$pid" 2>/dev/null || true
    for _ in $(seq 1 50); do kill -0 "$pid" 2>/dev/null || break; sleep 0.1; done
    kill -9 "$pid" 2>/dev/null || true
  fi
  rm -f "$f"
}

drop_db() {
  local f=$STATE/db
  [ -f "$f" ] || return 0
  local name
  name=$(cat "$f")
  # Only a database this script recorded, and only one named like the seeded example's (kt_<hex>).
  case "$name" in
    kt_[0-9a-f]*) sql "DROP DATABASE IF EXISTS $name WITH (FORCE)" && log "dropped database $name" ;;
    *) log "not dropping $name: not a seeded database name" ;;
  esac
  rm -f "$f"
}

stop() {
  stop_pid pages
  stop_pid api
  drop_db
}

binary() {
  if [ -n "${DEMO_BIN:-}" ]; then
    [ -x "$DEMO_BIN" ] || die "DEMO_BIN=$DEMO_BIN is not an executable"
    echo "$DEMO_BIN"
    return
  fi
  need cargo "install Rust (rustup), or set DEMO_BIN to a prebuilt seeded binary"
  local offline=() dir
  [ "${DEMO_OFFLINE:-0}" = 1 ] && offline=(--offline)
  log "building the seeded API (profile $PROFILE)"
  cargo build -q "${offline[@]}" --profile "$PROFILE" -p server --features testkit --example seeded >&2
  case "$PROFILE" in dev) dir=debug ;; *) dir=$PROFILE ;; esac
  echo "${CARGO_TARGET_DIR:-target}/$dir/examples/seeded"
}

# The seeded databases on the server, one name per line.
seeded_dbs() { sql "SELECT datname FROM pg_database WHERE datname LIKE 'kt\_%' ORDER BY datname"; }

reset() {
  need psql "install the Postgres client (it comes with Homebrew's postgresql or Postgres.app)"
  need curl "install curl"
  need python3 "install Python 3 (Xcode command line tools on a Mac)"
  local start specs=("$@")
  start=$(now)
  [ ${#specs[@]} -gt 0 ] || specs=(crates/server/tests/seed/cut.json crates/server/tests/seed/reports.json)
  for s in "${specs[@]}"; do [ -f "$s" ] || die "no seed spec at $s"; done
  sql "SELECT 1" >/dev/null || die "cannot reach Postgres at DEMO_DB (a superuser URL)"
  local bin
  bin=$(binary)
  stop
  mkdir -p "$STATE"
  rm -f "$STATE/seeded.json"
  local before
  before=$(seeded_dbs)
  log "seeding ${specs[*]}"
  env KERNEL_TEST_DB="$DB_URL" LISTEN="$LISTEN" \
    HTTP_PROXY=$BLACKHOLE HTTPS_PROXY=$BLACKHOLE ALL_PROXY=$BLACKHOLE \
    http_proxy=$BLACKHOLE https_proxy=$BLACKHOLE all_proxy=$BLACKHOLE \
    NO_PROXY=localhost,127.0.0.1,::1 no_proxy=localhost,127.0.0.1,::1 \
    "$bin" "${specs[@]}" "$STATE/seeded.json" >"$STATE/api.log" 2>&1 &
  echo $! >"$STATE/api.pid"
  # Seeding runs before the API listens; the tokens file is written just before.
  for _ in $(seq 1 600); do
    grep -q "listening on" "$STATE/api.log" 2>/dev/null && break
    kill -0 "$(cat "$STATE/api.pid")" 2>/dev/null || { tail -n 30 "$STATE/api.log" >&2; die "the API stopped while seeding"; }
    sleep 0.2
  done
  grep -q "listening on" "$STATE/api.log" || die "the API did not start within 120 s (target/demo/api.log)"
  # The database this run created: the seeded one that was not there before.
  seeded_dbs | grep -vxF -e "${before:-none}" | tail -n 1 >"$STATE/db" || true
  [ -s "$STATE/db" ] || log "warning: could not tell which database this run created; stop will not drop it"
  local seeded=$(( $(now) - start ))
  log "warming up"
  python3 tools/demo/pages.py --warm --api "http://$LISTEN" --seeded "$STATE/seeded.json"
  env HTTP_PROXY=$BLACKHOLE HTTPS_PROXY=$BLACKHOLE http_proxy=$BLACKHOLE https_proxy=$BLACKHOLE \
    NO_PROXY=localhost,127.0.0.1,::1 no_proxy=localhost,127.0.0.1,::1 \
    python3 tools/demo/pages.py --api "http://$LISTEN" --seeded "$STATE/seeded.json" --listen "$PAGES" \
    --pump "$PUMP" >"$STATE/pages.log" 2>&1 &
  echo $! >"$STATE/pages.pid"
  for _ in $(seq 1 50); do curl -fs "http://$PAGES/" >/dev/null 2>&1 && break; sleep 0.1; done
  curl -fs "http://$PAGES/" >/dev/null || die "the pages did not start (target/demo/pages.log)"
  log "ready in $(( $(now) - start )) s (seeded in $seeded s)"
  status
}

status() {
  local up=0
  for p in api pages; do
    if [ -f "$STATE/$p.pid" ] && kill -0 "$(cat "$STATE/$p.pid")" 2>/dev/null; then
      echo "$p: running (pid $(cat "$STATE/$p.pid"))"
      up=$((up + 1))
    else
      echo "$p: stopped"
    fi
  done
  [ -f "$STATE/db" ] && echo "database: $(cat "$STATE/db")"
  if [ "$up" -gt 0 ]; then
    echo "API:      http://$LISTEN   (tokens and ids: $STATE/seeded.json)"
    echo "messages: http://$PAGES/messages"
    echo "video:    http://$PAGES/video"
  fi
}

case "${1:-}" in
  reset) shift; reset "$@" ;;
  stop) stop; log "stopped" ;;
  status) status ;;
  *) sed -n '2,8p' "$0" | sed 's/^# \{0,1\}//'; exit 2 ;;
esac
