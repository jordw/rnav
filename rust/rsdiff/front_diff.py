#!/usr/bin/env python3
"""front_diff.py: the front of rnav (rust/SPIKE-step5-front.md):
the usage text, `rnav help [topic]`, `rnav <command> --help|-h`, unknown
commands, `rnav version`, and `rnav install` with the files it leaves.

# go-only-begin
Every case runs once per binary in the same scratch dir (rebuilt from the
case's fixture for each side), with HOME and USERPROFILE pointing into it,
and compares stdout, stderr, exit code, and the scratch tree afterwards
(paths, types, modes on Unix, bytes, symlink targets). The Rust binary runs
with RNAV_RS_NATIVE=help,version,install and RNAV_GO pointing nowhere, so a
hand-off to Go fails loudly instead of matching trivially.

  front_diff.py --go <rnav-go> --rust <rnav> --scratch <dir> [--only <substr>] [-v]

Golden modes (rust/golden/README.md; RS_GOLDEN=record|check):
  record  one binary runs (Go, or the Rust one with RS_GOLDEN_FROM=rust) and
          rust/golden/front/<os>/front.txt is rewritten: per case its argv,
          exit, stdout, stderr and the scratch tree (gh.snap_bytes), the
          scratch dir normalised to $SCRATCH.
  check   the Rust binary runs alone and must equal the golden; --go unused.
The command list (the Registry's names) comes from the Rust cmdspec.rs in
golden modes; recording from Go also checks it equals internal/cmdspec's
and freezes it as the "commands" record, which check compares too.
# go-only-else
# Every case runs in a scratch dir rebuilt from the case's fixture, with HOME
# and USERPROFILE pointing into it; its stdout, stderr, exit code and the
# scratch tree afterwards (paths, types, modes on Unix, bytes, symlink
# targets) are the transcript.
#
#   front_diff.py --rust <rnav> --scratch <dir> [--only <substr>] [-v]
#
# Modes (rust/golden/README.md; RS_GOLDEN=record|check, unset: check):
#   record  rust/golden/front/<os>/front.txt is rewritten: per case its argv,
#           exit, stdout, stderr and the scratch tree (gh.snap_bytes), the
#           scratch dir normalised to $SCRATCH.
#   check   rnav must equal the golden.
# The command list (the Registry's names, from cmdspec.rs) is the "commands"
# record, which check compares too.
# go-only-end
"""
import argparse
import hashlib
import os
import re
import shutil
import stat
import subprocess
import sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import harnessfs  # noqa: E402
sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "golden"))
import golden  # noqa: E402
import gharness as gh  # noqa: E402

WINDOWS = os.name == "nt"
HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))


def topics():
    return sorted(n[:-3] for n in os.listdir(os.path.join(ROOT, "help")) if n.endswith(".md"))


# go-only-begin
def go_commands():
    src = open(os.path.join(ROOT, "internal", "cmdspec", "cmdspec.go"), encoding="utf-8").read()
    return re.findall(r'Name:\s+"([^"]+)"', src)


# go-only-end
def rs_commands():
    src = open(os.path.join(ROOT, "rust", "crates", "rnav", "src", "cmdspec.rs"), encoding="utf-8").read()
    return re.findall(r'^        name: "([^"]+)"', src, re.M)


def commands():
    # The Registry's names, in order (the same list cmdspec.rs is tested against).
    # go-only-begin
    # Golden modes read the Rust copy: no Go source is needed to check.
    return rs_commands() if golden.mode() else go_commands()
    # go-only-else
    # return rs_commands()
    # go-only-end


ALIASES = ["orient", "read", "address", "addresses", "files", "refs", "grep", "edit", "create",
           "commit", "plan", "vote", "mask", "ballot", "json", "yaml"]


def C(name, argv, files=None, env=None, cwd="", unix=False, pre=None):
    """A case: argv (str or bytes items), files (rel path -> bytes/str; a
    trailing "/" makes a dir; ("link", target) a symlink), env overrides
    (None unsets), cwd under the scratch dir, pre: chmods after setup."""
    return dict(name=name, argv=argv, files=files or {}, env=env or {}, cwd=cwd, unix=unix, pre=pre or [])


