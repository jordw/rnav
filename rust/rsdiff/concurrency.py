#!/usr/bin/env python3
"""concurrency.py: the concurrency end-to-end checks, rnav processes racing
# go-only-begin
only (the Go tests concurrency_e2e_test.go, concurrency_set_e2e_test.go and
concurrency_vote_e2e_test.go, which interleave Go and Rust, need Go; this
needs none).
# go-only-else
# each other.
# go-only-end

  concurrency.py --rust <rnav> [--scratch DIR] [--only <substr>]

# go-only-begin
Every rnav process is the Rust binary (RNAV_RS_NATIVE: plan, commit and the
reads: orient, files, refs; RNAV_GO names a file that does not exist, so a
hand-off fails the check). Same invariants as the Go tests:
# go-only-else
# Invariants:
# go-only-end

- different files: two processes committing to two files at once, every
  commit lands;
- one file: two processes editing different lines of one file, each commit
  lands or is refused cleanly ("splice failed", retried), none lost, no
  temp/backup files left;
- index race: commits while another thread churns the index (forced full
  rebuilds, ticks after other files change, orient/files/refs), no edit
  lost, the index agrees with the tree afterwards;
- with --verify: each landed commit runs its slow .rnav/verify exactly once
  (exit 0, "verify: OK"), a refused one runs none;
- set: two processes `commit set`ting two keys of one JSON file;
- votes: two processes voting on one file through plan and a partial-vote
  commit (one renames, one drops lines with drop --match); every vote lands
  exactly once, an overtaken one is refused and re-voted, and no plan cache
  entry is left.

Scratch HOME/RNAV_HOME/TMPDIR; no real home is touched.
"""
import argparse
import glob
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "golden"))
import gharness as gh  # noqa: E402

NATIVE = "plan,commit,orient,files,refs"  # go-only


class Repo:
    def __init__(self, scratch, name, files, rs):
        base = os.path.join(scratch, name)
        if os.path.exists(base):
            shutil.rmtree(base)
        self.root, self.home = os.path.join(base, "repo"), os.path.join(base, "home")
        os.makedirs(self.root)
        os.makedirs(self.home)
        for rel, body in files.items():
            self.write(rel, body)
        gh.git_init(self.root)
        self.rs = rs
        # go-only-begin
        self.env = gh.side_env(os.environ, "rust", NATIVE, os.path.join(base, gh.NOGO))
        # go-only-else
        # self.env = dict(os.environ)
        # go-only-end
        self.env.update(RNAV_HOME=self.home, RNAV_VERIFY_CMD="", HOME=os.path.join(base, "h"),
                        USERPROFILE=os.path.join(base, "h"), TMPDIR=os.path.join(base, "tmp"), PWD=self.root)
        os.makedirs(self.env["TMPDIR"])
        self.env["PATH"] = gh.child_path(base, False)

    def write(self, rel, body):
        p = os.path.join(self.root, *rel.split("/"))
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "w", encoding="utf-8", newline="") as f:
            f.write(body)

    def read(self, rel):
        with open(os.path.join(self.root, *rel.split("/")), encoding="utf-8", newline="") as f:
            return f.read()

    def rnav(self, *args, stdin=None):
        p = subprocess.run([self.rs, *args], cwd=self.root, env=self.env, input=(stdin or "").encode(),
                           stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=300)
        return p.returncode, p.stdout.decode("utf-8", "replace")

    def must(self, *args):
        c, out = self.rnav(*args)
        if c != 0:
            raise AssertionError("rnav %s: exit %d\n%s" % (" ".join(args), c, out))
        return out

    def rnav_dirs(self):
        return sorted(glob.glob(os.path.join(self.home, "repos", "*")))


def go_files(n):
    files = {"go.mod": "module example.com/m\n\ngo 1.24\n"}
    for i in range(n):
        files["pkg/f%03d.go" % i] = ("package pkg\n\n// Func%03d is number %d.\nfunc Func%03d() int { return %d }\n\n"
                                     "type Type%03d struct{ N int }\n" % (i, i, i, i, i))
    return files


