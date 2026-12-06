#!/usr/bin/env python3
"""batch.py: record or check a whole transcript a shell harness wrote raw.

    batch.py <transcript> <raw-file> [--sub <literal>=<placeholder> ...] [--norm <field>,...]

A shell loop that runs hundreds of commands cannot afford a Python start per
command, so it appends its records, unnormalised, to <raw-file> in the
transcript encoding (golden.py's docstring; `raw_record` in scripts/rsdiff
writes it with printf and cat). This script then normalises the named fields
(default stdout,stderr) with golden.norm and the --sub pairs, and, by
RS_GOLDEN, writes the golden (record) or compares record by record (check:
prints each difference, a missing and an unused record; exit 1 if any).
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import golden  # noqa: E402


def main(argv):
    if len(argv) < 2:
        sys.exit(__doc__)
    rel, raw = argv[0], argv[1]
    subs, fields = [], {b"stdout", b"stderr"}
    i = 2
    while i < len(argv):
        if argv[i] == "--sub":
            lit, _, ph = argv[i + 1].rpartition("=")
            subs.append((os.fsencode(lit), ph.encode()))
            i += 2
        elif argv[i] == "--norm":
            fields = {f.encode() for f in argv[i + 1].split(",") if f}
            i += 2
        else:
            sys.exit(f"batch.py: unknown argument {argv[i]!r}")
    m = golden.mode()
    if m is None:
        sys.exit("batch.py: RS_GOLDEN is not set (record or check)")
    with open(raw, "rb") as f:
        recs = golden._dec(f.read(), raw)
    t = golden.Transcript(rel, m)
    for title, fl in recs:
        fl = [(k, golden.norm(v, subs) if k in fields else v) for k, v in fl]
        t.record_or_check(golden.norm(title, subs), fl)
    n = t.save()
    if m == "check":
        print(f"golden {rel}: {t.checked} records checked, {n} failed")
    else:
        print(f"golden {rel}: {len(recs)} records recorded")
    return 1 if n else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