def front_cases():
    cs = [C("no args", []), C("-h", ["-h"]), C("--help", ["--help"]), C("help", ["help"]),
          C("help extra args", ["help", "focus", "x", "y"]), C("help all", ["help", "all"]),
          C("help ALL", ["help", "ALL"]), C("help --help", ["help", "--help"]), C("help -h", ["help", "-h"]),
          C("help empty", ["help", ""]), C("help nope", ["help", "nope"]), C("help ../AGENTS", ["help", "../AGENTS"]),
          C("help focus.md", ["help", "focus.md"]), C("help help/focus", ["help", "help/focus"]),
          C("help quote", ["help", 'a"b\\c\t\n']), C("help unicode upper", ["help", "FÖCUS"]),
          C("help dotted I", ["help", "İnstall"]), C("help kelvin", ["help", "Kelvin"]),
          C("version", ["version"]), C("--version", ["--version"]), C("version --help", ["version", "--help"]),
          C("version extra", ["version", "x", "--bogus"]), C("Help (case)", ["Help"]), C("HELP --help", ["HELP", "--help"]),
          C("unknown", ["nope"]), C("unknown with args", ["nope", "a", "b"]), C("unknown --help", ["nope", "--help"]),
          C("unknown -h", ["nope", "-h"]), C("empty command", [""]), C("dash", ["-"]), C("-x", ["-x"]),
          C("--nope", ["--nope", "a"]), C("--Help", ["--Help"]), C("-help", ["-help"]),
          C("__symdump", ["__symdump", "a", "b"]), C("__ensure-index", ["__ensure-index"]),
          C("__build-index", ["__build-index"]), C("__buildvcs", ["__buildvcs", "."]),
          C("__ensure-index --help", ["__ensure-index", "--help"]),
          C("--help --help", ["--help", "--help"]), C("-h x", ["-h", "x"])]
    for t in topics() + ALIASES + commands():
        cs.append(C("help " + t, ["help", t]))
        cs.append(C("help upper " + t, ["help", t.upper()]))
    for c in commands():
        cs.append(C(c + " --help", [c, "--help"]))
        cs.append(C(c + " -h", [c, "-h"]))
        cs.append(C(c.upper() + " --help", [c.upper(), "--help"]))
    for a in ALIASES:
        cs.append(C(a + " -h", [a, "-h"]))
    if not WINDOWS:
        cs += [C("unknown bytes", [b"\xff\xfe"], unix=True), C("help bytes", ["help", b"fo\xffcus"], unix=True),
               C("bytes --help", [b"\xc3", "--help"], unix=True), C("unknown control", ["\x01\x7f​"], unix=True)]
    return cs


BLOCK_OLD = "<!-- rnav-instructions hash:00000000 -->\nold text\n<!-- /rnav-instructions -->"
CL = ".claude/CLAUDE.md"