def counter_file(*keys):
    return "package pkg\n\nvar (\n" + "".join("\t%s = 0\n" % k for k in keys) + ")\n"


def counter_edits(r, file, key, k, verify=False):
    landed = refused = 0
    i = 0
    while i < k:
        args = ["commit", "replace", "--in", file] + (["--verify"] if verify else []) + \
               ["--old", "%s = %d\n" % (key, i), "--new", "%s = %d\n" % (key, i + 1)]
        code, out = r.rnav(*args)
        if verify:
            if code == 0 and "verify: OK (.rnav/verify)\n" in out:
                i, landed = i + 1, landed + 1
            elif code == 1 and "splice failed" in out and "verify:" not in out:
                refused += 1
            else:
                return landed, refused, ["%s edit %d: exit %d\n%s" % (key, i, code, out)]
            continue
        if code == 0:
            i, landed = i + 1, landed + 1
        elif code == 1 and "splice failed" in out:
            refused += 1
        else:
            return landed, refused, ["edit %d of %s: exit %d\n%s" % (i, file, code, out)]
    return landed, refused, []


def in_threads(*fns):
    res = [None] * len(fns)

    def run(i, f):
        try:
            res[i] = f()
        except Exception as e:  # noqa: BLE001
            res[i] = e
    ts = [threading.Thread(target=run, args=(i, f)) for i, f in enumerate(fns)]
    for t in ts:
        t.start()
    for t in ts:
        t.join()
    for x in res:
        if isinstance(x, Exception):
            raise x
    return res


def t_different_files(scratch, rs):
    files = go_files(20)
    files["pkg/a.go"], files["pkg/b.go"] = counter_file("A"), counter_file("B")
    r = Repo(scratch, "different-files", files, rs)
    r.must("orient", "Func001")
    k = 12
    res = in_threads(lambda: counter_edits(r, "pkg/a.go", "A", k), lambda: counter_edits(r, "pkg/b.go", "B", k))
    bad = res[0][2] + res[1][2]
    for f, key in (("pkg/a.go", "A"), ("pkg/b.go", "B")):
        if r.read(f) != counter_file(key).replace("%s = 0" % key, "%s = %d" % (key, k), 1):
            bad.append("%s:\n%s" % (f, r.read(f)))
    return bad, ""


def t_one_file(scratch, rs):
    files = go_files(5)
    files["pkg/c.go"] = counter_file("A", "B")
    r = Repo(scratch, "one-file", files, rs)
    r.must("orient", "Func001")
    k = 15
    (la, ra, ba), (lb, rb, bb) = in_threads(lambda: counter_edits(r, "pkg/c.go", "A", k),
                                           lambda: counter_edits(r, "pkg/c.go", "B", k))
    bad = ba + bb
    want = counter_file("A", "B").replace("A = 0", "A = %d" % la).replace("B = 0", "B = %d" % lb)
    if r.read("pkg/c.go") != want:
        bad.append("c.go after %d A and %d B commits reported landed (a lost edit?):\n%s" % (la, lb, r.read("pkg/c.go")))
    left = glob.glob(os.path.join(r.root, "pkg", ".rnav-*"))
    if left:
        bad.append("temp/backup files left behind: %s" % left)
    return bad, "refused and retried: %d A, %d B" % (ra, rb)


