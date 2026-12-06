#!/usr/bin/env python3
"""\
# go-only-begin
Differential oracle for structedit (rust/SPIKE-step4-set.md): Go's
tools/setdump against `rnav __setdump`, case by case, byte for byte.

  set_diff.py --go-dump <setdump> --rust <rnav> [--corpus DIR ...] [-n FILES]
              [--ops K] [--seed S] [--scratch DIR] [--save-cases F]
              [--cases F]   # replay a saved case file instead
# go-only-else
# Golden check for structedit (rust/SPIKE-step4-set.md): `rnav __setdump`
# against rust/golden/setdiff/common/setdiff.txt, case by case, byte for byte.
#
#   set_diff.py --rust <rnav> [--corpus DIR ...] [-n FILES]
#               [--ops K] [--seed S] [--scratch DIR] [--save-cases F]
#               [--cases F]   # replay a saved case file instead (record)
# go-only-end

Sources: real JSON/YAML files from the corpora (k8s manifests, package.json,
tsconfig, workflows, helm charts, ansible...), mutated copies of them (CRLF,
BOM, tabs, a second document, no final newline, a byte deleted/inserted/
duplicated, a line cut), and synthetic documents from a small grammar of the
constructs the parsers model (anchors, tags, aliases, block scalars, flow
collections in block context, quoted keys, comments, multi-doc, directives,
wrapped plain scalars, `- key:` items, empty values, deep nesting).

# go-only-begin
Paths are discovered from Go itself: a --delete of a missing key under a path
fails with NotFound, whose detail lists the keys or items there, so a few
probe rounds walk each document as Go's parser sees it. Ops then set, insert
# go-only-else
# Paths are discovered from the parser itself: a --delete of a missing key
# under a path fails with NotFound, whose detail lists the keys or items there,
# so a few probe rounds walk each document as the parser sees it. Ops then set, insert
# go-only-end
(missing final keys, --create chains), delete, and miss (bad indexes, labels,
syntax errors), with values from a pool of every kind (scalars that need
quoting, typed-looking strings, flow literals, block text, invalid UTF-8...).

# go-only-begin
Golden modes (rust/golden/README.md; RS_GOLDEN=record|check):
  record  the oracle side (RS_GOLDEN_FROM=go: --go-dump; rust: `rnav
          __setdump`) probes, generates and answers the cases; every case
          and its result go to rust/golden/setdiff/common/setdiff.txt (docs
          stored once each, by sha256). A --corpus of "." means the pinned
          corpus (rust/golden/corpus/materialize.py --fresh); --seeds
          defaults to rust/golden/corpus/set-seeds.bin, Go's test seeds
          frozen by `go run rust/rsdiff/set_seeds.go internal/structedit`.
  check   the cases come from the golden; `rnav __setdump` alone answers
          them and each result must equal the golden's. No go, no setdump.
# go-only-else
# Modes (rust/golden/README.md; RS_GOLDEN=check, the default, or record):
#   record  `rnav __setdump` probes, generates and answers the cases; every
#           case and its result go to rust/golden/setdiff/common/setdiff.txt
#           (docs stored once each, by sha256). A --corpus of "." means the
#           pinned corpus (rust/golden/corpus/materialize.py --fresh); --seeds
#           defaults to rust/golden/corpus/set-seeds.bin, structedit's test
#           cases and literals, frozen at the cutover.
#   check   the cases come from the golden; `rnav __setdump` answers them
#           and each result must equal the golden's.
# go-only-end
"""
import argparse, os, random, struct, subprocess, sys, re
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "golden"))
import golden  # noqa: E402
import gharness as gh  # noqa: E402  go-only

GOLDEN = "setdiff/common/setdiff.txt"
FROZEN_SEEDS = os.path.join(HERE, "..", "golden", "corpus", "set-seeds.bin")

EXTS = (".json", ".yaml", ".yml", ".jsonc", ".json5", ".geojson", ".webmanifest")


def frame(b):
    return struct.pack("<I", len(b)) + b


def write_cases(path, cases):
    with open(path, "wb") as f:
        for name, src, p, v, flags in cases:
            f.write(frame(name) + frame(src) + frame(p) + frame(v) + frame(bytes([flags])))


def read_cases(path):
    data = open(path, "rb").read()
    pos = 0
    out = []

    def field():
        nonlocal pos
        n = struct.unpack_from("<I", data, pos)[0]
        b = data[pos + 4:pos + 4 + n]
        pos += 4 + n
        return b
    while pos < len(data):
        name, src, p, v, fl = field(), field(), field(), field(), field()
        out.append((name, src, p, v, fl[0]))
    return out


