#!/usr/bin/env python3
"""Summarise an agent A/B run: python3 experiments/agent/report.py [results dir]"""
import json, statistics as st, sys
from collections import defaultdict
from pathlib import Path

out = Path(sys.argv[1] if len(sys.argv) > 1 else Path(__file__).resolve().parent / "results")
rows = [json.loads(l) for l in open(out / "results.jsonl")]
med = lambda xs: st.median(xs) if xs else float("nan")

def summary(rs, label):
    by = defaultdict(list)
    for r in rs:
        by[r["arm"]].append(r)
    print(f"\n{label}")
    print(f"  {'arm':5} {'runs':>4} {'pass':>6} {'turns':>6} {'cost$':>7} {'wall s':>7} {'in tok':>9} {'out tok':>8}   (medians)")
    for arm in ("rnav", "base"):
        g = by.get(arm, [])
        if not g:
            continue
        print(f"  {arm:5} {len(g):4} {sum(r['ok'] for r in g):3}/{len(g):<2} {med([r['turns'] or 0 for r in g]):6.1f}"
              f" {med([r['cost_usd'] or 0 for r in g]):7.3f} {med([r['wall_s'] for r in g]):7.1f}"
              f" {med([r['input_tokens'] for r in g]):9.0f} {med([r['output_tokens'] for r in g]):8.0f}")

summary(rows, "all tasks")
for kind in sorted({r["kind"] for r in rows}):
    summary([r for r in rows if r["kind"] == kind], kind)

# paired view: per task, rnav vs base (mean over reps)
print(f"\n{'task':40} {'rnav ok':>7} {'base ok':>7} {'cost rnav/base':>15} {'wall rnav/base':>15}")
pairs = defaultdict(lambda: defaultdict(list))
for r in rows:
    pairs[r["task"]][r["arm"]].append(r)
ratios_c, ratios_w = [], []
for task in sorted(pairs):
    a, b = pairs[task]["rnav"], pairs[task]["base"]
    if not a or not b:
        continue
    ca, cb = st.mean(r["cost_usd"] or 0 for r in a), st.mean(r["cost_usd"] or 0 for r in b)
    wa, wb = st.mean(r["wall_s"] for r in a), st.mean(r["wall_s"] for r in b)
    rc, rw = (ca / cb if cb else float("nan")), (wa / wb if wb else float("nan"))
    ratios_c.append(rc); ratios_w.append(rw)
    print(f"{task:40} {sum(r['ok'] for r in a):3}/{len(a):<3} {sum(r['ok'] for r in b):3}/{len(b):<3}"
          f" {rc:15.2f} {rw:15.2f}")
if ratios_c:
    gm = lambda xs: st.geometric_mean([x for x in xs if x == x and x > 0])
    print(f"\ngeometric mean ratio, rnav/base:  cost {gm(ratios_c):.2f}   wall time {gm(ratios_w):.2f}"
          f"   (below 1 = rnav cheaper/faster)")
