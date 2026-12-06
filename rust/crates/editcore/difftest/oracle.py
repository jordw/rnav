#!/usr/bin/env python3
"""\
# go-only-begin
Differential oracle: Go rnav vs the Rust rnav on the edit commands
(rust/SPIKE-step4-edit.md): `plan`/`commit replace` (every form, symbol and
range targets included), `commit insert`, `plan`/`commit drop --in a range`
and `commit create`, with `--verify`, `--verify=related` and `--verify=…`
on every commit form; and the voted edits (rust/SPIKE-step4c-rename.md):
`plan`/`commit rename` (exact, --substring, --in, --round, --expand, --code
with --force, masks of 1/0/? that are right, short, long or bad, blank) and
`plan`/`commit drop --match`, as plan-then-commit sequences with the tree
moved in between now and then (an rnav edit, an outside write, a new file),
the plan cache aged past its TTL, or no plan at all (`--vote`, the share of
cases that are vote sequences).
# go-only-else
# CLI oracle: rnav's edit commands against their goldens
# (rust/SPIKE-step4-edit.md): `plan`/`commit replace` (every form, symbol and
# range targets included), `commit insert`, `plan`/`commit drop --in a range`
# and `commit create`, with `--verify`, `--verify=related` and `--verify=…`
# on every commit form; and the voted edits (rust/SPIKE-step4c-rename.md):
# `plan`/`commit rename` (exact, --substring, --in, --round, --expand, --code
# with --force, masks of 1/0/? that are right, short, long or bad, blank) and
# `plan`/`commit drop --match`, as plan-then-commit sequences with the tree
# moved in between now and then (an rnav edit, an outside write, a new file),
# the plan cache aged past its TTL, or no plan at all (`--vote`, the share of
# cases that are vote sequences).
# go-only-end

Each tree gets a check (setup_verify): none (exit 3, with or without a
detectable one), a `.rnav/verify` hook (passing, failing with addresses,
echoing its env, slow, editing tracked and untracked files, killing rnav
mid-check, interleaving stdout and stderr, not executable), RNAV_VERIFY_CMD,
or the `go vet ./...` default (go.mod); half the trees are real git repos,
so the check's side effects are reported.

# go-only-begin
Each case builds (or reuses) a small repo tree from real corpus files (source
files keep their language, so symbol targets and the "now:" report run the
parsers), copies it to one fixed path, runs the Go binary, snapshots stdout,
stderr, exit code, every file's bytes and mode and symlink target, the
RNAV_HOME it wrote (root.txt) and the commit-lock files under TMPDIR (Go's
lock key); then does the same with the Rust binary (RNAV_RS_NATIVE=plan,commit)
on a fresh copy at the same path, and compares. A sequence case runs 2-4
commands on one copy (edit, then edit or read the result again). Rust's
hand-offs to Go are counted through a wrapper in RNAV_GO: "native" is the
number of cases Rust answered itself.

  oracle.py --go <rnav-go> --rust <rnav> --corpus <dir>... [-n N] [--seed S] --scratch DIR

Seeds come from the Go tests: TestParseEdits/TestParseEditsErrors
(internal/plan/batch_test.go), the CRLF/insert pieces of
FuzzTransactionSplice (internal/edit/transaction_fuzz_test.go), and the
escape cases of UnescapeCandidates.
# go-only-else
# Each case builds (or reuses) a small repo tree from real corpus files (source
# files keep their language, so symbol targets and the "now:" report run the
# parsers), copies it to one fixed path, runs rnav, and records stdout,
# stderr, exit code, every file's bytes and mode and symlink target, the
# RNAV_HOME it wrote (root.txt) and the commit-lock files under TMPDIR. A
# sequence case runs 2-4 commands on one copy (edit, then edit or read the
# result again). Modes: see "golden mode" below.
#
#   oracle.py --rust <rnav> [--corpus <dir>...] [-n N] [--seed S] --scratch DIR
#
# Seeds: the edit-script parser's test cases, the CRLF/insert pieces of the
# transaction splice fuzz test, and the escape cases of UnescapeCandidates.
# go-only-end
"""
import argparse, collections, os, random, re, shutil, stat, subprocess, sys, json, hashlib
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..", "rsdiff"))
import harnessfs  # noqa: E402

PIECES = ["", "x", "YY", "\n", "z\n", "\r\n", "q\r\nr", "é", "\t", "​", "«»"]
PARSE_SEEDS = [
    "<<<<<<< old\na := \"x\" + $y\n=======\na := `z`\n>>>>>>> new\n\n<<<<<<< sub/b.yml\nline1\nline2\n=======\n>>>>>>>\n",
    "<<<<<<<\nx\n=======\n\n>>>>>>>\n",
    "",
    "hello\n<<<<<<<\nx\n=======\ny\n>>>>>>>\n",
    "<<<<<<<\nx\n=======\ny\n",
    "<<<<<<<\nx\n>>>>>>>\n",
    "<<<<<<<\n=======\ny\n>>>>>>>\n",
    "<<<<<<<\nx\n<<<<<<<\nx\n=======\ny\n>>>>>>>\n",
    "   \n\t\n",
    "<<<<<<<   old  \nx\n=======\ny\n>>>>>>>   new\n",
    "<<<<<<<old\nx\n=======\ny\n>>>>>>>\n",
    "<<<<<<< old\r\nx\r\n=======\r\ny\r\n>>>>>>> new\r\n",
    "\xa0garbage é" * 10 + "\n",
]
ESCAPES = ['\\"', "\\'", "\\$", "\\`", "\\\\", "\\n", "\\t"]
EXTS = [".txt", ".md", ".cfg", "", ".TXT", ".json", ".toml", ".sh"]
# Extensions with a parser: a corpus file keeping one of these runs the
# parsers (symbol targets, "now: file:Symbol", "edit 1: … [Sym]").
PARSED = (".go", ".py", ".ts", ".js", ".rs", ".rb", ".java", ".c", ".h", ".cpp", ".yml", ".yaml", ".lua",
          ".kt", ".swift", ".php", ".scala", ".zig", ".cs", ".erb")
SYMRE = re.compile(rb"(?:func|def|class|fn|struct|interface|type|module|function|const|let|var|enum|trait|impl)\s+"
                   rb"(?:\([^)]*\)\s*)?([A-Za-z_][A-Za-z0-9_]*)")
EXE = ".exe" if os.name == "nt" else ""  # go-only
# .rnav/verify hooks (setup_verify). "kill" checks that the command's output
# was written before the check started: rnav dies mid-check.
HOOKS = {
    "pass": "#!/bin/sh\necho checking >&2\nexit 0\n",
    "fail-addr": "#!/bin/sh\necho 'sym.go:5:2: undefined: thing'\necho './sub/k.py:3: error here' >&2\n"
                 "echo 'missing.go:9: nope'\necho '  File \"sub/k.py\", line 2, in m'\n"
                 "echo 'wide.txt(1,3): error TS1005: x'\necho 'sym.go:12: again'\nexit 1\n",
    "env": "#!/bin/sh\necho \"changed=[$RNAV_CHANGED_FILES] related=[$RNAV_RELATED_TESTS] pwd=$(pwd)\"\nexit 1\n",
    "slow": "#!/bin/sh\nsleep 1\necho slow done\nexit 0\n",
    "edits": "#!/bin/sh\necho touched >> gen.txt\nfor i in 1 2 3 4 5 6 7 8 9 10; do echo $i > made$i.tmp; done\n"
             "rm -f empty.txt\nexit 0\n",
    "edits-fail": "#!/bin/sh\necho x >> go.sum\necho new > \"sp ace's.tmp\"\necho 'sym.go:3: broke'\nexit 2\n",
    "interleave": "#!/bin/sh\necho out1\necho err1 >&2\necho out2\necho 'sym.go:3: bad' >&2\nprintf 'no newline'\nexit 3\n",
    "kill": "#!/bin/sh\nkill -9 $PPID\nsleep 0.3\n",
    "noexec": "#!/bin/sh\nexit 0\n",
}
ENV_CMDS = ["true", "echo \"$RNAV_CHANGED_FILES\"; exit 2", "   ", "printf 'sym.go:5: no newline'; false",
            "sleep 1; echo late >&2", "echo $RNAV_RELATED_TESTS; echo x >> uni.txt; exit 1"]
# go-only-begin
WRAPPER_GO = r'''package main

// Appends a line to $ORACLE_GO_LOG, then runs $ORACLE_GO_REAL with the same
// args, stdio and env, and exits with its code (or is killed, as it was).
import (
	"os"
	"os/exec"
	"strings"
)

func main() {
	if f, err := os.OpenFile(os.Getenv("ORACLE_GO_LOG"), os.O_APPEND|os.O_CREATE|os.O_WRONLY, 0o644); err == nil {
		f.WriteString(strings.ReplaceAll(strings.Join(os.Args[1:], " "), "\n", "\\n") + "\n")
		f.Close()
	}
	c := exec.Command(os.Getenv("ORACLE_GO_REAL"), os.Args[1:]...)
	c.Stdin, c.Stdout, c.Stderr = os.Stdin, os.Stdout, os.Stderr
	if err := c.Run(); err != nil {
		if e, ok := err.(*exec.ExitError); ok {
			if e.ExitCode() == -1 { // killed (a check's kill -9 $PPID): die the same way
				p, _ := os.FindProcess(os.Getpid())
				p.Signal(os.Kill)
			}
			os.Exit(e.ExitCode())
		}
		os.Exit(2)
	}
}
'''


