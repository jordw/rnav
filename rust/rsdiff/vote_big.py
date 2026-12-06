#!/usr/bin/env python3
"""vote_big.py: the voted edits on a big corpus, Go vs Rust
(rust/SPIKE-step4c-rename.md).

  vote_big.py --go <rnav-go> --rust <rnav> --corpus <git tree> [-n N] [--seed S]
              [--commits F] --scratch DIR

Names come from the corpus itself: the symbols of sampled files (symdump,
round-robin over extensions), raw words of those files (names that live only
in comments and strings), and short names. Each case is a `plan rename`
(sometimes --in the file's dir or basename, --round tight|wide, --substring,
--expand) or a `plan drop --match` (a token or a piece of a line), run by Go
and by Rust (RNAV_RS_NATIVE=plan,commit) in the same tree, each with its own
RNAV_HOME (both seeded with one Go-built index, so ContentFilter runs) and a
scratch HOME. stdout, stderr and the exit code must be identical, and so must
the plan cache each side wrote.

A share of the cases (--commits) then commit: `--code` (with --force now and
then), or a mask voted at random on the ballot Go printed. Go commits, the
tree's change is recorded (git status and git diff --binary), the tree is
restored (git checkout), Rust commits the same, and the outputs and the two
changes must be identical. The corpus must be a clean git work tree whose
index holds the exact bytes of the files (so `git checkout` restores them
byte for byte): nested .gitattributes with eol rules (text=auto, eol=crlf)
would otherwise normalise a restored file, and Rust would commit on another
tree than Go did. Prepare it once with

  printf '* -text -eol -filter -ident -working-tree-encoding\n' > .git/info/attributes
  git config core.autocrlf false && git add --renormalize . && git commit -qm exact

and track the files git ignores (rnav's walk and git do not always agree on
an ignore rule, and an ignored file a commit edits is not restored):
`git add -f` each `!!` path of `git status --porcelain --ignored`, commit.
The tree is restored after every commit, and checked clean.
"""
import argparse, collections, hashlib, json, os, random, re, shutil, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))
WORD = re.compile(rb"[A-Za-z_][A-Za-z0-9_]*")


