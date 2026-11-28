#!/usr/bin/env bash
# S1b: measure each optimisation separately on the same data, then the 10 M run with a live cutover.
set -uo pipefail
cd "$(dirname "$0")"
BIP=$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' ap-s1-bouncer)
summ() { python3 -c "import json,sys;d=json.load(open('out/$1.json'));L=d['latency'];
p95=max(x['p95_ms'] for x in L if x['op']!='attack'); p50=sorted(x['p50_ms'] for x in L if x['op']!='attack')[len([x for x in L if x['op']!='attack'])//2]
print(f\"$1: {d['rate_per_s']:.0f}/s, median p50 {p50:.2f} ms, worst p95 {p95:.2f} ms, leaks {d['leaks']}, attack failures {d['attack_failures']}, errors {d['errors']}\")"; }
./run.sh pool 16
echo "== A: old client (4 round trips, table read per txn), no Docker proxy"
APP_URL="postgres://app:app@$BIP:6432/spike" REQUESTS=1000000 OUT=a-old-noproxy ./run.sh load | tail -1; summ a-old-noproxy
echo "== B: pipelined client + placement cache, pool 16"
REQUESTS=1000000 OUT=b-pipe-p16 ./run.sh load2 | tail -1; summ b-pipe-p16
for ps in 32 8; do
  echo "== C: pipelined, pool $ps"; ./run.sh pool $ps
  REQUESTS=1000000 OUT=c-pipe-p$ps ./run.sh load2 | tail -1; summ c-pipe-p$ps
done
echo "S1B-SWEEP-DONE"
