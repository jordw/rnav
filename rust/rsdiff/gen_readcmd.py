#!/usr/bin/env python3
"""gen_readcmd.py <corpus> <files> <seed> [symdump]: print `orient` and
`focus` command lines for scripts/rsdiff, generated from the corpus's own
# go-only-begin
symbols (the parsers crate's symdump, the same parser Go and Rust run).
# go-only-else
# symbols (the parsers crate's symdump, the same parser rnav runs).
# go-only-end

For each of <files> sampled files (every language rnav parses, plus some it
does not): the file itself (outline or source), every symbol by file:Symbol
(up to 60 a file, then a sample), bare Symbol, Container:member, file:N on
symbol starts and random lines, line ranges, Sym1-Sym2 spans, --pad, and bad
addresses (typos for did-you-mean, line 0, past the end, reversed ranges,
missing files, empty parts); orient by name, with --kind/--lang/--glob/--in/
--grep, --ballot, --address; batched multi-target focus calls. Paths are
sometimes given with ./ or a ../<repo-name>/ prefix, and some commands run
from a subdirectory (`@dir`), so the cwd-relative rebasing is exercised.

symdump defaults to rust/target/release/symdump next to this script."""
import json, os, random, subprocess, sys
# The harness dir as the pinned corpus spells it (rnav at PIN), never relaid out.
HARNESS_IN_CORPUS = "rust/rsdiff/"  # relayout:keep

corpus, nfiles, seed = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
here = os.path.dirname(os.path.abspath(__file__))
symdump = sys.argv[4] if len(sys.argv) > 4 else os.path.join(here, "..", "target", "release", "symdump")
rng = random.Random(seed)
# One command per line, UTF-8 and LF on every OS (Windows would write the
# locale's code page and CRLF, and rsdiff would pass the CR on as argv).
sys.stdout.reconfigure(encoding="utf-8", newline="\n")

PARSE = {".go", ".py", ".pyi", ".js", ".jsx", ".mjs", ".cjs", ".ts", ".tsx", ".mts", ".cts", ".rs", ".java",
         ".rb", ".c", ".h", ".cpp", ".cc", ".hpp", ".cxx", ".hxx", ".hh", ".cs", ".kt", ".kts", ".swift",
         ".php", ".scala", ".sc", ".lua", ".zig", ".yml", ".yaml", ".erb"}
LANG = {".go": "go", ".py": "python", ".js": "javascript", ".ts": "TypeScript", ".tsx": "typescript",
        ".rs": "Rust", ".java": "java", ".rb": "ruby", ".c": "c", ".h": "C", ".cpp": "cpp", ".cc": "C++",
        ".hpp": "c++", ".cs": "C#", ".kt": "kotlin", ".swift": "swift", ".php": "PHP", ".scala": "scala",
        ".lua": "lua", ".zig": "zig", ".yml": "yaml", ".yaml": "YAML", ".erb": "erb"}

ls = subprocess.run(["git", "ls-files", "-z"], cwd=corpus, capture_output=True).stdout.split(b"\0")
files = []
for f in ls:
    f = f.decode("utf-8", "surrogateescape")  # names that are not UTF-8 too (shq.quote)
    if f and not f.startswith(HARNESS_IN_CORPUS) and os.path.isfile(os.path.join(corpus, f)) \
            and os.path.getsize(os.path.join(corpus, f)) <= (1 << 20) and "\n" not in f:
        files.append(f)
parseable = [f for f in files if os.path.splitext(f)[1].lower() in PARSE]
other = [f for f in files if os.path.splitext(f)[1].lower() not in PARSE]
# Spread the sample over languages: round-robin over extensions.
by_ext = {}
for f in parseable:
    by_ext.setdefault(os.path.splitext(f)[1].lower(), []).append(f)
sample = []
exts = sorted(by_ext)
while len(sample) < nfiles and any(by_ext.values()):
    for e in exts:
        if by_ext[e] and len(sample) < nfiles:
            sample.append(by_ext[e].pop(rng.randrange(len(by_ext[e]))))
