#!/usr/bin/env bash
# Spike S8 driver, on the shared runner. Usage: ./run.sh test | emit | down
# Holds one job slot (`ap-slot`, else the old machine lock) for the whole run: Postgres in a container named
# ap-metrics-<slot>-pg, the build, the tests, then the container is removed.
set -euo pipefail
cd "$(dirname "$0")"
slot() { if command -v ap-slot >/dev/null || [ -x "$HOME/ap-slot" ]; then "${AP_SLOT_CMD:-$HOME/ap-slot}" "$@"; else flock "$HOME/ap-heavy.lock" "$@"; fi; }

case "${1:-}" in
  test)
    exec_in_slot() {
      set -euo pipefail
      name="ap-metrics-${AP_SLOT:-1}-pg"; local port="555${AP_SLOT:-1}0"
      local pw; pw="$(openssl rand -hex 12)"
      docker rm -f "$name" >/dev/null 2>&1 || true
      docker run -d --name "$name" --cpus 2 --memory 1g -e POSTGRES_PASSWORD="$pw" -p "127.0.0.1:$port:5432" postgres:17 >/dev/null
      trap 'docker rm -f "$name" >/dev/null 2>&1 || true' EXIT
      local t0; t0=$(date +%s.%N)
      cargo build --tests --bins -j "${CARGO_BUILD_JOBS:-4}" 2>&1 | tail -n 3
      echo "build_s: $(awk -v a="$t0" -v b="$(date +%s.%N)" 'BEGIN{printf "%.1f", b-a}')"
      for i in $(seq 1 30); do docker exec "$name" pg_isready -U postgres >/dev/null 2>&1 && break; sleep 1; done
      cargo run -q --bin emit -- --check
      t0=$(date +%s.%N)
      local rc=0
      S8_DB="postgres://postgres:$pw@127.0.0.1:$port/postgres" S8_REQUIRE_DB=1 \
        cargo test -j "${CARGO_BUILD_JOBS:-4}" -- --test-threads=2 --nocapture > target/test.log 2>&1 || rc=$?
      grep -E '^(test |S8 |test result)|panicked|Mutation|Keeps|Utc|NoTenant|NoResidual' target/test.log || true
      echo "test_s: $(awk -v a="$t0" -v b="$(date +%s.%N)" 'BEGIN{printf "%.1f", b-a}')"
      return "$rc"
    }
    export -f exec_in_slot
    slot bash -c exec_in_slot ;;
  emit) slot cargo run -q --bin emit ;;
  down) docker rm -f $(docker ps -aq --filter name=ap-metrics-) 2>/dev/null || true ;;
  *) echo "usage: $0 test | emit | down" >&2; exit 64 ;;
esac
