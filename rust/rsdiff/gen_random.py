#!/usr/bin/env python3
"""gen_random.py <corpus> <n> <seed>: print n random `files` command lines
for scripts/rsdiff, sampled from the corpus itself (so most of them hit):
substrings of random lines (punctuation, spaces, unicode included),
identifiers, random flag combinations, scopes taken from real directories,
regexes built from escaped samples, and globs from real extensions."""
import os, random, re, shlex, subprocess, sys
# The harness dir as the pinned corpus spells it (rnav at PIN), never relaid out.
HARNESS_IN_CORPUS = "rust/rsdiff/"  # relayout:keep

corpus, n, seed = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
rng = random.Random(seed)
files = subprocess.run(["git", "ls-files"], cwd=corpus, capture_output=True, text=True).stdout.split("\n")
files = [f for f in files if f and not f.startswith(HARNESS_IN_CORPUS)]
dirs = sorted({os.path.dirname(f) for f in files if os.path.dirname(f)})
exts = sorted({os.path.splitext(f)[1] for f in files if os.path.splitext(f)[1]})


def sample_line():
    for _ in range(50):
        f = rng.choice(files)
        try:
            data = open(os.path.join(corpus, f), "rb").read(200000)
        except OSError:
            continue
        if b"\0" in data[:8000]:
            continue
        lines = [l for l in data.split(b"\n") if l.strip()]
        if lines:
            return rng.choice(lines).decode("utf-8", "replace").replace("�", "").rstrip("\r"), f
    return "TODO", files[0]


def literal():
    line, f = sample_line()
    k = rng.choice(["ident", "sub", "sub", "short"])
    if k == "ident":
        ids = re.findall(r"[A-Za-z_][A-Za-z0-9_]{2,}", line)
        return (rng.choice(ids) if ids else line.strip()[:12]), f
    if k == "short":
        s = line.strip()
        i = rng.randrange(max(1, len(s)))
        return s[i:i + rng.randint(1, 3)] or "x", f
    s = line.strip()
    i = rng.randrange(max(1, len(s)))
    return s[i:i + rng.randint(4, 30)] or "x", f


def scope(f):
    r = rng.random()
    if r < 0.4:
        return os.path.dirname(f) or "."
    if r < 0.6:
        return os.path.basename(f)
    if r < 0.8:
        return rng.choice(dirs) if dirs else "."
    return ",".join(rng.sample(dirs, min(2, len(dirs)))) if dirs else "."


for _ in range(n):
    kind = rng.random()
    args = ["files"]
    if kind < 0.12:
        e = rng.choice(exts) if exts else ".go"
        g = rng.choice([f"**/*{e}", f"**/{rng.choice(['a','b','c','s','t'])}*{e}", f"*/*{e}", f"{rng.choice(dirs) if dirs else 'x'}/**"])
        args.append(g)
        if rng.random() < 0.3:
            args += ["--in", rng.choice(dirs) if dirs else "."]
        if rng.random() < 0.3:
            args.append(rng.choice(["--json", "--ballot"]))
    else:
        pat, f = literal()
        if kind < 0.3:
            # regex from an escaped sample, with some operators
            esc = re.escape(pat)
            esc = esc.replace("\\ ", " ")
            pat = rng.choice([esc, esc + r"\w*", "^\\s*" + esc, esc + "|" + re.escape(literal()[0]), "(?i)" + esc])
            args.append("--regex")
        if pat.startswith("-"):
            args.append("--")
        args.append(pat)
        if rng.random() < 0.15:
            p2, _ = literal()
            if not p2.startswith("-"):
                args.append(p2)
        for flag, p in [("--word", 0.15), ("--json", 0.25), ("--ballot", 0.08), ("--in-loop", 0.08)]:
            if rng.random() < p:
                args.append(flag)
        if rng.random() < 0.35:
            args += ["--in", scope(f)]
        if rng.random() < 0.15:
            args += ["--context", str(rng.randint(0, 6))]
    # flags may come before the pattern too
    print(" ".join(shlex.quote(a) for a in args))
