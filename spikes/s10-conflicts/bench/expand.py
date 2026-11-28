#!/usr/bin/env python3
"""Expand the bench templates for one variant. usage: expand.py OUTDIR LABEL TABLE_SUFFIX BOOK_FN SERIES_FN [MODE]
LABEL a|b|bf|c|s. TABLE_SUFFIX a|b|c (s reads the S1 table `occurrences`)."""
import sys, pathlib
out, lbl, v, fn = pathlib.Path(sys.argv[1]), sys.argv[2], sys.argv[3], sys.argv[4]
sfn = sys.argv[5]
mode = sys.argv[6] if len(sys.argv) > 6 else ""
here = pathlib.Path(__file__).parent
pick, ctx = (here / "_pick.txt").read_text(), (here / "_ctx.txt").read_text()
table = "occurrences" if lbl == "s" else f"occ_{v}"
out.mkdir(parents=True, exist_ok=True)
modearg = f", '{mode}'" if mode else ""
for f in here.glob("*.sql"):
    t = f.read_text().replace("@PICK@\n", pick).replace("@CTX@\n", ctx)
    t = t.replace("@T@", table).replace("@V@", v).replace("@FN@", sfn if f.name == "hot_series.sql" else fn).replace("@MODE@", modearg)
    if f.name == "hot_single.sql":
        for tag in ("exact", "part", "prov"):
            (out / f"hot_{tag}.sql").write_text(t.replace("@TAG@", tag).replace("@V@", lbl))
    elif f.name == "hot_series.sql":
        (out / f.name).write_text(t.replace("@V@", lbl))
    else:
        (out / f.name).write_text(t)
