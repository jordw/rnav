"""Shared pieces of the golden-mode harnesses (rust/golden/README.md).

    import gharness as gh     # sys.path.insert(0, <repo>/rust/golden)

# go-only-begin
- gh.side(): which binary a run uses: "go" or "rust" in record mode
  (RS_GOLDEN_FROM=go|rust, default go), "rust" in check mode, None in diff
  mode (both run).
- gh.side_env(env, side, native, nogo): the env for that side: Go without
  RNAV_RS_NATIVE; Rust with RNAV_RS_NATIVE=<native> and RNAV_GO=<nogo>, a
  path that does not exist, so a hand-off fails loudly (exit 2, naming it).
# go-only-else
# - gh.side(): which binary a run uses: always "rust" (rnav), in record and
#   check mode alike.
# go-only-end
- gh.child_path(scratch, shim): a PATH with no `go` on it (directories that
  hold one are mirrored without it), and with shim=True the go shim first:
  a POSIX sh `go` (GO_SHIM) that answers `go vet` / `go test` from markers
  in the tree, the same on every machine. The `go vet ./...` default check
  of go.mod trees is then rnav's own behaviour (invocation, cwd, output,
  exit, address parsing), not the installed toolchain's.
- gh.hash_subs([(abs, label)]): norm() pairs for the names rnav derives by
  hashing an absolute path (RNAV_HOME/repos/<sha256[:12]>_<base>, the
  commit-lock files <sha256[:12 bytes]>.lock), so a golden recorded in one
  scratch dir checks in another. A name hashed from an unlisted path stays
  raw and shows up as a difference.
- gh.freeze_tree(root) / gh.thaw_tree(blob, dest): a directory as bytes
  (files with modes, empty dirs, symlinks; names as raw bytes) and back.
- gh.git_init(dest): a real repo with a fixed author, committer and date.
"""
import hashlib
import json
import os
import stat
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import golden  # noqa: E402

FIXED_GIT = dict(GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@t.invalid", GIT_COMMITTER_NAME="t",
                 GIT_COMMITTER_EMAIL="t@t.invalid", GIT_AUTHOR_DATE="2026-01-01T00:00:00Z",
                 GIT_COMMITTER_DATE="2026-01-01T00:00:00Z")
NOGO = "no-such-rnav-go"  # go-only

# The go shim. `go vet` / `go test` / `go build` print `<file>:<line>: <msg>` for every
# line holding `goshim-fail: <msg>` in a .go file under the cwd (sorted by
# path) and exit 1; else vet is silent and test prints `ok` per package.
GO_SHIM = r"""#!/bin/sh
# goshim: stands in for the go command in golden runs (rust/golden/gharness.py)
echo "goshim: go $*" >&2
case "$1" in
vet|test|build) ;;
*) echo "goshim: go $1: not supported" >&2; exit 2;;
esac
out=$(find . -name '*.go' -type f 2>/dev/null | LC_ALL=C sort | while IFS= read -r f; do
  grep -n 'goshim-fail:' "$f" 2>/dev/null | sed "s|^\([0-9]*\):.*goshim-fail: *|${f#./}:\1: |"
done)
if [ -n "$out" ]; then
  printf '%s\n' "$out" >&2
  [ "$1" = test ] && printf 'FAIL\n'
  exit 1
fi
if [ "$1" = test ]; then
  shift
  for p in "$@"; do printf 'ok  \t%s\t0.001s\n' "$p"; done
fi
exit 0
"""


def side():
    # go-only-begin
    m = golden.mode()
    if m is None:
        return None
    if m == "check":
        return "rust"
    f = os.environ.get("RS_GOLDEN_FROM", "") or "go"
    if f not in ("go", "rust"):
        sys.exit(f"RS_GOLDEN_FROM={f!r}: want go or rust")
    return f
    # go-only-else
    # return "rust"
    # go-only-end
# go-only-begin


def side_env(env, which, native, nogo):
    e = dict(env)
    e.pop("RNAV_RS_NATIVE", None)
    if which == "rust":
        e["RNAV_RS_NATIVE"] = native
        e["RNAV_GO"] = nogo
    return e


def handed_off(stderr, nogo):
    """Whether a Rust run tried to hand off (it names the missing Go binary)."""
    return os.fsencode(os.path.basename(nogo)) in stderr
# go-only-end


def _has_go(d):
    for n in ("go", "go.exe"):
        p = os.path.join(d, n)
        if os.path.isfile(p) and os.access(p, os.X_OK):
            return True
    return False


def child_path(scratch, shim, path=None):
    """PATH without go (mirrored dirs under scratch), the shim dir first if shim."""
    path = os.environ.get("PATH", "") if path is None else path
    out = []
    for i, d in enumerate(path.split(os.pathsep)):
        if not d or not os.path.isdir(d) or not _has_go(d):
            out.append(d)
            continue
        if os.name == "nt":
            continue  # a Go install's own bin dir: dropped
        m = os.path.join(scratch, "path-nogo", str(i))
        if not os.path.isdir(m):
            os.makedirs(m)
            for n in os.listdir(d):
                if n in ("go", "gofmt", "go.exe", "gofmt.exe"):
                    continue
                try:
                    os.symlink(os.path.join(d, n), os.path.join(m, n))
                except OSError:
                    pass
        out.append(m)
    if shim:
        sd = os.path.join(scratch, "goshim")
        p = os.path.join(sd, "go")
        if not os.path.exists(p):
            os.makedirs(sd, exist_ok=True)
            with open(p, "w", encoding="utf-8", newline="\n") as f:
                f.write(GO_SHIM)
            os.chmod(p, 0o755)
        out.insert(0, sd)
    return os.pathsep.join(out)


