#!/bin/sh
# Go vs Rust on large batch replaces (rust/SPIKE-editcore.md, "Benchmark").
#   bench.sh <go rnav> <rust rnav-replace> <k8s clone> <scratch dir> [runs]
# Builds <scratch>/k8s-txt: the kubernetes tree with every file renamed to
# *.txt (no language parser applies, so both binaries print the same report),
# .gitignore files kept. Each timed run starts from a fresh copy (not timed).
set -eu
GO=$1 RS=$2 K8S=$3 S=$4 RUNS=${5:-7}
T=$S/k8s-txt
if [ ! -d "$T" ]; then
  mkdir -p "$T/.git"
  (cd "$K8S" && find . -path ./.git -prune -o -type f -print) | while IFS= read -r f; do
    case "$(basename "$f")" in .gitignore) d="$T/$f" ;; *) d="$T/$f.txt" ;; esac
    mkdir -p "$(dirname "$d")" && cp "$K8S/$f" "$d"
  done
fi
W=$S/k8s-work
fresh() { rm -rf "$W"; cp -a "$T" "$W"; sync; }
# A file in the tree with many lines, for the one-file cases.
BIG=pkg/apis/core/types.go.txt
python3 - "$T/$BIG" > "$S/blocks-1file" <<'PY'
import sys, random
lines = [l for l in open(sys.argv[1], encoding="utf-8", errors="surrogateescape").read().split("\n") if len(l.strip()) > 25]
seen, out = set(), []
data = open(sys.argv[1], encoding="utf-8", errors="surrogateescape").read()
for l in lines:
    if data.count(l) == 1 and l not in seen and len(out) < 200:
        seen.add(l); out.append(f"<<<<<<< old\n{l}\n=======\n{l} // edited\n>>>>>>> new\n")
sys.stdout.write("".join(out))
PY
printf '<<<<<<< old\nkubernetes\n=======\nkubernetez\n>>>>>>> new\n<<<<<<< old\ncontext.Context\n=======\ncontext.Ctx\n>>>>>>> new\n<<<<<<< old\nfunc (\n=======\nfunc  (\n>>>>>>> new\n' > "$S/blocks-repo"
tm() { # label, then the command; prints median and min of $RUNS runs (ms)
  label=$1; shift
  python3 - "$label" "$RUNS" "$@" <<'PY'
import subprocess, sys, time, os, statistics
label, runs, cmd = sys.argv[1], int(sys.argv[2]), sys.argv[3:]
ts = []
for i in range(runs):
    if os.environ.get("FRESH"):
        subprocess.run(["sh", "-c", os.environ["FRESH"]], check=True)
    stdin = open(os.environ["STDIN"], "rb") if os.environ.get("STDIN") else subprocess.DEVNULL
    t = time.perf_counter()
    p = subprocess.run(cmd, cwd=os.environ["W"], stdin=stdin, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
    ts.append((time.perf_counter() - t) * 1000)
    if p.returncode != 0:
        print(label, "exit", p.returncode, p.stderr[-300:]); break
print(f"{label:46s} median {statistics.median(ts):8.1f} ms  min {min(ts):8.1f} ms  (n={len(ts)})")
PY
}
export W
fresh
for b in "$GO" "$RS"; do
  n=$(basename "$b")
  STDIN=$S/blocks-repo tm "$n plan: 3 blocks --all, whole k8s" "$b" plan replace --all
  STDIN= tm "$n plan --old/--new --all, whole k8s" "$b" plan replace --old kubernetes --new kubernetez --all
  STDIN=$S/blocks-1file tm "$n plan: 200 blocks, one 6k-line file" "$b" plan replace --in $BIG
  FRESH="rm -rf $W && cp -a $T $W" STDIN=$S/blocks-repo tm "$n commit: 3 blocks --all, whole k8s" "$b" commit replace --all
  FRESH="rm -rf $W && cp -a $T $W" STDIN= tm "$n commit --old/--new --all, one file" "$b" commit replace --in $BIG --old '	' --new '    ' --all
  FRESH="rm -rf $W && cp -a $T $W" STDIN=$S/blocks-1file tm "$n commit: 200 blocks, one file" "$b" commit replace --in $BIG
done