def read_results(path):
    data = open(path, "rb").read()
    pos = 0
    out = []

    def field():
        nonlocal pos
        n = struct.unpack_from("<I", data, pos)[0]
        b = data[pos + 4:pos + 4 + n]
        pos += 4 + n
        return b
    while pos < len(data):
        k = field()
        if k == b"O":
            out.append((k,) + tuple(field() for _ in range(6)))
        elif k == b"E":
            out.append((k, field()))
        else:
            out.append((k,))
    return out


# go-only-begin
def run_go(tool, cases_path, out_path):
    """tool: Go's setdump, or a callable (cases_path, out_path) -> results
    (the Rust side standing in for it: rust_dumper)."""
    if callable(tool):
        return tool(cases_path, out_path)
    subprocess.run([tool, cases_path, out_path], check=True)
    return read_results(out_path)


# go-only-end
def run_rust(rnav, cases_path, out_path):
    # go-only-begin
    env = dict(os.environ, RNAV_RS_NATIVE="__setdump")
    if golden.mode():  # a hand-off to Go fails loudly
        env["RNAV_GO"] = os.path.join(os.path.dirname(os.path.abspath(out_path)), gh.NOGO)
    subprocess.run([rnav, "__setdump", cases_path, out_path], check=True, env=env)
    # go-only-else
    # subprocess.run([rnav, "__setdump", cases_path, out_path], check=True)
    # go-only-end
    return read_results(out_path)


def rust_dumper(rnav):
    return lambda cp, op: run_rust(rnav, cp, op)


# ------------------------------------------------------------- sources

def corpus_files(dirs, rng, n, max_size=256 << 10):
    found = []
    for d in dirs:
        for root, ds, fs in os.walk(d):
            ds[:] = sorted(x for x in ds if x not in (".git", "node_modules"))
            for f in sorted(fs):
                if f.lower().endswith(EXTS) or f in ("tsconfig.json", ".eslintrc", ".babelrc", "Chart.lock"):
                    p = os.path.join(root, f)
                    try:
                        if 0 < os.path.getsize(p) <= max_size and not os.path.islink(p):
                            found.append(p)
                    except OSError:
                        pass
    rng.shuffle(found)
    return found[:n]


def mutate(src, rng):
    """One mutation of a real file (or none)."""
    m = rng.randrange(12)
    if m == 0:
        return src.replace(b"\r\n", b"\n").replace(b"\n", b"\r\n")
    if m == 1:
        return b"\xef\xbb\xbf" + src
    if m == 2:
        return src.rstrip(b"\n")
    if m == 3 and src:
        i = rng.randrange(len(src))
        return src[:i] + src[i + 1:]
    if m == 4 and src:
        i = rng.randrange(len(src) + 1)
        return src[:i] + bytes([rng.choice(b" \t\n#:-[]{}\"',&*!|>")]) + src[i:]
    if m == 5:
        return src + b"---\nother: doc\n"
    if m == 6:
        return src.replace(b"  ", b"\t", rng.randrange(1, 4))
    if m == 7 and src:
        lines = src.split(b"\n")
        i = rng.randrange(len(lines))
        return b"\n".join(lines[:i])
    if m == 8:
        return b"%YAML 1.2\n---\n" + src
    if m == 9:
        return src.replace(b"\n", b"\n  # c\n", 1)
    if m == 10 and src:
        i = rng.randrange(len(src))
        j = min(len(src), i + rng.randrange(1, 40))
        return src[:j] + src[i:j] + src[j:]
    return src


KEYS = ["a", "b", "name", "id", "Name", "ID", "key with space", "dot.key", "x-y", "on", "'q'", "\"dq\"",
        "日本", "k#", "k:v", "-dash", "?q", "a[0]", "", "true", "01", "0", "steps", "spec", "metadata", "ñ"]
SCALARS = ["1", "-2.5e3", "true", "null", "~", "yes", "plain text", "'single'", "\"double\"", "\"esc\\n\\u00e9\"",
           "'it''s'", "x: y", "a #c", "*alias", "&anc v", "!tag v", "!!str 5", "0x1F", ".inf", "", "\"\"",
           "''", "é", "\"\\x41\"", "1_000", "+1"]


def ykey(rng):
    k = rng.choice(KEYS)
    if k == "" or k.startswith("-") or k.startswith("?") or ": " in k or k.startswith("'") or k.startswith('"'):
        if rng.random() < 0.5:
            return '"' + k.replace('"', '\\"') + '"'
    return k


