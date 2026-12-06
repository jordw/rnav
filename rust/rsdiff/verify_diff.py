#!/usr/bin/env python3
"""verify_diff.py: `rnav verify` (and the --verify library path it shares),
# go-only-begin
Go vs Rust. Each case builds a fixture repo once, then for each binary copies
it to the same path, runs the case's commands there with the same fresh
RNAV_HOME, and compares stdout, stderr and exit code of every command, the
resulting work tree (bytes, modes, symlink targets; .git excluded) and the
RNAV_HOME files (last-verify.log, root.txt). The Rust binary runs with
RNAV_RS_NATIVE=verify and RNAV_GO pointing nowhere, so a hand-off to Go
fails loudly instead of matching trivially.

Then two file-safety checks of `verify --save` (atomic.WriteFile):
- crash: kill -9 at random points while it replaces .rnav/verify; the hook
  is always the old or the new script, never torn, never missing;
- race: Go and Rust saving different scripts at once; the hook ends as one
  of them, and no temp file is left behind.

  verify_diff.py --go <rnav-go> --rust <rnav> --scratch <dir> [--only <substr>] [-v]

Golden modes (rust/golden/README.md; RS_GOLDEN=record|check):
  record  one binary runs the fixtures (Go, or the Rust one with
          RS_GOLDEN_FROM=rust) and rust/golden/verify/<os>/verify.txt is
          rewritten: per command its exit, stdout and stderr, per case the
          work tree and RNAV_HOME after the commands (file contents of
          RNAV_HOME, content hashes of the tree), all normalised: scratch,
          work and home dirs as placeholders, the names rnav hashes from the
          work tree's paths (home key, lock files) as <home:…>/<lock:…>.
          The --save crash and race checks do not run (nothing to freeze).
  check   the Rust binary alone, compared with the golden; then the --save
          kill -9 rounds (Rust, as before) and the races Rust-vs-Rust (8 Rust
          saves at once). The Go/Rust mixed race is gone with Go.
# go-only-else
# against goldens. Each case builds a fixture repo, runs its commands there
# with a fresh RNAV_HOME, and records stdout, stderr and exit code of every
# command, the resulting work tree (bytes, modes, symlink targets; .git
# excluded) and the RNAV_HOME files (last-verify.log, root.txt).
#
#   verify_diff.py --rust <rnav> --scratch <dir> [--only <substr>] [-v]
#
# Modes (rust/golden/README.md; RS_GOLDEN=record|check, unset: check):
#   record  rust/golden/verify/<os>/verify.txt is rewritten: per command its
#           exit, stdout and stderr, per case the work tree and RNAV_HOME
#           after the commands (file contents of RNAV_HOME, content hashes of
#           the tree), all normalised: scratch, work and home dirs as
#           placeholders, the names rnav hashes from the work tree's paths
#           (home key, lock files) as <home:…>/<lock:…>.
#           The --save crash and race checks do not run (nothing to freeze).
#   check   compared with the golden; then two file-safety checks of
#           `verify --save`: crash (kill -9 at random points while it
#           replaces .rnav/verify; the hook is always the old or the new
#           script, never torn, never missing) and race (8 saves of
#           different scripts at once; the hook ends as one of them, no temp
#           file is left behind).
# go-only-end
In both modes no `go` is on the children's PATH: the go.mod cases (govet-*,
gotest-*) get rust/golden/gharness.py's go shim, which answers `go vet`/`go
test` from `// goshim-fail: <msg>` lines (added to the bad fixtures in
golden modes only), and one golden-only case (govet-missing) runs the go.mod
default with no go at all. So rnav's side (the command it picks, its cwd,
output relay, exit, address parsing) is what is checked, not the toolchain.
"""
import argparse
import hashlib
import os
import random
import shutil
import stat
import subprocess
import sys
import time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import harnessfs  # noqa: E402
sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "golden"))
import golden  # noqa: E402
import gharness as gh  # noqa: E402

WINDOWS = os.name == "nt"

# A case: name, files (path -> bytes/str; a trailing "/" makes a dir),
# post (files written after the commit: untracked/dirty state), sh (setup
# shell run in the repo after files), git (init + commit), cmds (a list of
# (argv, env, cwd-subdir)), unix (skip on Windows).


def C(name, files=None, cmds=None, post=None, sh=None, git=True, unix=False, env=None, norm=None, gopath="nogo"):
    norm_re = norm
    cmds = cmds or [["verify"]]
    norm = []
    for c in cmds:
        if isinstance(c, tuple):
            norm.append(c)
        else:
            norm.append((c, env or {}, ""))
    return dict(name=name, files=files or {}, post=post or {}, sh=sh, git=git, cmds=norm, unix=unix, norm=norm_re,
                gopath=gopath)


def V(cmd, *args, cwd="", env=None):
    e = {"RNAV_VERIFY_CMD": cmd} if cmd is not None else {}
    e.update(env or {})
    return (["verify", *args], e, cwd)


