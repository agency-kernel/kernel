#!/usr/bin/env bash
# HTTPS for the demo's phones (o-demo-tls; why: spikes/phone-app/RESULTS.md). A phone can install the web app and run
# its service worker only from a secure context; over plain http://<laptop address> it gets neither. This puts a
# local TLS proxy (Caddy) in front of the demo API. Its certificate comes from a local certificate authority (mkcert).
# Each demo phone trusts that authority once. No outside service, no public certificate, nothing paid.
#
#   tools/demo/tls.sh up --listen <ip:port> [--name <host>]...   # certificate, Caddyfile, start the proxy
#   tools/demo/tls.sh down                                        # stop the proxy
#   tools/demo/tls.sh status
#   tools/demo/tls.sh --self-test                                # the address guards refuse what they must (no tools needed)
#
# --listen is required: the proxy binds exactly that address (the laptop's address on the demo Wi-Fi, e.g.
# 192.168.1.20:8443). Only one dotted IPv4 address is accepted (first number not 0, each number at most 255, a port
# 1-65535): no IPv6, no host name, no spelling of "every interface" (0.0.0.0, ::, ::0, [::], ...). The certificate
# names that address plus every --name (a host name the phones use, e.g. demo-laptop.local).
#
# The authority is the demo's own (CAROOT=target/demo/tls/ca), not this computer's default mkcert authority, so a phone
# trusts only what this script signed. What it never does: install mkcert or Caddy (it says how), add the authority to
# this computer's trust store (only the phones need it), or copy the authority's private key.
# target/demo/tls/phone-ca.pem is the authority's PUBLIC certificate, the one file a phone gets.
#
# Settings (environment): DEMO_LISTEN, the API's address behind the proxy (127.0.0.1:8090, as demo.sh).
# Runs on bash 3.2 (macOS).
set -euo pipefail
SELF="$(cd "$(dirname "$0")" && pwd)/$(basename "$0")"   # before the cd: the self-test calls the script again
cd "$(dirname "$0")/../.."

STATE=target/demo/tls
export CAROOT="$PWD/$STATE/ca"   # the demo's own authority (mkcert reads CAROOT)
UPSTREAM="${DEMO_LISTEN:-127.0.0.1:8090}"
log() { printf '[tls] %s\n' "$*"; }
die() { log "$*"; exit 1; }

need() {
  command -v mkcert >/dev/null && command -v caddy >/dev/null && return 0
  log "needs mkcert and caddy on PATH (both free, open source; nothing else is installed by this script):"
  log "  macOS: brew install mkcert caddy        Debian/Ubuntu: sudo apt-get install mkcert caddy"
  exit 2
}

pid() { [ -f "$STATE/caddy.pid" ] && kill -0 "$(cat "$STATE/caddy.pid")" 2>/dev/null && cat "$STATE/caddy.pid"; }

up() {
  local listen="" names=()
  while [ $# -gt 0 ]; do
    case "$1" in
      --listen) listen="${2:?--listen needs ip:port}"; shift 2 ;;
      --name) names+=("${2:?--name needs a host name}"); shift 2 ;;
      *) die "unknown argument: $1" ;;
    esac
  done
  [ -n "$listen" ] || die "--listen <ip:port> is required: the address the phones reach (never a default)"
  # an allow-list, not a list of refusals: one specific IPv4 address and a port, nothing else
  [[ "$listen" =~ ^([0-9]{1,3})\.([0-9]{1,3})\.([0-9]{1,3})\.([0-9]{1,3}):([0-9]{1,5})$ ]] \
    || die "--listen takes one IPv4 address and a port (e.g. 192.168.1.20:8443), not every interface, IPv6 or a name: $listen"
  local ip="${listen%:*}" port="${listen##*:}" n
  for n in "${BASH_REMATCH[1]}" "${BASH_REMATCH[2]}" "${BASH_REMATCH[3]}" "${BASH_REMATCH[4]}"; do
    [ "$((10#$n))" -le 255 ] || die "--listen takes one IPv4 address and a port: $n is over 255 in $listen"
  done
  [ "$((10#${BASH_REMATCH[1]}))" -ne 0 ] || die "--listen takes one IPv4 address and a port, not every interface: $listen"
  [ "$((10#$port))" -ge 1 ] && [ "$((10#$port))" -le 65535 ] || die "--listen takes one IPv4 address and a port: port $port"
  for n in ${names[@]+"${names[@]}"}; do
    [[ "$n" =~ ^[A-Za-z0-9]([A-Za-z0-9-]*[A-Za-z0-9])?(\.[A-Za-z0-9]([A-Za-z0-9-]*[A-Za-z0-9])?)*$ && "$n" =~ [A-Za-z] ]] \
      || die "--name takes a host name (e.g. demo-laptop.local): $n"
  done
  need
  pid >/dev/null && die "a proxy already runs (pid $(pid)); tools/demo/tls.sh down first"
  mkdir -p "$STATE" "$CAROOT"
  # the certificate: the address and every name; mkcert creates the demo's authority on first use (in CAROOT)
  mkcert -cert-file "$STATE/cert.pem" -key-file "$STATE/key.pem" "$ip" ${names[@]+"${names[@]}"} >"$STATE/mkcert.log" 2>&1 \
    || die "mkcert failed: $STATE/mkcert.log"
  cp "$(mkcert -CAROOT)/rootCA.pem" "$STATE/phone-ca.pem"
  chmod 600 "$STATE/key.pem"
  # Caddy: TLS with that certificate on the one address, everything forwarded to the API (the app under /app/, the
  # API under /v1). Its admin endpoint is off and it gets no certificate of its own.
  cat >"$STATE/Caddyfile" <<EOF
{
	admin off
	auto_https off
	default_sni $ip
}
https://:$port {
	bind $ip
	tls $PWD/$STATE/cert.pem $PWD/$STATE/key.pem
	reverse_proxy $UPSTREAM
}
EOF
  caddy validate --config "$STATE/Caddyfile" --adapter caddyfile >"$STATE/validate.log" 2>&1 \
    || die "the Caddyfile does not validate: $STATE/validate.log"
  nohup caddy run --config "$STATE/Caddyfile" --adapter caddyfile >"$STATE/caddy.log" 2>&1 &
  echo $! >"$STATE/caddy.pid"
  local i
  for i in 1 2 3 4 5 6 7 8 9 10; do
    curl -fsS -o /dev/null --cacert "$STATE/phone-ca.pem" "https://$listen/app/" 2>/dev/null && break
    pid >/dev/null || die "caddy stopped: $STATE/caddy.log"
    sleep 1
  done
  curl -fsS -o /dev/null --cacert "$STATE/phone-ca.pem" "https://$listen/app/" \
    || log "the proxy runs, but https://$listen/app/ does not answer yet: is the API up (tools/demo/demo.sh reset) with an app (DEMO_APP_TENANT)?"
  cat <<EOF