def synth_yaml(rng, depth=0, ind=0, budget=None):
    """A block node at indentation ind (lines without the first indent)."""
    sp = " " * ind
    out = []
    kind = rng.randrange(3) if depth < 5 else 2
    unit = rng.choice([2, 2, 4, 1, 3])
    n = rng.randrange(1, 5)
    if kind == 0:  # map
        for _ in range(n):
            k = ykey(rng)
            r = rng.random()
            pre = rng.choice(["", "", "", " &a1", " !t", " &x !!map"]) if r < 0.3 else ""
            com = rng.choice(["", "", "", " # c", "  #c2"])
            if r < 0.35:
                out.append(f"{sp}{k}:{pre}{com}")
                out.append(synth_yaml(rng, depth + 1, ind + unit))
            elif r < 0.42:
                out.append(f"{sp}{k}:{com}")  # empty value
            elif r < 0.5:
                out.append(f"{sp}{k}: {rng.choice(['|', '>', '|-', '>+', '|2'])}")
                for _ in range(rng.randrange(0, 4)):
                    out.append(f"{sp}{' ' * unit}{rng.choice(['line', 'more text', '', '  deeper', 'x: y'])}")
            elif r < 0.58:
                out.append(f"{sp}{k}: {rng.choice(['[a, b]', '[]', '{}', '{a: 1, b: [x]}', '[{name: n1, v: 1}, {id: i2}]', '{\"q\": 1}', '[1,2,3]  # c'])}")
            elif r < 0.63:
                out.append(f"{sp}{k}:")
                out.append(synth_seq(rng, depth + 1, ind))  # same-column sequence
            elif r < 0.68:
                out.append(f"{sp}{k}: wrapped plain")
                out.append(f"{sp}{' ' * unit}continued here")
            elif r < 0.72:
                out.append(f"{sp}{k}: \"multi")
                out.append(f"{sp}  line quoted\"")
            else:
                out.append(f"{sp}{k}: {rng.choice(SCALARS)}{com}")
            if rng.random() < 0.1:
                out.append(rng.choice(["", "# comment", sp + "# indented comment", "   "]))
        return "\n".join(out)
    if kind == 1:
        return synth_seq(rng, depth, ind)
    return sp + rng.choice(SCALARS + ["[x, y]", "{a: b}", "|\n" + sp + "  text"])


def synth_seq(rng, depth, ind):
    sp = " " * ind
    out = []
    for _ in range(rng.randrange(1, 5)):
        r = rng.random()
        if r < 0.3:
            out.append(f"{sp}- {rng.choice(['name', 'id', 'k'])}: {rng.choice(['n1', 'n2', 'step one', '\"q n\"', ''])}")
            for _ in range(rng.randrange(0, 3)):
                out.append(f"{sp}  {ykey(rng)}: {rng.choice(SCALARS)}")
        elif r < 0.45:
            out.append(f"{sp}-")
            out.append(synth_yaml(rng, depth + 1, ind + 2))
        elif r < 0.55:
            out.append(f"{sp}- - {rng.choice(SCALARS)}")
            out.append(f"{sp}  - x")
        elif r < 0.6:
            out.append(f"{sp}-\t{rng.choice(SCALARS)}")
        else:
            out.append(f"{sp}- {rng.choice(SCALARS)}")
    return "\n".join(out)


def synth_json(rng, depth=0, ind=0, unit="  ", pretty=True):
    r = rng.random()
    if depth > 4 or r < 0.3:
        return rng.choice(["1", "-0.5e+2", "true", "false", "null", '"s"', '"esc \\" \\u00e9 \\ud83d\\ude00"', '""',
                           '"\\ud800"', '"x\\/y"'])
    nl = "\n" if pretty else ""
    sp = unit * (ind + 1) if pretty else ""
    end = unit * ind if pretty else ""
    sep = rng.choice([": ", ":", " : "]) if pretty else rng.choice([":", ": "])
    com = ","
    if r < 0.65:
        n = rng.randrange(0, 4)
        items = []
        for _ in range(n):
            k = rng.choice(KEYS)
            items.append(sp + '"' + k.replace('"', '\\"') + '"' + sep + synth_json(rng, depth + 1, ind + 1, unit, pretty))
        if n and rng.random() < 0.15:
            items[-1] += ","  # trailing comma (JSONC)
        if n and rng.random() < 0.15:
            items.insert(0, sp + "// line comment")
            return "{" + nl + items[0] + nl + (com + nl).join(items[1:]) + nl + end + "}"
        return "{" + (nl if n else "") + (com + nl).join(items) + (nl + end if n else "") + "}"
    n = rng.randrange(0, 4)
    items = [sp + synth_json(rng, depth + 1, ind + 1, unit, pretty) for _ in range(n)]
    if rng.random() < 0.2 and n:
        items = [sp + '{"name": "n%d", "v": %d}' % (i, i) for i in range(n)]
    return "[" + (nl if n else "") + (com + nl).join(items) + (nl + end if n else "") + "]"


