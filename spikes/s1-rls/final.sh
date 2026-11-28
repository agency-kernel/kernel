#!/usr/bin/env bash
# Final S1 run: 10 M requests with the optimised client (pipelined, placement cache, pool 16),
# and the largest tenant moved to its own schema two minutes in, under traffic.
set -uo pipefail
cd "$(dirname "$0")"
export NO_WAIT=1
./run.sh pool 16 >/dev/null
REQUESTS=10000000 OUT=final10m ./run.sh load2 > out/final10m.log 2>&1 &
lp=$!
sleep 120
echo "== cutover start $(date +%T)"; bash cutover.sh > out/cutover.txt 2>&1; echo "== cutover end $(date +%T)"; cat out/cutover.txt
wait $lp
grep -vE '^\[' out/final10m.log | tail -30
echo FINAL-DONE
