#!/usr/bin/env python3
"""treegold.py: a golden for an output tree, one record per file (title: its
path relative to the tree, '/'-separated; field `o`: its bytes). Used for
# go-only-begin
step 3b's annotations (tools/rsoracle and `rnav __symdump` write one
<file>.o per annotated input; rust/golden/README.md).
# go-only-else
# step 3b's annotations (`rnav __symdump` writes one <file>.o per annotated
# input; rust/golden/README.md).
# go-only-end

    treegold.py record <transcript> <tree>
    treegold.py check  <transcript> <tree>

check names the differing, missing and extra files, prints
`files=<n> differing=<m>` and exits 1 on any difference.
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import golden  # noqa: E402


def walk(tree):
    root = os.fsencode(tree)
    out = []
    for d, dirs, files in os.walk(root):
        dirs.sort()
        for f in files:
            p = os.path.join(d, f)
            out.append((os.path.relpath(p, root).replace(b"\\", b"/"), p))
    return sorted(out)


def main(argv):
    if len(argv) != 3 or argv[0] not in ("record", "check"):
        print(__doc__)
        return 2
    cmd, rel, tree = argv
    t = golden.Transcript(rel, cmd)
    files = walk(tree)
    shown = 0
    for name, p in files:
        with open(p, "rb") as f:
            data = f.read()
        ok = t.record_or_check(name, [("o", data)], quiet=shown >= 5)
        if not ok:
            shown += 1
    n = t.save()
    if cmd == "record":
        print(f"files={len(files)} differing=0 recorded={rel}")
        return 0
    print(f"files={len(files)} differing={n} golden={rel}")
    return 1 if n else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
