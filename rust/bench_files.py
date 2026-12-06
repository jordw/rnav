#!/usr/bin/env python3
"""Benchmark `files`: the Go rnav against one or more Rust rnav builds with
`files` switched on natively (RNAV_RS_NATIVE=files). The Rust binary writes
the index itself (rust/SPIKE-writer.md), so its cold, tick and edit numbers
are its own build, tick and patch.

    python3 rust/bench_files.py <corpus> <rounds> go=<go-bin> <name>=<rs-bin>... \\
        [--modes warm,warm+tick] -- <query args>... [';;' <query args>...]

The first binary is the baseline (its name must start with "go" to run it
without RNAV_RS_NATIVE). Per query and binary it times, in the --modes given
(default: all four):
  cold      fresh RNAV_HOME: full index build + query (1 run per round, first
            query only)
  warm      index built, walk stamp just touched: Staleness fast path
  warm+tick index built, walk stamp aged past the 3 s TTL: stat-walk tick
  warm+edit as warm+tick, after rewriting one .go file (zz_bench_edit.go, created
            at the corpus root): the tick patches it (or, at >= 32 MiB of
            index, defers it to the dirty tracker)
Rounds interleave the binaries. Prints median / min wall ms and peak RSS.
"""
import os, shutil, statistics, subprocess, sys, tempfile, time

argv = sys.argv[1:]
tail = argv[argv.index("--") + 1:]
head = argv[:argv.index("--")]
corpus, rounds = head[0], int(head[1])
modes = ["cold", "warm", "warm+tick", "warm+edit"]
bins = []
i = 2
while i < len(head):
    if head[i] == "--modes":
        modes = head[i + 1].split(",")
        i += 2
        continue
    name, path = head[i].split("=", 1)
    bins.append((name, os.path.abspath(path)))
    i += 1
gobin = next(p for n, p in bins if n.startswith("go"))
queries, cur = [], []
for a in tail:
    if a == ";;":
        queries.append(cur); cur = []
    else:
        cur.append(a)
if cur:
    queries.append(cur)

tmp = tempfile.mkdtemp(prefix="benchfiles-")
edit_path = os.path.join(corpus, "zz_bench_edit.go")
edits = [0]


def edit():
    edits[0] += 1
    with open(edit_path, "w") as f:
        f.write("package zz\n\nfunc ZzBench%d() {}\n" % edits[0])


edit()
variants = [(n, p, {} if n.startswith("go") else {"RNAV_RS_NATIVE": "files", "RNAV_GO": gobin}) for n, p in bins]


def run(binary, args, env_extra, home):
    env = dict(os.environ, RNAV_HOME=home, **env_extra)
    t0 = time.perf_counter()
    p = subprocess.Popen([binary] + args, cwd=corpus, env=env,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    _, _, ru = os.wait4(p.pid, 0)
    dt = (time.perf_counter() - t0) * 1000
    p.returncode = 0
    return dt, ru.ru_maxrss // 1024


def stamps(home, age):
    for root, _, files in os.walk(home):
        for f in files:
            if f == ".walk.stamp":
                p = os.path.join(root, f)
                t = time.time() - age
                os.utime(p, (t, t))


res = {}
for q in queries:
    key = " ".join(q)
    for name, b, env in variants:
        home = os.path.join(tmp, name + "-warmhome")
        shutil.rmtree(home, ignore_errors=True)
        # Build the warm index once (a glob alone never builds one, and in a
        # real session it exists: the walk cache lives in it), then let any
        # per-repo cache settle.
        run(b, ["files", "zz_bench_warmup"], env, home)
        run(b, q, env, home)
    for r in range(rounds):
        for name, b, env in variants:
            if q is queries[0] and "cold" in modes:  # cold is the index build: once per corpus
                cold = os.path.join(tmp, "cold")
                shutil.rmtree(cold, ignore_errors=True)
                res.setdefault((key, name, "cold"), []).append(run(b, q, env, cold))
            home = os.path.join(tmp, name + "-warmhome")
            if "warm" in modes:
                stamps(home, 0)
                res.setdefault((key, name, "warm"), []).append(run(b, q, env, home))
            if "warm+tick" in modes:
                stamps(home, 10)
                res.setdefault((key, name, "warm+tick"), []).append(run(b, q, env, home))
            if "warm+edit" in modes:
                edit()
                stamps(home, 10)
                res.setdefault((key, name, "warm+edit"), []).append(run(b, q, env, home))

names = [n for n, _ in bins]
base = names[0]
print(f"corpus={corpus} rounds={rounds}")
print(f"{'query':44} {'mode':10}" + "".join(f" {n + ' ms':>11}" for n in names)
      + "".join(f" {base + '/' + n:>13}" for n in names[1:]) + "  rss MB   (min ms)")
for q in queries:
    key = " ".join(q)
    for mode in modes:
        if (key, base, mode) not in res:
            continue
        med = {n: statistics.median([x[0] for x in res[(key, n, mode)]]) for n in names}
        mins = {n: min(x[0] for x in res[(key, n, mode)]) for n in names}
        rss = "/".join(str(max(x[1] for x in res[(key, n, mode)])) for n in names)
        print(f"{key[:44]:44} {mode:10}" + "".join(f" {med[n]:11.1f}" for n in names)
              + "".join(f" {med[base] / med[n]:13.2f}" for n in names[1:])
              + f"  {rss}   ({'/'.join(f'{mins[n]:.0f}' for n in names)})")
shutil.rmtree(tmp, ignore_errors=True)
os.remove(edit_path)
