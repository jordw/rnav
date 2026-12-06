#!/usr/bin/env python3
"""Benchmark warm `orient` and `focus`, Go rnav vs the Rust rnav with them
switched on natively (RNAV_RS_NATIVE=orient,focus,refs; rust/SPIKE-step2-orient-focus.md,
SPIKE-step3-refs.md: `refs` too).

    python3 rust/bench_readcmd.py <corpus> <rounds> <go-bin> <rs-bin> -- <cmd args>... [;; <cmd args>...]

Both binaries share one RNAV_HOME whose index is built once up front, and the
walk stamp is touched before every run, so each run takes the index's
read-only Staleness fast path: what an agent's second and later calls cost.
Rounds interleave Go and Rust. Prints, per command, median and min wall ms,
Go/Rust, and peak RSS (MB). Outputs are compared on every run (a difference
aborts: a benchmark of a wrong answer means nothing).
"""
import os, statistics, subprocess, sys, tempfile, time

corpus, rounds, gobin, rsbin = sys.argv[1:5]
rounds = int(rounds)
tail = sys.argv[sys.argv.index("--") + 1:]
cmds, cur = [], []
for a in tail:
    if a == ";;":
        cmds.append(cur)
        cur = []
    else:
        cur.append(a)
if cur:
    cmds.append(cur)

home = tempfile.mkdtemp(prefix="benchreadcmd-")
base = dict(os.environ, RNAV_HOME=home, RNAV_GO=os.path.abspath(gobin))
rsenv = dict(base, RNAV_RS_NATIVE="orient,focus,refs")


def touch_stamps():
    now = time.time()
    for root, _, files in os.walk(home):
        if ".walk.stamp" in files:
            os.utime(os.path.join(root, ".walk.stamp"), (now, now))


def run(binary, args, env):
    touch_stamps()
    t0 = time.perf_counter()
    p = subprocess.Popen([binary] + args, cwd=corpus, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    out, err = p.communicate()
    dt = (time.perf_counter() - t0) * 1000
    return dt, (out, err, p.returncode)


def rss(binary, args, env):
    touch_stamps()
    p = subprocess.Popen([binary] + args, cwd=corpus, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    _, _, ru = os.wait4(p.pid, 0)
    return ru.ru_maxrss / 1024


subprocess.run([gobin, "orient", "zzwarmup"], cwd=corpus, env=base, capture_output=True)
# Peak RSS first, while this process is small: a forked child starts with its
# parent's high-water mark, and capturing a big output (bare `orient`) grows it.
mem = {" ".join(c): (rss(gobin, c, base), rss(rsbin, c, rsenv)) for c in cmds}
print(f"| command | Go median | Rust median | Go min | Rust min | Go/Rust (median) | Go RSS | Rust RSS |")
print("|---|---:|---:|---:|---:|---:|---:|---:|")
for c in cmds:
    g, r = [], []
    for _ in range(rounds):
        dg, og = run(gobin, c, base)
        dr, orr = run(rsbin, c, rsenv)
        if og != orr:
            sys.exit(f"outputs differ for {' '.join(c)}")
        g.append(dg)
        r.append(dr)
    mg, mr = statistics.median(g), statistics.median(r)
    print(f"| `{' '.join(c)}` | {mg:.1f} | {mr:.1f} | {min(g):.1f} | {min(r):.1f} | {mg / mr:.2f} | "
          f"{mem[' '.join(c)][0]:.0f} | {mem[' '.join(c)][1]:.0f} |", flush=True)