def counting_wrapper(scratch):
    exe = os.path.join(scratch, "rnav-go-counting" + EXE)
    src = os.path.join(scratch, "wrapsrc")
    os.makedirs(src, exist_ok=True)
    with open(os.path.join(src, "main.go"), "w", encoding="utf-8", newline="") as f:
        f.write(WRAPPER_GO)
    with open(os.path.join(src, "go.mod"), "w", encoding="utf-8", newline="") as f:
        f.write("module wrap\n\ngo 1.21\n")
    subprocess.run(["go", "build", "-o", exe, "."], cwd=src, check=True, capture_output=True)
    return exe
# go-only-end


def symbols_of(data):
    return sorted(set(m.group(1).decode() for m in SYMRE.finditer(data)))



def load_corpus(dirs, limit=4000):
    files = []
    for d in dirs:
        for dp, dn, fn in os.walk(d):
            dn[:] = sorted(x for x in dn if x not in (".git", "node_modules", "target", ".lake"))
            for f in sorted(fn):
                p = os.path.join(dp, f)
                try:
                    if os.path.islink(p) or os.path.getsize(p) > 300000:
                        continue
                except OSError:
                    continue
                files.append(p)
    random.Random(1).shuffle(files)
    return files[:limit]


def _odd_names():
    """Names that are not UTF-8 (Windows: an unpaired surrogate; a backslash-udcXX escape is
    the byte XX on Unix) where the file system takes them (not macOS's APFS),
    and names in U+10FF00..U+10FFFF everywhere (rust/SPIKE-step6-bytepaths.md)."""
    names = ["\U0010ff41hi", "z\U0010ffff"]
    import tempfile
    d = tempfile.mkdtemp(prefix="rnav-oddprobe-")
    try:
        open(os.path.join(d, "caf\udcff"), "wb").close()
        names += ["caf\udcff", "\udc80lead", "d\udcc3"]
    except (OSError, UnicodeError):
        pass
    harnessfs.rmtree(d, ignore_errors=True)
    return names


ODD_NAMES = _odd_names()


WIN_RESERVED = {"CON", "PRN", "AUX", "NUL"} | {f"COM{i}" for i in range(1, 10)} | {f"LPT{i}" for i in range(1, 10)}


