#!/usr/bin/env python3
"""fixmtimes.py <dir> [<mtime>]: give a generated corpus materialize.py's
fixed mtimes, so an index of it is the same bytes on every run.

Every path under <dir> gets <mtime> (default materialize.MTIME); then each
git repo in it (<dir> and nested ones: any directory holding .git) has its
index refreshed and .git/index set a minute later, as materialize.py does,
so no later git command rewrites it.
"""
import os
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import materialize  # noqa: E402


def fix(dest, t=materialize.MTIME):
    dest = os.path.abspath(dest)
    materialize.set_mtimes(dest, t)
    repos = []
    for dirpath, dirs, files in os.walk(dest):
        if ".git" in dirs or ".git" in files:
            repos.append(dirpath)
        if ".git" in dirs:
            dirs.remove(".git")
    for r in repos:
        gi = os.path.join(r, ".git", "index")
        if not os.path.isfile(gi):
            continue
        subprocess.run(["git", *materialize.GITCFG, "update-index", "-q", "--refresh"], cwd=r,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        os.utime(gi, (t + 60, t + 60))
    return dest


if __name__ == "__main__":
    if len(sys.argv) not in (2, 3):
        sys.exit(__doc__)
    fix(sys.argv[1], int(sys.argv[2]) if len(sys.argv) == 3 else materialize.MTIME)