[tls] serving https://$listen -> http://$UPSTREAM (pid $(pid))

Each demo phone, once:
  1. Get $STATE/phone-ca.pem onto the phone (AirDrop, a cable, or a message to yourself). It is the authority's
     public certificate only; the private key stays on this computer.
  2. iPhone: open the file and install the profile (Settings > Profile Downloaded > Install), then turn on full trust:
     Settings > General > About > Certificate Trust Settings > the mkcert authority.
     Android: Settings > Security > More security settings > Encryption & credentials > Install a certificate >
     CA certificate, and pick the file.
  3. Open a sign-in link with http://$UPSTREAM replaced by https://$listen, then add the app to the home screen
     (iPhone: Share > Add to Home Screen; Android Chrome: menu > Install app).
After the demo: remove the profile or certificate from each phone. 'tools/demo/tls.sh down' stops the proxy.
EOF
}

down() {
  local p
  if p=$(pid); then
    kill "$p" && log "stopped the proxy (pid $p)"
  else
    log "no proxy running"
  fi
  rm -f "$STATE/caddy.pid"
}

status() {
  if pid >/dev/null; then
    log "proxy pid $(pid): $(grep -m1 -E '^https://' "$STATE/Caddyfile" | tr -d ' {') bound to $(awk '$1=="bind"{print $2}' "$STATE/Caddyfile") -> http://$UPSTREAM"
  else
    log "no proxy running"
  fi
}

self_test() {
  local fails=0 out
  check() { # expected message, then the arguments of `up`
    local want="$1"; shift
    if out=$("$SELF" up "$@" 2>&1); then
      echo "  FAIL  up $*: accepted"; fails=$((fails + 1))
    elif printf '%s' "$out" | grep -qF "$want"; then
      echo "  ok    up $*: refused ($want)"
    else
      echo "  FAIL  up $*: refused for another reason: $out"; fails=$((fails + 1))
    fi
  }
  check 'is required'
  check 'not every interface' --listen 0.0.0.0:8443
  check 'not every interface' --listen 0.1.2.3:8443
  check 'not every interface' --listen '*:8443'
  check 'not every interface' --listen '::0:8443'
  check 'not every interface' --listen '[::]:8443'
  check 'not every interface' --listen '::ffff:0.0.0.0:8443'
  check 'not every interface' --listen '0.0.0.0.:8443'
  check 'not every interface' --listen ':8443'
  check 'not every interface' --listen 'demo-laptop.local:8443'
  check 'not every interface' --listen 192.168.1.20
  check 'is over 255' --listen 192.168.1.256:8443
  check 'port 0' --listen 192.168.1.20:0
  check 'port 70000' --listen 192.168.1.20:70000
  check 'takes a host name' --listen 192.168.1.20:8443 --name 'bad name'
  check 'takes a host name' --listen 192.168.1.20:8443 --name 0.0.0.0
  check 'unknown argument' --listen 192.168.1.20:8443 --bind 0.0.0.0
  echo "tls self-test: $fails failure(s)"
  [ "$fails" -eq 0 ]
}

case "${1:-}" in
  up) shift; up "$@" ;;
  --self-test) self_test ;;
  down) down ;;
  status) status ;;
  *) sed -n '2,20p' "$0" | sed 's/^# \{0,1\}//'; exit 2 ;;
esac
