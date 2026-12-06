#!/usr/bin/env python3
"""Go vs Rust timings of the edit commands (rust/SPIKE-step4-edit.md).

  python3 rust/bench_edit.py <git corpus> <rounds> <rnav-go> <rust rnav>

Wall clock per command, median (min) of <rounds>, Go and Rust alternating on
one warm tree. Commits toggle (A->B, then B->A) so every round edits; each
binary gets its own RNAV_HOME. The corpus is edited and restored: use a
scratch clone. Prints a markdown table.
"""
import os, statistics, subprocess, sys, time

corpus, rounds, go, rs = os.path.abspath(sys.argv[1]), int(sys.argv[2]), sys.argv[3], sys.argv[4]
go, rs = os.path.abspath(go), os.path.abspath(rs)
env = dict(os.environ, RNAV_VERIFY_CMD="")
env.pop("RNAV_RS_NATIVE", None)
envs = {"go": dict(env, RNAV_HOME="/tmp/bench-edit-home-go"),
        "rs": dict(env, RNAV_HOME="/tmp/bench-edit-home-rs", RNAV_GO=go, RNAV_RS_NATIVE="plan,commit")}
bins = {"go": go, "rs": rs}


def sh(args, stdin=None, side="go"):
    t = time.perf_counter()
    p = subprocess.run([bins[side]] + args, cwd=corpus, input=stdin, capture_output=True,
                       env=dict(envs[side], PWD=corpus))
    return time.perf_counter() - t, p


def biggest_go_symbol():
    best = None
    for dp, dn, fn in os.walk(os.path.join(corpus, "pkg")):
        for f in fn:
            if f.endswith(".go") and not f.endswith("_test.go"):
                p = os.path.join(dp, f)
                n = os.path.getsize(p)
                if best is None or n > best[0]:
                    best = (n, p)
    rel = os.path.relpath(best[1], corpus)
    for line in open(best[1], encoding="utf-8", errors="replace"):
        if line.startswith("func ") and "(" in line:
            name = line[5:].split("(")[0].strip()
            if name.isidentifier():
                return rel, name
    return rel, None


rel, sym = biggest_go_symbol()
blocks = "".join("<<<<<<< old\n%s\n=======\n%s\n>>>>>>> new\n" % (a, b)
                 for a, b in (("func ", "func  "), ("return nil", "return  nil"), ("if err != nil", "if  err != nil")))
# (name, args, stdin, undo args or a callable, or None for plan rows)
CASES = [
    ("plan replace --old ZZZ_NOPE (walk + read every file)", ["plan", "replace", "--old", "ZZZ_NOPE_X", "--new", "y"], None, None),
    ("plan replace --old kubernetes --all (many hunks)", ["plan", "replace", "--old", "kubernetes", "--new", "kubernetez", "--all"], None, None),
    ("plan replace, 3 blocks --all --in pkg/kubelet (whole-file diffs)", ["plan", "replace", "--in", "pkg/kubelet", "--all"], blocks.encode(), None),
    ("commit replace --in <biggest .go>:<func> --old/--new", ["commit", "replace", "--in", f"{rel}:{sym}", "--old", "func " + sym, "--new", "func  " + sym], None,
     ["commit", "replace", "--in", rel, "--old", "func  " + sym, "--new", "func " + sym]),
    ("commit insert --after <biggest .go>:<func>", ["commit", "insert", "--after", f"{rel}:{sym}", "--content", "// bench"], None,
     ["commit", "replace", "--in", rel, "--old", "\n// bench\n", "--new", ""]),
    ("commit replace --in pkg/kubelet --all (walk + ~100 files written)", ["commit", "replace", "--in", "pkg/kubelet", "--old", "context.Context", "--new", "context.Kontext", "--all"], None,
     ["commit", "replace", "--in", "pkg/kubelet", "--old", "context.Kontext", "--new", "context.Context", "--all"]),
    ("commit create (atomic write)", ["commit", "create", "bench/x.txt", "--content", "hello\n"], None,
     lambda: os.remove(os.path.join(corpus, "bench", "x.txt"))),
]

print(f"corpus {corpus}, {rounds} rounds, biggest file {rel} ({sym})\n")
print("| case | Go ms | Rust ms | Go/Rust |")
print("|---|---:|---:|---:|")
for name, args, stdin, undo in CASES:
    t = {"go": [], "rs": []}
    for r in range(rounds * 2):
        side = "go" if r % 2 == 0 else "rs"
        dt, p = sh(args, stdin, side)
        if p.returncode not in (0, 1):
            print(f"  {side} {args}: exit {p.returncode}: {p.stderr[-300:]!r}", file=sys.stderr)
        t[side].append(dt * 1000)
        if callable(undo):
            undo()
        elif undo:
            sh(undo, None, side)
    g, s = statistics.median(t["go"]), statistics.median(t["rs"])
    print(f"| {name} | {g:.0f} ({min(t['go']):.0f}) | {s:.0f} ({min(t['rs']):.0f}) | {g / s:.2f}x |", flush=True)
subprocess.run(["git", "checkout", "-q", "--", "."], cwd=corpus)
subprocess.run(["git", "clean", "-qfd", "bench"], cwd=corpus)
