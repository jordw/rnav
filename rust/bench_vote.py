#!/usr/bin/env python3
"""bench_vote.py: the voted edits' speed, Go vs Rust (rust/SPIKE-step4c-rename.md).

  bench_vote.py deletions <rnav-go> <rnav> <scratch> [k ...]
      One file with k matching lines (each followed by a blank line, so every
      deletion closes a gap): `plan drop --match` and `commit drop --match`
      (accept all), Go, Rust, and Rust with the generated splice called once
      for the whole file (RNAV_RS_SPLICE_WHOLE=1, the quadratic path). The
      tree is restored (git checkout) after every commit; outputs and the
      resulting bytes are checked equal.
  bench_vote.py rename <rnav-go> <rnav> <git corpus> <rounds> <name> [<name> ...]
      `plan rename <name> --to <name>X` on a big corpus, warm, Go and Rust
      alternating, each with its own RNAV_HOME seeded from one Go-built
      index: wall ms, median (min) of the rounds.

A scratch HOME for every run; nothing outside the scratch dirs is written."""
import hashlib, os, shutil, statistics, subprocess, sys, time


def timed(argv, cwd, env):
    t = time.perf_counter()
    p = subprocess.run(argv, cwd=cwd, env=env, capture_output=True, timeout=7200)
    return (time.perf_counter() - t) * 1000, p


def env_for(scratch, home, **kw):
    e = dict(os.environ, HOME=os.path.join(scratch, "userhome"), USERPROFILE=os.path.join(scratch, "userhome"),
             RNAV_HOME=home, RNAV_VERIFY_CMD="", **kw)
    e.pop("RNAV_RS_NATIVE", None)
    e.update(kw)
    return e


def deletions(go, rs, scratch, ks):
    os.makedirs(os.path.join(scratch, "userhome"), exist_ok=True)
    print("| k deletions | plan Go | plan Rust | commit Go | commit Rust | commit Rust, whole-file splice |")
    print("|---:|---:|---:|---:|---:|---:|")
    for k in ks:
        repo = os.path.join(scratch, "del%d" % k)
        if os.path.exists(repo):
            shutil.rmtree(repo)
        os.makedirs(repo)
        with open(os.path.join(repo, "big.txt"), "w") as f:
            for i in range(k):
                f.write("keep %d\nDROP %d\n\n" % (i, i))
        subprocess.run("git init -q && git add -A && git -c user.name=t -c user.email=t@t commit -qm i",
                       shell=True, cwd=repo, check=True)
        sides = {
            "go": (go, env_for(scratch, os.path.join(scratch, "h-go"))),
            "rs": (rs, env_for(scratch, os.path.join(scratch, "h-rs"), RNAV_RS_NATIVE="plan,commit")),
            "rs-whole": (rs, env_for(scratch, os.path.join(scratch, "h-rsw"), RNAV_RS_NATIVE="plan,commit",
                                     RNAV_RS_SPLICE_WHOLE="1")),
        }
        row, results = {}, {}
        for name, (b, e) in sides.items():
            if name != "rs-whole":
                row["plan " + name], p = timed([b, "plan", "drop", "--match", "DROP"], repo, e)
            if name == "rs-whole" and k > 20000:
                row["commit " + name] = None  # minutes; the 20k row shows the curve
                continue
            row["commit " + name], p = timed([b, "commit", "drop", "--match", "DROP"], repo, e)
            results[name] = (p.returncode, p.stdout, p.stderr, hashlib.sha256(open(os.path.join(repo, "big.txt"), "rb").read()).hexdigest())
            subprocess.run(["git", "checkout", "-q", "--", "."], cwd=repo, check=True)
        same = all(r == results["go"] for r in results.values())
        fmt = lambda v: "—" if v is None else "%.0f" % v
        print("| %d | %s | %s | %s | %s | %s |%s" % (k, fmt(row["plan go"]), fmt(row["plan rs"]), fmt(row["commit go"]),
                                                  fmt(row["commit rs"]), fmt(row.get("commit rs-whole")),
                                                  "" if same else "  OUTPUTS DIFFER"))
        shutil.rmtree(repo)


def rename(go, rs, corpus, rounds, names, scratch):
    os.makedirs(os.path.join(scratch, "userhome"), exist_ok=True)
    seed = os.path.join(scratch, "rh-seed")
    if not os.path.isdir(seed):
        timed([go, "files", "zzzz_seed"], corpus, env_for(scratch, seed))
    homes = {}
    for s in ("go", "rs"):
        homes[s] = os.path.join(scratch, "rh-" + s)
        if os.path.exists(homes[s]):
            shutil.rmtree(homes[s])
        shutil.copytree(seed, homes[s])
    envs = {"go": env_for(scratch, homes["go"]), "rs": env_for(scratch, homes["rs"], RNAV_RS_NATIVE="plan,commit")}
    print("| plan rename | ballot | Go ms | Rust ms | Go/Rust |")
    print("|---|---:|---:|---:|---:|")
    for name in names:
        t = {"go": [], "rs": []}
        outs = {}
        for _ in range(rounds):
            for s, b in (("go", go), ("rs", rs)):
                ms, p = timed([b, "plan", "rename", name, "--to", name + "X"], corpus, envs[s])
                t[s].append(ms)
                outs[s] = (p.returncode, p.stdout, p.stderr)
        n = outs["go"][2].decode("utf-8", "replace").split("plan — ")[-1].split(" ")[0]
        g, r = statistics.median(t["go"]), statistics.median(t["rs"])
        print("| %s | %s | %.0f (%.0f) | %.0f (%.0f) | %.2fx |%s" % (name, n, g, min(t["go"]), r, min(t["rs"]), g / r,
                                                               "" if outs["go"] == outs["rs"] else "  OUTPUTS DIFFER"))


if __name__ == "__main__":
    if len(sys.argv) < 5:
        sys.exit(__doc__)
    if sys.argv[1] == "deletions":
        deletions(os.path.abspath(sys.argv[2]), os.path.abspath(sys.argv[3]), os.path.abspath(sys.argv[4]),
                  [int(x) for x in sys.argv[5:]] or [1000, 5000, 20000, 50000])
    else:
        rename(os.path.abspath(sys.argv[2]), os.path.abspath(sys.argv[3]), os.path.abspath(sys.argv[4]),
               int(sys.argv[5]), sys.argv[6:], os.path.join(os.path.dirname(os.path.abspath(sys.argv[4])), "bench-vote-scratch"))
