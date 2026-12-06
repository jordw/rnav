#!/usr/bin/env python3
"""dumpgold.py: goldens for the JSON-lines dumps of symdump and classifydump
(rust/crates/parsers/diff.sh, rust/crates/refs/diff.sh; rust/golden/README.md).

Every dump line starts with {"f":"<path>", the input file it describes. The
fixture corpora write the same bytes under many extensions, and the dumps of
one input are the same for every extension of one language, so lines are
stored grouped by "<label> <ext>" (the path made relative to a labelled root,
its extension dropped: "<stem>\\t<rest of the line>"), and a group equal to an
earlier one is stored once, as a `same` reference. No scratch path survives.

    dumpgold.py record <transcript> <dump> <root>=<label> ...
    dumpgold.py check  <transcript> <dump> <root>=<label> ...

<transcript> is relative to rust/golden. check compares every group (as
content: a `same` reference is resolved), names the differing files and
prints `files=<n> differing=<m>`; exits 1 on any difference.
"""
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import golden  # noqa: E402

NOEXT = "(none)"


def groups(dump, roots):
    """{(label, ext): [b"stem\\trest", ...]} in input order, and the file count."""
    dec = json.JSONDecoder()
    out, files, last = {}, 0, None
    roots = sorted(roots, key=lambda r: -len(r[0]))
    with open(dump, "rb") as f:
        for raw in f:
            raw = raw.rstrip(b"\n")
            if not raw:
                continue
            if not raw.startswith(b'{"f":'):
                sys.exit(f"dumpgold: not a dump line: {raw[:200]!r}")
            text = raw.decode("utf-8", "surrogateescape")
            p, end = dec.raw_decode(text, 5)
            rest = text[end:].encode("utf-8", "surrogateescape")
            pn = p.replace("\\", "/")
            for r, label in roots:
                if pn.startswith(r + "/"):
                    rel = pn[len(r) + 1:]
                    break
            else:
                sys.exit(f"dumpgold: {p!r} is under no root of {[r for r, _ in roots]}")
            d, b = os.path.split(rel)
            stem, ext = os.path.splitext(b)
            if b.startswith(".") and not ext:
                stem = b
            stem = os.path.join(d, stem).replace("\\", "/") if d else stem
            key = (label, ext or NOEXT)
            if (key, stem) != last:
                files += 1
                last = (key, stem)
            out.setdefault(key, []).append(stem.encode("utf-8", "surrogateescape") + b"\t" + rest)
    return out, files


def title(key):
    return f"{key[0]} {key[1]}"


def by_stem(lines):
    d = {}
    for ln in lines:
        s, _, rest = ln.partition(b"\t")
        d.setdefault(s, []).append(rest)
    return d


def main(argv):
    if len(argv) < 4 or argv[0] not in ("record", "check"):
        print(__doc__)
        return 2
    cmd, rel, dump = argv[0], argv[1], argv[2]
    roots = []
    for a in argv[3:]:
        r, _, label = a.rpartition("=")
        roots.append((os.path.abspath(r).replace("\\", "/") if not os.path.isabs(r) else r.replace("\\", "/"), label))
    g, files = groups(dump, roots)
    keys = sorted(g)
    if cmd == "record":
        recs, first = [], {}
        for k in keys:
            blob = b"\n".join(g[k]) + b"\n"
            h = golden.sha256(blob)
            if h in first:
                recs.append((title(k).encode(), [(b"same", first[h].encode())]))
            else:
                first[h] = title(k)
                recs.append((title(k).encode(), [(b"lines", b"%d" % len(g[k])), (b"dump", blob)]))
        golden.store(rel, recs)
        print(f"files={files} differing=0 groups={len(keys)} distinct={len(first)} recorded={rel}")
        return 0
    recs = golden.load(rel)
    if recs is None:
        sys.exit(f"dumpgold: no golden {golden.path(rel)} (record it: RS_GOLDEN=record)")
    want = {}
    for t, fields in recs:
        f = dict(fields)
        want[t.decode()] = f[b"dump"] if b"dump" in f else want[f[b"same"].decode()]
    bad, shown = set(), 0
    for k in keys:
        t = title(k)
        got = b"\n".join(g[k]) + b"\n"
        w = want.pop(t, None)
        if w is None:
            print(f"GOLDEN MISSING group [{t}] in {rel}")
            bad.add((t, "*"))
            continue
        if w == got:
            continue
        ws, gs = by_stem(w.rstrip(b"\n").split(b"\n")), by_stem(got.rstrip(b"\n").split(b"\n"))
        for s in sorted(set(ws) | set(gs)):
            if ws.get(s) != gs.get(s):
                bad.add((t, s))
                if shown < 5:
                    shown += 1
                    print(f"GOLDEN DIFF [{t}] {s.decode('utf-8', 'replace')}")
                    print("  golden:", b"\n          ".join(ws.get(s, [b"<absent>"]))[:600].decode("utf-8", "replace"))
                    print("  now:   ", b"\n          ".join(gs.get(s, [b"<absent>"]))[:600].decode("utf-8", "replace"))
    for t in sorted(want):
        print(f"GOLDEN UNUSED group [{t}] in {rel}")
        bad.add((t, "*"))
    print(f"files={files} differing={len(bad)} golden={rel}")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