def synth(rng):
    r = rng.random()
    if r < 0.5:
        doc = synth_yaml(rng)
        pre = rng.choice(["", "", "---\n", "--- # c\n", "%YAML 1.2\n---\n", "# head\n", "\n\n"])
        post = rng.choice(["\n", "", "\n...\n", "\n---\nsecond: 2\n", "\n\n# tail\n"])
        s = pre + doc + post
        if rng.random() < 0.15:
            s = s.replace("\n", "\r\n")
        return (rng.choice(["s.yaml", "s.yml", "s.YAML", "noext"]), s.encode())
    if r < 0.9:
        pretty = rng.random() < 0.7
        unit = rng.choice(["  ", "    ", "\t", " "])
        s = synth_json(rng, unit=unit, pretty=pretty) + rng.choice(["\n", "", "  \n", "\n// c\n"])
        if rng.random() < 0.1:
            s = "\ufeff" + s
        if rng.random() < 0.1:
            s = s.replace("\n", "\r\n")
        return (rng.choice(["s.json", "s.jsonc", "s.JSON", "x.webmanifest", "noext"]), s.encode())
    # flow YAML / edge docs
    s = rng.choice(["", "\n", "# only comment\n", "---\n", "---\n...\n", "{a: 1, b: [x, y]}\n", "[a, b]\n",
                    "- a\n- b\n", "key: value", "a: {}\n", "a: []\n", "a:\n", "\ufeffa: 1\n", "...\n", "--- x\n",
                    "a: 'x' trailing\n", "a: {b: 1}x\n", "a: [1, 2\n", "a: \"unterminated\n", "{\"a\": 1} x",
                    "{\"a\" 1}", "{a: 1}", "[1, 2,]", "{\"a\": 01}", "/* c */ {\"a\": 1}", "{\"a\": 1 /* x", "  - x\n  - y\n",
                    "a: |\n  t\n\n  u\n\nb: 2\n", "a:\n- x\n- y\nb: 1\n", "a: b: c\n", "- - - x\n", "? q\n"])
    return (rng.choice(["e.yaml", "e.json", "e"]), s.encode())


# ------------------------------------------------------------- probing

def path_join(base, seg_kind, seg, rng):
    """Append one step to a path string, in one of the accepted spellings."""
    if seg_kind == "index":
        return base + f"[{seg}]"
    if seg_kind == "label":
        if any(c in seg for c in "[]\"'") or rng.random() < 0.3:
            return base + '["' + seg.replace("\\", "\\\\").replace('"', '\\"') + '"]'
        return base + f"[{seg}]"
    k = seg
    simple = k and not any(c in k for c in ".[]\"' ") and not k.startswith("$")
    r = rng.random()
    if simple and r < 0.7:
        return (base + "." + k) if base else (rng.choice(["", "", ".", "$", "$."]) + k)
    if "'" not in k and r < 0.85:
        q = "'" + k + "'"
        return (base + "." + q) if base and rng.random() < 0.5 else base + "[" + q + "]"
    q = '"' + k.replace("\\", "\\\\").replace('"', '\\"') + '"'
    if base and rng.random() < 0.5:
        return base + "." + q
    return base + "[" + q + "]" if base or rng.random() < 0.5 else q


MISSING = "zz\u0001missing"


def parse_detail(msg):
    """Children named by a NotFound detail: ('map', keys) / ('seq', n, labels) / None."""
    m = re.search(rb"has no key .*? \xe2\x80\x94 keys there: (.*)$", msg, re.S)
    if m:
        body = m.group(1)
        body = re.sub(rb", \xe2\x80\xa6 \(\+\d+ more\)$", b"", body)
        body = re.sub(rb" \(--create adds the missing maps\)$", b"", body)
        return ("map", body.split(b", "))
    m = re.search(rb"(\d+) item\(s\) \[0\]-\[\d+\](?:; named: (.*))?", msg, re.S)
    if m:
        labels = []
        if m.group(2):
            for part in re.findall(rb"\[\d+\] (.*?)(?=, \[\d+\] |, \xe2\x80\xa6|$)", m.group(2), re.S):
                labels.append(part)
        return ("seq", int(m.group(1)), labels)
    return None


