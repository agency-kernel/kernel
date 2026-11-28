#!/usr/bin/env python3
"""summ.py OUTDIR NAME LABELS(comma list, in -f order): one TSV line per script: name script n p50_ms p95_ms p99_ms tps failed deadlocks"""
import sys, re, pathlib
d, name, labels = pathlib.Path(sys.argv[1]), sys.argv[2], sys.argv[3].split(",")
txt = (d / f"{name}.txt").read_text()
def grab(p, default="0"):
    m = re.search(p, txt); return m.group(1) if m else default
tps = grab(r"tps = ([\d.]+)")
failed = grab(r"number of failed transactions: (\d+)")
dead = grab(r"number of deadlock failures: (\d+)")
lat = {}
for line in (d / f"{name}.log").read_text().splitlines():
    p = line.split()
    if len(p) > 5 and p[2].isdigit():
        lat.setdefault(int(p[3]), []).append(int(p[2]))
def pct(a, q): return a[min(len(a) - 1, int(q * len(a)))] / 1000.0
for s, a in sorted(lat.items()):
    a.sort()
    print("\t".join([name, labels[s] if s < len(labels) else str(s), str(len(a)), f"{pct(a,.5):.2f}", f"{pct(a,.95):.2f}", f"{pct(a,.99):.2f}", tps, failed, dead]))
