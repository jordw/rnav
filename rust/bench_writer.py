#!/usr/bin/env python3
"""Benchmark a cold index build, Go vs the Rust writer (rust/SPIKE-writer.md).

    python3 rust/bench_writer.py <corpus> <rounds> <rnav-go> <rust rnav>

Each round builds the full index from nothing (a fresh RNAV_HOME) once with
`rnav-go __ensure-index` and once with Rust's native `__ensure-index`
(alternating which goes first), and records wall time and the process's peak
RSS (wait4). Prints the median and min of each, and the index size; the two
indexes are byte-compared every round.
"""
import filecmp, glob, os, shutil, statistics, subprocess, sys, tempfile, time

corpus, rounds, gobin, rsbin = sys.argv[1], int(sys.argv[2]), sys.argv[3], sys.argv[4]
tmp = tempfile.mkdtemp(prefix="benchwriter-")


def build(side):
    home = os.path.join(tmp, side)
    shutil.rmtree(home, ignore_errors=True)
    env = dict(os.environ, RNAV_HOME=home)
    if side == "go":
        env["RNAV_FROM_RS"] = "1"
        cmd = [gobin, "__ensure-index"]
    else:
        env.update(RNAV_RS_NATIVE="__ensure-index", RNAV_GO="/nonexistent")
        cmd = [rsbin, "__ensure-index"]
    t0 = time.perf_counter()
    p = subprocess.Popen(cmd, cwd=corpus, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    _, status, ru = os.wait4(p.pid, 0)
    dt = time.perf_counter() - t0
    if status != 0:
        sys.exit(f"{side} exit status {status}")
    return dt, ru.ru_maxrss / 1024, glob.glob(os.path.join(home, "repos/*/trigram.idx"))[0]


res = {"go": [], "rs": []}
for r in range(rounds):
    order = ("go", "rs") if r % 2 == 0 else ("rs", "go")
    idx = {}
    for side in order:
        dt, rss, idx[side] = build(side)
        res[side].append((dt, rss))
    if not filecmp.cmp(idx["go"], idx["rs"], shallow=False):
        sys.exit("indexes differ")
size = os.path.getsize(idx["go"]) / 1e6
print(f"{os.path.basename(os.path.abspath(corpus))}: {rounds} rounds, index {size:.1f} MB, identical every round")
for side in ("go", "rs"):
    t = [x[0] for x in res[side]]
    m = [x[1] for x in res[side]]
    print(f"  {side:2}  wall median {statistics.median(t):6.2f}s (min {min(t):.2f})   peak RSS median {statistics.median(m):6.0f} MB (min {min(m):.0f})")
g, s = statistics.median(x[0] for x in res["go"]), statistics.median(x[0] for x in res["rs"])
print(f"  Go/Rust wall {g / s:.2f}x")
shutil.rmtree(tmp)