def sample_names(corpus, n, rng, symdump):
    ls = subprocess.run(["git", "ls-files", "-z"], cwd=corpus, capture_output=True).stdout.split(b"\0")
    files = []
    for f in ls:
        try:
            f = f.decode()
        except UnicodeDecodeError:
            continue
        p = os.path.join(corpus, f)
        if f and "\n" not in f and os.path.isfile(p) and not os.path.islink(p) and os.path.getsize(p) <= (1 << 20):
            files.append(f)
    by_ext = collections.defaultdict(list)
    for f in files:
        by_ext[os.path.splitext(f)[1].lower()].append(f)
    sample = []
    exts = sorted(by_ext)
    while len(sample) < max(1, n // 2) and any(by_ext.values()):
        for e in exts:
            if by_ext[e] and len(sample) < max(1, n // 2):
                sample.append(by_ext[e].pop(rng.randrange(len(by_ext[e]))))
    syms = {}
    if os.path.exists(symdump):
        out = subprocess.run([symdump], cwd=corpus, input="\n".join(sample).encode(), capture_output=True).stdout
        for line in out.decode("utf-8", "replace").splitlines():
            try:
                d = json.loads(line)
            except ValueError:
                continue
            syms[d["f"]] = [s[1] for s in d["s"] if isinstance(s[1], str) and s[1]]
    picks = []
    for f in sample:
        data = open(os.path.join(corpus, f), "rb").read()
        words = sorted(set(w.decode() for w in WORD.findall(data) if len(w) <= 40))
        lines = [l.strip() for l in data.split(b"\n") if l.strip() and b"\0" not in l]
        picks.append((f, syms.get(f) or [], words, lines))
    return picks


def run(binary, corpus, argv, env):
    p = subprocess.run([binary] + argv, cwd=corpus, capture_output=True, env=env, timeout=1800)
    return p.returncode, p.stdout, p.stderr


def tree_change(corpus):
    st = subprocess.run(["git", "status", "--porcelain", "-z", "--untracked-files=all"], cwd=corpus,
                        capture_output=True).stdout
    d = subprocess.run(["git", "diff", "--binary"], cwd=corpus, capture_output=True).stdout
    return hashlib.sha256(st).hexdigest()[:16], hashlib.sha256(d).hexdigest()[:16], st.count(b"\0")


def restore(corpus):
    subprocess.run(["git", "checkout", "-q", "--", "."], cwd=corpus, check=True)
    subprocess.run(["git", "clean", "-fdq"], cwd=corpus, check=True)
    if subprocess.run(["git", "status", "--porcelain", "--ignored"], cwd=corpus, capture_output=True).stdout:
        sys.exit("vote_big: the corpus is not clean after a restore")


def clear_plans(home):
    for dp, dn, _ in os.walk(home):
        if "plans" in dn:
            shutil.rmtree(os.path.join(dp, "plans"))


def plans(home):
    out = {}
    for dp, _, fn in os.walk(home):
        if os.path.basename(dp) == "plans":
            for f in fn:
                out[f] = open(os.path.join(dp, f), "rb").read()
    return out


def ballot_counts(out):
    total = code = 0
    tail = False
    for line in out.split(b"\n"):
        if line.startswith("— comment/string".encode()):
            tail = True
        elif re.match(rb"\[\d+\] ", line):
            total += 1
            code += 0 if tail else 1
    return total, code


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--go", required=True)
    ap.add_argument("--rust", required=True)
    ap.add_argument("--corpus", required=True)
    ap.add_argument("-n", type=int, default=100)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--commits", type=float, default=0.15)
    ap.add_argument("--scratch", required=True)
    ap.add_argument("--symdump", default=os.path.join(HERE, "..", "target", "release", "symdump"))
    a = ap.parse_args()
    corpus, scratch = os.path.abspath(a.corpus), os.path.abspath(a.scratch)
    go, rs = os.path.abspath(a.go), os.path.abspath(a.rust)
    if subprocess.run(["git", "status", "--porcelain", "--ignored"], cwd=corpus, capture_output=True).stdout:
        sys.exit("vote_big: the corpus work tree is not clean, or holds ignored files (see --help)")
    attrs = os.path.join(corpus, ".git", "info", "attributes")
    if "-text" not in (open(attrs).read() if os.path.exists(attrs) else ""):
        sys.exit("vote_big: prepare the corpus so git restores exact bytes (see --help)")
    rng = random.Random(a.seed)
    os.makedirs(scratch, exist_ok=True)
    userhome = os.path.join(scratch, "userhome")
    os.makedirs(userhome, exist_ok=True)
    base = dict(os.environ, HOME=userhome, USERPROFILE=userhome, RNAV_VERIFY_CMD="", PWD=corpus)
    base.pop("RNAV_RS_NATIVE", None)
    homes = {s: os.path.join(scratch, "home-" + s) for s in ("go", "rs")}
    # One Go-built index, copied into both homes (same root, same key).
    seedhome = os.path.join(scratch, "home-seed")
    if not os.path.isdir(seedhome):
        run(go, corpus, ["files", "zzzz_seed_the_index"], dict(base, RNAV_HOME=seedhome))
    for h in homes.values():
        if os.path.exists(h):
            shutil.rmtree(h)
        shutil.copytree(seedhome, h)
    envs = {"go": dict(base, RNAV_HOME=homes["go"]),
            "rs": dict(base, RNAV_HOME=homes["rs"], RNAV_RS_NATIVE="plan,commit", RNAV_GO="/nonexistent-rnav-go")}
    bins = {"go": go, "rs": rs}
    picks = sample_names(corpus, a.n, rng, a.symdump)
    diffs, kinds, codes = [], collections.Counter(), collections.Counter()
    ballot_sizes = []
    killed = []
    for i in range(a.n):
        f, syms, words, lines = rng.choice(picks)
        r = rng.random()
        flags = []
        if rng.random() < 0.2:
            flags += ["--in", rng.choice([os.path.dirname(f) or ".", os.path.basename(f), f])]
        if r < 0.7:
            pool = syms if syms and rng.random() < 0.6 else words
            name = rng.choice(pool) if pool else "x"
            if rng.random() < 0.05:
                name = rng.choice(["i", "x", "if", "id", "fn"])
            new = name + "Renamed"
            intent = ["rename", name, "--to", new]
            if rng.random() < 0.08:
                flags.append("--substring")
            if rng.random() < 0.1:
                flags += ["--round", rng.choice(["tight", "wide"])]
            kind = "rename" + (" --substring" if "--substring" in flags else "")
        else:
            if lines and rng.random() < 0.5:
                l = rng.choice(lines).decode("utf-8", "replace")
                s = rng.randrange(len(l))
                m = l[s:s + rng.randint(4, 16)].replace("\0", "") or "TODO"
            else:
                m = rng.choice(words) if words else "TODO"
            intent = ["drop", "--match", m]
            kind = "drop --match"
        kinds[kind] += 1
        plan = ["plan"] + intent + flags
        for h in homes.values():  # each case's plan cache on its own
            clear_plans(h)
        if intent[0] == "rename" and rng.random() < 0.05:
            plan += ["--expand", rng.choice(["0", "0,1,2", "all"])]
        res = {s: run(bins[s], corpus, plan, envs[s]) for s in ("go", "rs")}
        codes[(kind, "plan", res["go"][0])] += 1
        if -9 in (res["go"][0], res["rs"][0]):
            killed.append(plan)  # out of memory on a huge ballot: not an outcome to compare
            continue
        if res["go"] != res["rs"]:
            diffs.append({"cmd": plan, "go": [res["go"][0], res["go"][2][-600:].decode("utf-8", "replace")],
                          "rs": [res["rs"][0], res["rs"][2][-600:].decode("utf-8", "replace")],
                          "stdout_same": res["go"][1] == res["rs"][1]})
            continue
        total, ncode = ballot_counts(res["go"][1])
        ballot_sizes.append(total)
        if plans(homes["go"]) != plans(homes["rs"]):
            diffs.append({"cmd": plan, "plan cache": "differs"})
        if res["go"][0] != 0 or rng.random() >= a.commits or "--expand" in plan or total > 100000:
            continue  # (a mask for 100k+ candidates would pass the kernel's 128 KiB argument limit)
        commit = ["commit"] + intent + flags
        if intent[0] == "rename" and rng.random() < 0.4:
            commit.append("--code")
            if rng.random() < 0.3:
                commit.append("--force")
        else:
            n = total if rng.random() < 0.5 else ncode
            commit.append("".join(rng.choices("110?", k=n)))
        out = {}
        for s in ("go", "rs"):
            c = run(bins[s], corpus, commit, envs[s])
            out[s] = (c, tree_change(corpus))
            restore(corpus)
        codes[(kind, "commit", out["go"][0][0])] += 1
        if -9 in (out["go"][0][0], out["rs"][0][0]):
            killed.append(commit[:4])
            continue
        if out["go"] != out["rs"]:
            diffs.append({"cmd": commit, "go": [out["go"][0][0], out["go"][0][2][-600:].decode("utf-8", "replace"), out["go"][1]],
                          "rs": [out["rs"][0][0], out["rs"][0][2][-600:].decode("utf-8", "replace"), out["rs"][1]]})
        elif out["go"][1][2]:
            codes[(kind, "commit changed files", "")] += out["go"][1][2]
    ballot_sizes.sort()
    print(json.dumps({"corpus": corpus, "cases": a.n, "kinds": dict(kinds),
                      "go_exit_codes": {" ".join(map(str, k)): v for k, v in sorted(codes.items(), key=str)},
                      "ballot_sizes": {"max": ballot_sizes[-1] if ballot_sizes else 0,
                                       "median": ballot_sizes[len(ballot_sizes) // 2] if ballot_sizes else 0,
                                       "over_1000": sum(1 for b in ballot_sizes if b > 1000)},
                      "killed (SIGKILL, memory; not compared)": len(killed), "killed_examples": killed[:5],
                      "diffs": len(diffs), "examples": diffs[:5]}, indent=1))
    sys.exit(1 if diffs else 0)


if __name__ == "__main__":
    main()