def install_cases():
    I = lambda name, args, **kw: C("install: " + name, ["install", *args], **kw)
    cs = [
        I("fresh home", []),
        I("print", ["--print"]),
        I("dry-run fresh", ["--dry-run"]),
        I("uninstall absent file", ["--uninstall"]),
        I("uninstall dry-run absent", ["--uninstall", "--dry-run"]),
        I("existing, no trailing newline", [], files={CL: "# mine\nkeep"}),
        I("existing, trailing newline", [], files={CL: "# mine\n"}),
        I("existing, blank lines", [], files={CL: "\n\n"}),
        I("existing empty", [], files={CL: ""}),
        I("stale block updated", [], files={CL: "a\n\n" + BLOCK_OLD + "\n\nz\n"}),
        I("stale block dry-run", ["--dry-run"], files={CL: "a\n\n" + BLOCK_OLD + "\n"}),
        I("open marker only", [], files={CL: "a\n<!-- rnav-instructions hash:1 -->\nno close\n"}),
        I("close before open", [], files={CL: "<!-- /rnav-instructions -->\n<!-- rnav-instructions x\n"}),
        I("uninstall stale block", ["--uninstall"], files={CL: "a\n\n\n" + BLOCK_OLD + "\n\n\nz"}),
        I("uninstall only block", ["--uninstall"], files={CL: BLOCK_OLD + "\n"}),
        I("uninstall block first", ["--uninstall"], files={CL: BLOCK_OLD + "\nrest"}),
        I("uninstall block last", ["--uninstall"], files={CL: "head" + BLOCK_OLD}),
        I("uninstall dry-run with block", ["--uninstall", "--dry-run"], files={CL: "a\n" + BLOCK_OLD + "\n"}),
        I("uninstall no block", ["--uninstall"], files={CL: "just text\n"}),
        I("crlf file", [], files={CL: "a\r\nb\r\n"}),
        I("crlf stale block", [], files={CL: "a\r\n\r\n" + BLOCK_OLD.replace("\n", "\r\n") + "\r\n"}),
        I("crlf uninstall", ["--uninstall"], files={CL: "a\r\n\r\n" + BLOCK_OLD.replace("\n", "\r\n") + "\r\nz\r\n"}),
        I("mixed eol", [], files={CL: "a\r\nb\nc\r\n"}),
        I("lone cr", [], files={CL: "a\rb\r"}),
        I("target relative", ["--target", "x/AGENTS.md"]),
        I("target relative, cwd sub", ["--target", "AGENTS.md"], files={"sub/": ""}, cwd="sub"),
        I("target absolute", ["--target", "@/abs/t.md"]),
        I("target nested dirs", ["--target", "a/b/c/d.md"]),
        I("target twice", ["--target", "one.md", "--target", "two.md"]),
        I("target last, no value", ["--target"]),
        I("target swallows --print", ["--target", "--print"]),
        I("target empty", ["--target", ""]),
        I("target is a dir", ["--target", "d"], files={"d/": ""}),
        I("target is a dir, dry-run", ["--target", "d", "--dry-run"], files={"d/": ""}),
        I("target parent is a file", ["--target", "f/x.md"], files={"f": "file"}),
        I("target trailing slash", ["--target", "new/"]),
        I("target dot", ["--target", "."]),
        I("target in cwd (dir .)", ["--target", "t.md"], files={"t.md": "x\n"}),
        I("target dotdot", ["--target", "../outside.md"], files={"sub/": ""}, cwd="sub"),
        I("install twice (current)", ["--target", "t.md"], files={"t.md": "x\n"}, pre=["run-first"]),
        I("current then dry-run", ["--target", "t.md", "--dry-run"], pre=["run-first"]),
        I("current then uninstall", ["--uninstall"], pre=["run-first"]),
        I("bogus flag", ["--bogus"]),
        I("single dash flag", ["-x"]),
        I("lone dash", ["-"]),
        I("double dash then bogus", ["--", "--bogus"]),
        I("bogus after value", ["--target", "--bogus"]),
        I("positional junk", ["junk", "more"]),
        I("uninstall twice", ["--uninstall", "--uninstall"]),
        I("print and uninstall", ["--print", "--uninstall"]),
        I("print with bad target", ["--print", "--target", "f/x"], files={"f": "file"}),
        I("verify flag", ["--verify"]),
        I("verify= flag", ["--verify=related"]),
        I("no HOME", [], env={"HOME": None, "USERPROFILE": None}),
        I("empty HOME", [], env={"HOME": "", "USERPROFILE": ""}),
        I("HOME trailing slash", [], env={"HOME": "@/h/", "USERPROFILE": "@/h/"}),
        I("HOME relative", [], env={"HOME": "rel", "USERPROFILE": "rel"}),
        I("HOME dotdot", [], env={"HOME": "@/h/../g", "USERPROFILE": "@/h/../g"}),
        I("--help", ["--help"]),
        I("-h", ["-h"]),
        I("--help with args", ["--help", "x"]),
    ]
    if not WINDOWS:
        cs += [
            I("mode 0644 becomes 0600", [], files={CL: "x\n"}, pre=["chmod 0644 " + CL], unix=True),
            I("mode 0755 file", [], files={CL: "x\n"}, pre=["chmod 0755 " + CL], unix=True),
            I("symlink target", [], files={".claude/": "", "real.md": "x\n", CL: ("link", "../real.md")}, unix=True),
            I("dangling symlink", [], files={".claude/": "", CL: ("link", "../nowhere.md")}, unix=True),
            I("unreadable file", [], files={CL: "x\n"}, pre=["chmod 0000 " + CL], unix=True),
            I("read-only dir", [], files={CL: "x\n"}, pre=["chmod 0555 .claude"], unix=True),
            I("read-only dir, current", [], pre=["run-first", "chmod 0555 .claude"], unix=True),
            I("unwritable parent for mkdir", ["--target", "ro/a/b.md"], files={"ro/": ""}, pre=["chmod 0555 ro"], unix=True),
            I("non-UTF-8 target", ["--target", b"t\xff.md"], unix=True),
            I("non-UTF-8 bogus flag", [b"--\xff"], unix=True),
            I("non-UTF-8 HOME", [], env={"HOME": b"@/h\xfe"}, unix=True),
        ]
    return cs


def subst(v, base):
    if v is None:
        return None
    if isinstance(v, bytes):
        return v.replace(b"@/", os.fsencode(base) + b"/")
    return v.replace("@/", base + os.sep) if v.startswith("@/") else v