def _sha(b):
    return hashlib.sha256(b).hexdigest().encode()


def hash_subs(pairs):
    """[(abs path, label)] -> norm() pairs: the home key <sha12>_<base> and
    the lock name <sha24>.lock of each path become <home:label>, <lock:label>."""
    out = []
    lower = golden.osname() in ("darwin", "windows")
    for p, label in pairs:
        b = os.fsencode(p)
        lb = label if isinstance(label, bytes) else os.fsencode(label)
        home = _sha(b)[:12] + b"_" + os.path.basename(b.rstrip(b"/\\"))
        out.append((home, b"<home:" + lb + b">"))
        k = os.fsencode(os.fsdecode(b).lower()) if lower else b
        out.append((_sha(k)[:24] + b".lock", b"<lock:" + lb + b">.lock"))
    return out


def uid_subs():
    if hasattr(os, "getuid"):
        return [(b"rnav-locks-%d" % os.getuid(), b"rnav-locks-$UID")]
    return []


def tree_paths(root, label_root=b"$ROOT"):
    """Every path under root (and root) as (abs, label) for hash_subs."""
    out = [(root, label_root)]
    rb = os.fsencode(root)
    for dp, dn, fn in os.walk(rb):
        for n in dn + fn:
            p = os.path.join(dp, n)
            out.append((os.fsdecode(p), label_root + b"/" + os.path.relpath(p, rb).replace(b"\\", b"/")))
    return out


def freeze_tree(root, skip_top=()):
    """The tree under root as bytes (a nested transcript, sorted by path)."""
    rb = os.fsencode(root)
    recs = []
    for dp, dn, fn in os.walk(rb):
        if dp == rb:
            dn[:] = [d for d in dn if os.fsdecode(d) not in skip_top]
            fn = [f for f in fn if os.fsdecode(f) not in skip_top]
        for n in dn + fn:
            p = os.path.join(dp, n)
            rel = os.path.relpath(p, rb).replace(b"\\", b"/")
            st = os.lstat(p)
            mode = b"%o" % stat.S_IMODE(st.st_mode)
            if stat.S_ISLNK(st.st_mode):
                recs.append((rel, [(b"link", os.readlink(p))]))
            elif stat.S_ISDIR(st.st_mode):
                recs.append((rel, [(b"dir", mode)]))
            else:
                with open(p, "rb") as f:
                    recs.append((rel, [(b"file", mode), (b"data", f.read())]))
    recs.sort()
    return golden._enc(recs)


def thaw_tree(blob, dest):
    db = os.fsencode(dest)
    os.makedirs(db, exist_ok=True)
    recs = golden._dec(blob, "tree")
    dirmodes = []
    for rel, fields in recs:
        p = os.path.join(db, *rel.split(b"/"))
        f = dict(fields)
        if b"dir" in f:
            os.makedirs(p, exist_ok=True)
            dirmodes.append((p, int(f[b"dir"], 8)))
    for rel, fields in recs:
        p = os.path.join(db, *rel.split(b"/"))
        f = dict(fields)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        if b"link" in f:
            os.symlink(f[b"link"], p)
        elif b"file" in f:
            with open(p, "wb") as fh:
                fh.write(f[b"data"])
            os.chmod(p, int(f[b"file"], 8))
    for p, m in sorted(dirmodes, reverse=True):
        os.chmod(p, m)


def git_init(dest):
    env = dict(os.environ, **FIXED_GIT)
    g = ["git", "-c", "core.autocrlf=false", "-c", "init.defaultBranch=main", "-c", "core.hooksPath=/dev/null"]
    subprocess.run(g + ["init", "-q"], cwd=dest, check=True, env=env)
    for k, v in (("core.autocrlf", "false"), ("gc.auto", "0"), ("maintenance.auto", "false"),
                 ("gc.autoDetach", "false"), ("user.name", "t"), ("user.email", "t@t.invalid")):
        subprocess.run(["git", "config", k, v], cwd=dest, check=True, env=env)
    subprocess.run(g + ["add", "-A"], cwd=dest, check=True, env=env, capture_output=True)
    subprocess.run(g + ["commit", "-qm", "init", "--allow-empty"], cwd=dest, check=True, env=env, capture_output=True)


def jdump(x):
    return json.dumps(x, ensure_ascii=True, sort_keys=True).encode()


def jload(b):
    return json.loads(b.decode())


def snap_bytes(snap):
    """A {rel: tuple} snapshot as sorted text lines (rel, tab, value)."""
    lines = []
    for k in sorted(snap, key=lambda s: os.fsencode(s) if isinstance(s, str) else s):
        kb = os.fsencode(k) if isinstance(k, str) else k
        v = snap[k]
        vs = " ".join(os.fsdecode(x) if isinstance(x, bytes) else str(x) for x in (v if isinstance(v, tuple) else (v,)))
        lines.append(kb + b"\t" + os.fsencode(vs))
    return b"\n".join(lines) + (b"\n" if lines else b"")