sample += rng.sample(other, min(len(other), max(1, nfiles // 10)))
dirs = sorted({os.path.dirname(f) for f in files if os.path.dirname(f)})

out = subprocess.run([symdump], cwd=corpus, input="\n".join(sample).encode("utf-8", "surrogateescape"), capture_output=True).stdout
syms = {}
for line in out.decode("utf-8", "replace").splitlines():
    try:
        d = json.loads(line)
    except ValueError:
        continue
    syms[d["f"]] = d["s"]

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import shq  # noqa: E402

q = shq.quote
name = os.path.basename(os.path.abspath(corpus))


def path(f):
    r = rng.random()
    if r < 0.05:
        return "./" + f
    if r < 0.08:
        return f"../{name}/" + f
    return f


def emit(*args, sub=None):
    line = " ".join(q(a) for a in args)
    if sub is not None:
        line = f"@{q(sub)} " + line
    print(line)


def typo(n):
    if not n:
        return "x"
    i = rng.randrange(len(n))
    return rng.choice([n[:i] + n[i + 1:], n + "X", n[:i] + "z" + n[i:], n.lower(), n.upper()])


for f in sample:
    ss = syms.get(f, [])
    try:
        nlines = open(os.path.join(corpus, f), "rb").read().count(b"\n") + 1
    except OSError:
        nlines = 10
    ext = os.path.splitext(f)[1].lower()
    emit("focus", path(f))
    if rng.random() < 0.2 and "/" in f:
        d = os.path.dirname(f)
        emit("focus", os.path.basename(f), sub=d)
        emit("focus", os.path.basename(f) + ":1-5", sub=d)
    pick = ss if len(ss) <= 60 else rng.sample(ss, 60)
    for s in pick:
        typ, nm, sl, el, parent = s[0], s[1], s[2], s[3], s[6]
        if "\n" in nm or nm.startswith("-"):
            continue
        emit("focus", f"{path(f)}:{nm}")
        r = rng.random()
        if r < 0.25:
            emit("focus", nm)
        elif r < 0.35:
            emit("focus", "--pad", str(rng.randint(0, 5)), f"{f}:{nm}")
        elif r < 0.45:
            emit("focus", f"{f}:{sl}")
        elif r < 0.5:
            emit("focus", f"{f}:{typo(nm)}")
        if 0 <= parent < len(ss) and rng.random() < 0.5:
            pn = ss[parent][1]
            if ":" not in pn and not pn.startswith("-"):
                emit("focus", f"{pn}:{nm}")
                if rng.random() < 0.2:
                    emit("focus", f"{pn}:{typo(nm)}")
        if rng.random() < 0.12:
            emit("orient", nm)
        if rng.random() < 0.05:
            emit("orient", nm, "--kind", rng.choice([typ, typ.upper(), "function", "bogus"]))
        if rng.random() < 0.05:
            emit("orient", "--address", rng.choice([nm, f"{f}:{nm}", f"{os.path.basename(f)}:{nm}"]))
    # lines and ranges
    for _ in range(3):
        n = rng.randint(1, max(1, nlines + 5))
        emit("focus", f"{f}:{n}")
    a = rng.randint(1, max(1, nlines))
    b = a + rng.randint(-3, 40)
    emit("focus", f"{f}:{a}-{b}")
    emit("focus", "--pad", str(rng.randint(1, 8)), f"{f}:{a}-{b}")
    if len(ss) >= 2:
        s1, s2 = rng.sample(ss, 2)
        if "-" not in s1[1] + s2[1] and "\n" not in s1[1] + s2[1]:
            emit("focus", f"{f}:{s1[1]}-{s2[1]}")
            if rng.random() < 0.3:
                emit("focus", "--pad", "2", f"{f}:{s1[1]}-{s2[1]}")
    # bad addresses
    emit("focus", rng.choice([f"{f}:0", f"{f}:999999", f"{f}:5-2", f"{f}:", f"{f}:-3", f"{f}:+4",
                               f"{f}:1-", f"{f}.missing:x", f"{f}:999999-1000005", f"{f}:nosuchsymbolzz"]))
    # orient filters
    if ss:
        s = rng.choice(ss)
        nm = s[1]
        if not nm.startswith("-") and "\n" not in nm:
            emit("orient", nm[: rng.randint(1, max(1, len(nm)))])
            emit("orient", nm, "--lang", LANG.get(ext, "go"))
            emit("orient", nm, "--in", rng.choice([os.path.dirname(f) or ".", os.path.basename(f)]))
            emit("orient", nm, "--glob", rng.choice([f"*{ext}", f"**/*{ext}", f"{os.path.dirname(f) or '.'}/*"]))
            emit("orient", "--grep", "^" + "".join(c if c.isalnum() else "." for c in nm[:6]), "--kind", s[0])
            emit("orient", nm, "--ballot")
    # batches
    if len(ss) >= 3:
        t = [f"{f}:{s[1]}" for s in rng.sample(ss, 3) if "\n" not in s[1] and not s[1].startswith("-")]
        t.insert(rng.randrange(len(t) + 1), rng.choice([f"{f}:zzmissing", "zzNoSuchSymbol", f"{f}:3-6"]))
        emit("focus", *t)

if dirs:
    for _ in range(max(2, nfiles // 10)):
        d = rng.choice(dirs)
        emit("orient", "--in", d, "--kind", rng.choice(["function", "method", "class", "type", "struct"]))
        emit("orient", "--glob", rng.choice(["*_test.go", "**/*.py", "*.ts", "**/*.rb", "*/*"]), "--in", d)