def t_index_race(scratch, rs):
    files = go_files(150)
    files["pkg/a.go"] = counter_file("A")
    r = Repo(scratch, "index-race", files, rs)
    r.must("orient", "Func001")
    dirs = r.rnav_dirs()
    if len(dirs) != 1:
        return ["want one index dir under RNAV_HOME, have %s" % dirs], ""
    k = 30
    done = threading.Event()
    bad, churns = [], [0]
    lock = threading.Lock()

    def churn():
        n = 0
        while not done.is_set():
            if n % 2 == 0:
                try:
                    os.remove(os.path.join(dirs[0], "extractor-version"))  # forces a full rebuild
                except OSError:
                    pass
            else:
                f = "pkg/f%03d.go" % (n % 150)
                r.write(f, r.read(f).replace("struct{ N int }", "struct{ N int; M%d int }" % n, 1))
            for args in (("orient", "Func002"), ("files", "Type003"), ("refs", "Func004")):
                c, out = r.rnav(*args)
                if c != 0:
                    with lock:
                        bad.append("rnav %s during commits: exit %d\n%s" % (" ".join(args), c, out))
            n += 1
        churns[0] = n

    t = threading.Thread(target=churn)
    t.start()
    try:
        _, _, cbad = counter_edits(r, "pkg/a.go", "A", k)
        bad += cbad
        r.must("commit", "insert", "--after", "pkg/a.go", "--content", "\nfunc AddedLate() int { return A }\n")
        time.sleep(0.2)
    finally:
        done.set()
        t.join()
    got = r.read("pkg/a.go")
    if "A = %d\n" % k not in got or "func AddedLate()" not in got:
        bad.append("a.go lost an edit:\n%s" % got)
    for args, want in ((("orient", "AddedLate"), "pkg/a.go"), (("orient", "Func149"), "pkg/f149.go"),
                       (("files", "M1 int"), "pkg/f001.go")):
        out = r.must(*args)
        if want not in out:
            bad.append("%s after the race:\n%s" % (" ".join(args), out))
    return bad, "%d index churns (full rebuilds and ticks) alongside %d commits" % (churns[0], k + 1)


def t_with_verify(scratch, rs):
    if not shutil.which("sh"):
        return [], "skipped: no sh"
    files = go_files(3)
    files["pkg/c.go"] = counter_file("A", "B")
    files[".rnav/verify"] = "#!/bin/sh\nsleep 0.1\necho \"$RNAV_CHANGED_FILES\" >> checks.log\ngrep -q 'A = ' pkg/c.go\n"
    r = Repo(scratch, "with-verify", files, rs)
    os.chmod(os.path.join(r.root, ".rnav", "verify"), 0o755)
    k = 6
    (la, ra, ba), (lb, rb, bb) = in_threads(lambda: counter_edits(r, "pkg/c.go", "A", k, verify=True),
                                           lambda: counter_edits(r, "pkg/c.go", "B", k, verify=True))
    bad = ba + bb
    want = counter_file("A", "B").replace("A = 0", "A = %d" % k).replace("B = 0", "B = %d" % k)
    if r.read("pkg/c.go") != want:
        bad.append("c.go lost an edit:\n%s" % r.read("pkg/c.go"))
    log = r.read("checks.log") if os.path.exists(os.path.join(r.root, "checks.log")) else ""
    if log != "pkg/c.go\n" * (la + lb):
        bad.append("want one check per landed commit (%d), checks.log:\n%s" % (la + lb, log))
    return bad, "refused and retried: %d A, %d B" % (ra, rb)


def set_counter(r, file, key, k):
    landed = refused = 0
    i = 0
    while i < k:
        code, out = r.rnav("commit", "set", file, key, str(i + 1))
        if code == 0:
            i, landed = i + 1, landed + 1
        elif code == 1 and "splice failed" in out:
            refused += 1
        else:
            return landed, refused, ["set %s=%d: exit %d\n%s" % (key, i + 1, code, out)]
    return landed, refused, []


def t_sets(scratch, rs):
    files = go_files(3)
    files["cfg/c.json"] = "{\n  \"A\": 0,\n  \"B\": 0\n}\n"
    r = Repo(scratch, "sets", files, rs)
    k = 15
    (la, ra, ba), (lb, rb, bb) = in_threads(lambda: set_counter(r, "cfg/c.json", "A", k),
                                           lambda: set_counter(r, "cfg/c.json", "B", k))
    bad = ba + bb
    if r.read("cfg/c.json") != "{\n  \"A\": %d,\n  \"B\": %d\n}\n" % (k, k):
        bad.append("c.json (a lost set?):\n%s" % r.read("cfg/c.json"))
    left = glob.glob(os.path.join(r.root, "cfg", ".rnav-*"))
    if left:
        bad.append("temp/backup files left behind: %s" % left)
    return bad, "refused and retried: %d A, %d B" % (ra, rb)