GO_SRC = {
    "go.mod": "module example.com/m\n\ngo 1.21\n",
    "a.go": "package m\n\nimport \"fmt\"\n\n// Hello says hello.\nfunc Hello() {\n\tfmt.Println(\"hi\")\n}\n",
    "sub/b.go": "package sub\n\n// B is b.\nfunc B() int {\n\treturn 1\n}\n",
}
VET_BAD = dict(GO_SRC)
VET_BAD["a.go"] = "package m\n\nimport \"fmt\"\n\nfunc Hello() {\n\tfmt.Printf(\"%d\\n\", \"x\")\n}\n"
TEST_BAD = dict(GO_SRC)
TEST_BAD["sub/b_test.go"] = "package sub\n\nimport \"testing\"\n\nfunc TestB(t *testing.T) {\n\tif B() != 2 {\n\t\tt.Fatal(\"want 2\")\n\t}\n}\n"

FAIL_SRC = {
    "a.go": "package m\n\nfunc Alpha() {\n\tx := 1\n\t_ = x\n}\n\nfunc Beta() {}\n",
    "sub/b.go": "package sub\n\ntype T struct{}\n\nfunc (t *T) Method() {\n\tprintln(1)\n}\n",
    "sub/x_test.go": "package sub\n\nfunc TestX() {\n}\n",
    "one/util.go": "package one\n\nfunc U1() {\n}\n",
    "two/util.go": "package two\n\nfunc U2() {\n}\n",
    "vendor/v.go": "package v\n\nfunc V() {}\n",
    "pkg/m.py": "class K:\n    def f(self):\n        return 1\n\n\ndef g():\n    raise ValueError()\n",
    "tests/test_m.py": "def test_y():\n    assert False\n",
    "src/a.ts": "export function f(): number {\n  return 'x';\n}\n",
    "ci.yml": "jobs:\n  build:\n    steps:\n      - name: Run the tests\n        run: make\n",
    "long.go": "package m\n\nfunc Long() {\n\t_ = \"" + "é" * 120 + "\"\n}\n",
    "data.bin": b"\x00\x01\x02\n\x03\n",
    "plain.txt": "one\ntwo\nthree\n",
}

FAIL_LINES = [
    "a.go:4:2: x declared and not used",
    "./sub/b.go:6: something",
    "sub\\b.go:5:1: backslashes",
    "C:\\nowhere\\x.go:3: drive path",
    "x_test.go:3: bare test file name",
    "util.go:3: ambiguous basename",
    "vendor/v.go:3: vendored",
    "../outside.go:1: outside",
    "missing.go:7: no such file",
    "src/a.ts(2,3): error TS2322: tsc",
    '  File "pkg/m.py", line 7, in g',
    "FAILED tests/test_m.py::test_y - assert False",
    "ERROR pkg/m.py::K::f[param-1] - boom",
    "a.go:999999999999999999999: overflow",
    "a.go:0: zero",
    "a.go:4:2: duplicate",
    "ci.yml:4: yaml step",
    "long.go:4: long line",
    "data.bin:2: binary",
    "plain.txt:2: no symbol",
    "see (a.go:8) and [sub/b.go:3] and 'a.go:3' and \"a.go:5\" and x=a.go:6",
    "a.go:1:1: a.go:3:1: two on one line",
]


def fail_cmd(lines, tail="exit 1"):
    """A shell line printing each of lines (printf '%s\\n' 'l1' 'l2' ...)."""
    args = " ".join("'" + l.replace("'", "'\\''") + "'" for l in lines)
    return "printf '%s\\n' " + args + "; " + tail


