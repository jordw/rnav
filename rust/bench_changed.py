#!/usr/bin/env python3
"""bench_changed.py <repo> <rounds> <rnav-go> <rust rnav> -- <args> ;; <args> ...

Wall time of `rnav <args>` (changed or verify), Go vs Rust natively
(RNAV_RS_NATIVE=<first arg>), interleaved, median of <rounds> runs, outputs
compared on every run. Both are dominated by git (changed) or by the check
(verify); this measures what rnav adds around them."""
import os
import shlex
import statistics
import subprocess
import sys
import time


def main():
    if "--" not in sys.argv:
        sys.exit(__doc__)
    i = sys.argv.index("--")
    repo, rounds = sys.argv[1], int(sys.argv[2])
    go, rs = os.path.abspath(sys.argv[3]), os.path.abspath(sys.argv[4])
    sets = [shlex.split(s) for s in " ".join(sys.argv[i + 1:]).split(";;") if s.strip()]
    base = {k: v for k, v in os.environ.items() if not k.startswith("RNAV_") or k == "RNAV_VERIFY_CMD"}
    print("| command | Go ms | Rust ms | Go/Rust |")
    print("|---|---:|---:|---:|")
    for args in sets:
        tg, tr = [], []
        for _ in range(rounds):
            for which in ("go", "rs"):
                env = dict(base)
                b = go
                if which == "rs":
                    env.update(RNAV_RS_NATIVE=args[0], RNAV_GO=go)
                    b = rs
                t0 = time.perf_counter()
                p = subprocess.run([b, *args], cwd=repo, env=env, capture_output=True)
                dt = (time.perf_counter() - t0) * 1000
                (tg if which == "go" else tr).append((dt, p.stdout, p.stderr, p.returncode))
        if any(g[1:] != r[1:] for g, r in zip(tg, tr)):
            print("OUTPUT DIFFERS: %s" % " ".join(args))
        mg = statistics.median(t[0] for t in tg)
        mr = statistics.median(t[0] for t in tr)
        print("| `%s` | %.1f | %.1f | %.2f |" % (" ".join(args), mg, mr, mg / mr))


if __name__ == "__main__":
    main()