# go-only-begin
def probe(go_dump, scratch, docs, rng, rounds):
# go-only-else
# def probe(dumper, scratch, docs, rng, rounds):
# go-only-end
    """docs: [(name, src)] -> per doc, list of existing path strings."""
    known = [[] for _ in docs]
    frontier = [[""] for _ in docs]
    for _ in range(rounds):
        cases, owners = [], []
        for i, (name, src) in enumerate(docs):
            fr = frontier[i]
            rng.shuffle(fr)
            for base in fr[:3]:
                cases.append((name, src, (base + "." + MISSING if base else MISSING).encode(), b"", 2))
                owners.append((i, base))
            frontier[i] = []
        if not cases:
            break
        cp, op = os.path.join(scratch, "probe.cases"), os.path.join(scratch, "probe.out")
        write_cases(cp, cases)
        # go-only-begin
        res = run_go(go_dump, cp, op)
        # go-only-else
        # res = dumper(cp, op)
        # go-only-end
        for (i, base), r in zip(owners, res):
            if r[0] != b"E":
                continue
            d = parse_detail(r[1])
            if not d:
                continue
            kids = []
            if d[0] == "map":
                for k in d[1]:
                    try:
                        kids.append(path_join(base, "key", k.decode(), rng))
                    except UnicodeDecodeError:
                        pass
            else:
                n, labels = d[1], d[2]
                for j in sorted(set([0, n - 1, rng.randrange(n)])):
                    kids.append(path_join(base, "index", j, rng))
                for lb in labels[:3]:
                    try:
                        kids.append(path_join(base, "label", lb.decode(), rng))
                    except UnicodeDecodeError:
                        pass
            known[i].extend(kids)
            frontier[i].extend(kids)
    return known


# ------------------------------------------------------------- ops

VALUES = ["1", "42", "-0", "1.5e3", "true", "false", "null", "~", "", " ", "yes", "No", "on", "0x1F", "0o17", "1_000",
          ".inf", "-.inf", ".NaN", "+1", ".5", "1e", "hello", "hello world", "x: y", "a #b", "a#b", "k:", "-", "- x",
          "--- x", "?", "!tag", "&a", "*a", "|", ">", "%x", "@x", "`x", "'q'", '"dq"', "it's", 'say "hi"', "a,b",
          "[x]", "[]", "{}", "[1, 2]", "[a, 'b c', \"d\"]", "{a: 1}", '{"a": 1, "b": [true, null]}', "{a: {b: [c]}}",
          "[unclosed", "[a#b, c]", "{k: v#w}", "{bad", '"unterminated', "'x' y", "[1,]", "{\"a\":1}", "[ 1 , 2 ]",
          "line1\nline2", "  indented\n    more\n  back", "a: 1\nb: 2", "- x\n- y", "\n\nlead\n", "tab\there",
          "\ttab lead", "trail ", "é", "日本語", "\u00a0nbsp\u00a0", "\u2028", "emoji 😀", "\x7f", "\x01ctl",
          "\\", "\\n", "C:\\path", "#hash", "a: b: c", "0", "007", "-5", "1.0", "true ", "NULL", "Yes", "y", "n",
          '"\\u00e9"', "'single ''quoted'''", '["a", 1, {"k": "v"}]', "{x: [1, 2], y: {z: w}}", "x\r\ny",
          "x\r", "multi\nline\nvalue\n", "    \n  x\n", "\u3000"]


def make_ops(rng, name, src, paths, k):
    ops = []
    for _ in range(k):
        r = rng.random()
        flags = 0
        if paths and r < 0.55:
            p = rng.choice(paths)
        elif paths and r < 0.75:
            base = rng.choice(paths)
            p = path_join(base, "key", rng.choice(["new", "n2", "with space", "dot.ted", "name", "q\"k", "日"]), rng)
            if rng.random() < 0.4:
                p = path_join(p, "key", rng.choice(["deep", "x"]), rng)
                flags |= 4 if rng.random() < 0.6 else 0
        elif r < 0.85:
            p = rng.choice(["new", "a.b.c", "x", "[0]", "$", ".", "", "a..b", "a[", "a[]", "a[-1]", "a[01]",
                            "[\"a\"", "'a", "a.'b'", "a[ 1]", "a[+1]", "a[99999999999999999999]", "$.a", "..a",
                            "a]b", "a.[0]", '["q\\"k"]', "['it''s']", "x y", "a.\"b.c\".d", "spec.containers[0].name",
                            "metadata.name", "jobs.build.steps[0]", "on", "true", "name"])
            if rng.random() < 0.3:
                flags |= 4
        else:
            p = (rng.choice(paths) if paths else "a") + rng.choice(["[999]", "[x]", ".missing", "[0][0]", ".a.b", "[name]"])
        v = rng.choice(VALUES)
        rr = rng.random()
        if rr < 0.12:
            flags |= 2
            v = ""
        elif rr < 0.25:
            flags |= 1
        if rng.random() < 0.02:
            v = "bad\xff"  # invalid UTF-8 below
        vb = v.encode("utf-8", "surrogateescape") if "\xff" not in v else b"bad\xff"
        pb = p.encode("utf-8")
        if rng.random() < 0.01:
            pb += b"\xfe"
        ops.append((name, src, pb, vb, flags))
    return ops