def cases():
    cs = []
    # --- nothing configured, and what detectVerify proposes
    cs.append(C("none", {"README": "x\n"}, [["verify"], ["verify", "--detect"], ["verify", "--related"]]))
    det = {
        "rails": {"bin/rails": "#!/bin/sh\n"},
        "rails-web": {"bin/rails": "x", "docker-compose.yml": "services:\n  db:\n  web:\n"},
        "rails-app": {"bin/rails": "x", "compose.yaml": "services:\r\n  app:  \r\n"},
        "rails-nosvc": {"bin/rails": "x", "compose.yml": "services:\n   web:\n  webx:\n"},
        "rspec": {"Gemfile": "x", "spec/": None},
        "gemfile-only": {"Gemfile": "x"},
        "npm": {"package.json": '{"scripts": {"test": "jest --ci"}}'},
        "pnpm": {"package.json": '{"scripts": {"test": "vitest"}}', "pnpm-lock.yaml": ""},
        "yarn": {"package.json": '{"scripts": {"test": "mocha"}}', "yarn.lock": ""},
        "bun": {"package.json": '{"scripts": {"test": "bun test"}}', "bun.lock": ""},
        "bunb": {"package.json": '{"scripts": {"test": "bun test"}}', "bun.lockb": ""},
        "npm-placeholder": {"package.json": '{"scripts":{"test":"echo \\"Error: no test specified\\" && exit 1"}}'},
        "npm-placeholder-ts": {"package.json": '{"scripts":{"test":"echo no test specified"}}', "tsconfig.json": "{}"},
        "npm-badjson": {"package.json": '{"scripts": {"test": "jest",}}', "Makefile": "test:\n\techo\n"},
        "npm-type": {"package.json": '{"scripts": {"test": 5}}'},
        "npm-case": {"package.json": '{"SCRIPTS": {"test": "ava"}, "Scripts": {"lint": "x"}}'},
        "npm-null": {"package.json": '{"scripts": {"test": "ava"}, "scripts": null}', "tsconfig.json": ""},
        "npm-escape": {"package.json": '{"scripts": {"test": "t\\u00e9st \\ud83d\\ude00 \\ud800"}}'},
        "npm-noscripts": {"package.json": "{}", "Makefile": "build:\ntest: build\n"},
        "cargo": {"Cargo.toml": ""},
        "swift": {"Package.swift": ""},
        "py": {"pyproject.toml": ""},
        "setupcfg": {"setup.cfg": ""},
        "tox": {"tox.ini": ""},
        "make": {"Makefile": "all:\n\ntest:\n\tgo test\n"},
        "make-notest": {"Makefile": "all:\n tests:\n"},
    }
    for name, files in det.items():
        cs.append(C("detect-" + name, files, [["verify"], ["verify", "--detect"]]))
    cs.append(C("detect-configured", {"go.mod": "module x\n", "Cargo.toml": ""},
                [["verify", "--detect"], V("make", "--detect"), V("   ", "--detect"), V("\t\n", "--detect")]))
    cs.append(C("detect-hook", {".rnav/verify": "#!/bin/sh\nexit 0\n"}, [V("make", "--detect")], sh="chmod +x .rnav/verify"))
    cs.append(C("hook-dir", {".rnav/verify/": None, "go.mod": "module x\n"}, [["verify", "--detect"], V("make", "--detect")]))

    # --- --save
    cs.append(C("save-given", {"README": "x\n"}, [["verify", "--save", "make", "check"], ["verify", "--detect"],
                                                 ["verify", "--save", "go", "test", "-run", "X", "./..."],
                                                 ["verify", "--save", "--bogus", "--related"]]))
    cs.append(C("save-detected", {"Cargo.toml": ""}, [["verify", "--save"], ["verify", "--detect"]]))
    cs.append(C("save-nothing", {"README": "x\n"}, [["verify", "--save"], ["verify", "--save", "verify"]]))
    cs.append(C("save-rnav-is-file", {".rnav": "not a dir\n"}, [["verify", "--save", "true"]]))
    cs.append(C("save-then-run", {"README": "x\n"},
                [["verify", "--save", "echo from-hook; exit 1"], ["verify"], ["verify", "a.go"]], unix=True))
    cs.append(C("save-subdir", {"sub/x.txt": "x\n"}, [(["verify", "--save", "true"], {}, "sub"), (["verify"], {}, "sub")], unix=True))
    cs.append(C("save-overwrite", {".rnav/verify": "#!/bin/sh\nold\n"}, [["verify", "--save", "new"]], sh="chmod 644 .rnav/verify"))

    # --- flags
    cs.append(C("flags", {"README": "x\n"}, [["verify", "--bogus"], ["verify", "-x"], ["verify", "--json"],
                                            ["verify", "--detect", "--bogus"], ["verify", "--", "-x"],
                                            ["verify", "verify", "--detect"], ["verify", "-"],
                                            ["verify", "--related", "--related"], ["verify", "--verify"]]))

    # --- RNAV_VERIFY_CMD
    cs.append(C("cmd-ok", {"README": "x\n"}, [V("true"), V("echo out; true"), V("true", "--related"), V("true", "x.go", "y.py")]))
    cs.append(C("cmd-fail-quiet", {"README": "x\n"}, [V("exit 1"), V("exit 7"), V("printf 'no newline'; exit 2"), V("echo; exit 1")]))
    cs.append(C("cmd-env", {"README": "x\n", "app/models/user.rb": "x", "test/models/user_test.rb": "x",
                            "pkg/m.py": "x", "pkg/test_m.py": "x", "tests/test_m.py": "x"},
                [V('echo "C=[$RNAV_CHANGED_FILES] R=[$RNAV_RELATED_TESTS] P=[$(pwd)]"; exit 1', "app/models/user.rb", "pkg/m.py"),
                 V('echo "C=[$RNAV_CHANGED_FILES] R=[$RNAV_RELATED_TESTS]"; exit 1', "--related", "app/models/user.rb", "pkg/m.py"),
                 V('echo "R=[$RNAV_RELATED_TESTS]"; exit 1', "--related", "nothing.go"),
                 V('echo "R=[$RNAV_RELATED_TESTS]"; exit 1', "--related"),
                 V('echo "C=[$RNAV_CHANGED_FILES]"; exit 1', "--related", "app/models/user.rb", cwd="pkg"),
                 V('echo "C=[$RNAV_CHANGED_FILES]"; exit 1', "./a.go", "../x/y.go", "/abs/z.go", "a b.go")]))
    related = {
        "README": "x\n",
        "app/models/user.rb": "x", "test/models/user_test.rb": "x", "spec/models/user_spec.rb": "x",
        "lib/tools/x.rb": "x", "test/lib/tools/x_test.rb": "x", "spec/lib/tools/x_spec.rb": "x", "test/tools/x_test.rb": "x",
        "app/views/errors/show.html.erb": "x", "test/controllers/errors_controller_test.rb": "x",
        "spec/requests/errors_spec.rb": "x",
        "pkg/m.py": "x", "pkg/test_m.py": "x", "pkg/m_test.py": "x", "tests/test_m.py": "x", "tests/pkg/test_m.py": "x",
        "test/test_m.py": "x",
        "src/a.ts": "x", "src/a.test.ts": "x", "src/a.spec.js": "x", "src/__tests__/a.tsx": "x",
        "src/__tests__/a.test.mjs": "x", "web/c.vue": "x", "web/c.spec.ts": "x",
        "z_test.go": "x", "spec/thing_spec.rb": "x", "q.test.js": "x", "test_solo.py": "x",
        "src/__tests__/": None, "src/a.test.ts.dir/": None,
    }
    files_rel = ["app/models/user.rb", "lib/tools/x.rb", "app/views/errors/show.html.erb", "pkg/m.py", "src/a.ts",
                 "web/c.vue", "z_test.go", "spec/thing_spec.rb", "q.test.js", "test_solo.py", "missing.rb", "x.svelte"]
    cs.append(C("related-map", related, [V('echo "R=[$RNAV_RELATED_TESTS]"; exit 1', "--related", *files_rel),
                                         V("true", "--related", *files_rel), V("true", "--related", "README")]))
    cs.append(C("related-hook", dict(related, **{".rnav/verify": "#!/bin/sh\necho \"hook R=[$RNAV_RELATED_TESTS]\"\nexit 1\n"}),
                [["verify", "--related", "pkg/m.py"], ["verify", "--related", "README"], ["verify", "pkg/m.py"]],
                sh="chmod +x .rnav/verify"))
    cs.append(C("hook-not-executable", {".rnav/verify": "#!/bin/sh\nexit 0\n"}, [["verify"]], sh="chmod 644 .rnav/verify", unix=True))
    cs.append(C("hook-dir-falls-through", {".rnav/verify/": None}, [V("echo env-cmd; exit 1"), ["verify"]]))
    cs.append(C("hook-symlink", {"real.sh": "#!/bin/sh\necho via-link; exit 3\n", ".rnav/": None},
                [["verify"]], sh="chmod +x real.sh && ln -s ../real.sh .rnav/verify", unix=True))
    cs.append(C("hook-dangling", {".rnav/": None}, [["verify"], V("true")], sh="ln -s nowhere .rnav/verify", unix=True))

    # --- failures parsed into addresses
    cs.append(C("fail-addresses", FAIL_SRC, [V(fail_cmd(FAIL_LINES), "one/util.go"),
                                             V(fail_cmd(FAIL_LINES[:11]), "two/x.go"),
                                             V(fail_cmd(FAIL_LINES[11:])),
                                             V(fail_cmd(FAIL_LINES)),
                                             V(fail_cmd(["a.go:4: crlf\r", "sub/b.go:6: x\r"])),
                                             V(fail_cmd(["a.go:4: no newline at end"], "printf 'sub/b.go:6'; exit 1"))]))
    many = ["a.go:%d: e" % i for i in range(1, 9)] + ["sub/b.go:%d: e" % i for i in range(1, 8)]
    cs.append(C("fail-many", FAIL_SRC, [V(fail_cmd(many)), V(fail_cmd(["noise %d" % i for i in range(70)] + ["a.go:4: x"])),
                                        V(fail_cmd(["noise %d" % i for i in range(70)])),
                                        V(fail_cmd(["noise %d" % i for i in range(59)] + ["a.go:4: x"]))]))
    cs.append(C("fail-abs", FAIL_SRC, [V('echo "$(pwd)/a.go:4: abs"; echo "$(pwd)/vendor/v.go:3: abs vendored"; exit 1')]))
    cs.append(C("fail-bytes", FAIL_SRC,
                [V("printf 'a.go:4: \\377\\376 bad utf8\\nsub/b.go:6 \\303\\251\\n\\v a.go:8 vtab\\n\\f a.go:3 ff\\n'; exit 1"),
                 V("printf 'K\\342\\204\\252 a.go:4\\n'; exit 1")]))
    cs.append(C("fail-huge-line", FAIL_SRC,
                [V("printf 'a.go:4: first\\n'; head -c 4194304 /dev/zero | tr '\\0' x; printf '\\nsub/b.go:6: after\\n'; exit 1"),
                 V("printf 'a.go:4: first\\n'; head -c 4194303 /dev/zero | tr '\\0' x; printf '\\nsub/b.go:6: after\\n'; exit 1")],
                unix=True))
    cs.append(C("fail-signal", FAIL_SRC, [V("echo a.go:4: before; kill -9 $$")], unix=True))
    cs.append(C("fail-outside-git", FAIL_SRC, [V(fail_cmd(["a.go:4: x", "x_test.go:3: y"])), V("touch new.txt; exit 1")], git=False))
    cs.append(C("fail-subdir-cwd", FAIL_SRC, [V(fail_cmd(["a.go:4: x", "b.go:6: y"]), "sub/b.go", cwd="sub")]))

    # --- side effects of the check
    se = {"a.go": "package m\n", "go.sum": "x v1\n", "gen.go": "// Code generated by x. DO NOT EDIT.\npackage m\n",
          "keep.txt": "k\n", "b c.txt": "x\n", "it's.txt": "q\n", "lib.min.js": "x", "del.txt": "d\n"}
    se_post = {"dirty.txt": "dirty\n", "untracked-old.txt": "u\n", "keep.txt": "k2\n"}
    cs.append(C("effects", dict(se, **{"dirty.txt": "clean\n"}), [
        V("echo y >> a.go; echo z >> go.sum; echo g >> gen.go; echo q >> \"b c.txt\"; echo r >> \"it's.txt\"; echo m >> lib.min.js"),
        V("for i in 1 2 3 4 5 6 7 8 9 10; do echo $i > new$i.tmp; done; rm untracked-old.txt; exit 1"),
        V("git checkout -q -- dirty.txt; rm del.txt"),
        V("echo again >> keep.txt; mkdir -p d/e && echo x > d/e/f.txt"),
        V("true"),
    ], post=se_post))
    cs.append(C("effects-badname", {"a.txt": "a\n"}, [V("printf x > \"$(printf 'bad\\377.txt')\"; echo x > a.txt; exit 1")], unix=True))
    cs.append(C("effects-none", {"a.txt": "a\n"}, [V("cat a.txt >/dev/null")], post={"u.txt": "u\n"}))

    # --- the built-in go vet check (needs go on PATH)
    vet_bad, test_bad = VET_BAD, TEST_BAD
    if golden.mode():  # the go shim's failures (gharness.GO_SHIM)
        vet_bad = dict(VET_BAD, **{"a.go": VET_BAD["a.go"] + "// goshim-fail: fmt.Printf format %d has arg \"x\" of wrong type string\n"})
        test_bad = dict(TEST_BAD, **{"sub/b_test.go": TEST_BAD["sub/b_test.go"] + "// goshim-fail: --- FAIL: TestB: want 2\n"})
    cs.append(C("govet-ok", GO_SRC, [["verify"], ["verify", "--related", "a.go", "sub/b.go", "README.md"], ["verify", "--detect"]],
                gopath="shim"))
    cs.append(C("govet-bad", vet_bad, [["verify"], ["verify", "--related", "a.go"]], gopath="shim"))
    # go test prints its run time: compared as "<t>s"
    cs.append(C("gotest-bad", test_bad, [["verify", "--related", "sub/b.go"], ["verify", "--related", "sub/b_test.go", "a.go"]],
                norm=rb"\t[0-9.]+s\n", gopath="shim"))
    if golden.mode():  # the go.mod default with no go on PATH
        cs.append(C("govet-missing", GO_SRC, [["verify"], ["verify", "--related", "a.go"], ["verify", "--detect"]]))
    return cs


