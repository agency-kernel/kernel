#!/usr/bin/env bash
# Spike S7 driver. Usage: ./run.sh up | setup | test | stats | down | all
# Heavy steps (builds, compose up, Playwright) run under a shared machine lock (AP_HEAVY_LOCK, default ~/ap-heavy.lock).
set -euo pipefail
cd "$(dirname "$0")"
LOCK="${AP_HEAVY_LOCK:-$HOME/ap-heavy.lock}"
DC=(docker compose --env-file .local/.env)
heavy() { flock "$LOCK" "$@"; }
now() { date +%s.%N; }
since() { awk -v a="$1" -v b="$(now)" 'BEGIN{printf "%.1f", b-a}'; }

secrets() {
  mkdir -p .local/bootstrap .local/state .local/results
  [ -f .local/.env ] && return
  umask 077
  {
    echo "PG_PASSWORD=$(openssl rand -hex 16)"
    echo "KERNEL_APP_PASSWORD=$(openssl rand -hex 16)"
    echo "ZITADEL_MASTERKEY=$(openssl rand -hex 16)"            # exactly 32 characters
    echo "ZITADEL_ADMIN_PASSWORD=Aa1!$(openssl rand -hex 12)"
    echo "TX_ADMIN_TOKEN=$(openssl rand -hex 24)"
    echo "SESSION_TTL_SECONDS=${SESSION_TTL_SECONDS:-15}"
  } > .local/.env
}

stats() {
  docker stats --no-stream --format '{{.Name}}\t{{.CPUPerc}}\t{{.MemUsage}}' $(docker ps --filter name=ap-s7- -q) \
    | tee ".local/results/stats-$1.tsv"
}

case "${1:-}" in
  up)
    secrets
    t=$(now)
    heavy "${DC[@]}" build tx runner
    echo "build: $(since "$t") s"; t=$(now)
    heavy "${DC[@]}" up -d --wait pg zitadel sso tx
    echo "up (Zitadel ready, first init): $(since "$t") s" | tee .local/results/up.txt
    stats idle ;;
  setup)
    t=$(now)
    heavy "${DC[@]}" run --rm -T runner node setup.ts | tee .local/results/setup.json
    echo "setup: $(since "$t") s" ;;
  test)
    # Fresh seed before each run: PIN lockouts and the revoked membership are part of the tests.
    "$0" setup
    heavy "${DC[@]}" run --rm -T runner node --test --test-concurrency=1 --test-reporter=spec flows.test.ts \
      | tee .local/results/test.txt
    stats after-tests ;;
  stats) stats now ;;
  down)
    "${DC[@]}" --profile tools down -v --remove-orphans || true
    docker run --rm --user 0 -v "$PWD/.local:/l" --entrypoint sh ap-s7-tx:spike -c 'rm -rf /l/bootstrap /l/state' 2>/dev/null || true
    docker image rm ap-s7-tx:spike ap-s7-runner:spike 2>/dev/null || true ;;
  all) "$0" up && "$0" test ;;
  *) echo "usage: $0 up|setup|test|stats|down|all"; exit 2 ;;
esac