# go-only-begin
# Inputs aimed at the blocks the random cases rarely reach (set_cov_gaps.py
# lists what is left): (name, src, [paths], [values], flags).
# go-only-else
# # Inputs aimed at the blocks the random cases rarely reach: (name, src,
# # [paths], [values], flags).
# go-only-end
EDGE_CASES = [
    ("e.json", '/* c */ {"a": 1} // t\n', ["a", "b"], ["2", "x"], 0),
    ("e.json", '[,1]', ["[0]"], ["1"], 0),
    ("e.json", '{"a": 1.}', ["a"], ["1"], 0),
    ("e.json", '{"a" 1}', ["a"], ["1"], 0),
    ("e.yaml", "a: {b: x #c\n}\n", ["a.b", "a.c"], ["y"], 0),
    ("e.yaml", "a: [x#y, z]\nb: {k: v#1, l: w #c\n}\n", ["a[0]", "a[1]", "b.k", "b.l"], ["q", "[p#q, r]", "{m: n#o}"], 0),
    ("e.yaml", "a: [x, :]\n", ["a[0]"], ["y"], 0),
    ("e.yaml", "a: [x, ]\n", ["a[0]", "a[1]"], ["y"], 0),
    ("e.json", '{"a": {"b": 1}}', ["a.'b", "a[0]b", "a.\"b", "a['b'", "a[\"b\"]x"], ["1"], 0),
    ("e.yaml", "# only comment", ["a", "a.b"], ["1", "x\ny"], 4),
    ("e.yaml", "---", ["a"], ["1"], 0),
    ("e.yaml", "%YAML 1.2\n---\n---\nb: 2\n", ["a"], ["1"], 0),
    ("e.yaml", "...", ["a"], ["1"], 0),
    ("e.json", '{"a": 1,\n  "b": 2, "c": 3}', ["d", "d.e"], ["1", "[1, 2]"], 4),
    ("e.json", '{\n"a": 1\n}', ["b", "b.c.d"], ["1", "{\"k\": 2}"], 4),
    ("e.json", '{\n"a": {"x": 1,\n"y": 2}\n}', ["a.z", "a.z.w"], ["1"], 4),
    ("e.yaml", "a: {x: 1,\n  y: 2}\n", ["a.z", "a.z.w", "a.x"], ["1", "[p, q]", "multi\nline"], 4),
    ("e.yaml", "a: {x: 1,\n  y: 2, w: 3}\n", ["a.z", "a.z.w"], ["1"], 4),
    ("e.yaml", "a: x\nb:\n  c: 1\n", ["a", "b.c", "b.d", "n"], ["a\n\nb", "  a\n  b", "x\n\n\ny\n  z"], 0),
    ("e.json", '{"a":1}', ["a", "b"], ["[true, x]", "{a: [false, y]}", "[null, 1, z]"], 0),
    ("e.yaml", "a: x\n", ["a"], ["+", "-", "+-", "+1", "-.5"], 1),
    ("e.yaml", "a: 1\n- x\n", ["a", "b", "[0]"], ["2"], 0),
    ("e.yaml", 'a:\n  "unterminated\n', ["a"], ["2"], 0),
    ("e.yaml", 'a:\n  "k": v\n  \'q\' : w\n  "x":y\n', ["a.k", "a.q", "a.x"], ["2"], 0),
    ("e.yaml", "- name: a\n  v: 1\n- id: b\n- Name: c\n- NAME: d\n- nAmE: \"\"\n", ["[a]", "[b]", "[c]", "[d]", "[e]", "[a].v"], ["2"], 0),
    ("e.yaml", "k: &a !t\n  x: 1\nl: &b\nm: !t\n  - 1\n", ["k", "l", "m", "k.x", "l.y"], ["v", "a\nb"], 0),
    ("e.yaml", "k: |\n  a\n\n  b\n\nl: 2\n", ["k", "l"], ["v"], 0),
    ("e.yaml", "k:\n- a\n- b\nl: 1\n", ["k[1]", "k"], ["v"], 2),
    ("e.yaml", "- a: 1\n  b: 2\n- c: 3\n", ["[0].a", "[1].c", "[0].b"], ["v"], 2),
    ("e.json", "\ufeff{\"a\": [1, 2, 3]}\n", ["a[0]", "a[1]", "a[2]"], ["v"], 2),
    ("e.json", '{"a": {}, "b": []}', ["a.x", "b.x", "a.x.y"], ["1"], 4),
    ("e.yaml", "a: {}\nb: []\n", ["a.x", "b.x", "a.x.y"], ["1"], 4),
]


def edge_cases():
    out = []
    for name, src, paths, values, flags in EDGE_CASES:
        for p in paths:
            for v in values:
                for fl in sorted({flags, 0, 1, 2, 4}):
                    out.append((name.encode(), src.encode(), p.encode(), b"" if fl & 2 else v.encode(), fl))
    return out