def write_files(root, files):
    for p, data in files.items():
        full = os.path.join(root, *p.rstrip("/").split("/"))
        if p.endswith("/"):
            os.makedirs(full, exist_ok=True)
            continue
        os.makedirs(os.path.dirname(full), exist_ok=True)
        with open(full, "wb") as f:
            f.write(data if isinstance(data, bytes) else data.encode())


def git_env():
    e = dict(os.environ)
    e.update(GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@t", GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@t",
             GIT_AUTHOR_DATE="2026-01-01T00:00:00Z", GIT_COMMITTER_DATE="2026-01-01T00:00:00Z")
    return e


def build_fixture(case, dest):
    if os.path.exists(dest):
        harnessfs.rmtree(dest)
    os.makedirs(dest)
    write_files(dest, case["files"])
    if case["sh"]:
        subprocess.run(["sh", "-c", case["sh"]], cwd=dest, check=True)
    if case["git"]:
        e = git_env()
        subprocess.run(["git", "init", "-q", "."], cwd=dest, check=True, env=e)
        subprocess.run(["git", "config", "core.autocrlf", "false"], cwd=dest, check=True, env=e)
        harnessfs.quiet_git(dest, env=e)
        subprocess.run(["git", "add", "-A"], cwd=dest, check=True, env=e)
        subprocess.run(["git", "commit", "-q", "-m", "init", "--allow-empty"], cwd=dest, check=True, env=e)
    write_files(dest, case["post"])


