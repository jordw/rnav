#!/usr/bin/env python3
"""Goldens: rnav's expected outputs, byte for byte (rust/golden/README.md).
# go-only-begin
Recorded from Go, so the Rust checks run without Go.

Every differential harness has three modes, picked by RS_GOLDEN (or the
harness's own --record/--check flag, which sets it):

  (unset)  diff    Go and Rust both run, compared to each other (the old way)
  record           Go runs; what it did is written under rust/golden/
  check            Rust runs alone; what it did must equal the golden, byte
                   for byte. No Go toolchain or binary is needed.
# go-only-else
# They are Go's outputs frozen at the cutover, re-recorded from rnav after an
# intentional behaviour change.
#
# Every harness has two modes, picked by RS_GOLDEN (or the harness's own
# --record/--check flag, which sets it):
#
#   check    (also unset) rnav runs; what it did must equal the golden, byte
#            for byte
#   record   rnav runs; what it did is written under rust/golden/
# go-only-end

A golden is a *transcript*: a text file of records, each a title line and
length-prefixed fields, so arbitrary bytes (non-UTF-8, CR, NUL) survive and
the file still reads and diffs as text:

    === <title>
    -- <field> <nbytes>
    <exactly nbytes raw bytes>
    -- <field> <nbytes>
    ...
    (a blank line ends the record)

Titles are unique within a transcript (put() refuses a duplicate). Field
order is preserved. A transcript larger than XZ_OVER bytes is written as
<name>.xz instead (lzma, preset 9, deterministic for the same input), and
read back transparently; the other one is removed, so exactly one of the two
exists.

Scratch paths are not stable: norm() replaces them by placeholders before a
value is stored or compared, in both modes (the same function both ways).

Python API (import from a harness: sys.path.insert(0, <repo>/rust/golden)):

    g = golden.Transcript("rsdiff/linux/common.txt")    # path under rust/golden
    g.put(title, [("exit", b"0"), ("stdout", out), ("stderr", err)])   # record
    g.check(title, [(...)])   # check: compare; prints a diff, counts a failure
    g.save()                  # record: write the file; check: report unused titles
# go-only-begin
    golden.mode()             # "record" | "check" | None
# go-only-else
    # golden.mode()             # "record" | "check" (unset: check)
# go-only-end

CLI, for the shell harnesses:

    golden.py put   <transcript> <title> <field>=@<file>|<field>=<text> ...
    golden.py check <transcript> <title> <field>=@<file>|<field>=<text> ...
    golden.py get   <transcript> <title> <field>        # raw bytes to stdout
    golden.py titles <transcript>
    golden.py dump  <transcript>                        # decompressed, to stdout
    golden.py os                                        # linux | darwin | windows

`put` from the shell appends to an open transcript kept in <transcript>.part
until `golden.py close <transcript>` writes it (so a crashed record run
leaves the old golden in place). `check` exits 1 on a difference and prints it.
"""
import difflib
import hashlib
import lzma
import os
import sys

ROOT = os.path.dirname(os.path.abspath(__file__))
# The harnesses call rnav's hidden `__` hooks (front.rs: on only with
# RNAV_HOOKS=1); a harness run on its own gets them too.
os.environ.setdefault("RNAV_HOOKS", "1")
XZ_OVER = 2 << 20


def mode():
    m = os.environ.get("RS_GOLDEN", "") or None  # go-only
    # go-only-begin
    if m not in (None, "record", "check"):
    # go-only-else
    # m = os.environ.get("RS_GOLDEN", "") or "check"
    # if m not in ("record", "check"):
    # go-only-end
        sys.exit(f"RS_GOLDEN={m!r}: want record or check")
    return m


def osname():
    if os.name == "nt" or sys.platform.startswith(("win", "cygwin", "msys")):
        return "windows"
    return "darwin" if sys.platform == "darwin" else "linux"


def path(rel):
    return rel if os.path.isabs(rel) else os.path.join(ROOT, rel)


def sha256(b):
    return hashlib.sha256(b).hexdigest().encode()


