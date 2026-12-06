#!/usr/bin/env python3
"""gen_changed.py <repo> <count> <seed>: random `rnav changed` command lines
(an rsdiff list) over <repo>'s own git history: single commits (merges and
the root included), a..b and a...b ranges in both directions, --since,
--json, --in with the repo's directories and files (relative, from a
subdirectory, absolute via $corpus), and subdirectory working dirs.
Read-only: the work tree is whatever it is when the list runs."""
import random
import subprocess
import sys


def git(repo, *args):
    return subprocess.run(["git", "-C", repo, *args], capture_output=True, check=True).stdout.decode("utf-8", "replace")


def main():
    repo, count, seed = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
    rnd = random.Random(seed)
    revs = git(repo, "rev-list", "--all").split()
    merges = git(repo, "rev-list", "--merges", "--all").split()
    roots = git(repo, "rev-list", "--max-parents=0", "--all").split()
    tags = git(repo, "tag").split()
    files = [f for f in git(repo, "ls-files").splitlines() if f and " " not in f and "'" not in f]
    dirs = sorted({f.rsplit("/", 1)[0] for f in files if "/" in f})
    if not revs:
        sys.exit("no commits")

    def rev():
        r = rnd.random()
        if r < 0.1 and merges:
            return rnd.choice(merges)[:rnd.choice([7, 12, 40])]
        if r < 0.15 and roots:
            return rnd.choice(roots)[:12]
        if r < 0.2 and tags:
            return rnd.choice(tags)
        if r < 0.35:
            return "HEAD~%d" % rnd.randrange(0, min(len(revs), 60))
        return rnd.choice(revs[:400])[:rnd.choice([7, 9, 12, 40])]

    def scope(sub):
        r = rnd.random()
        if r < 0.4 and dirs:
            d = rnd.choice(dirs)
        elif r < 0.6 and files:
            d = rnd.choice(files)
        elif r < 0.7 and dirs:
            return '"$corpus/%s"' % rnd.choice(dirs)
        elif r < 0.75:
            return rnd.choice([".", "..", "nonexistent", "./"])
        else:
            return None
        if sub:
            depth = sub.count("/") + 1
            d = "../" * depth + d
        return d

    out = []
    for _ in range(count):
        sub = rnd.choice(dirs) if dirs and rnd.random() < 0.25 else ""
        form = rnd.random()
        if form < 0.35:
            args = ["changed", rev()]
        elif form < 0.55:
            args = ["changed", "%s..%s" % (rev(), rev())]
        elif form < 0.65:
            args = ["changed", "%s...%s" % (rev(), rev())]
        elif form < 0.8:
            args = ["changed", "--since", rev()]
        else:
            args = ["changed"]
        if rnd.random() < 0.4:
            args.append("--json")
        if rnd.random() < 0.35:
            s = scope(sub)
            if s:
                args += ["--in", s]
        line = " ".join(args)
        out.append(("@%s " % sub if sub else "") + line)
    print("# generated: gen_changed.py %s %d %d" % (repo, count, seed))
    print("\n".join(out))


if __name__ == "__main__":
    main()