def normalize(b, norm):
    import re
    return re.sub(norm, b"\t<t>s\n", b) if norm else b


def snapshot(root, norm=None):
    """Every path under root except .git: (type, mode, content hash or link)."""
    out = {}
    for dp, dns, fns in os.walk(root):
        dns[:] = [d for d in dns if not (dp == root and d == ".git")]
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
                with open(p, "rb") as f:
                    out[rel] = ("file", mode, hashlib.sha256(normalize(f.read(), norm)).hexdigest()[:16])
    return out


# go-only-begin
def run_side(binary, is_rust, case, work, home, verbose):
# go-only-else
# def run_side(binary, case, work, home, verbose):
# go-only-end
    if os.path.exists(work):
        harnessfs.rmtree(work)
    if os.path.exists(home):
        harnessfs.rmtree(home)
    os.makedirs(home)
    harnessfs.copytree(case["tpl"], work, symlinks=True)
    results = []
    for argv, env, cwd in case["cmds"]:
        e = {k: v for k, v in os.environ.items() if not k.startswith("RNAV_")}
        e["RNAV_HOME"] = home
        if case.get("PATH"):
            e["PATH"] = case["PATH"]
        e.update(env)
        # go-only-begin
        if is_rust:
            e["RNAV_RS_NATIVE"] = "verify"
            e["RNAV_GO"] = os.path.join(home, "no-such-go")
        # go-only-end
        d = os.path.join(work, cwd) if cwd else work
        e["PWD"] = d
        p = subprocess.run([binary, *argv], cwd=d, env=e, stdin=subprocess.DEVNULL, capture_output=True, timeout=600)
        results.append((normalize(p.stdout, case["norm"]), normalize(p.stderr, case["norm"]), p.returncode))
    return results, snapshot(work), snapshot(home, case["norm"])