def read_seeds(path):
    # go-only-begin
    """set_seeds.go's output: Go's own test cases, and its string literals."""
    # go-only-else
    # """rust/golden/corpus/set-seeds.bin: structedit's test cases and string literals."""
    # go-only-end
    data = open(path, "rb").read()
    pos, cases, pool = 0, [], []
    while pos < len(data):
        n = struct.unpack_from("<I", data, pos)[0]
        rec, pos = data[pos + 4:pos + 4 + n], pos + 4 + n
        fields, q = [], 0
        while q < len(rec):
            m = struct.unpack_from("<I", rec, q)[0]
            fields.append(rec[q + 4:q + 4 + m])
            q += 4 + m
        if fields[0] == b"C":
            name = b"s.json" if fields[1] == b"j" else b"s.yaml"
            cases.append((name, fields[2], fields[3], fields[4], int(fields[5])))
        else:
            pool.append(fields[1])
    return cases, pool


def result_fields(r):
    if r[0] == b"O":
        return [("result", b"O")] + list(zip(("start", "end", "text", "action", "old", "rpath"), r[1:]))
    if r[0] == b"E":
        return [("result", b"E"), ("error", r[1])]
    return [("result", r[0])]


def case_fields(case, r):
    name, src, p, v, fl = case
    return [("name", name), ("src", golden.sha256(src)), ("path", p), ("value", v),
            ("flags", str(fl))] + result_fields(r)


def record(cases, results, rel=GOLDEN):
    t = golden.Transcript(rel, "record")
    seen = set()
    for i, (case, r) in enumerate(zip(cases, results)):
        h = golden.sha256(case[1])
        if h not in seen:
            seen.add(h)
            t.put(b"src " + h, [("data", case[1])])
        t.put("case %d" % i, case_fields(case, r))
    t.save()
    print(f"recorded {len(cases)} cases ({len(seen)} documents) to {golden.path(rel)}")


