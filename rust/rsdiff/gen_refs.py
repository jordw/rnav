#!/usr/bin/env python3
"""gen_refs.py <corpus> <commands> <seed> [symdump]: print `refs` command
lines for scripts/rsdiff, with names sampled from the corpus itself.

Files are sampled round-robin over extensions (every language rnav parses
and some it does not). Names come from the sampled file's symbols (the
parsers crate's symdump) and from its raw text (any identifier-like word, so
names that live only in comments, strings, heredocs, f-strings, templates and
the like are hit too), plus short (1-2 byte) names that defeat the trigram
filter. Each command gets a random mix of: file:Symbol (good, typo, empty),
--in (the file's dir, its basename, a comma list, ./ forms, a missing dir),
--json, --ballot, --in-loop, and a subdirectory cwd (`@dir`) with the paths
rebased (./ and ../<repo>/ forms).

symdump defaults to rust/target/release/symdump next to this script."""
import json, os, random, re, subprocess, sys
# The harness dir as the pinned corpus spells it (rnav at PIN), never relaid out.
HARNESS_IN_CORPUS = "rust/rsdiff/"  # relayout:keep

corpus, ncmd, seed = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
here = os.path.dirname(os.path.abspath(__file__))
symdump = sys.argv[4] if len(sys.argv) > 4 else os.path.join(here, "..", "target", "release", "symdump")
rng = random.Random(seed)

ls = subprocess.run(["git", "ls-files", "-z"], cwd=corpus, capture_output=True).stdout.split(b"\0")
files = []
for f in ls:
    f = f.decode("utf-8", "surrogateescape")  # names that are not UTF-8 too (shq.quote)
    p = os.path.join(corpus, f)
    if f and not f.startswith(HARNESS_IN_CORPUS) and "\n" not in f and os.path.isfile(p) \
            and os.path.getsize(p) <= (1 << 20):
        files.append(f)
by_ext = {}
for f in files:
    by_ext.setdefault(os.path.splitext(f)[1].lower(), []).append(f)
exts = sorted(by_ext)
nfiles = max(1, ncmd // 4)
sample = []
while len(sample) < nfiles and any(by_ext.values()):
    for e in exts:
        if by_ext[e] and len(sample) < nfiles:
            sample.append(by_ext[e].pop(rng.randrange(len(by_ext[e]))))

syms = {}
if os.path.exists(symdump):
    out = subprocess.run([symdump], cwd=corpus, input="\n".join(sample).encode("utf-8", "surrogateescape"), capture_output=True).stdout
    for line in out.decode("utf-8", "replace").splitlines():
        try:
            d = json.loads(line)
        except ValueError:
            continue
        syms[d["f"]] = [s[1] for s in d["s"] if isinstance(s[1], str)]

word = re.compile(rb"[A-Za-z_][A-Za-z0-9_]*")
words = {}
for f in sample:
    try:
        data = open(os.path.join(corpus, f), "rb").read()
    except OSError:
        continue
    ws = sorted({m.group().decode() for m in word.finditer(data)})
    words[f] = ws

dirs = sorted({os.path.dirname(f) for f in files if os.path.dirname(f)})
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import shq  # noqa: E402

q = shq.quote
repo = os.path.basename(os.path.abspath(corpus))


def typo(s):
    if len(s) < 2:
        return s + "z"
    i = rng.randrange(len(s))
    return s[:i] + s[i + 1:]


def relto(path, sub):
    # path relative to the subdirectory sub ("" = root)
    if not sub:
        return path
    return os.path.relpath(path, sub)


def pathform(p):
    r = rng.random()
    if r < 0.1:
        return "./" + p
    if r < 0.15:
        return f"../{repo}/" + p if "/" not in p and False else p
    return p


out = []
for _ in range(ncmd):
    f = rng.choice(sample)
    names = (syms.get(f) or []) + (words.get(f) or [])
    r = rng.random()
    if not names or r < 0.05:
        name = rng.choice(["a", "i", "x", "id", "_", "do", "if", "fn", "s", "T", "ok", "err", "self", "this"])
    else:
        name = rng.choice(names)
    sub = ""
    if rng.random() < 0.15 and dirs:
        d = os.path.dirname(f) if rng.random() < 0.6 and os.path.dirname(f) else rng.choice(dirs)
        sub = d
    args = ["refs"]
    r = rng.random()
    fs = syms.get(f) or []
    if r < 0.25 and fs:
        s = rng.choice(fs)
        args.append(pathform(relto(f, sub)) + ":" + s)
    elif r < 0.30:
        args.append(pathform(relto(f, sub)) + ":" + typo(name))
    elif r < 0.32:
        args.append(relto(f, sub) + ":")
    elif r < 0.34 and sub:
        args.append(f"../{os.path.basename(sub)}/" + os.path.basename(f) + ":" + name)
    else:
        args.append(name)
    if rng.random() < 0.3:
        d = os.path.dirname(f)
        choice = rng.random()
        if choice < 0.4 and d:
            scope = relto(d, sub)
        elif choice < 0.55:
            scope = os.path.basename(f)
        elif choice < 0.7 and len(dirs) > 1:
            scope = ",".join(relto(x, sub) for x in rng.sample(dirs, 2))
        elif choice < 0.8:
            scope = "./" + (relto(d, sub) if d else ".")
        elif choice < 0.9:
            scope = "nowhere/at/all"
        else:
            scope = "."
        if rng.random() < 0.5:
            args += ["--in", scope]
        else:
            args = args[:1] + ["--in", scope] + args[1:]
    for flag, p in (("--json", 0.25), ("--ballot", 0.2), ("--in-loop", 0.15)):
        if rng.random() < p:
            args.insert(rng.randrange(1, len(args) + 1), flag)
    line = " ".join(q(a) for a in args)
    out.append(("@" + q(sub) + " " if sub else "") + line)
print("\n".join(out))