def norm(b, subs):
    """Replace each (literal bytes, placeholder bytes) in subs, longest
    literal first; each literal also in its backslash, forward-slash and
    (macOS) /private-prefixed spellings. Pass str or bytes."""
    out = b if isinstance(b, bytes) else b.encode("utf-8", "surrogateescape")
    pairs = []
    for lit, ph in subs:
        lit = lit if isinstance(lit, bytes) else os.fsencode(lit)
        ph = ph if isinstance(ph, bytes) else ph.encode()
        if not lit:
            continue
        for v in {lit, lit.replace(b"\\", b"/"), lit.replace(b"/", b"\\")}:
            pairs.append((v, ph))
            if v.startswith(b"/var/") or v.startswith(b"/tmp/"):
                pairs.append((b"/private" + v, ph))
    for lit, ph in sorted(pairs, key=lambda p: -len(p[0])):
        out = out.replace(lit, ph)
    return out


def _enc(records):
    buf = []
    for title, fields in records:
        buf.append(b"=== " + title + b"\n")
        for name, val in fields:
            buf.append(b"-- %s %d\n" % (name, len(val)))
            buf.append(val)
            buf.append(b"\n")
        buf.append(b"\n")
    return b"".join(buf)


def _dec(data, where):
    recs, i, n = [], 0, len(data)
    while i < n:
        j = data.index(b"\n", i)
        line = data[i:j]
        if not line.startswith(b"=== "):
            raise ValueError(f"{where}: bad record header at byte {i}: {line[:80]!r}")
        title, fields, i = line[4:], [], j + 1
        while i < n and data[i:i + 3] == b"-- ":
            j = data.index(b"\n", i)
            name, _, ln = data[i + 3:j].rpartition(b" ")
            ln = int(ln)
            val = data[j + 1:j + 1 + ln]
            fields.append((name, val))
            i = j + 1 + ln + 1
        if data[i:i + 1] != b"\n":
            raise ValueError(f"{where}: record {title!r} not ended by a blank line")
        i += 1
        recs.append((title, fields))
    return recs


def _b(x):
    if isinstance(x, bytes):
        return x
    if isinstance(x, int):
        return str(x).encode()
    return str(x).encode("utf-8", "surrogateescape")


def load(rel):
    p = path(rel)
    if os.path.exists(p + ".xz"):
        with open(p + ".xz", "rb") as f:
            return _dec(lzma.decompress(f.read()), p + ".xz")
    if os.path.exists(p):
        with open(p, "rb") as f:
            return _dec(f.read(), p)
    return None


def store(rel, records):
    p = path(rel)
    os.makedirs(os.path.dirname(p), exist_ok=True)
    data = _enc(records)
    for stale in (p, p + ".xz"):
        if os.path.exists(stale):
            os.remove(stale)
    if len(data) > XZ_OVER:
        with open(p + ".xz", "wb") as f:
            f.write(lzma.compress(data, format=lzma.FORMAT_XZ, check=lzma.CHECK_CRC64, preset=9))
    else:
        with open(p, "wb") as f:
            f.write(data)


def show_diff(title, name, want, got, lines=12, out=sys.stdout):
    out.write(f"GOLDEN DIFF [{title.decode('utf-8', 'replace')}] {name.decode()}"
              f" ({len(want)} bytes golden, {len(got)} now)\n")
    w = want.decode("utf-8", "replace").splitlines(keepends=True)
    g = got.decode("utf-8", "replace").splitlines(keepends=True)
    for k, ln in enumerate(difflib.unified_diff(w, g, "golden", "now", n=1)):
        if k >= lines + 2:
            out.write("    ...\n")
            break
        if k >= 2:
            out.write("    " + ln.rstrip("\n")[:240] + "\n")


