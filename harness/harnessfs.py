"""File-system helpers the Python harnesses share, for Windows and macOS.

- rmtree: git writes .git/objects read-only; on Windows os.unlink refuses a
  read-only file (WinError 5), so clear the bit and retry.
- copytree: a fixture repo's git may run background maintenance whose lock
  files (.git/**/*.lock) come and go while the copy walks; they are never
  part of the fixture, so copies skip them.
- quiet_git: fixture repos get no automatic gc or maintenance at all.
- bash: the bash the harness runs under. On Windows subprocess's search finds
  System32's bash.exe (WSL) before PATH; shutil.which reads PATH, so Git
  Bash's own comes first.
"""
import os
import shutil
import stat
import subprocess
import sys


def _clear_ro(func, path, _exc):
    try:
        os.chmod(path, stat.S_IWRITE | stat.S_IREAD | (stat.S_IEXEC if os.path.isdir(path) else 0))
    except OSError:
        pass
    func(path)


def rmtree(path, ignore_errors=False):
    try:
        if sys.version_info >= (3, 12):
            shutil.rmtree(path, onexc=_clear_ro)
        else:
            shutil.rmtree(path, onerror=_clear_ro)
    except OSError:
        if not ignore_errors:
            raise


def _skip_git_locks(dirpath, names):
    parts = os.path.normpath(dirpath).replace("\\", "/").split("/")
    if ".git" not in parts:
        return []
    return [n for n in names if n.endswith(".lock")]


def copytree(src, dst, **kw):
    if "ignore" not in kw:
        kw["ignore"] = _skip_git_locks
    return shutil.copytree(src, dst, **kw)


QUIET_GIT = (("gc.auto", "0"), ("maintenance.auto", "false"), ("gc.autoDetach", "false"))


def quiet_git(repo, env=None):
    """No background gc/maintenance in a fixture repo (they race copies)."""
    for k, v in QUIET_GIT:
        subprocess.run(["git", "config", k, v], cwd=repo, check=True, env=env)


def bash():
    if os.name == "nt":
        return shutil.which("bash") or "bash"
    return "bash"