def vote_edits(r, k, done, step):
    """k plan-then-commit votes (a one-candidate ballot voted "1"). A vote
    another process overtook is refused (exit 1: "stale plan" when the tree
    moved between plan and commit, "splice failed" when it moved under the
    commit itself; exit 2 when the other commit's backup copy was on disk
    and added candidates the mask does not cover) and is planned again."""
    landed = refused = 0
    i = 0
    while i < k:
        plan, commit = step(i)
        code, out = r.rnav(*plan)
        if code != 0:
            return landed, refused, ["vote %d: %s: exit %d\n%s" % (i, plan, code, out)]
        code, out = r.rnav(*commit)
        if code == 0 and done in out:
            i, landed = i + 1, landed + 1
        elif code == 1 and ("stale plan" in out or "splice failed" in out):
            refused += 1
        elif code == 2 and "code candidates" in out and "Nothing applied" in out:
            refused += 1
        else:
            return landed, refused, ["vote %d: %s: exit %d\n%s" % (i, commit, code, out)]
    return landed, refused, []


def t_votes(scratch, rs):
    k = 10
    body = "package pkg\n\nvar VoteA0 = 0\n\n" + "".join("var DropB%d = %d\n" % (i, i) for i in range(k)) + "\nvar Tail = 1\n"
    r = Repo(scratch, "votes", {"go.mod": "module example.com/m\n\ngo 1.24\n", "pkg/v.go": body}, rs)

    def rename(i):
        o, n = "VoteA%d" % i, "VoteA%d" % (i + 1)
        return ["plan", "rename", o, "--to", n], ["commit", "rename", o, "--to", n, "1"]

    def drop(i):
        m = "DropB%d =" % i
        return ["plan", "drop", "--match", m], ["commit", "drop", "--match", m, "1"]
    (la, ra, ba), (lb, rb, bb) = in_threads(lambda: vote_edits(r, k, "committed 1/1", rename),
                                           lambda: vote_edits(r, k, "dropped 1/1", drop))
    bad = ba + bb
    want = "package pkg\n\nvar VoteA%d = 0\n\nvar Tail = 1\n" % k
    if r.read("pkg/v.go") != want:
        bad.append("v.go after %d renames and %d drops reported landed:\n%s\nwant:\n%s" % (la, lb, r.read("pkg/v.go"), want))
    left = glob.glob(os.path.join(r.home, "repos", "*", "plans", "*"))
    if left:
        bad.append("plan cache entries left after every vote landed: %s" % left)
    return bad, "refused and re-voted: %d A, %d B" % (ra, rb)


TESTS = [("CommitsToDifferentFiles", t_different_files), ("CommitsToOneFile", t_one_file),
         ("CommitRacesIndexRebuild", t_index_race), ("CommitsWithVerify", t_with_verify), ("SetsToOneFile", t_sets),
         ("VotesOnOneFile", t_votes)]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--rust", required=True)
    ap.add_argument("--scratch")
    ap.add_argument("--only", default="")
    a = ap.parse_args()
    rs = os.path.abspath(a.rust)
    scratch = os.path.abspath(a.scratch or tempfile.mkdtemp(prefix="rnav-concurrency-"))
    os.makedirs(scratch, exist_ok=True)
    failed = 0
    for name, fn in TESTS:
        if a.only and a.only not in name:
            continue
        t0 = time.time()
        try:
            bad, note = fn(scratch, rs)
        except AssertionError as e:
            bad, note = [str(e)], ""
        status = "FAIL" if bad else "ok  "
        print("%s TestConcurrent_%s (%.1fs)%s" % (status, name, time.time() - t0, ("  " + note) if note else ""))
        for b in bad[:10]:
            print("    " + b.replace("\n", "\n    ")[:2000])
        failed += bool(bad)
    print("concurrency (Rust processes only): %d tests, %d failed" % (sum(1 for n, _ in TESTS if a.only in n), failed))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