def setup(case, work):
    if os.path.exists(work):
        for dp, dns, _ in os.walk(work):
            for d in dns:
                try:
                    os.chmod(os.path.join(dp, d), 0o755)
                except OSError:
                    pass
        harnessfs.rmtree(work)
    os.makedirs(work)
    for rel, body in case["files"].items():
        p = os.path.join(work, rel)
        if rel.endswith("/"):
            os.makedirs(p, exist_ok=True)
            continue
        os.makedirs(os.path.dirname(p), exist_ok=True)
        if isinstance(body, tuple):
            os.symlink(body[1], p)
            continue
        with open(p, "wb") as f:
            f.write(body.encode() if isinstance(body, str) else body)


def snapshot(root):
    out = {}
    for dp, dns, fns in os.walk(root):
        for n in dns + fns:
            p = os.path.join(dp, n)
            rel = os.path.relpath(p, root)
            st = os.lstat(p)
            mode = "" if WINDOWS else oct(st.st_mode & 0o7777)
            if stat.S_ISLNK(st.st_mode):
                out[rel] = ("link", mode, os.readlink(p))
            elif stat.S_ISDIR(st.st_mode):
                out[rel] = ("dir", mode, "")
            else:
                try:
                    with open(p, "rb") as f:
                        out[rel] = ("file", mode, hashlib.sha256(f.read()).hexdigest()[:16])
                except OSError as e:
                    out[rel] = ("file", mode, "unreadable %s" % e.errno)
    return out


# go-only-begin
def run_side(binary, is_rust, case, work):
# go-only-else
# def run_side(binary, case, work):
# go-only-end
    setup(case, work)
    e = {k: v for k, v in os.environ.items() if not k.startswith("RNAV_")}
    e["HOME"] = e["USERPROFILE"] = work
    e["RNAV_HOME"] = os.path.join(os.path.dirname(work), "rnav-home")
    for k, v in case["env"].items():
        v = subst(v, work)
        if v is None:
            e.pop(k, None)
        elif isinstance(v, bytes):
            e[k] = os.fsdecode(v)
        else:
            e[k] = v
    # go-only-begin
    if is_rust:
        e["RNAV_RS_NATIVE"] = "help,version,install"
        e["RNAV_GO"] = os.path.join(os.path.dirname(work), "no-such-go")
    # go-only-end
    d = os.path.join(work, case["cwd"]) if case["cwd"] else work
    e["PWD"] = d
    argv = [subst(a, work) for a in case["argv"]]
    for p in case["pre"]:
        if p == "run-first":
            subprocess.run([binary, "install"] + (["--target", "t.md"] if "--target" in argv else []),
                           cwd=d, env=e, stdin=subprocess.DEVNULL, capture_output=True)
        else:
            mode, path = p.split()[1:]
            os.chmod(os.path.join(work, path), int(mode, 8))
    p = subprocess.run([binary, *argv], cwd=d, env=e, stdin=subprocess.DEVNULL, capture_output=True, timeout=60)
    # os.CreateTemp's random part is the one field that differs run to run.
    out, err = (re.sub(rb"\.[0-9]+\.tmp", b".N.tmp", x) for x in (p.stdout, p.stderr))
    # Undo chmods so the tree can be read and removed.
    for q in case["pre"]:
        if q.startswith("chmod"):
            os.chmod(os.path.join(work, q.split()[2]), 0o755)
    snap = snapshot(work)
    for q in case["pre"]:
        if q.startswith("chmod"):
            path = q.split()[2]
            snap[path] = snap[path][:1] + ("(chmod'ed)",) + snap[path][2:]
    return (out, err, p.returncode), snap


# go-only-begin
def show(a, b, label):
    import difflib
    al = a.decode("utf-8", "replace").splitlines()
    bl = b.decode("utf-8", "replace").splitlines()
    for line in list(difflib.unified_diff(al, bl, "go." + label, "rs." + label, lineterm="", n=1))[:12]:
        print("    " + line[:240])