def build_tree(rng, corpus, dest):
    if os.path.exists(dest):
        harnessfs.rmtree(dest)
    os.makedirs(os.path.join(dest, ".git"))
    files = {}
    dirs = ["", "", "sub", "sub/deeper", "pkg", "pkg/a", "docs"]
    n = rng.randint(4, 14)
    for i in range(n):
        src = rng.choice(corpus)
        try:
            data = open(src, "rb").read()
        except OSError:
            continue
        if rng.random() < 0.7 and len(data) > 3000:
            s = rng.randint(0, len(data) - 2000)
            data = data[s:s + rng.randint(200, 2000)]
        d = rng.choice(dirs)
        name = os.path.splitext(os.path.basename(src))[0].replace(" ", "_") or "f"
        if os.name == "nt" and name.split(".")[0].upper() in WIN_RESERVED:
            name = "w_" + name  # NUL, CON, … are devices on Windows (no rng draw: same trees elsewhere)
        if rng.random() < 0.08:
            name = rng.choice(["naïve name", "日本", "a b", "x,y", "dash-", "-lead"]) + name[:5]
        elif rng.random() < 0.06:
            name = rng.choice(ODD_NAMES) + name[:5]
        if rng.random() < 0.03:
            d = rng.choice(ODD_NAMES)
        ext = os.path.splitext(src)[1]
        if ext.lower() in PARSED and rng.random() < 0.6:
            rel = (d + "/" if d else "") + name + ext
        else:
            rel = (d + "/" if d else "") + name + rng.choice(EXTS)
        r = rng.random()
        if r < 0.2:
            data = data.replace(b"\r\n", b"\n").replace(b"\n", b"\r\n")
        elif r < 0.27:
            lines = data.split(b"\n")
            data = b"\n".join(l + (b"\r" if rng.random() < 0.5 else b"") for l in lines)
        elif r < 0.32:
            data = data.rstrip(b"\n")
        files[rel] = data
    # fixed specials
    common = rng.choice([b"TODO", b"return", b"func", b"the", b"import"])
    files["gen.txt"] = b"// Code generated by tool. DO NOT EDIT.\n\n" + common + b" here\n"
    files["go.sum"] = b"example.com/m v1.0.0 h1:" + common + b"\n"
    files["bin.dat"] = b"\x00\x01" + common + b"\x00"
    files[".gitignore"] = b"ignored/\n*.log\n"
    files["ignored/x.txt"] = common + b" ignored\n"
    files["a.log"] = common + b" log\n"
    files["tabs.txt"] = b"a\t" + common + b"\tb\n\t" + common + b"\n" + common + b"\xff\tz\n"
    files["empty.txt"] = b""
    files["sub/keep.txt"] = common + b" in sub\n"
    files["uni.txt"] = "héllo «x» ​ ".encode() + common + b"\n\xe2\x82 broken " + common + b"\n"
    files["nested/.git/HEAD"] = b"ref\n"
    files["nested/n.txt"] = common + b"\n"
    if rng.random() < 0.3:
        files["big.txt"] = (common + b" ") * (1100000 // (len(common) + 1))
    for rel, data in list(files.items()):
        p = os.path.join(dest, rel)
        try:
            os.makedirs(os.path.dirname(p), exist_ok=True)
            with open(p, "wb") as f:
                f.write(data)
        except (OSError, UnicodeError):
            # a name this file system refuses (APFS: invalid UTF-8; Windows:
            # unpaired surrogates): leave it out, as oddnames.py does
            del files[rel]
    if "nested/.git/HEAD" in files:
        pass
    # an executable and a symlink
    exe = os.path.join(dest, "run.sh.txt")
    with open(exe, "wb") as f:
        f.write(b"#!/bin/sh\necho " + common + b"\n")
    os.chmod(exe, 0o755)
    ro = os.path.join(dest, "readonly.txt")
    with open(ro, "wb") as f:
        f.write(common + b" read-only\n")
    os.chmod(ro, 0o444)
    files["readonly.txt"] = common + b" read-only\n"
    src_go = (b"package p\n\n// Doc for Alpha.\n// More doc.\nfunc Alpha() int {\n\treturn 1 // " + common +
              b"\n}\n\n#define NOT_DOC 1\n// Beta doc\nfunc Beta(x int) {\n\t" + common + b"(x)\n\t" + common +
              b"(x)\n}\n\ntype T struct{}\n\nfunc (T) Gamma() {}\n\nfunc Alpha2() {}")
    files["sym.go"] = src_go
    with open(os.path.join(dest, "sym.go"), "wb") as f:
        f.write(src_go)
    py = b"class K:\n    @staticmethod\n    def m(self):\n        return 1\n\n\ndef top():\n    pass\n"
    files["sub/k.py"] = py
    with open(os.path.join(dest, "sub/k.py"), "wb") as f:
        f.write(py.replace(b"\n", b"\r\n") if rng.random() < 0.3 else py)
    try:
        os.symlink("gen.txt", os.path.join(dest, "link.txt"))
        os.symlink("sub", os.path.join(dest, "sublink"))
        os.symlink("sym.go", os.path.join(dest, "symlink.go"))
    except OSError:
        pass  # no symlinks here (Windows without the privilege)
    with open(os.path.join(dest, "wide.txt"), "wb") as f:
        f.write(("Ω≈ç√∫ " * 20 + "\u0378\u0c80\U0001F600 \u00ad end " + common.decode() + "\n").encode() * 3
                + b"\x80\x81 " + common + b" \xf4\x90\x80\x80\n")
    files["wide.txt"] = open(os.path.join(dest, "wide.txt"), "rb").read()
    out = {k: v for k, v in files.items() if not k.startswith(("nested/", "ignored/")) and k not in ("a.log", "bin.dat")}
    if os.path.islink(os.path.join(dest, "link.txt")):
        out["link.txt"] = files["gen.txt"]
        out["symlink.go"] = files["sym.go"]
    return out


def setup_verify(rng, dest):
    """Gives the tree a check for --verify; returns the env the runs get."""
    env = {}
    kind = rng.choices(["none", "detect", "hook", "env", "gomod"], [20, 8, 45, 17, 10])[0]
    if kind == "hook" and os.name == "nt":
        kind = rng.choice(["hook", "env"])
    if kind == "detect":
        name, body = rng.choice([("Makefile", "test:\n\ttrue\n"), ("package.json", '{"scripts":{"test":"jest"}}\n'),
                                 ("Cargo.toml", "[package]\nname='x'\n")])
        with open(os.path.join(dest, name), "w", encoding="utf-8", newline="") as f:
            f.write(body)
    elif kind == "hook":
        name = rng.choice(sorted(h for h in HOOKS if not (os.name == "nt" and h == "kill")))
        os.makedirs(os.path.join(dest, ".rnav"), exist_ok=True)
        p = os.path.join(dest, ".rnav", "verify")
        with open(p, "w", encoding="utf-8", newline="") as f:
            f.write(HOOKS[name])
        os.chmod(p, 0o644 if name == "noexec" else 0o755)
    elif kind == "env":
        env["RNAV_VERIFY_CMD"] = rng.choice(ENV_CMDS)
    elif kind == "gomod":
        with open(os.path.join(dest, "go.mod"), "w", encoding="utf-8", newline="") as f:
            f.write("module example.com/m\n\ngo 1.21\n")
        env.update(GOFLAGS="-p=1", GOPROXY="off", GOTOOLCHAIN="local", GOWORK="off")
    if rng.random() < 0.5:  # a real repo: the check's side effects are reported
        harnessfs.rmtree(os.path.join(dest, ".git"))
        g = ["git", "-c", "user.name=t", "-c", "user.email=t@t.invalid", "-c", "core.autocrlf=false"]
        subprocess.run(["git", "init", "-q"], cwd=dest, check=True)
        harnessfs.quiet_git(dest)
        subprocess.run(g + ["add", "-A"], cwd=dest, check=True, capture_output=True)
        subprocess.run(g + ["commit", "-qm", "init"], cwd=dest, check=True, capture_output=True)
    return kind, env


def mutate(rng, s):
    r = rng.random()
    if r < 0.15:
        return ""
    if r < 0.3:
        return s + rng.choice(PIECES)
    if r < 0.45:
        return rng.choice(PIECES) + s[::-1][:20]
    if r < 0.55:
        return s.upper()
    if r < 0.65:
        return s.replace("\n", "\r\n")
    if r < 0.7:
        return s + "\n" + s
    return "".join(rng.choice(PIECES) for _ in range(rng.randint(1, 4))) + s[: len(s) // 2]


def pick_old(rng, data):
    text = data.decode("utf-8", "surrogateescape")
    if not text:
        return "nothing-here"
    r = rng.random()
    lines = text.split("\n")
    if r < 0.45:
        i = rng.randrange(len(lines))
        k = rng.choice([1, 1, 1, 2, 3])
        s = "\n".join(lines[i:i + k])
    elif r < 0.75:
        i = rng.randrange(len(text))
        s = text[i:i + rng.randint(1, 40)]
    elif r < 0.8:
        s = rng.choice(["return", "the", "func", "TODO", "import", "if", "\t", " ", "x", "e", ";\n", "\n\n"])
    elif r < 0.85:
        s = "".join(chr(rng.choice([0x378, 0xad, 0x200b, 0x1f600, 0xe000, 0x10ffff, 0xfffe, 0x7f, 0x1b, 0xe9, 0x301, 0x2028]))
                    for _ in range(rng.randint(1, 4))) + "x" * rng.randint(0, 70)
    else:
        s = "".join(rng.choice("abcxyz \n\"$\\") for _ in range(rng.randint(1, 8)))
    if rng.random() < 0.08:
        s = s.replace("\r\n", "\n")
    if rng.random() < 0.05:
        s = s.replace("$", "\\$").replace('"', '\\"') + rng.choice(ESCAPES)
    if s.strip() == "" and rng.random() < 0.7:
        s = "return"
    return s


def enc(s):
    return s.encode("utf-8", "surrogateescape")


def sym_target(rng, files, rels):
    """A file:Symbol address: a real symbol of a parsed file mostly."""
    parsed = [r for r in rels if r.lower().endswith(PARSED)] or rels
    f = rng.choice(parsed)
    names = symbols_of(files[f])
    r = rng.random()
    if names and r < 0.75:
        name = rng.choice(names)
    elif r < 0.85:
        name = rng.choice(["Alpha", "Beta", "Gamma", "T", "K", "m", "top", "Alpha2"])
        f = rng.choice(["sym.go", "sub/k.py", "symlink.go"]) if "sym.go" in files else f
    else:
        name = rng.choice(["Missing", "alpha", "Alph", "main", "x-y", "0", "1-2", "T.Gamma"])
    return f, name


def addr_for(rng, files, rels):
    r = rng.random()
    if r < 0.45:
        f, name = sym_target(rng, files, rels)
        return f + ":" + name
    f = rng.choice(rels)
    if r < 0.7:
        n = files[f].count(b"\n") + 1
        return f + ":" + str(rng.choice([1, 2, n, n + 1, n + 5, rng.randint(1, max(1, n)), 0, -1]))
    if r < 0.88:
        return f
    return rng.choice(["missing.go", "sub", "sub:3", "sublink/keep.txt", "/ABS/" + f, "./" + f, f + ":", "nope:Alpha"])


def gen_insert(rng, files):
    rels = sorted(files)
    argv = ["commit", "insert"]
    stdin, extra = None, {}
    which = rng.choices(["--after", "--before", "both", "none"], [50, 40, 4, 3])[0]
    if which in ("--after", "both"):
        argv += ["--after", addr_for(rng, files, rels)]
    if which in ("--before", "both"):
        argv += ["--before", addr_for(rng, files, rels)]
    r = rng.random()
    content = rng.choice(["func New() {}", "// note\nx := 1", "line\n", "a\nb\n\n", "\n", "# c\n@dec\n", "é\r\nz",
                          "\tindented()", "x" * 70])
    if r < 0.1:
        extra["content.in"] = enc(content)
        argv += ["--content", "@CONTENTFILE"]
    elif r < 0.18:
        argv += ["--content", "@-"]
        stdin = enc(content)
    elif r < 0.22:
        argv += ["--content", ""]
    elif r < 0.25:
        pass  # no --content
    elif r < 0.27:
        argv += ["--content", "@/nonexistent/c"]
    else:
        argv += ["--content", content]
    if rng.random() < 0.05:
        argv.append("--bogus")
    return argv, stdin, extra


def gen_drop(rng, files):
    rels = sorted(files)
    cmd = rng.choice(["plan", "commit", "commit"])
    argv = [cmd, "drop"]
    f = rng.choice(rels)
    n = files[f].count(b"\n") + 1
    lo = rng.choice([1, 1, 2, n, n + 1, rng.randint(1, max(1, n)), 0])
    hi = lo + rng.choice([0, 0, 1, 2, 5, -1, 1000])
    r = rng.random()
    if r < 0.85:
        argv += ["--in", f"{f}:{lo}-{hi}"]
    elif r < 0.9:
        argv += ["--in", f]
    elif r < 0.93:
        pass
    elif r < 0.96:
        argv += ["--in", f"/ABS/{f}:{lo}-{hi}"]
    else:
        argv += ["--match", "return"]  # a vote with no mask: drops every candidate
    if cmd == "commit" and rng.random() < 0.1:
        argv.append("--force")
    if rng.random() < 0.03:
        argv.append("--all")
    return argv, None, {}


def gen_create(rng, files):
    rels = sorted(files)
    argv = ["commit", "create"]
    stdin, extra = None, {}
    r = rng.random()
    if r < 0.35:
        path = rng.choice(["new.txt", "n.go", "sub/new.md", "deep/a/b/c.txt", "-dash.txt", "sp ace.txt"])
    elif r < 0.55:
        path = rng.choice(rels)
    elif r < 0.65:
        path = rng.choice(["link.txt", "symlink.go", "sublink/x.txt", "readonly.txt"])
    elif r < 0.72:
        path = "/ABS/created/z.txt"
    elif r < 0.8:
        path = rng.choice(["gen.txt/under", "sub", "empty.txt/x"])
    elif r < 0.85:
        path = None
    else:
        path = "x" + str(rng.randint(0, 9)) + rng.choice(EXTS)
    if path is not None:
        argv.append(path)
    r = rng.random()
    content = rng.choice(["hello\n", "", "package x\n", "a\r\nb", "é" * 5, "\x01bin"])
    if r < 0.15:
        extra["content.in"] = enc(content)
        argv += ["--content", "@CONTENTFILE"]
    elif r < 0.25:
        argv += ["--content", "@-"]
        stdin = enc(content)
    elif r < 0.3:
        pass
    else:
        argv += ["--content", content]
    return argv, stdin, extra


def gen_case(rng, files):
    """Returns (argv after binary, stdin bytes or None, cwd rel, extra files)."""
    kind = rng.choices(["replace", "insert", "drop", "create", "symbol", "verify"], [42, 11, 8, 5, 9, 25])[0]
    extra = {}
    verify_flag = None
    if kind == "verify":
        verify_flag = rng.choices(["--verify", "--verify=related", "--verify=all", "--verify=bogus"], [50, 30, 10, 10])[0]
        kind = rng.choices(["replace", "insert", "drop", "create", "symbol"], [50, 15, 12, 10, 13])[0]
    if kind == "insert":
        argv, stdin, extra = gen_insert(rng, files)
    elif kind == "drop":
        argv, stdin, extra = gen_drop(rng, files)
    elif kind == "create":
        argv, stdin, extra = gen_create(rng, files)
    elif kind == "symbol":
        rels = sorted(files)
        f, name = sym_target(rng, files, rels)
        argv = [rng.choice(["plan", "commit", "commit", "commit"]), "replace", "--in", f + ":" + name]
        stdin = None
        r = rng.random()
        if r < 0.35:
            argv += ["--new", rng.choice(["func " + name + "() {}", "// New doc\nfunc " + name + "() {}", "",
                                           "@decorator\ndef " + name + "():\n    pass", "#define X\nint y;",
                                           "  \n  // doc after blank\nx", "one line"])]
        elif r < 0.65:
            data = files.get(f, b"")
            old = pick_old(rng, data) if rng.random() < 0.5 else rng.choice(["return", "x", "(", "\n"])
            argv += ["--old", old, "--new", mutate(rng, old)]
        elif r < 0.85:
            data = files.get(f, b"")
            old = pick_old(rng, data)
            stdin = enc("<<<<<<< old\n" + old + "\n=======\n" + mutate(rng, old) + "\n>>>>>>> new\n")
        else:
            pass  # no --new, no blocks: refused
        if rng.random() < 0.3:
            argv.append("--all")
    else:
        argv, stdin, extra = gen_replace(rng, files)
    if verify_flag:
        if argv[0] == "plan":
            argv[0] = "commit"
        argv.insert(rng.randint(2, len(argv)), verify_flag)
    cwd = ""
    rels = set(files)
    if rng.random() < 0.15 and "sub/x" not in files:
        cwd = "sub"
        flags = ("--in", "--after", "--before")
        argv = [("../" + a if (i > 0 and argv[i - 1] in flags and (a in rels or a.split(":")[0] in rels)) else a)
                for i, a in enumerate(argv)]
        if argv[1] == "create" and len(argv) > 2 and not argv[2].startswith(("-", "/")):
            argv[2] = rng.choice([argv[2], "../" + argv[2]])
    return argv, stdin, cwd, extra


def gen_replace(rng, files):
    """Returns (argv after binary, stdin bytes or None, extra files)."""
    cmd = rng.choice(["plan", "commit", "commit"])
    rels = sorted(files)
    form = rng.choices(["blocks", "edits", "oldnew", "range", "parse", "symbol", "misc"], [40, 8, 25, 8, 8, 3, 8])[0]
    argv = [cmd, "replace"]
    stdin = None
    extra = {}
    cwd = ""
    target = rng.choice(rels)

    def scope_for(rel):
        r = rng.random()
        if r < 0.45:
            return rel
        if r < 0.6:
            return os.path.basename(rel)
        if r < 0.7:
            return os.path.dirname(rel) or "."
        if r < 0.75:
            return "./" + rel
        if r < 0.8:
            return "/ABS/" + rel
        if r < 0.85:
            return rel + "," + rng.choice(rels)
        if r < 0.88:
            return "nope/" + rel
        if r < 0.93:
            return rng.choice(["sublink", "sublink/keep.txt", "link.txt", "sub/", "../" + rel])
        return "."

    def blocks(n):
        out = []
        prev_new = None
        for i in range(n):
            f = rng.choice(rels) if rng.random() < 0.3 else target
            if prev_new and rng.random() < 0.25:
                old = prev_new
            else:
                old = pick_old(rng, files[f])
            new = mutate(rng, old)
            label = "old"
            r = rng.random()
            if r < 0.15:
                label = f
            elif r < 0.2:
                label = os.path.basename(f)
            elif r < 0.25:
                label = ""
            elif r < 0.27:
                label = "missing.txt"
            head = "<<<<<<<" + ((" " + label) if label else "")
            tail = rng.choice([">>>>>>> new", ">>>>>>>", ">>>>>>>  new  "])
            if new == "" and rng.random() < 0.5:
                body = head + "\n" + old + "\n=======\n" + tail + "\n"  # drop-line
            else:
                body = head + "\n" + old + "\n=======\n" + new + "\n" + tail + "\n"
            if rng.random() < 0.3:
                body += "\n"
            out.append(body)
            prev_new = new or None
        s = "".join(out)
        if rng.random() < 0.05:
            s = s.replace("\n", "\r\n")
        if rng.random() < 0.04:
            s = "stray\n" + s
        if rng.random() < 0.04:
            s = s.replace("=======", "", 1)
        return s

    if form in ("blocks", "edits", "range"):
        if rng.random() < 0.85:
            argv += ["--in", scope_for(target)] if form != "range" else []
        text = blocks(rng.choice([1, 1, 1, 2, 2, 3, 4]))
        if form == "range":
            nlines = files[target].count(b"\n") + 1
            lo = rng.randint(0, nlines + 1)
            hi = lo + rng.randint(-1, 4)
            argv += ["--in", f"{target}:{lo}-{hi}"]
            if rng.random() < 0.4:
                argv += ["--new", mutate(rng, "replacement line")]
                stdin = None
            else:
                stdin = enc(text)
        elif form == "edits":
            extra["edits.in"] = enc(text)
            argv += ["--edits", "@" + "EDITSFILE"]
            if rng.random() < 0.1:
                argv += ["--old", "x"]
            if rng.random() < 0.1:
                argv[-1] = "@missing-edits"
        else:
            stdin = enc(text)
            if rng.random() < 0.05:
                stdin = b""
    elif form == "oldnew":
        if rng.random() < 0.8:
            argv += ["--in", scope_for(target)]
        old = pick_old(rng, files[target])
        new = mutate(rng, old)
        old, new = old[:3000], new[:3000]
        if "\x00" in old or "\x00" in new:
            old, new = "return", "RETURN"
        r = rng.random()
        if r < 0.1:
            extra["old.in"] = enc(old)
            argv += ["--old", "@OLDFILE"]
        elif r < 0.13:
            argv += ["--old", "@@" + old]
        elif r < 0.15:
            argv += ["--old", "@/nonexistent/x"]
        else:
            argv += ["--old", old]
        if rng.random() < 0.95:
            argv += ["--new", new]
        stdin = None
    elif form == "parse":
        argv += ["--in", target]
        s = rng.choice(PARSE_SEEDS)
        if rng.random() < 0.5:
            s = s.replace("x\n", pick_old(rng, files[target]) + "\n")
        stdin = enc(s)
    elif form == "symbol":
        argv += ["--in", target + ":" + rng.choice(["Foo", "main", "10", "1-2", "0", "x-y"])]
        if rng.random() < 0.5:
            argv += ["--old", "return", "--new", "RET"]
        else:
            stdin = enc(blocks(1))
    else:
        r = rng.random()
        if r < 0.2:
            argv += ["--bogus"]
        elif r < 0.35:
            argv += ["--verify=bogus"] if cmd == "commit" else ["--verify"]
        elif r < 0.5:
            argv += ["--new", "only-new"]
        elif r < 0.6:
            argv += ["--in", target]
        elif r < 0.75:
            argv += ["--in", " " + target + " , ", "--in", rng.choice(rels)]
            stdin = enc(blocks(2))
        else:
            argv += ["--in", target, "--old", "", "--new", "x"]
    if rng.random() < 0.3:
        argv.append("--all")
    if rng.random() < 0.15:
        argv.insert(2 + rng.randint(0, max(0, len(argv) - 2)), "--all")
    return argv, stdin, extra


WORDS = ["return", "err", "x", "self", "name", "value", "data", "i", "Nope_Absent", "fmt", "type", "end"]


def pick_name(rng, files):
    """A name to rename: a symbol of some file, an identifier from a line,
    a common word, or one that occurs nowhere."""
    rels = sorted(files)
    r = rng.random()
    if r < 0.45:
        syms = symbols_of(files[rng.choice(rels)])
        if syms:
            return rng.choice(syms)
    if r < 0.75:
        toks = re.findall(rb"[A-Za-z_][A-Za-z0-9_]{1,30}", files[rng.choice(rels)])
        if toks:
            return rng.choice(toks).decode()
    return rng.choice(WORDS)


def pick_match(rng, files):
    """A drop --match text: a piece of some line, a token, or a word."""
    rels = sorted(files)
    data = files[rng.choice(rels)]
    lines = [l for l in data.split(b"\n") if l.strip()]
    r = rng.random()
    if lines and r < 0.5:
        l = rng.choice(lines).strip().decode("utf-8", "replace")
        a = rng.randrange(len(l))
        return l[a:a + rng.randint(2, 12)].replace("\r", "") or "x"
    if r < 0.8:
        toks = re.findall(rb"[A-Za-z_][A-Za-z0-9_.(]{2,20}", data)
        if toks:
            return rng.choice(toks).decode()
    return rng.choice(WORDS + ["(", "{", "//", "#", "\"", "import"])


def mask_for(rng, n_guess, ballot=None):
    """A vote: usually as many votes as the ballot has candidates (or its
    code candidates only, leaving the tail off), sometimes short of the
    code, too long, with a bad character, or blank. ballot = (candidates,
    code candidates) when the base tree was probed, else n_guess."""
    r = rng.random()
    n = n_guess
    if ballot is not None:
        total, code = ballot
        n = min(total if rng.random() < 0.6 else code, 20000)  # argv: one arg is at most 128 KiB
    if r < 0.08:
        return ""
    if r < 0.14:
        n = max(0, n - rng.randint(1, 3))
    elif r < 0.2:
        n = n + rng.randint(1, 3)
    m = "".join(rng.choices("1100?", k=n))
    if r > 0.95 and m:
        i = rng.randrange(len(m))
        m = m[:i] + rng.choice(["x", "2", " ", "é", "-"]) + m[i + 1:]
    return m


def probe_ballot(go, base, argv, scratch):
    """The ballot `plan` prints for argv on the base tree (Go, a throwaway
    RNAV_HOME): (candidates, code candidates), or None."""
    home = os.path.join(scratch, "probe-home")
    fresh(home)
    av = [a.replace("/ABS/", base + "/") for a in argv]
    env = dict(os.environ, RNAV_HOME=home, PWD=base, HOME=home, USERPROFILE=home)
    env.pop("RNAV_RS_NATIVE", None)
    p = subprocess.run([go] + av, cwd=base, capture_output=True, env=env, timeout=120)
    if p.returncode != 0:
        return None
    total = code = 0
    tail = False
    for line in p.stdout.split(b"\n"):
        if line.startswith("— comment/string".encode()):
            tail = True
        elif re.match(rb"\[\d+\] ", line):
            total += 1
            code += 0 if tail else 1
    return total, code


def gen_vote_seq(rng, files, probe=None):
    """A plan-then-commit vote sequence: steps (argv, stdin, cwd, extra).
    Masks are guessed from a plain count of the name in the tree (the
    harness cannot see the ballot before the run), so they land right,
    short and long; `--code`, `--force` and an empty mask cover the rest."""
    rels = sorted(files)
    steps = []
    drop = rng.random() < 0.35
    flags = []
    if drop:
        m = pick_match(rng, files)
        intent = ["drop", "--match", m]
        guess = sum(files[f].count(m.encode()) for f in rels)
    else:
        old = pick_name(rng, files)
        new = rng.choice([old + "2", "renamed", old.upper(), "x", old[:1] + "Q" + old[1:], "é" + old])
        if rng.random() < 0.15:
            intent = ["rename", old + "->" + new] if rng.random() < 0.7 else ["rename", old + " -> " + new]
        else:
            intent = ["rename", old, "--to", new]
        guess = sum(len(re.findall(rb"(?<![A-Za-z0-9_])" + re.escape(old.encode()) + rb"(?![A-Za-z0-9_])", files[f]))
                    for f in rels)
        if rng.random() < 0.2:
            flags.append("--substring")
            guess = sum(files[f].lower().count(old.lower().encode()) for f in rels)
        if rng.random() < 0.12:
            flags += ["--round", rng.choice(["tight", "wide", "widest", "bogus"])]
    if rng.random() < 0.25:
        f = rng.choice(rels)
        flags += ["--in", rng.choice([f, os.path.dirname(f) or ".", os.path.basename(f), f + "," + rng.choice(rels),
                                      "sub", "nowhere", "/ABS/" + f])]
    guess = min(guess, 60)
    if not drop and rng.random() < 0.08:
        steps.append((["plan"] + intent + flags + ["--expand", rng.choice(["all", "0", "0,2,999", "x", "1, 3"])],
                      None, "", {}))
    plan_it = rng.random() < 0.85
    if plan_it:
        steps.append((["plan"] + intent + flags, None, "", {}))
    # the tree moves between plan and commit, now and then
    r = rng.random()
    if r < 0.1:
        f = rng.choice(rels)
        word = intent[1] if drop else intent[1].split("->")[0].strip()
        steps.append((["!append", f, "\n// moved " + word + "\n"], None, "", {}))
    elif r < 0.15:
        steps.append((["!append", "added_" + str(rng.randint(0, 9)) + ".go", "package x // " + intent[1] + "\n"], None, "", {}))
    elif r < 0.2:
        old_t = pick_old(rng, files[rng.choice(rels)])
        steps.append((["commit", "replace", "--old", old_t, "--new", mutate(rng, old_t)], None, "", {}))
    elif r < 0.25:
        steps.append((["!age-plans"], None, "", {}))
    commit = ["commit"] + intent + flags
    r = rng.random()
    if not drop and r < 0.25:
        commit.append("--code")
        if rng.random() < 0.3:
            commit.append("--force")
        if rng.random() < 0.05:
            commit.append("1")
    else:
        ballot = probe(["plan"] + intent + flags) if probe and rng.random() < 0.85 else None
        m = mask_for(rng, guess, ballot)
        if m or rng.random() < 0.5:
            commit.append(m)
        if rng.random() < 0.1:
            commit.append("--force")
        if rng.random() < 0.03:
            commit.append("extra")
    if rng.random() < 0.3:
        commit.insert(rng.randint(2, len(commit)), rng.choice(["--verify", "--verify=related", "--verify", "--verify=bogus"]))
    if rng.random() < 0.03:
        commit.append("--bogus")
    steps.append((commit, None, "", {}))
    if rng.random() < 0.3:  # commit again: the plan was consumed (or a no-op)
        steps.append((list(commit), None, "", {}))
    if rng.random() < 0.12:
        cwd = "sub"
        steps = [([("../" + a if (i > 0 and st[0][i - 1] == "--in" and a.split(",")[0] in files) else a)
                   for i, a in enumerate(st[0])] if not st[0][0].startswith("!") else st[0], st[1], cwd, st[3])
                 for st in steps]
    return steps


def snapshot(root):
    out = {}
    for dp, dn, fn in os.walk(root):
        if dp == root and os.path.isdir(os.path.join(root, ".git", "objects")):
            dn.remove(".git")  # a real repo: git status rewrites its index (stat data)
        dn.sort()
        for f in sorted(fn + [d for d in dn if os.path.islink(os.path.join(dp, d))]):
            p = os.path.join(dp, f)
            rel = os.path.relpath(p, root)
            st = os.lstat(p)
            if stat.S_ISLNK(st.st_mode):
                out[rel] = ("link", os.readlink(p))
            else:
                out[rel] = (oct(st.st_mode & 0o777), hashlib.sha256(open(p, "rb").read()).hexdigest())
    return out


def fresh(d):
    if os.path.exists(d):
        harnessfs.rmtree(d)
    os.makedirs(d)


# go-only-begin
def side_dirs(scratch):
    """What a run wrote outside the tree: RNAV_HOME (root.txt) and TMPDIR
    (the commit-lock files, named by Go's lock key)."""
    out = {}
    for name in ("home", "tmp"):
        for k, v in snapshot(os.path.join(scratch, name)).items():
            if name == "home" and os.path.basename(k) == "rs-walk.snap":
                continue  # Rust's walk cache: a Rust-only file Go never reads (rust/README.md)
            if name == "tmp" and k.endswith(".lock"):
                v = "lock"  # flock files: name and existence only
            out[name + "/" + k] = v
    return out


# go-only-end
def run_one(binary, work, argv, stdin, cwd, extra, scratch, stdin_mode, env, venv):
    if argv[0] == "!append":  # an outside write between rnav steps
        try:
            with open(os.path.join(work, argv[1]), "ab") as f:
                f.write(argv[2].encode())
        except OSError:  # read-only, a dir, a dangling link: the same for both sides
            pass
        return 0, b"", b""
    if argv[0] == "!age-plans":  # the plan cache past its TTL (1 h)
        for dp, dn, fn in os.walk(os.path.join(scratch, "home")):
            if os.path.basename(dp) == "plans":
                for f in fn:
                    t = os.path.getmtime(os.path.join(dp, f)) - 7200
                    os.utime(os.path.join(dp, f), (t, t))
        return 0, b"", b""
    av = []
    for a in argv:
        a = a.replace("/ABS/", work + "/")
        if a == "@EDITSFILE":
            a = "@" + os.path.join(scratch, "edits.in")
        if a == "@OLDFILE":
            a = "@" + os.path.join(scratch, "old.in")
        if a == "@CONTENTFILE":
            a = "@" + os.path.join(scratch, "content.in")
        if a == "@VALUEFILE":  # set_oracle.py's
            a = "@" + os.path.join(scratch, "value.in")
        av.append(a)
    for k, v in extra.items():
        with open(os.path.join(scratch, k), "wb") as f:
            f.write(v)
    wd = os.path.join(work, cwd)
    env = dict(env, PWD=wd, TMPDIR=os.path.join(scratch, "tmp"), RNAV_HOME=os.path.join(scratch, "home"),
               RNAV_VERIFY_CMD="")
    env.update(venv)
    if stdin_mode == "pipe":
        p = subprocess.run([binary] + av, cwd=wd, input=stdin or b"", capture_output=True, env=env, timeout=120)
        return p.returncode, p.stdout, p.stderr
    if stdin_mode == "idle":
        # A pipe nobody writes or closes (an agent harness's stdin): the
        # implicit read gives up after 300 ms; an explicit @- waits forever,
        # go-only-begin
        # in Go as in Rust, so it is cut off here and counted as a timeout.
        # go-only-else
        # # so it is cut off here and counted as a timeout.
        # go-only-end
        pr = subprocess.Popen([binary] + av, cwd=wd, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              stderr=subprocess.PIPE, env=env)
        try:
            o, e = pr.communicate(timeout=3)
        except subprocess.TimeoutExpired:
            pr.kill()
            pr.communicate()
            return "timeout", b"", b""
        return pr.returncode, o, e
    stdin_path = os.path.join(scratch, "stdin")
    if stdin is not None:
        with open(stdin_path, "wb") as f:
            f.write(stdin)
        fin = open(stdin_path, "rb")
    else:
        fin = open(os.devnull, "rb")
    try:
        p = subprocess.run([binary] + av, cwd=wd, stdin=fin, capture_output=True, env=env, timeout=120)
    except OSError as e:  # E2BIG: a generated argument past the kernel's limit, for both sides alike
        fin.close()
        return "oserror %d" % e.errno, b"", b""
    fin.close()
    return p.returncode, p.stdout, p.stderr


# go-only-begin
def run_seq(binary, base, work, steps, scratch, env, venv):
    """Runs the steps on one fresh copy; returns per step (code, out, err,
    tree + side dirs snapshot)."""
    if os.path.exists(work):
        harnessfs.rmtree(work)
    harnessfs.copytree(base, work, symlinks=True)
    fresh(os.path.join(scratch, "home"))
    fresh(os.path.join(scratch, "tmp"))
    res = []
    for (argv, stdin, cwd, extra, mode) in steps:
        c, o, e = run_one(binary, work, argv, stdin, cwd, extra, scratch, mode, env, venv)
        snap = snapshot(work)
        snap.update(side_dirs(scratch))
        res.append((c, o, e, snap))
    return res


# go-only-end
# go-only-begin
# os.CreateTemp's random part (a decimal uint32), random in Go as in Rust.
# go-only-else
# # A temp file's random part (a decimal uint32): random per run.
# go-only-end
TEMPNAME = re.compile(rb"(\.rnav-backup-|\.rnav-edit-)[0-9]+|\.[0-9]+\.tmp")
# go-only-begin
# go test's run time, or "(cached)" once the other side ran it.
VERDICTS = [("OK", b"verify: OK"), ("FAILED", b"verify: FAILED"), ("NOT RUN", b"verify: NOT RUN"),
            ("bad flag", b"unknown --verify=")]
VOTE_VERDICTS = [("applied", b"committed "), ("applied", b"dropped "), ("ballot", b"Vote a bit-vector"),
                 ("stale plan", b"stale plan"), ("no fresh plan", b"no fresh plan"), ("bad mask", b"mask "),
                 ("--code refused", b"nothing applied"), ("no occurrences", b"no occurrences"),
                 ("no code occurrences", b"no code occurrences"), ("usage", b"usage:"), ("flag", b"unknown flag"),
                 ("splice failed", b"splice failed")]
# go-only-else
# # go test's run time, or "(cached)".
# go-only-end
GOTEST_TIME = re.compile(rb"\t(?:[0-9.]+s|\(cached\))")


# go-only-begin
def classify(g, r):
    gc, go, ge, gs = g
    rc, ro, re_, rs = r
    ge, re_ = TEMPNAME.sub(rb"<tmp>", ge), TEMPNAME.sub(rb"<tmp>", re_)
    ge, re_ = GOTEST_TIME.sub(rb"\t<t>", ge), GOTEST_TIME.sub(rb"\t<t>", re_)
    cls = []
    if gc != rc:
        cls.append(f"exit {gc}!={rc}")
    if go != ro:
        cls.append("stdout")
    if ge != re_:
        # first differing line, for grouping
        gl, rl = ge.split(b"\n"), re_.split(b"\n")
        for a, b in zip(gl + [b""] * len(rl), rl + [b""] * len(gl)):
            if a != b:
                cls.append("stderr:" + a[:40].decode("utf-8", "replace"))
                break
    if gs != rs:
        cls.append("files")
    return cls


# go-only-end
def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--go", help="the Go rnav (not needed in check mode)")  # go-only
    ap.add_argument("--rust", required=True)
    ap.add_argument("--corpus", nargs="+", help="corpus dirs (not needed in check mode)")
    ap.add_argument("-n", type=int, default=500)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--scratch", required=True)
    ap.add_argument("--trees", type=int, default=8, help="cases per generated tree")
    ap.add_argument("--keep", type=int, default=3, help="failures kept per class")  # go-only
    ap.add_argument("--vote", type=float, default=0.35, help="share of cases that are rename/drop --match vote sequences")
    args = ap.parse_args()
    golden, gh = _golden_libs()
    # go-only-begin
    if gh.side():
        corpus = load_corpus(args.corpus) if golden.mode() == "record" else []
        sys.exit(golden_main(args, GOLDEN_REL % golden.osname(), oracle_tree(corpus), oracle_steps(args)))
    # go-only-else
    # corpus = load_corpus(args.corpus) if golden.mode() == "record" else []
    # sys.exit(golden_main(args, GOLDEN_REL % golden.osname(), oracle_tree(corpus), oracle_steps(args)))
    # go-only-end
    # go-only-begin
    args.go, args.rust = os.path.abspath(args.go), os.path.abspath(args.rust)
    corpus = load_corpus(args.corpus)
    rng = random.Random(args.seed)
    scratch = os.path.abspath(args.scratch)
    os.makedirs(scratch, exist_ok=True)
    for d in os.listdir(scratch):
        if d.startswith("fail-"):
            harnessfs.rmtree(os.path.join(scratch, d))
    golog = os.path.join(scratch, "go-calls.log")
    wrapper = counting_wrapper(scratch)
    # Never the real HOME (~/.rnav, ~/.claude): a scratch HOME/USERPROFILE,
    # and a scratch Go cache for the `go vet` checks (warmed by the first).
    userhome = os.path.join(scratch, "userhome")
    fresh(userhome)
    scratch_home = {"HOME": userhome, "USERPROFILE": userhome,
                    "GOCACHE": os.environ.get("GOCACHE") or os.path.join(scratch, "gocache"),
                    "GOPATH": os.environ.get("GOPATH") or os.path.join(scratch, "gopath")}
    go_env = dict(os.environ, **scratch_home)
    rs_env = dict(os.environ, RNAV_RS_NATIVE="plan,commit", RNAV_GO=wrapper, ORACLE_GO_REAL=args.go,
                  ORACLE_GO_LOG=golog, **scratch_home)
    for e in (go_env, rs_env):
        e.pop("RNAV_RS_NATIVE", None) if e is go_env else None
    base, work = os.path.join(scratch, "base"), os.path.join(scratch, "work")
    fails = collections.Counter()
    kept = collections.defaultdict(list)
    codes = collections.Counter()
    native = handed = steps_total = verify_steps = 0
    handed_why = collections.Counter()
    handed_ex = collections.defaultdict(list)
    files = None
    vkinds = collections.Counter()
    kinds = collections.Counter()
    vote_codes = collections.Counter()
    vout = collections.Counter()
    for i in range(args.n):
        if i % args.trees == 0:
            files = build_tree(rng, corpus, base)
            vkind, venv = setup_verify(rng, base)
        vkinds[vkind] += 1
        steps = []
        if rng.random() < args.vote:
            def probe(av):
                return probe_ballot(args.go, base, av, scratch)
            for argv, stdin, cwd, extra in gen_vote_seq(rng, files, probe):
                steps.append((argv, stdin, cwd, extra, rng.choices(["file", "pipe"], [90, 10])[0]))
            kinds["vote:" + ("drop" if steps[-1][0][1] == "drop" else "rename")] += 1
        else:
            for _ in range(rng.choices([1, 2, 3, 4], [70, 15, 10, 5])[0]):
                argv, stdin, cwd, extra = gen_case(rng, files)
                mode = rng.choices(["file", "pipe", "idle"], [85, 13, 2])[0]
                steps.append((argv, stdin, cwd, extra, mode))
            kinds["other"] += 1
        g = run_seq(args.go, base, work, steps, scratch, go_env, venv)
        if os.path.exists(golog):
            os.remove(golog)
        r = run_seq(args.rust, base, work, steps, scratch, rs_env, venv)
        logged = open(golog, encoding="utf-8", errors="replace").read().splitlines() if os.path.exists(golog) else []
        calls = len(logged)
        for line in logged:
            why = "drop --match" if "--match" in line else "verify" if "--verify" in line else " ".join(line.split()[:2])
            handed_why[why] += 1
            if len(handed_ex[why]) < 3:
                handed_ex[why].append(line[:300])
        rn = [st for st in steps if not st[0][0].startswith("!")]
        steps_total += len(rn)
        verify_steps += sum(1 for st in rn if any(a.startswith("--verify") for a in st[0]))
        handed += calls
        native += len(rn) - min(calls, len(rn))
        for k, (gs, rs) in enumerate(zip(g, r)):
            codes[gs[0]] += 1
            if any(a.startswith("--verify") for a in steps[k][0]):
                e = gs[2]
                vout[next((w for w, m in VERDICTS if m in e), "no check (edit refused)") + f", exit {gs[0]}"] += 1
            if gs[0] == 0 and steps[k][0][0] == "commit":
                codes["commit_ok"] += 1
            st0 = steps[k][0]
            if len(st0) > 1 and st0[0] in ("plan", "commit") and (
                    "--match" in st0 or (st0[1] not in ("replace", "drop", "insert", "create", "set"))):
                verdict = next((w for w, m in VOTE_VERDICTS if m in gs[2]), "other")
                vote_codes[f"{st0[0]} {'drop' if st0[1] == 'drop' else 'rename'}: {verdict}, exit {gs[0]}"] += 1
            cls = classify(gs, rs)
            if cls:
                key = " | ".join(cls)
                fails[key] += 1
                if len(kept[key]) < args.keep:
                    argv, stdin, cwd, extra, mode = steps[k]
                    kept[key].append({"step": k, "steps": [s[0] for s in steps], "cwd": cwd, "mode": mode,
                                      "stdin": (stdin or b"").decode("utf-8", "replace"),
                                      "go": [gs[0], gs[1].decode("utf-8", "replace")[-2000:], gs[2].decode("utf-8", "replace")[-2000:]],
                                      "rust": [rs[0], rs[1].decode("utf-8", "replace")[-2000:], rs[2].decode("utf-8", "replace")[-2000:]],
                                      "filediff": sorted(set(x for x in set(gs[3]) | set(rs[3]) if gs[3].get(x) != rs[3].get(x)))[:10]})
                    harnessfs.copytree(base, os.path.join(scratch, "fail-%d" % i), symlinks=True, dirs_exist_ok=True)
                    kept[key][-1]["tree"] = os.path.join(scratch, "fail-%d" % i)
                break  # later steps of a diverged sequence would only echo it
    print(json.dumps({"cases": args.n, "steps": steps_total, "native_steps": native, "handed_to_go": handed, "handed_why": dict(handed_why),
                      "handed_examples": dict(handed_ex),
                      "verify_setups": dict(vkinds), "verify_steps": verify_steps,
                      "verify_outcomes": dict(sorted(vout.items())),
                      "case_kinds": dict(kinds), "vote_outcomes": dict(sorted(vote_codes.items())),
                      "diffs": sum(fails.values()), "go_exit_codes": {str(k): v for k, v in codes.items()},
                      "classes": dict(fails)}, indent=1))
    with open(os.path.join(scratch, "failures.json"), "w") as f:
        json.dump(kept, f, indent=1)
    # CI keeps only the log: the kept cases go there too, trimmed.
    for key, cases in kept.items():
        for c in cases:
            print("FAIL [%s] steps=%r step=%d cwd=%r mode=%s stdin=%r" % (key, c["steps"], c["step"], c["cwd"], c["mode"],
                                                                          c["stdin"][:300]))
            for side in ("go", "rust"):
                print("  %s: exit %s\n    stdout %r\n    stderr %r" % (side, c[side][0], c[side][1][-600:], c[side][2][-600:]))
            if c["filediff"]:
                print("  files differ: %r" % c["filediff"])
    if handed:
        print("FAIL: %d step(s) handed to Go; every edit command is native" % handed)
    sys.exit(1 if fails or handed else 0)
    # go-only-end


# ------------------------------------------------------------- golden mode
#
# go-only-begin
# RS_GOLDEN=record|check (rust/golden/README.md). Record runs one binary (Go,
# or Rust with RS_GOLDEN_FROM=rust) and writes, per tree, the tree itself
# (frozen bytes, so check needs neither the corpus nor the generator) and,
# per case, the steps and what each did: exit, stdout, stderr, the tree and
# RNAV_HOME/TMPDIR afterwards, normalised. Check runs the Rust binary alone
# (RNAV_GO names a file that does not exist: a hand-off fails) and compares.
# go-only-else
# # RS_GOLDEN=check (the default) or record (rust/golden/README.md). Record runs
# # rnav and writes, per tree, the tree itself (frozen bytes, so check needs
# # neither the corpus nor the generator) and, per case, the steps and what each
# # did: exit, stdout, stderr, the tree and RNAV_HOME/TMPDIR afterwards,
# # normalised. Check replays the steps and compares.
# go-only-end
#
# The `go vet ./...` default of go.mod trees (verify kind "gomod"): every
# golden run gets a PATH without go; gomod trees take turns between no go at
# all ("go: not found" is what rnav reports), the go shim passing, and the
# go shim failing on a `goshim-fail:` marker in vet.go (gharness.GO_SHIM).
# So the goldens hold rnav's handling of the default check (invocation, cwd,
# output relayed, failures parsed into addresses, exit codes), the same on
# every machine and without Go; what the real `go vet` says about these
# trees is the toolchain's business, not rnav's.
# go-only-begin
#
# A case whose Rust run hands a step off to Go (it names the missing Go
# binary) is listed as HANDOFF and fails: every edit form is native.
# RS_GOLDEN_STRICT=0 only counts it (debugging).
SIDE_NATIVE = "plan,commit"
# go-only-end


def _golden_libs():
    sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..", "golden"))
    import golden, gharness  # noqa: E401
    return golden, gharness


def golden_snapshot(work, scratch):
    """The tree (as snapshot()) plus RNAV_HOME (contents kept: root.txt
    names the root) and TMPDIR (lock files: name only)."""
    out = {k: v for k, v in snapshot(work).items()}
    for name in ("home", "tmp"):
        d = os.path.join(scratch, name)
        for dp, dn, fn in os.walk(d):
            dn.sort()
            for f in sorted(fn):
                p = os.path.join(dp, f)
                rel = name + "/" + os.path.relpath(p, d)
                if name == "home" and f == "rs-walk.snap":
                    continue  # the walk cache: a cache file of its own, not part of the result
                if f.endswith(".lock"):
                    out[rel] = "lock"
                elif os.path.basename(dp) == "plans":
                    # go-only-begin
                    out[rel] = "plan"  # a plan cache entry (Go's plancache): name only, it holds a time
                    # go-only-else
                    # out[rel] = "plan"  # a plan cache entry: name only, it holds a time
                    # go-only-end
                else:
                    out[rel] = open(p, "rb").read()
    return out


def golden_subs(gh, scratch, work, before, argvs):
    """norm() pairs: the scratch dir, and the hashed names of every path the
    run may have locked or indexed."""
    pairs = [(work, "$WORK")]
    seen = {work}
    for rel in list(before):
        p = os.path.join(work, rel)
        if p not in seen:
            seen.add(p)
            pairs.append((p, "$WORK/" + rel))
    for p, lb in gh.tree_paths(work, b"$WORK"):
        if p not in seen:
            seen.add(p)
            pairs.append((p, lb))
    for argv, cwd in argvs:
        for a in argv:
            for part in a.split(","):
                part = part.strip().split(":")[0].replace("/ABS/", "")
                if not part or part.startswith("-") or part.startswith("@"):
                    continue
                p = os.path.normpath(os.path.join(work, cwd, part))
                if p not in seen:
                    seen.add(p)
                    pairs.append((p, "$WORK/" + os.path.relpath(p, work)))
    return [(scratch, "$SCRATCH")] + gh.hash_subs(pairs) + gh.uid_subs()


def golden_snap_text(golden, subs, snap):
    """One line per path, normalised (hashed names too), then sorted, so the
    order does not depend on the scratch dir's hashes."""
    lines = []
    for k, v in snap.items():
        if isinstance(v, bytes):
            v = repr(v)[2:-1]
        elif isinstance(v, tuple):
            v = " ".join(str(x) for x in v)
        lines.append(golden.norm(os.fsencode(k) + b"\t" + os.fsencode(v), subs))
    return b"".join(l + b"\n" for l in sorted(lines))


def golden_clean(golden, subs, b):
    b = TEMPNAME.sub(rb"<tmp>", b)
    b = GOTEST_TIME.sub(rb"\t<t>", b)
    return golden.norm(b, subs)


def golden_run_case(golden, gh, binary, env, venv, base, work, scratch, steps):
    """Runs a sequence; returns the result fields (normalised)."""
    if os.path.exists(work):
        harnessfs.rmtree(work)
    harnessfs.copytree(base, work, symlinks=True)
    fresh(os.path.join(scratch, "home"))
    fresh(os.path.join(scratch, "tmp"))
    before = list(snapshot(work))
    out = []
    for k, (argv, stdin, cwd, extra, mode) in enumerate(steps):
        c, o, e = run_one(binary, work, argv, stdin, cwd, extra, scratch, mode, env, venv)
        snap = golden_snapshot(work, scratch)
        subs = golden_subs(gh, scratch, work, before, [(s[0], s[2]) for s in steps])
        out += [("exit.%d" % k, str(c)), ("stdout.%d" % k, golden_clean(golden, subs, o)),
                ("stderr.%d" % k, golden_clean(golden, subs, e)),
                ("files.%d" % k, golden_snap_text(golden, subs, snap))]
    return out


def golden_steps_fields(steps):
    meta, fields = [], []
    for k, (argv, stdin, cwd, extra, mode) in enumerate(steps):
        meta.append({"argv": argv, "cwd": cwd, "mode": mode, "stdin": stdin is not None, "extra": sorted(extra)})
        if stdin is not None:
            fields.append(("stdin.%d" % k, stdin))
        for name in sorted(extra):
            fields.append(("extra.%d.%s" % (k, name), extra[name]))
    return [("steps", meta)], fields


def golden_steps_from(gh, rec):
    d = dict(rec)
    meta = gh.jload(d[b"steps"])
    steps = []
    for k, m in enumerate(meta):
        stdin = d[b"stdin.%d" % k] if m["stdin"] else None
        extra = {n: d[("extra.%d.%s" % (k, n)).encode()] for n in m["extra"]}
        steps.append((m["argv"], stdin, m["cwd"], extra, m["mode"]))
    return steps


# go-only-begin
def golden_main(args, rel, new_tree, new_steps, native=SIDE_NATIVE, summary_name="oracle"):
# go-only-else
# def golden_main(args, rel, new_tree, new_steps, summary_name="oracle"):
# go-only-end
    """The record/check loop shared with set_oracle.py.

    new_tree(rng, i, gen_dir) -> (state, venv, git): builds a tree in gen_dir
    (its own fake .git kept unless git) and returns whatever new_steps needs;
    new_steps(rng, state) -> steps [(argv, stdin, cwd, extra, mode)]."""
    golden, gh = _golden_libs()
    side = gh.side()  # go-only
    g = golden.Transcript(rel)
    scratch = os.path.abspath(args.scratch)
    if os.path.exists(scratch):
        harnessfs.rmtree(scratch)
    os.makedirs(scratch)
    # go-only-begin
    nogo = os.path.join(scratch, gh.NOGO)
    binary = os.path.abspath(args.go if side == "go" else args.rust)
    env = gh.side_env(os.environ, side, native, nogo)
    # go-only-else
    # binary = os.path.abspath(args.rust)
    # env = dict(os.environ)
    # go-only-end
    paths = {"shim": gh.child_path(scratch, True), "nogo": gh.child_path(scratch, False)}
    base, work, gen = (os.path.join(scratch, n) for n in ("base", "work", "gen"))
    # go-only-begin
    codes, pending, handed, failed = collections.Counter(), 0, 0, 0
    # go-only-else
    # codes, failed = collections.Counter(), 0
    # go-only-end
    tree_meta = None

    def thaw(blob, meta):
        if os.path.exists(base):
            harnessfs.rmtree(base)
        gh.thaw_tree(blob, base)
        if meta["git"]:
            gh.git_init(base)

    def run(steps, meta, title, check):
        # go-only-begin
        nonlocal pending, handed, failed
        # go-only-else
        # nonlocal failed
        # go-only-end
        venv = dict(meta["venv"], PATH=paths[meta["path"]])
        res = golden_run_case(golden, gh, binary, env, venv, base, work, scratch, steps)
        sf, inputs = golden_steps_fields(steps)
        fields = [("tree", str(meta["id"])), ("steps", gh.jdump(sf[0][1]))] + inputs + res
        for k in range(len(steps)):
            codes[dict(res)["exit.%d" % k]] += 1
        if not check:
            g.put(title, fields)
            return
        # go-only-begin
        errs = [dict(res)["stderr.%d" % k] for k in range(len(steps))]
        if any(gh.handed_off(e, nogo) for e in errs):
            handed += 1
            if os.environ.get("RS_GOLDEN_STRICT") == "0":
                pending += 1
                g.seen.add(golden._b(title))
                k = next(k for k, e in enumerate(errs) if gh.handed_off(e, nogo))
                print("HANDOFF (not native yet) %s step %d: %r" % (golden._b(title).decode(), k, steps[k][0])[:300])
                return
        # go-only-end
        if not g.check(title, fields):
            failed += 1
            print("  in case %s: %r" % (title.decode() if isinstance(title, bytes) else title, [s[0] for s in steps]))

    if g.mode == "record":
        rng = random.Random(args.seed)
        state = None
        for i in range(args.n):
            if i % args.trees == 0:
                t = i // args.trees
                if os.path.exists(gen):
                    harnessfs.rmtree(gen)
                os.makedirs(gen)
                state, venv, git, gopath = new_tree(rng, t, gen)
                tree_meta = {"id": t, "venv": venv, "git": git, "path": gopath}
                blob = gh.freeze_tree(gen, skip_top=(".git",) if git else ())
                g.put("tree %d" % t, [("meta", gh.jdump(tree_meta)), ("files", blob)])
                thaw(blob, tree_meta)
            run(new_steps(rng, state), tree_meta, "case %d" % i, False)
        g.save()
        # go-only-begin
        print("%s golden recorded from %s: %d cases, exit codes %s -> %s" % (
            summary_name, side, args.n, dict(codes), golden.path(rel)))
        # go-only-else
        # print("%s golden recorded: %d cases, exit codes %s -> %s" % (
        #     summary_name, args.n, dict(codes), golden.path(rel)))
        # go-only-end
        return 0
    n = 0
    for title in g.order:
        rec = g.golden[title]
        if title.startswith(b"tree "):
            g.seen.add(title)
            tree_meta = gh.jload(dict(rec)[b"meta"])
            thaw(dict(rec)[b"files"], tree_meta)
            continue
        if int(dict(rec)[b"tree"]) != tree_meta["id"]:
            sys.exit("golden %s: %s is not on the tree before it" % (rel, title))
        n += 1
        run(golden_steps_from(gh, rec), tree_meta, title, True)
    bad = g.save()
    # go-only-begin
    print("%s check: %d cases, %d differ from the golden, %d handed off to Go (%d tolerated: RS_GOLDEN_STRICT=0); exit codes %s" % (
        summary_name, n, bad, handed, pending, dict(codes)))
    # go-only-else
    # print("%s check: %d cases, %d differ from the golden; exit codes %s" % (summary_name, n, bad, dict(codes)))
    # go-only-end
    return 1 if bad else 0


def oracle_tree(corpus):
    def new_tree(rng, t, gen):
        files = build_tree(rng, corpus, gen)
        kind, venv = setup_verify(rng, gen)
        git = os.path.isdir(os.path.join(gen, ".git", "objects"))
        gopath = "nogo"
        if kind == "gomod":
            gopath = ("nogo", "shim", "shim")[t % 3]
            if t % 3 == 2:  # the shim's vet fails here (not in `files`: the case rng is untouched)
                with open(os.path.join(gen, "vet.go"), "wb") as f:
                    f.write(b"package p\n\n// goshim-fail: undefined: thing\nvar v = thing\n")
        return files, venv, git, gopath
    return new_tree


def oracle_steps(args):
    """Golden cases: as main()'s, vote sequences included. A vote's mask is
    sized from the ballot the recording binary prints for it on the case's
    tree (scratch/base, thawed before its cases), as main() probes with Go;
    the steps are stored, so check never probes."""
    # go-only-begin
    binary = os.path.abspath(args.go if golden_side() == "go" else args.rust)
    # go-only-else
    # binary = os.path.abspath(args.rust)
    # go-only-end
    base = os.path.join(os.path.abspath(args.scratch), "base")
    probe_dir = os.path.join(os.path.abspath(args.scratch), "probe")

    def new_steps(rng, files):
        steps = []
        if rng.random() < args.vote:
            def probe(av):
                return probe_ballot(binary, base, av, probe_dir)
            for argv, stdin, cwd, extra in gen_vote_seq(rng, files, probe):
                steps.append((argv, stdin, cwd, extra, rng.choices(["file", "pipe"], [90, 10])[0]))
            return steps
        for _ in range(rng.choices([1, 2, 3, 4], [70, 15, 10, 5])[0]):
            argv, stdin, cwd, extra = gen_case(rng, files)
            mode = rng.choices(["file", "pipe", "idle"], [85, 13, 2])[0]
            steps.append((argv, stdin, cwd, extra, mode))
        return steps
    return new_steps


def golden_side():
    return _golden_libs()[1].side()


GOLDEN_REL = "edit-oracle/%s/oracle.txt"


if __name__ == "__main__":
    main()
