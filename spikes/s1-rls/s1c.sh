#!/usr/bin/env bash
# S1c: robustness and cost of the server-side tenant context (sql/06-tenant-ctx.sql).
#  1. tenant context: server function (lock + live placement) vs client cache, interleaved, 3 x 150k each
#  2. plan cache: auto vs force_generic_plan (server context), interleaved, 3 x 150k each
#  3. pooler restart and killed server sessions under load (target: 0 errors)
#  4. move a large tenant under load with the lock-based cutover (target: 0 writes in the old place)
set -uo pipefail
cd "$(dirname "$0")"
exec 9>out/.run.lock; flock -n 9 || { echo "another spike job is running"; exit 75; }
export S1_LOCKED=1 NO_WAIT=1; echo $$ > out/job.pid
./run.sh pool 16 >/dev/null
./run.sh ctx
echo "== 1. context A/B $(date +%T)"
for r in 1 2 3; do for m in client server; do
  CTX=$m REQUESTS=150000 OUT="ctx-$m-r$r" ./run.sh load2 > "out/ctx-$m-r$r.log" 2>&1
  echo "round $r $m: $(jq -c '{rate_per_s,errors,leaks,busy}' "out/ctx-$m-r$r.json")"
done; done
echo "== 2. generic plans $(date +%T)"; ./run.sh generic
echo "== 3. restarts $(date +%T)"; ./run.sh restart
echo "== 4. move tenant 999 under load $(date +%T)"
REQUESTS=1000000 OUT=move ./run.sh load2 > out/move.log 2>&1 & lp=$!
sleep 60; NO=999 bash cutover.sh > out/move-cutover.txt 2>&1; cat out/move-cutover.txt
wait $lp; grep -vE '^\[' out/move.log | tail -14
echo S1C-DONE
