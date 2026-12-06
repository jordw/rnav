#!/usr/bin/env python3
# go-only-begin
"""Core-level differential: the Go and Rust code leanto generated from
spec/RnavCore, on the same random cases (splice with closeGap, CheckMask,
Accepted, fingerprint Preimage). Inputs follow FuzzTransactionSplice
(internal/edit/transaction_fuzz_test.go): pieces of "", "x", "\\n", "\\r\\n",
"é"…, many insertions at one offset, CRLF files, blank-line runs for the
close-gap rule.

  core_diff.py <go coredump> <rust coredump> [-n N] [--seed S]

Golden modes (rust/golden/README.md; RS_GOLDEN=record|check): the cases
themselves and the oracle's output are one record of
rust/golden/editcore/common/core.txt ("core n=<N> seed=<S>"). record runs one
side (RS_GOLDEN_FROM=go, the default: the Go coredump; rust: the Rust one);
check reads the cases back from the golden (not from Python's random) and
runs the Rust coredump alone (the Go path may be anything).
"""
# go-only-else
# """Core-level golden check: the code leanto generated from spec/RnavCore
# (the coredump binary) on random cases (splice with closeGap, CheckMask,
# Accepted, fingerprint Preimage): pieces of "", "x", "\\n", "\\r\\n", "é"…,
# many insertions at one offset, CRLF files, blank-line runs for the close-gap
# rule.
#
#   core_diff.py <coredump> [-n N] [--seed S]
#
# Modes (rust/golden/README.md; RS_GOLDEN=check, the default, or record): the
# cases themselves and the coredump's output are one record of
# rust/golden/editcore/common/core.txt ("core n=<N> seed=<S>"). record
# generates the cases and stores them with the output; check reads the cases
# back from the golden (not from Python's random) and compares the output.
# """
# go-only-end
import os, random, subprocess, sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..", "golden"))
import golden  # noqa: E402

GOLDEN = "editcore/common/core.txt"

PIECES = [b"", b"x", b"YY", b"\n", b"z\n", b"\r\n", b"q\r\nr", "é".encode(), b"\n\n", b"\r\n\r\n"]


def hx(b):
    return b.hex() if b else "-"


def gen(rng):
    k = rng.random()
    if k < 0.7:
        units = [b"a", b"bb", b"\n", b"\r\n", b"\n\n", b"\r", b"line\n", b"x\r\n", "é".encode()]
        data = b"".join(rng.choice(units) for _ in range(rng.randint(0, 30)))
        n = len(data)
        es = []
        for _ in range(rng.randint(0, 8)):
            s = rng.randint(0, n + (1 if rng.random() < 0.05 else 0))
            ln = 0 if rng.random() < 0.3 else rng.randint(0, max(0, n - s) + (1 if rng.random() < 0.05 else 0))
            if rng.random() < 0.4 and n:
                # snap to whole lines, the close-gap case
                ls = data.rfind(b"\n", 0, s) + 1
                le = data.find(b"\n", s)
                s, ln = ls, (le + 1 - ls) if le >= 0 else n - ls
            repl = rng.choice(PIECES) + rng.choice(PIECES)
            cg = rng.random() < 0.4
            if cg and rng.random() < 0.7:
                repl = b""
            es.append(f"{s} {s + ln} {hx(repl)} {1 if cg else 0}")
        return f"S {hx(data)} {len(es)} " + " ".join(es)
    if k < 0.85:
        m = bytes(rng.choice(b"01?01?x") for _ in range(rng.randint(0, 8)))
        cl = [rng.choice(["code", "comment", "string", "code"]) for _ in range(rng.randint(0, 8))]
        return f"M {hx(m)} {','.join(cl) if cl else '-'} {rng.randint(0, 10)}"
    hs = []
    for _ in range(rng.randint(0, 4)):
        hs.append(f"{hx(rng.choice([b'a.go', b'', b'x/y', b'\x00']))} {rng.randint(0, 10**12)} {rng.randint(0, 99)} {hx(rng.choice(PIECES))}")
    return f"F {len(hs)} " + " ".join(hs)


def main():
    # go-only-begin
    go, rs = sys.argv[1], sys.argv[2]
    # go-only-else
    # rs = sys.argv[1]
    # go-only-end
    n = int(sys.argv[sys.argv.index("-n") + 1]) if "-n" in sys.argv else 200000
    seed = int(sys.argv[sys.argv.index("--seed") + 1]) if "--seed" in sys.argv else 1
    gm = golden.mode()
    title = f"core n={n} seed={seed}"
    if gm == "check":
        recs = golden.load(GOLDEN)
        if recs is None:
            sys.exit(f"core_diff: no golden {golden.path(GOLDEN)} (record it: RS_GOLDEN=record)")
        rec = dict(recs).get(title.encode())
        if rec is None:
            sys.exit(f"core_diff: no record [{title}] in {GOLDEN} (re-record at this -n/--seed)")
        rec = dict(rec)
        cases = rec[b"cases"].decode()
        a = rec[b"out"].split(b"\n")
    else:
        rng = random.Random(seed)
        cases = "\n".join(gen(rng) for _ in range(n)) + "\n"
    if gm == "record":
        # go-only-begin
        side = os.environ.get("RS_GOLDEN_FROM", "") or "go"
        if side not in ("go", "rust"):
            sys.exit(f"RS_GOLDEN_FROM={side!r}: want go or rust")
        out = subprocess.run([go if side == "go" else rs], input=cases.encode(), capture_output=True, check=True).stdout
        golden.store(GOLDEN, [(title.encode(), [(b"cases", cases.encode()), (b"out", out)])])
        print(f"cases={n} recorded {GOLDEN} [{title}] from {side}")
        # go-only-else
        # out = subprocess.run([rs], input=cases.encode(), capture_output=True, check=True).stdout
        # golden.store(GOLDEN, [(title.encode(), [(b"cases", cases.encode()), (b"out", out)])])
        # print(f"cases={n} recorded {GOLDEN} [{title}]")
        # go-only-end
        return
    # go-only-begin
    if gm is None:
        a = subprocess.run([go], input=cases.encode(), capture_output=True, check=True).stdout.split(b"\n")
    # go-only-end
    b = subprocess.run([rs], input=cases.encode(), capture_output=True, check=True).stdout.split(b"\n")
    lines = cases.split("\n")
    bad = [(lines[i], x, y) for i, (x, y) in enumerate(zip(a, b)) if x != y]
    kinds = {}
    for l in lines[:-1]:
        kinds[l[0]] = kinds.get(l[0], 0) + 1
    oks = sum(1 for x in a if x.startswith(b"OK"))
    print(f"cases={n} kinds={kinds} splice_ok={oks} diffs={len(bad)} lens={len(a)}/{len(b)}")
    for c in bad[:5]:
        print(c)
    sys.exit(1 if bad or len(a) != len(b) else 0)


if __name__ == "__main__":
    main()