# go-only-begin
def show(a, b, label):
    import difflib
    al = a.decode("utf-8", "replace").splitlines()
    bl = b.decode("utf-8", "replace").splitlines()
    for l in list(difflib.unified_diff(al, bl, "go." + label, "rs." + label, lineterm=""))[:14]:
        print("    " + l[:240])


def crash_and_race(go, rs, scratch, rounds, seed, rust_only=False):
    """verify --save: kill -9 mid-write never tears the hook; concurrent
    Go and Rust saves (rust_only: eight Rust saves) leave one whole script
    and no temp files."""
# go-only-else
# def crash_and_race(rs, scratch, rounds, seed):
#     """verify --save: kill -9 mid-write never tears the hook; eight
#     concurrent saves leave one whole script and no temp files."""
# go-only-end
    rnd = random.Random(seed)
    repo = os.path.join(scratch, "crash")
    if os.path.exists(repo):
        harnessfs.rmtree(repo)
    os.makedirs(os.path.join(repo, ".git"))
    hook = os.path.join(repo, ".rnav", "verify")
    # A large script widens the write window. One argv string: < 128 KiB on
    # Linux; Windows caps the whole command line at 32767 UTF-16 units
    # (CreateProcess, WinError 206), the binary's path included.
    big = "x" * (100000 if not WINDOWS else 30000)

    def script(cmd, why="given"):
        return ("#!/bin/sh\n# Written by `rnav verify --save` (" + why + "). rnav runs this after an\n"
                "# edit committed with --verify; edit it freely. It sees:\n"
                "#   RNAV_CHANGED_FILES  files the edit touched (space-separated)\n"
                "#   RNAV_RELATED_TESTS  with --verify=related: tests mapped from them\n"
                "#                       (empty otherwise, so the full suite runs)\n"
                "set -e\n" + cmd + "\n").encode()

    env = {k: v for k, v in os.environ.items() if not k.startswith("RNAV_")}
    env["RNAV_HOME"] = os.path.join(scratch, "crash-home")
    # go-only-begin
    rsenv = dict(env, RNAV_RS_NATIVE="verify", RNAV_GO=os.path.join(scratch, "no-such-go"))
    # go-only-else
    # rsenv = env
    # go-only-end
    bad = 0
    killed = 0
    for i in range(rounds):
        old, new = "old%d %s" % (i, big), "new%d %s" % (i, big)
        subprocess.run([rs, "verify", "--save", old], cwd=repo, env=rsenv, capture_output=True, check=True)
        p = subprocess.Popen([rs, "verify", "--save", new], cwd=repo, env=rsenv, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(rnd.random() * 0.004)
        p.kill()
        if p.wait() != 0:
            killed += 1
        with open(hook, "rb") as f:
            got = f.read()
        if got not in (script(old), script(new)):
            print("CRASH: torn hook after kill (round %d, %d bytes)" % (i, len(got)))
            bad += 1
        # go-only-begin
        # temp files a kill leaves (Go leaves them too): clean for the next round
        # go-only-else
        # # temp files a kill leaves: clean for the next round
        # go-only-end
        for n in os.listdir(os.path.dirname(hook)):
            if n != "verify":
                os.remove(os.path.join(os.path.dirname(hook), n))
    print("crash: %d rounds, %d killed mid-run, %d torn" % (rounds, killed, bad))

    # go-only-begin
    # race: 4 Go + 4 Rust saves at once, several rounds
    # go-only-else
    # # race: 8 saves at once, several rounds
    # go-only-end
    for r in range(max(1, rounds // 10)):
        procs, want = [], []
        for k in range(8):
            cmd = "race%d-%d %s" % (r, k, big[: 1000 * (k + 1)])
            want.append(script(cmd))
            # go-only-begin
            b, e = (go, env) if k % 2 == 0 and not rust_only else (rs, rsenv)
            procs.append(subprocess.Popen([b, "verify", "--save", cmd], cwd=repo, env=e, stdout=subprocess.DEVNULL,
            # go-only-else
            # procs.append(subprocess.Popen([rs, "verify", "--save", cmd], cwd=repo, env=rsenv, stdout=subprocess.DEVNULL,
            # go-only-end
                                          stderr=subprocess.PIPE))
        for p in procs:
            if p.wait() != 0:
                print("RACE: a save failed: " + p.stderr.read().decode()[:200])
                bad += 1
        with open(hook, "rb") as f:
            got = f.read()
        if got not in want:
            print("RACE: hook is none of the scripts (round %d)" % r)
            bad += 1
        left = [n for n in os.listdir(os.path.dirname(hook)) if n != "verify"]
        if left:
            print("RACE: temp files left: %s" % left)
            bad += 1
        if not WINDOWS and os.stat(hook).st_mode & 0o777 != 0o755:
            print("RACE: hook mode %o" % (os.stat(hook).st_mode & 0o777))
            bad += 1
    # go-only-begin
    print("race: %d rounds of %s saves" % (max(1, rounds // 10), "8 Rust" if rust_only else "4 Go + 4 Rust"))
    # go-only-else
    # print("race: %d rounds of 8 saves" % max(1, rounds // 10))
    # go-only-end
    return bad


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--go", required=True)  # go-only
    ap.add_argument("--rust", required=True)
    ap.add_argument("--scratch", required=True)
    ap.add_argument("--only", default="")
    ap.add_argument("--crash-rounds", type=int, default=60)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("-v", action="store_true")
    a = ap.parse_args()
    # go-only-begin
    go, rs = os.path.abspath(a.go), os.path.abspath(a.rust)
    # go-only-else
    # rs = os.path.abspath(a.rust)
    # go-only-end
    scratch = os.path.abspath(a.scratch)
    os.makedirs(scratch, exist_ok=True)
    # go-only-begin
    if golden.mode():
        return golden_main(a, go, rs, scratch)
    total = same = differ = skipped = 0
    for case in cases():
        if a.only and a.only not in case["name"]:
            continue
        if case["unix"] and WINDOWS:
            skipped += 1
            continue
        tpl = os.path.join(scratch, "tpl", case["name"])
        try:
            build_fixture(case, tpl)
        except (subprocess.CalledProcessError, OSError) as ex:
            print("SETUP FAILED %s: %s" % (case["name"], ex))
            differ += 1
            continue
        case["tpl"] = tpl
        work = os.path.join(scratch, "work", "repo")
        home = os.path.join(scratch, "work", "home")
        g = run_side(go, False, case, work, home, a.v)
        r = run_side(rs, True, case, work, home, a.v)
        for i, ((go_o, go_e, go_c), (rs_o, rs_e, rs_c)) in enumerate(zip(g[0], r[0])):
            total += 1
            argv = " ".join(case["cmds"][i][0])
            what = []
            if go_o != rs_o:
                what.append("stdout")
            if go_e != rs_e:
                what.append("stderr")
            if go_c != rs_c:
                what.append("exit(%d vs %d)" % (go_c, rs_c))
            if what:
                differ += 1
                print("DIFF [%s] %s :: rnav %s  %s" % (case["name"], " ".join(what), argv, case["cmds"][i][1]))
                if go_o != rs_o:
                    show(go_o, rs_o, "out")
                if go_e != rs_e:
                    show(go_e, rs_e, "err")
            else:
                same += 1
                if a.v:
                    print("same [%s] rnav %s (exit %d)" % (case["name"], argv, go_c))
                    sys.stdout.buffer.write(go_e[:2000])
        for label, gs, rs_ in (("tree", g[1], r[1]), ("RNAV_HOME", g[2], r[2])):
            total += 1
            if gs != rs_:
                differ += 1
                print("DIFF [%s] %s after the commands:" % (case["name"], label))
                for k in sorted(set(gs) | set(rs_)):
                    if gs.get(k) != rs_.get(k):
                        print("    %s: go %s rs %s" % (k, gs.get(k), rs_.get(k)))
            else:
                same += 1
    print("verify_diff: %d checks, %d identical, %d differ%s" % (total, same, differ,
          (", %d cases skipped (Unix only)" % skipped) if skipped else ""))
    bad = 0
    if not a.only and a.crash_rounds > 0:
        bad = crash_and_race(go, rs, scratch, a.crash_rounds, a.seed)
    return 1 if differ or bad else 0
    # go-only-else
    # return golden_main(a, rs, scratch)
    # go-only-end


def golden_snapshot(root, subs, contents):
    """Like snapshot(), normalised: names and (contents=True) the file bytes
    themselves through golden.norm, else a hash of the normalised bytes."""
    out = []
    rb = os.fsencode(root)
    for dp, dns, fns in os.walk(rb):
        dns[:] = sorted(d for d in dns if not (dp == rb and d == b".git"))
        for n in sorted(dns + fns):
            p = os.path.join(dp, n)
            rel = golden.norm(os.path.relpath(p, rb).replace(b"\\", b"/"), subs)
            st = os.lstat(p)
            mode = b"" if WINDOWS else b"%o" % (st.st_mode & 0o7777)
            if stat.S_ISLNK(st.st_mode):
                out.append(rel + b"\tlink " + mode + b" " + golden.norm(os.readlink(p), subs) + b"\n")
            elif stat.S_ISDIR(st.st_mode):
                out.append(rel + b"\tdir " + mode + b"\n")
            else:
                with open(p, "rb") as f:
                    data = golden.norm(f.read(), subs)
                if contents:
                    out.append(rel + b"\tfile " + mode + b" %d\n" % len(data) + data + b"\n")
                else:
                    out.append(rel + b"\tfile " + mode + b" " + golden.sha256(data)[:16] + b"\n")
    return b"".join(out)


# go-only-begin
def golden_main(a, go, rs, scratch):
    which = gh.side()
# go-only-else
# def golden_main(a, rs, scratch):
# go-only-end
    if a.only and golden.mode() == "record":
        print("verify_diff: --only and record mode: a partial golden would be written")
        return 2
    # go-only-begin
    binary, is_rust = (go, False) if which == "go" else (rs, True)
    # go-only-else
    # binary = rs
    # go-only-end
    t = golden.Transcript("verify/%s/verify.txt" % golden.osname())
    paths = {"nogo": gh.child_path(scratch, False), "shim": gh.child_path(scratch, True)}
    total = skipped = 0
    for case in cases():
        if a.only and a.only not in case["name"]:
            continue
        if case["unix"] and WINDOWS:
            skipped += 1
            continue
        tpl = os.path.join(scratch, "tpl", case["name"])
        build_fixture(case, tpl)
        case["tpl"] = tpl
        case["PATH"] = paths[case["gopath"]]
        work = os.path.join(scratch, "work", "repo")
        home = os.path.join(scratch, "work", "home")
        # go-only-begin
        res, _, _ = run_side(binary, is_rust, case, work, home, a.v)
        # go-only-else
        # res, _, _ = run_side(binary, case, work, home, a.v)
        # go-only-end
        # a relative path from the work tree to / (cmd-env's /abs/z.go) is as deep as the scratch dir
        up = "../" * len([c for c in work.replace("\\", "/").split("/") if c and not c.endswith(":")])
        subs = ([(work, "$WORK"), (home, "$RNAV_HOME"), (scratch, "$SCRATCH"), (up, "$UP_TO_ROOT/")] + gh.uid_subs() +
                gh.hash_subs(gh.tree_paths(work, b"$WORK")))
        for i, (o, e, c) in enumerate(res):
            argv, env, cwd = case["cmds"][i]
            total += 1
            title = "%s %d: rnav %s" % (case["name"], i, " ".join(argv))
            fields = [("env", gh.jdump(env)), ("cwd", cwd), ("exit", c),
                      ("stdout", golden.norm(o, subs)), ("stderr", golden.norm(e, subs))]
            t.record_or_check(title, fields)
        total += 1
        t.record_or_check(case["name"] + ": after", [("tree", golden_snapshot(work, subs, False)),
                                                    ("RNAV_HOME", golden_snapshot(home, subs, True))])
    fails = t.fails if a.only else t.save()
    # go-only-begin
    print("verify_diff (%s from %s): %d checks, %d golden differences%s" % (
        golden.mode(), which, total, fails, (", %d cases skipped (Unix only)" % skipped) if skipped else ""))
    # go-only-else
    # print("verify_diff (%s): %d checks, %d golden differences%s" % (
    #     golden.mode(), total, fails, (", %d cases skipped (Unix only)" % skipped) if skipped else ""))
    # go-only-end
    bad = 0
    if golden.mode() == "check" and not a.only and a.crash_rounds > 0:
        # go-only-begin
        bad = crash_and_race(None, rs, scratch, a.crash_rounds, a.seed, rust_only=True)
        # go-only-else
        # bad = crash_and_race(rs, scratch, a.crash_rounds, a.seed)
        # go-only-end
    return 1 if fails or bad else 0


if __name__ == "__main__":
    sys.exit(main())
