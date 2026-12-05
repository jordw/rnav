#!/usr/bin/env python3
"""Benchmark `files`, Go rnav vs the Rust rnav with `files` switched on natively
(RNAV_RS_NATIVE=files; rust/SPIKE-files.md). Since the writer step the Rust
binary writes the index itself (rust/SPIKE-writer.md): its cold, tick and edit
numbers are its own build, tick and patch.

    python3 rust/bench_files.py <corpus> <rounds> <go-bin> <rs-bin> <oracle-dir> -- <query args>...

Queries are separated by `;;` in the argv tail. Per query and binary it times:
  cold      fresh RNAV_HOME: full index build + query (1 run per round)
  warm      index built, walk stamp just touched: Staleness fast path
  warm+tick index built, walk stamp aged past the 3 s TTL: stat-walk tick
  warm+edit as warm+tick, after rewriting one .go file (zz_bench_edit.go, created
            at the corpus root): the tick patches it (or, at >= 32 MiB of
            index, defers it to the dirty tracker)
Rounds interleave Go and Rust. Prints median / min wall ms and peak RSS.
Rust runs twice per mode: with the symbol sidecar (RNAV_RS_ORACLE, what the
harness diffs) and without (annotations dropped; no symbol work at all).
"""
import os, resource, shutil, statistics, subprocess, sys, tempfile, time

corpus, rounds, gobin, rsbin, oracle = sys.argv[1:6]
rounds = int(rounds)
tail = sys.argv[sys.argv.index("--") + 1:]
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
rsenv = {"RNAV_RS_NATIVE": "files", "RNAV_GO": os.path.abspath(gobin)}
variants = [("go", gobin, {}), ("rs+oracle", rsbin, dict(rsenv, RNAV_RS_ORACLE=oracle)), ("rs", rsbin, rsenv)]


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
        home = os.path.join(tmp, name.replace("+", "_") + "-warmhome")
        shutil.rmtree(home, ignore_errors=True)
        run(b, q, env, home)  # build the warm index once
    for r in range(rounds):
        for name, b, env in variants:
            if q is queries[0]:  # cold is dominated by the index build: time it once per corpus
                cold = os.path.join(tmp, "cold")
                shutil.rmtree(cold, ignore_errors=True)
                res.setdefault((key, name, "cold"), []).append(run(b, q, env, cold))
            home = os.path.join(tmp, name.replace("+", "_") + "-warmhome")
            stamps(home, 0)
            res.setdefault((key, name, "warm"), []).append(run(b, q, env, home))
            stamps(home, 10)
            res.setdefault((key, name, "warm+tick"), []).append(run(b, q, env, home))
            edit()
            stamps(home, 10)
            res.setdefault((key, name, "warm+edit"), []).append(run(b, q, env, home))

print(f"corpus={corpus} rounds={rounds}")
print(f"{'query':45} {'mode':10} {'go ms':>9} {'rs+orc ms':>10} {'rs ms':>9} {'go/rs+orc':>9} {'go/rs':>7}  rss go/rs MB")
for q in queries:
    key = " ".join(q)
    for mode in ("cold", "warm", "warm+tick", "warm+edit"):
        if (key, "go", mode) not in res:
            continue
        g = [x[0] for x in res[(key, "go", mode)]]
        ro = [x[0] for x in res[(key, "rs+oracle", mode)]]
        r = [x[0] for x in res[(key, "rs", mode)]]
        gm, rom, rm = statistics.median(g), statistics.median(ro), statistics.median(r)
        grss = max(x[1] for x in res[(key, "go", mode)])
        rrss = max(x[1] for x in res[(key, "rs", mode)])
        print(f"{key[:45]:45} {mode:10} {gm:9.1f} {rom:10.1f} {rm:9.1f} {gm/rom:9.2f} {gm/rm:7.2f}  {grss}/{rrss}"
              f"   (min {min(g):.0f}/{min(ro):.0f}/{min(r):.0f})")
shutil.rmtree(tmp, ignore_errors=True)
os.remove(edit_path)
