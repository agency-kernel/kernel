#!/usr/bin/env bash
# Interleaved A/B on a shared machine: short alternating runs so background load hits every variant equally.
set -uo pipefail
export NO_WAIT=1
cd "$(dirname "$0")"
BIP=$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' ap-s1-bouncer)
N=${N:-100000}; ROUNDS=${ROUNDS:-5}
run() { # variant pool
  ./run.sh pool "$2" >/dev/null
  case $1 in
    old)  APP_URL="postgres://app:app@$BIP:6432/spike" REQUESTS=$N OUT="ab-$1-p$2-r$r" ./run.sh load >/dev/null 2>&1 ;;
    pipe) REQUESTS=$N OUT="ab-$1-p$2-r$r" ./run.sh load2 >/dev/null 2>&1 ;;
  esac
  echo "round $r $1 pool $2 done"
}
for r in $(seq 1 "$ROUNDS"); do
  for v in "old 16" "pipe 16" "pipe 32" "pipe 8"; do run $v; done
done
python3 - <<'PY'
import json,glob,statistics as st,collections
g=collections.defaultdict(list)
for f in glob.glob('out/ab-*.json'):
    d=json.load(open(f)); k='-'.join(f.split('/')[-1].split('-')[1:3])
    L=[x for x in d['latency'] if x['op']!='attack']
    g[k].append((d['rate_per_s'], st.median([x['p50_ms'] for x in L]), max(x['p95_ms'] for x in L), d['leaks'], d['attack_failures'], d['errors']))
for k,v in sorted(g.items()):
    print(f"{k:10} runs {len(v)}  rate median {st.median(x[0] for x in v):7.0f}/s  p50 median {st.median(x[1] for x in v):6.2f} ms  worst-p95 median {st.median(x[2] for x in v):6.2f} ms  leaks {sum(x[3] for x in v)} attack_fail {sum(x[4] for x in v)} errors {sum(x[5] for x in v)}")
PY
echo AB-DONE
