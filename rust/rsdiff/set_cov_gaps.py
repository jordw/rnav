#!/usr/bin/env python3
"""Prints structedit's uncovered blocks from a Go coverage text profile
(go tool covdata textfmt): file:line.col-line.col statements, with the
source of each block's first line. Used to steer set_diff.py's inputs."""
import sys, os
prof, srcdir = sys.argv[1], sys.argv[2]
seen = {}
for l in open(prof):
    if l.startswith("mode"):
        continue
    loc, n, c = l.rsplit(" ", 2)
    key = loc
    seen[key] = max(seen.get(key, 0), int(c))
gaps = sorted((k for k, c in seen.items() if c == 0), key=lambda k: (k.split(":")[0], int(k.split(":")[1].split(".")[0])))
for k in gaps:
    f, span = k.split(":")
    line = int(span.split(".")[0])
    src = open(os.path.join(srcdir, os.path.basename(f))).read().split("\n")[line - 1].strip()
    print(f"{os.path.basename(f)}:{span}  {src}")
print(f"{len(gaps)} uncovered blocks", file=sys.stderr)
