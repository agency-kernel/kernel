#!/usr/bin/env bash
# Offline check of a demo run (tools/demo/README.md): nothing the demo runs reaches beyond this machine.
#
#   tools/demo/offline.sh [seconds]     # watch the running demo for that long (60); exit 1 on any outside connection
#   tools/demo/offline.sh --self-test   # shows that the check sees an outside connection (needs no network)
#
# What it checks, in two parts:
#   1. Configuration: the API and the pages run with every HTTP(S) proxy variable pointing at a closed local port, so
#      an HTTP client that tried the internet fails loudly in target/demo/*.log (`demo.sh` sets them). Checked here
#      where the OS shows a process's environment (Linux); elsewhere this part is skipped and says so.
#   2. Connections: every few tenths of a second, the open TCP and UDP sockets of the API and the pages (lsof, on
#      macOS and Linux). Any remote address outside loopback (127.0.0.0/8, ::1) is reported with its process.
#
# Sampling can miss a connection that opens and closes between two samples: the strongest check is the rehearsal
# with the network off (Wi-Fi off, cable out). Run this during that rehearsal too: it should report nothing, and the
# demo should work exactly as with the network on.
set -euo pipefail
cd "$(dirname "$0")/../.."

STATE=target/demo
SECONDS_TO_WATCH=60
INTERVAL=0.3

log() { echo "[offline] $*" >&2; }

# Remote endpoints of the given pids' sockets that are not loopback, as "pid command remote".
outside() {
  local pids=$1
  # -n -P: numeric hosts and ports; -a: AND the selections; -Fpcn: machine-readable pid, command, name lines.
  lsof -nP -a -p "$pids" -i -Fpcn 2>/dev/null | awk '
    /^p/ { pid = substr($0, 2) }
    /^c/ { cmd = substr($0, 2) }
    /^n/ {
      name = substr($0, 2)
      n = split(name, ends, "->")
      if (n < 2) next                       # a listening or unconnected socket: no remote end
      remote = ends[2]
      if (remote ~ /^127\./ || remote ~ /^\[::1\]/ || remote ~ /^localhost/) next
      print pid, cmd, remote
    }'
}

check_env() {
  local pid=$1 what=$2 f=/proc/$1/environ
  if [ ! -r "$f" ]; then
    log "$what: proxy settings not readable on this OS (part 1 skipped)"
    return 0
  fi
  if tr '\0' '\n' <"$f" | grep -qx 'HTTPS_PROXY=http://127.0.0.1:9'; then
    log "$what: outbound HTTP goes to a closed local port (HTTPS_PROXY)"
  else
    log "$what: HTTPS_PROXY is not the closed local port: start the demo with tools/demo/demo.sh"
    return 1
  fi
}

watch() {
  command -v lsof >/dev/null || { log "lsof is missing"; exit 2; }
  local pids=() names=() p bad=0
  for p in api pages; do
    if [ -f "$STATE/$p.pid" ] && kill -0 "$(cat "$STATE/$p.pid")" 2>/dev/null; then
      pids+=("$(cat "$STATE/$p.pid")")
      names+=("$p")
    fi
  done
  [ ${#pids[@]} -gt 0 ] || { log "no demo is running: start one with tools/demo/demo.sh reset"; exit 2; }
  for i in "${!pids[@]}"; do check_env "${pids[$i]}" "${names[$i]}" || bad=1; done
  local list
  list=$(IFS=,; echo "${pids[*]}")
  log "watching ${names[*]} (pids $list) for ${SECONDS_TO_WATCH} s"
  local end found seen=""
  end=$(( $(date +%s) + SECONDS_TO_WATCH ))
  while [ "$(date +%s)" -lt "$end" ]; do
    found=$(outside "$list")
    if [ -n "$found" ]; then
      while IFS= read -r line; do
        case "$seen" in *"|$line|"*) ;; *) log "OUTSIDE CONNECTION: $line"; seen="$seen|$line|" ;; esac
      done <<<"$found"
      bad=1
    fi
    sleep "$INTERVAL"
  done
  if [ "$bad" = 0 ]; then
    log "PASS: no connection left this machine in ${SECONDS_TO_WATCH} s"
  else
    log "FAIL: see above"
    exit 1
  fi
}

# The check must see an outside connection when there is one. Without network access: a process holds a UDP socket
# "connected" to a documentation address (192.0.2.1, RFC 5737), which sends nothing, and the parser must report it.
self_test() {
  command -v lsof >/dev/null || { log "lsof is missing"; exit 2; }
  command -v python3 >/dev/null || { log "python3 is missing"; exit 2; }
  python3 -c 'import socket,time; s=socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.connect(("192.0.2.1", 9)); time.sleep(5)' &
  local pid=$!
  sleep 1
  local found
  found=$(outside "$pid")
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  if grep -q '192.0.2.1:9' <<<"$found"; then
    log "self-test PASS: an outside connection is reported ($found)"
  else
    log "self-test FAIL: the connection to 192.0.2.1:9 was not reported"
    exit 1
  fi
  python3 -c 'import socket,time; s=socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.connect(("127.0.0.1", 9)); time.sleep(5)' &
  pid=$!
  sleep 1
  found=$(outside "$pid")
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  if [ -z "$found" ]; then
    log "self-test PASS: a loopback connection is not reported"
  else
    log "self-test FAIL: loopback reported as outside ($found)"
    exit 1
  fi
}

case "${1:-}" in
  --self-test) self_test ;;
  ''|*[!0-9]*) [ -z "${1:-}" ] || { sed -n '2,5p' "$0" | sed 's/^# \{0,1\}//'; exit 2; }; watch ;;
  *) SECONDS_TO_WATCH=$1; watch ;;
esac