# go-only-end
def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--go", required=True)  # go-only
    ap.add_argument("--rust", required=True)
    ap.add_argument("--scratch", required=True)
    ap.add_argument("--only", default="")
    ap.add_argument("-v", action="store_true")
    a = ap.parse_args()
    # go-only-begin
    go, rs = os.path.abspath(a.go), os.path.abspath(a.rust)
    # go-only-else
    # rs = os.path.abspath(a.rust)
    # go-only-end
    os.makedirs(a.scratch, exist_ok=True)
    work = os.path.join(os.path.abspath(a.scratch), "w")
    # go-only-begin
    if golden.mode():
        return golden_main(a, go, rs, work)
    total = same = 0
    for case in front_cases() + install_cases():
        if a.only and a.only not in case["name"]:
            continue
        if case["unix"] and WINDOWS:
            continue
        total += 1
        (gres, gsnap) = run_side(go, False, case, work)
        (rres, rsnap) = run_side(rs, True, case, work)
        what = []
        if gres[0] != rres[0]:
            what.append("stdout")
        if gres[1] != rres[1]:
            what.append("stderr")
        if gres[2] != rres[2]:
            what.append("exit(%d vs %d)" % (gres[2], rres[2]))
        if gsnap != rsnap:
            what.append("tree")
        if not what:
            same += 1
            if a.v:
                print("ok   %s" % case["name"])
            continue
        print("DIFF %s: %s :: rnav %r" % (case["name"], " ".join(what), case["argv"]))
        if gres[0] != rres[0]:
            show(gres[0], rres[0], "out")
        if gres[1] != rres[1]:
            show(gres[1], rres[1], "err")
        if gsnap != rsnap:
            for k in sorted(set(gsnap) | set(rsnap)):
                if gsnap.get(k) != rsnap.get(k):
                    print("    %s: go %s rs %s" % (k, gsnap.get(k), rsnap.get(k)))
    print("front_diff: %d cases, %d identical, %d differ" % (total, same, total - same))
    return 0 if same == total else 1
    # go-only-else
    # return golden_main(a, rs, work)
    # go-only-end


# go-only-begin
def golden_main(a, go, rs, work):
    which = gh.side()
# go-only-else
# def golden_main(a, rs, work):
# go-only-end
    if a.only and golden.mode() == "record":
        print("front_diff: --only and record mode: a partial golden would be written")
        return 2
    # go-only-begin
    binary, is_rust = (go, False) if which == "go" else (rs, True)
    # go-only-else
    # binary = rs
    # go-only-end
    scratch = os.path.dirname(work)
    t = golden.Transcript("front/%s/front.txt" % golden.osname())
    cmds = "\n".join(commands()).encode()
    # go-only-begin
    if golden.mode() == "record" and which == "go" and go_commands() != commands():
        print("front_diff: cmdspec.rs's command list differs from internal/cmdspec: %r vs %r" % (commands(), go_commands()))
        return 1
    # go-only-end
    t.record_or_check("commands", [("names", cmds)])
    # `rnav version` prints the dev build's VCS string (the live checkout's
    # commit and date): learned from the binary, stored as $VERSION.
    # rs-version-check checks the string itself.
    # go-only-begin
    vo = subprocess.run([binary, "version"], env=dict(gh.side_env(os.environ, which, "help,version,install",
                        os.path.join(scratch, gh.NOGO))), capture_output=True).stdout
    # go-only-else
    # vo = subprocess.run([binary, "version"], capture_output=True).stdout
    # go-only-end
    m = re.fullmatch(rb"rnav (\S+)\r?\n", vo)
    vsubs = [(m.group(1), b"$VERSION")] if m else []
    total = 0
    seen = {}
    for case in front_cases() + install_cases():
        if a.only and a.only not in case["name"]:
            continue
        if case["unix"] and WINDOWS:
            continue
        total += 1
        # go-only-begin
        (out, err, code), snap = run_side(binary, is_rust, case, work)
        # go-only-else
        # (out, err, code), snap = run_side(binary, case, work)
        # go-only-end
        subs = [(work, "$SCRATCH/w"), (scratch, "$SCRATCH")] + vsubs
        argv = b" ".join(x if isinstance(x, bytes) else x.encode("utf-8", "surrogateescape") for x in case["argv"])
        fields = [("argv", argv), ("exit", code), ("stdout", golden.norm(out, subs)),
                  ("stderr", golden.norm(err, subs)), ("tree", golden.norm(gh.snap_bytes(snap), subs))]
        seen[case["name"]] = seen.get(case["name"], 0) + 1
        title = case["name"] + ("" if seen[case["name"]] == 1 else " #%d" % seen[case["name"]])
        ok = t.record_or_check(title, fields)
        if a.v and ok:
            print("ok   %s" % case["name"])
    fails = t.fails if a.only else t.save()
    # go-only-begin
    print("front_diff (%s from %s): %d cases, %d golden differences" % (golden.mode(), which, total, fails))
    # go-only-else
    # print("front_diff (%s): %d cases, %d golden differences" % (golden.mode(), total, fails))
    # go-only-end
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