class Transcript:
    """One golden file. In record mode put() collects records and save()
    writes them; in check mode check() compares against the loaded file."""

    def __init__(self, rel, m=None):
        self.rel, self.mode = rel, (m or mode())
        self.records, self.seen, self.fails, self.checked = [], set(), 0, 0
        self.golden = {}
        if self.mode == "check":
            recs = load(rel)
            if recs is None:
                sys.exit(f"golden: no golden {path(rel)} (record it: RS_GOLDEN=record, see rust/golden/README.md)")
            self.golden = {t: f for t, f in recs}
            self.order = [t for t, _ in recs]

    def put(self, title, fields):
        title = _b(title)
        if title in self.seen:
            raise ValueError(f"golden {self.rel}: duplicate title {title!r}")
        self.seen.add(title)
        self.records.append((title, [(_b(k), _b(v)) for k, v in fields]))

    def check(self, title, fields, quiet=False):
        """True when the fields equal the golden record."""
        title = _b(title)
        self.seen.add(title)
        self.checked += 1
        want = self.golden.get(title)
        got = [(_b(k), _b(v)) for k, v in fields]
        if want is None:
            self.fails += 1
            print(f"GOLDEN MISSING [{title.decode('utf-8', 'replace')}] in {self.rel}")
            return False
        if want == got:
            return True
        self.fails += 1
        if not quiet:
            wd, gd = dict(want), dict(got)
            for name in [k for k, _ in want] + [k for k, _ in got if k not in wd]:
                if wd.get(name) != gd.get(name):
                    show_diff(title, name, wd.get(name, b"<absent>"), gd.get(name, b"<absent>"))
        return False

    def record_or_check(self, title, fields, quiet=False):
        if self.mode == "record":
            self.put(title, fields)
            return True
        return self.check(title, fields, quiet)

    def save(self):
        """record: write. check: a golden record never checked is a failure
        (a case the harness no longer runs), counted and named."""
        if self.mode == "record":
            store(self.rel, self.records)
            return 0
        unused = [t for t in self.order if t not in self.seen]
        for t in unused[:10]:
            print(f"GOLDEN UNUSED [{t.decode('utf-8', 'replace')}] in {self.rel}")
        self.fails += len(unused)
        return self.fails


def _fields(args):
    out = []
    for a in args:
        k, _, v = a.partition("=")
        if v.startswith("@"):
            with open(v[1:], "rb") as f:
                v = f.read()
        out.append((k.encode(), v if isinstance(v, bytes) else os.fsencode(v)))
    return out


def main(argv):
    if not argv:
        print(__doc__)
        return 2
    cmd, rest = argv[0], argv[1:]
    if cmd == "os":
        print(osname())
        return 0
    if cmd == "put":
        rel, title = rest[0], os.fsencode(rest[1])
        part = path(rel) + ".part"
        os.makedirs(os.path.dirname(part), exist_ok=True)
        with open(part, "ab") as f:
            f.write(_enc([(title, _fields(rest[2:]))]))
        return 0
    if cmd == "close":
        part = path(rest[0]) + ".part"
        data = b""
        if os.path.exists(part):
            with open(part, "rb") as f:
                data = f.read()
            os.remove(part)
        recs = _dec(data, part)
        titles = [t for t, _ in recs]
        if len(set(titles)) != len(titles):
            dup = sorted({t for t in titles if titles.count(t) > 1})[:5]
            sys.exit(f"golden {rest[0]}: duplicate titles {dup}")
        store(rest[0], recs)
        return 0
    if cmd == "begin":  # drop a stale .part
        part = path(rest[0]) + ".part"
        if os.path.exists(part):
            os.remove(part)
        return 0
    recs = load(rest[0])
    if recs is None:
        sys.exit(f"golden: no golden {path(rest[0])} (record it: RS_GOLDEN=record, see rust/golden/README.md)")
    if cmd == "titles":
        for t, _ in recs:
            sys.stdout.buffer.write(t + b"\n")
        return 0
    if cmd == "dump":
        sys.stdout.buffer.write(_enc(recs))
        return 0
    d = {t: f for t, f in recs}
    title = os.fsencode(rest[1])
    if title not in d:
        print(f"GOLDEN MISSING [{rest[1]}] in {rest[0]}")
        return 1
    if cmd == "get":
        want = dict(d[title]).get(os.fsencode(rest[2]))
        if want is None:
            return 1
        sys.stdout.buffer.write(want)
        return 0
    if cmd == "check":
        want, got = d[title], _fields(rest[2:])
        if want == got:
            return 0
        wd, gd = dict(want), dict(got)
        for name in [k for k, _ in want] + [k for k, _ in got if k not in wd]:
            if wd.get(name) != gd.get(name):
                show_diff(title, name, wd.get(name, b"<absent>"), gd.get(name, b"<absent>"))
        return 1
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