def check(rnav, scratch, show, rel=GOLDEN):
    t = golden.Transcript(rel, "check")
    srcs, cases, titles = {}, [], []
    for title in t.order:
        f = dict(t.golden[title])
        if title.startswith(b"src "):
            srcs[title[4:]] = f[b"data"]
    for title in t.order:
        if title.startswith(b"case "):
            f = dict(t.golden[title])
            cases.append((f[b"name"], srcs[f[b"src"]], f[b"path"], f[b"value"], int(f[b"flags"])))
            titles.append(title)
    for h, data in srcs.items():
        t.check(b"src " + h, [("data", data)])
    cp = os.path.join(scratch, "cases")
    write_cases(cp, cases)
    r = run_rust(rnav, cp, os.path.join(scratch, "rs.out"))
    if len(r) != len(cases):
        print(f"result count differs: golden {len(cases)} rust {len(r)}")
        return 1
    shown = 0
    for title, case, res in zip(titles, cases, r):
        ok = t.check(title, case_fields(case, res), quiet=shown >= show)
        if not ok and shown < show:
            shown += 1
            print(f"    case: name={case[0]!r} path={case[2]!r} value={case[3]!r} flags={case[4]} src={case[1][:200]!r}")
    fails = t.save()
    print(f"set_diff check: {len(cases)} cases against {golden.path(rel)}, {fails} differ")
    return 1 if fails else 0


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--go-dump", help="Go's tools/setdump (diff mode, record from go)")  # go-only
    ap.add_argument("--rust", required=True)
    ap.add_argument("--corpus", nargs="*", default=[])
    ap.add_argument("-n", type=int, default=500, help="real files")
    ap.add_argument("--synth", type=int, default=1000, help="synthetic documents")
    ap.add_argument("--ops", type=int, default=12, help="ops per document")
    ap.add_argument("--rounds", type=int, default=5, help="probe rounds")
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--scratch", default="/tmp/setdiff")
    ap.add_argument("--save-cases")
    ap.add_argument("--cases", help="replay a saved case file")
    ap.add_argument("--show", type=int, default=5)
    # go-only-begin
    ap.add_argument("--seeds", help="set_seeds.go output (Go's test cases and literals)")
    # go-only-else
    # ap.add_argument("--seeds", help="test cases and literals (record; default: the frozen set-seeds.bin)")
    # go-only-end
    a = ap.parse_args()
    a.scratch = os.path.abspath(a.scratch)
    os.makedirs(a.scratch, exist_ok=True)
    # go-only-begin
    gmode, side = golden.mode(), gh.side()
    if gmode == "check":
        return check(a.rust, a.scratch, a.show)
    if side == "rust":
        oracle = rust_dumper(a.rust)
    elif a.go_dump:
        oracle = a.go_dump
    else:
        ap.error("--go-dump is required (diff mode, or record with RS_GOLDEN_FROM=go)")
    if gmode == "record":
        if a.seeds is None:
            a.seeds = FROZEN_SEEDS
        if a.corpus == ["."]:
            pinned = os.path.join(a.scratch, "pinned")
            if os.path.exists(pinned):
                import shutil
                shutil.rmtree(pinned)
            subprocess.run([sys.executable, os.path.join(HERE, "..", "golden", "corpus", "materialize.py"), pinned,
                            "--fresh"], check=True, stdout=subprocess.DEVNULL)
            a.corpus = [pinned]
    # go-only-else
    # if golden.mode() == "check":
    #     return check(a.rust, a.scratch, a.show)
    # # record: rnav __setdump is the oracle
    # oracle = rust_dumper(a.rust)
    # if a.seeds is None:
    #     a.seeds = FROZEN_SEEDS
    # if a.corpus == ["."]:
    #     pinned = os.path.join(a.scratch, "pinned")
    #     if os.path.exists(pinned):
    #         import shutil
    #         shutil.rmtree(pinned)
    #     subprocess.run([sys.executable, os.path.join(HERE, "..", "golden", "corpus", "materialize.py"), pinned,
    #                     "--fresh"], check=True, stdout=subprocess.DEVNULL)
    #     a.corpus = [pinned]
    # go-only-end
    rng = random.Random(a.seed)
    if a.cases:
        cases = read_cases(a.cases)
    else:
        docs = []
        for p in corpus_files(a.corpus, rng, a.n):
            src = open(p, "rb").read()
            name = os.path.basename(p)
            docs.append((name.encode(), src))
            if rng.random() < 0.5:
                docs.append((name.encode(), mutate(src, rng)))
        for _ in range(a.synth):
            n, s = synth(rng)
            docs.append((n.encode(), s))
        cases = edge_cases()
        if a.seeds:
            seed_cases, pool = read_seeds(a.seeds)
            cases.extend(seed_cases)
            for name, src, _, _, _ in seed_cases:
                docs.append((name, src))
                docs.append((name, mutate(src, rng)))
            for lit in pool:
                if any(c in lit for c in b":{[-"):
                    docs.append((rng.choice([b"p.json", b"p.yaml"]), lit))
            for lit in pool:
                if len(lit) < 300:
                    VALUES.append(lit.decode("utf-8", "surrogateescape"))
        known = probe(oracle, a.scratch, docs, rng, a.rounds)
        for (name, src), paths in zip(docs, known):
            cases.extend(make_ops(rng, name, src, paths, a.ops))
    cp = a.save_cases or os.path.join(a.scratch, "cases")
    write_cases(cp, cases)
    # go-only-begin
    g = run_go(oracle, cp, os.path.join(a.scratch, "go.out"))
    if gmode == "record":
        if len(g) != len(cases):
            print(f"result count differs: {len(cases)} cases, {len(g)} results")
            return 1
        record(cases, g)
        return 0
    # go-only-else
    # g = oracle(cp, os.path.join(a.scratch, "rs.out"))
    # if len(g) != len(cases):
    #     print(f"result count differs: {len(cases)} cases, {len(g)} results")
    #     return 1
    # record(cases, g)
    # return 0
    # go-only-end
    # go-only-begin
    r = run_rust(a.rust, cp, os.path.join(a.scratch, "rs.out"))
    if len(g) != len(r):
        print(f"result count differs: go {len(g)} rust {len(r)}")
        return 1
    kinds = {}
    for x in g:
        key = x[0].decode() + (":" + x[4].decode() if x[0] == b"O" else "")
        kinds[key] = kinds.get(key, 0) + 1
    diffs = [i for i in range(len(g)) if g[i] != r[i]]
    print(f"{len(cases)} cases, {len(diffs)} diffs; go results: " + ", ".join(f"{k} {v}" for k, v in sorted(kinds.items())))
    for i in diffs[:a.show]:
        name, src, p, v, fl = cases[i]
        print(f"--- case {i}: name={name!r} path={p!r} value={v!r} flags={fl}")
        print(f"    src={src[:300]!r}{'…' if len(src) > 300 else ''}")
        print(f"    go:   {g[i]!r}"[:2000])
        print(f"    rust: {r[i]!r}"[:2000])
    if diffs:
        write_cases(os.path.join(a.scratch, "diff.cases"), [cases[i] for i in diffs])
        print(f"diff cases saved to {os.path.join(a.scratch, 'diff.cases')}")
    return 1 if diffs else 0
    # go-only-end

if __name__ == "__main__":
    sys.exit(main())
