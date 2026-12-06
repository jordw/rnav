#!/usr/bin/env python3
"""materialize.py: the pinned "this repo" corpus, the same bytes on every run.

# go-only-begin
The Go-vs-Rust harnesses ran on this repo's live tree and history. Goldens
cannot: the tree moves with every commit (and loses its Go sources at the
cutover). So the corpus is rnav itself frozen at PIN, shipped as a git bundle
# go-only-else
# Goldens cannot run on this repo's live tree and history: they move with every
# commit. So the corpus is rnav itself frozen at PIN, shipped as a git bundle
# go-only-end
(rnav.bundle, the history up to PIN).

    materialize.py <dest> [--history | --fresh]

  --history (default)  a clone of the bundle with PIN checked out on branch
                       main: real commit ids, the whole history (`changed`)
  --fresh              PIN's tree alone, committed once to a new repo with a
                       fixed author, committer and date (a fixed commit id):
                       the "git archive HEAD | git init" scratch copies

Either way: no remote, no hooks, autocrlf off, no gc or maintenance, and
every file under <dest> (work tree and .git, directories too) gets mtime
MTIME, except .git/index (refreshed, then GIT_INDEX_MTIME = MTIME+60), so the index's file table and .git/index stamp are the same
bytes on every run. <dest> must not exist or be empty. Prints <dest>.
"""
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
BUNDLE = os.path.join(HERE, "rnav.bundle")
PIN = "e5dc04ad6b868dece9cc53c81301801c0068b590"
MTIME = 1767225600  # 2026-01-01T00:00:00Z
GIT_INDEX_MTIME = MTIME + 60
DATE = "2026-01-01T00:00:00Z"
GITCFG = ["-c", "core.autocrlf=false", "-c", "gc.auto=0", "-c", "maintenance.auto=false",
          "-c", "init.defaultBranch=main", "-c", "core.hooksPath=/dev/null"]
ENV = dict(os.environ, GIT_AUTHOR_NAME="rnav golden", GIT_AUTHOR_EMAIL="golden@rnav.invalid",
           GIT_COMMITTER_NAME="rnav golden", GIT_COMMITTER_EMAIL="golden@rnav.invalid",
           GIT_AUTHOR_DATE=DATE, GIT_COMMITTER_DATE=DATE)


def git(*args, cwd=None):
    subprocess.run(["git", *GITCFG, *args], cwd=cwd, env=ENV, check=True,
                   stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)


def set_mtimes(dest, t=MTIME):
    """Every path under dest, deepest first, gets mtime t (atime too)."""
    for dirpath, dirs, files in os.walk(dest, topdown=False):
        for n in files + dirs:
            p = os.path.join(dirpath, n)
            try:
                os.utime(p, (t, t), follow_symlinks=False)
            except (NotImplementedError, OSError):
                if not os.path.islink(p):
                    raise
    os.utime(dest, (t, t))


def configure(dest):
    for k, v in (("core.autocrlf", "false"), ("gc.auto", "0"), ("maintenance.auto", "false"),
                 ("user.name", "rnav golden"), ("user.email", "golden@rnav.invalid")):
        git("config", k, v, cwd=dest)


def materialize(dest, how="history"):
    dest = os.path.abspath(dest)
    if os.path.exists(dest) and os.listdir(dest):
        sys.exit(f"materialize: {dest} is not empty")
    os.makedirs(dest, exist_ok=True)
    if how == "history":
        git("clone", "-q", "--no-checkout", BUNDLE, dest)
        configure(dest)
        git("checkout", "-q", "-f", "-B", "main", PIN, cwd=dest)
        git("remote", "remove", "origin", cwd=dest)
        for leftover in ("FETCH_HEAD", "ORIG_HEAD"):
            p = os.path.join(dest, ".git", leftover)
            if os.path.exists(p):
                os.remove(p)
    else:
        src = dest + ".src"
        git("init", "-q", "--bare", src)
        git("fetch", "-q", BUNDLE, f"{PIN}:refs/heads/main", cwd=src)
        tar = subprocess.run(["git", "-C", src, "archive", PIN], check=True, capture_output=True).stdout
        subprocess.run(["tar", "-x", "-C", dest], input=tar, check=True)
        import shutil
        shutil.rmtree(src, ignore_errors=True)
        git("init", "-q", dest)
        configure(dest)
        git("add", "-A", ".", cwd=dest)
        git("commit", "-q", "-m", "init", cwd=dest)
    set_mtimes(dest)
    # The index's stat cache now disagrees with the work tree: refresh it, so
    # no later git command (status, diff) rewrites .git/index behind the
    # harness's back. Then .git/index gets GIT_INDEX_MTIME, after every work
    # file's, so no entry is "racily clean" (which also makes git rewrite it).
    git("update-index", "-q", "--refresh", cwd=dest)
    os.utime(os.path.join(dest, ".git", "index"), (GIT_INDEX_MTIME, GIT_INDEX_MTIME))
    return dest


if __name__ == "__main__":
    args = sys.argv[1:]
    how = "history"
    for f in ("--history", "--fresh"):
        if f in args:
            how = f[2:]
            args.remove(f)
    if len(args) != 1:
        sys.exit(__doc__)
    print(materialize(args[0], how))
