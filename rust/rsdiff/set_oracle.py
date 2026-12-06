#!/usr/bin/env python3
"""\
# go-only-begin
CLI differential oracle for `plan set` / `commit set` (rust/SPIKE-step4-set.md):
Go rnav against the Rust rnav (RNAV_RS_NATIVE=plan,commit), on the same
trees, compared per step: stdout, stderr, exit code, every file's bytes, mode
and symlink target, and what the run wrote outside the tree (RNAV_HOME, the
commit-lock files). The machinery is editcore/difftest/oracle.py's (trees,
run_seq, classify, the counting wrapper for hand-offs); the cases are set's.

  set_oracle.py --go <rnav-go> --rust <rnav> --go-dump <setdump> --corpus DIR... [-n N] [--seed S] --scratch DIR
# go-only-else
# CLI oracle for `plan set` / `commit set` (rust/SPIKE-step4-set.md): rnav
# against rust/golden/set-oracle/, per step: stdout, stderr, exit code, every
# file's bytes, mode and symlink target, and what the run wrote outside the
# tree (RNAV_HOME, the commit-lock files). The machinery is
# editcore/difftest/oracle.py's golden loop; the cases are set's.
#
#   set_oracle.py --rust <rnav> [--corpus DIR...] [-n N] [--seed S] --scratch DIR
# go-only-end

Each tree is oracle.py's tree (real corpus files, CRLF, read-only, symlinks,
generated files...) plus JSON/YAML files taken whole from the corpus (k8s,
helm, workflows, package.json, tsconfig...) and set fixtures (CRLF, BOM,
multi-doc, empty, read-only, a symlink, a subdir, a file with no extension).
# go-only-begin
Existing paths come from probing Go's structedit (set_diff.py's probe), so
# go-only-else
# Existing paths come from probing structedit (set_diff.py's probe), so
# go-only-end
most cases hit real keys; the rest exercise every argument form and error.
"""
import argparse, collections, json, os, random, shutil, sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "crates", "editcore", "difftest"))
sys.path.insert(0, HERE)
import oracle  # noqa: E402
import set_diff  # noqa: E402
import harnessfs  # noqa: E402

FIXTURES = {
    "cfg/app.json": b'{\n  "name": "app",\n  "version": "1.0.0",\n  "scripts": {"build": "tsc", "test": "jest"},\n'
                    b'  "deps": ["a", "b"],\n  "nested": {"deep": {"x": 1}},\n  "empty": {}\n}\n',
    "cfg/tsconfig.json": b'{\n\t// comment\n\t"compilerOptions": {\n\t\t"strict": true, /* inline */\n\t\t"paths": {},\n'
                         b'\t},\n\t"include": ["src"],\n}\n',
    "cfg/min.json": b'{"a":1,"b":[1,2],"c":{"d":null}}',
    "cfg/bom.json": b'\xef\xbb\xbf{\r\n  "a": "x",\r\n  "list": [\r\n    {"name": "one", "v": 1},\r\n    {"name": "two"}\r\n  ]\r\n}\r\n',
    "k8s/deploy.yaml": b"apiVersion: apps/v1\nkind: Deployment\nmetadata:\n  name: web  # the name\n  labels:\n    app: web\n"
                       b"spec:\n  replicas: 3\n  template:\n    spec:\n      containers:\n        - name: web\n"
                       b"          image: nginx:1.25\n          ports:\n            - containerPort: 80\n"
                       b"        - name: side\n          image: 'busybox'\n---\nkind: Service\n",
    "k8s/crlf.yml": b"a: 1\r\nb:\r\n  c: \"q\"\r\n  d: [x, y]\r\n",
    "wf/ci.yml": b"name: CI\non:\n  push:\n    branches: [main]\n  pull_request:\njobs:\n  build:\n    runs-on: ubuntu-latest\n"
                 b"    steps:\n      - uses: actions/checkout@v4\n      - name: Test\n        run: |\n          go test ./...\n"
                 b"          go vet ./...\n      - name: Lint\n        run: make lint\n",
    "anchors.yaml": b"base: &base\n  a: 1\n  b: two\nderived:\n  <<: *base\n  c: !!str 3\ntagged: !custom\n  k: v\n"
                    b"empty:\nlist:\n- x\n- y\n",
    "empty.yaml": b"",
    "comment.yaml": b"# only a comment",
    "multi.yaml": b"%YAML 1.2\n---\nfirst: 1\n...\n---\nsecond: 2\n",
    "tabs.yaml": b"a:\n\tb: 1\n",
    "noext": b"top:\n  k: v\n",
    "noextjson": b'  [1, {"a": 2}]',
    "bad.json": b'{"a": 1,, }',
    "bad.yaml": b"a: [1, 2\n",
    "sub/x.json": b'{"x": {"y": [1, 2, 3]}}\n',
    "UPPER.JSON": b'{"k": "v"}',
    "nul.yaml": b"a: \"x\x00y\"\nb: \xff\xfe\n",
}


def build(rng, corpus, set_corpus, dest):
    files = oracle.build_tree(rng, corpus, dest)
    extra = dict(FIXTURES)
    for p in rng.sample(set_corpus, min(len(set_corpus), rng.randint(2, 6))):
        try:
            data = open(p, "rb").read()
        except OSError:
            continue
        name = os.path.basename(p).replace(" ", "_")
        extra["real/" + str(len(extra)) + "_" + name] = data
    for rel, data in extra.items():
        p = os.path.join(dest, rel)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "wb") as f:
            f.write(data)
        files[rel] = data
    ro = os.path.join(dest, "cfg/readonly.json")
    with open(ro, "wb") as f:
        f.write(b'{"ro": true}\n')
    os.chmod(ro, 0o444)
    files["cfg/readonly.json"] = b'{"ro": true}\n'
    try:
        os.symlink("app.json", os.path.join(dest, "cfg/link.json"))
        files["cfg/link.json"] = files["cfg/app.json"]
    except OSError:
        pass
    return files


def set_targets(files):
    return sorted(r for r in files if r.lower().endswith(set_diff.EXTS) or r in ("noext", "noextjson")
                  or r.startswith("real/"))


# go-only-begin
def probe_tree(go_dump, scratch, files, rng):
    rels = set_targets(files)
    docs = [(r.encode(), files[r]) for r in rels]
    known = set_diff.probe(go_dump, scratch, docs, rng, 4)
# go-only-else
# def probe_tree(dumper, scratch, files, rng):
#     rels = set_targets(files)
#     docs = [(r.encode(), files[r]) for r in rels]
#     known = set_diff.probe(dumper, scratch, docs, rng, 4)
# go-only-end
    return {r: k for r, k in zip(rels, known)}


def gen_set(rng, files, paths):
    rels = set_targets(files)
    cmd = rng.choice(["plan", "commit", "commit"])
    f = rng.choice(rels)
    known = paths.get(f, [])
    r = rng.random()
    if known and r < 0.6:
        p = rng.choice(known)
    elif known and r < 0.8:
        p = set_diff.path_join(rng.choice(known), "key", rng.choice(["new", "k two", "a.b", "name"]), rng)
    else:
        p = rng.choice(["new", "a", "a.b.c", "x[0]", "[0]", "$", "", "a..b", "a[", "spec.replicas", "name",
                        "scripts.build", "jobs.build.steps[Test].run", "list[1]", "base.a", "first", "second",
                        "compilerOptions.strict", "deps[5]", "top.k"])
    value = rng.choice(set_diff.VALUES)
    argv = [cmd, "set"]
    stdin, extra = None, {}
    fa = f
    rr = rng.random()
    if rr < 0.05:
        fa = "./" + f
    elif rr < 0.08:
        fa = "/ABS/" + f
    elif rr < 0.1:
        fa = rng.choice(["missing.json", "sub", "cfg", "nope/x.yaml"])
    form = rng.random()
    tail = []
    if form < 0.55:
        tail = [fa, p, value]
    elif form < 0.65:
        tail = [fa, p, "--value", value]
    elif form < 0.7:
        extra["value.in"] = oracle.enc(value + rng.choice(["\n", "\r\n", "", "\n\n"]))
        tail = [fa, p] + rng.choice([["@VALUEFILE"], ["--value", "@VALUEFILE"]])
    elif form < 0.75:
        stdin = oracle.enc(value + rng.choice(["\n", "", "\r\n"]))
        tail = [fa, p] + rng.choice([["@-"], ["--value", "@-"]])
    elif form < 0.78:
        tail = [fa, p, "@@" + value]
    elif form < 0.86:
        tail = [fa, p, "--delete"]
    elif form < 0.88:
        tail = [fa, p, value, "--delete"]
    elif form < 0.9:
        tail = [fa, p]
    elif form < 0.92:
        tail = [fa, p, value, "--value", "x"]
    elif form < 0.94:
        tail = [fa, p, "a", "b"]
    elif form < 0.95:
        tail = [fa]
    elif form < 0.96:
        tail = [fa, p, value, "--bogus"]
    elif form < 0.97:
        tail = [fa, p, "-5"]
    elif form < 0.98:
        tail = [fa, p, "--", value]
    elif form < 0.99:
        tail = [fa, p, value, "--value"]
    else:
        tail = [fa, p, "@/nonexistent/v"]
    if rng.random() < 0.15:
        tail.append("--string")
    if rng.random() < 0.15:
        tail.append("--create")
    if rng.random() < 0.1:
        k = rng.randrange(len(tail) + 1)
        tail = tail[:k] + [rng.choice(["--string", "--create"])] + tail[k:]
    argv += tail
    if rng.random() < 0.1:
        argv = [argv[0]] + [a for a in argv[2:3]] + ["set"] + argv[3:]  # verb after the file
    if cmd == "commit" and rng.random() < 0.03:
        argv.append(rng.choice(["--verify", "--verify=related", "--verify=bogus"]))
    if cmd == "plan" and rng.random() < 0.02:
        argv.append("--verify")
    cwd = ""
    if rng.random() < 0.1:
        cwd = "sub"
    return argv, stdin, cwd, extra


def golden_main(args, golden, gh):
    # go-only-begin
    """RS_GOLDEN=record|check: oracle.py's golden loop with set's trees and
    cases. Paths are probed (record only) with the recording side's
    structedit: Go's setdump, or `rnav __setdump` (RS_GOLDEN_FROM=rust);
    the steps and frozen trees in the golden make check need neither."""
    # go-only-else
    # """RS_GOLDEN=check|record: oracle.py's golden loop with set's trees and
    # cases. Paths are probed (record only) with `rnav __setdump`; the steps
    # and frozen trees in the golden make check need no probing."""
    # go-only-end
    corpus, set_corpus, dump = [], [], None
    if golden.mode() == "record":
        corpus = oracle.load_corpus(args.corpus)
        set_corpus = set_diff.corpus_files(args.corpus, random.Random(args.seed), 4000, 64 << 10)
        # go-only-begin
        if gh.side() == "go":
            dump = os.path.abspath(args.go_dump)
        else:
            rs = os.path.abspath(args.rust)
            dump = lambda cp, op: set_diff.run_rust(rs, cp, op)  # noqa: E731
        # go-only-else
        # dump = set_diff.rust_dumper(os.path.abspath(args.rust))
        # go-only-end

    def new_tree(rng, t, gen):
        files = build(rng, corpus, set_corpus, gen)
        pd = os.path.join(os.path.abspath(args.scratch), "probe")
        os.makedirs(pd, exist_ok=True)
        paths = probe_tree(dump, pd, files, rng)
        return (files, paths), {}, False, "nogo"

    def new_steps(rng, state):
        files, paths = state
        steps = []
        for _ in range(rng.choices([1, 2, 3, 4], [60, 20, 12, 8])[0]):
            argv, stdin, cwd, extra = gen_set(rng, files, paths)
            mode = rng.choices(["file", "pipe", "idle"], [85, 13, 2])[0]
            steps.append((argv, stdin, cwd, extra, mode))
        return steps

    return oracle.golden_main(args, "set-oracle/%s/set_oracle.txt" % golden.osname(), new_tree, new_steps,
                              summary_name="set_oracle")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--go", help="the Go rnav (not needed in check mode)")  # go-only
    ap.add_argument("--rust", required=True)
    ap.add_argument("--go-dump", help="tools/setdump (diff mode and record from Go)")  # go-only
    ap.add_argument("--corpus", nargs="+", help="corpus dirs (not needed in check mode)")
    ap.add_argument("-n", type=int, default=300)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--scratch", required=True)
    ap.add_argument("--trees", type=int, default=25)
    ap.add_argument("--keep", type=int, default=3)  # go-only
    args = ap.parse_args()
    golden, gh = oracle._golden_libs()
    # go-only-begin
    if gh.side():
        return golden_main(args, golden, gh)
    args.go, args.rust = os.path.abspath(args.go), os.path.abspath(args.rust)
    rng = random.Random(args.seed)
    corpus = oracle.load_corpus(args.corpus)
    set_corpus = set_diff.corpus_files(args.corpus, random.Random(args.seed), 4000, 64 << 10)
    scratch = os.path.abspath(args.scratch)
    os.makedirs(scratch, exist_ok=True)
    for d in os.listdir(scratch):
        if d.startswith("fail-"):
            harnessfs.rmtree(os.path.join(scratch, d))
    golog = os.path.join(scratch, "go-calls.log")
    wrapper = oracle.counting_wrapper(scratch)
    go_env = {k: v for k, v in os.environ.items() if k != "RNAV_RS_NATIVE"}
    rs_env = dict(os.environ, RNAV_RS_NATIVE="plan,commit", RNAV_GO=wrapper, ORACLE_GO_REAL=args.go,
                  ORACLE_GO_LOG=golog)
    base, work = os.path.join(scratch, "base"), os.path.join(scratch, "work")
    fails = collections.Counter()
    kept = collections.defaultdict(list)
    codes = collections.Counter()
    native = handed = steps_total = 0
    files, paths = None, {}
    handed_why = collections.Counter()
    for i in range(args.n):
        if i % args.trees == 0:
            files = build(rng, corpus, set_corpus, base)
            paths = probe_tree(args.go_dump, scratch, files, rng)
        steps = []
        for _ in range(rng.choices([1, 2, 3, 4], [60, 20, 12, 8])[0]):
            argv, stdin, cwd, extra = gen_set(rng, files, paths)
            argv = [("@" + os.path.join(scratch, "value.in")) if a == "@VALUEFILE" else a for a in argv]
            mode = rng.choices(["file", "pipe", "idle"], [85, 13, 2])[0]
            steps.append((argv, stdin, cwd, extra, mode))
        g = oracle.run_seq(args.go, base, work, steps, scratch, go_env, {})
        if os.path.exists(golog):
            os.remove(golog)
        r = oracle.run_seq(args.rust, base, work, steps, scratch, rs_env, {})
        logged = open(golog, encoding="utf-8", errors="replace").read().splitlines() if os.path.exists(golog) else []
        calls = len(logged)
        for line in logged:
            w = line.split()
            handed_why["verify" if "--verify" in line else "set" if w[1:2] == ["set"] else
                       "rename (verb after the file)"] += 1
        steps_total += len(steps)
        handed += calls
        native += len(steps) - min(calls, len(steps))
        for k, (gs, rs) in enumerate(zip(g, r)):
            codes[gs[0]] += 1
            if gs[0] == 0 and steps[k][0][0] == "commit" and b"\nset " in b"\n" + gs[2]:
                codes["commit_written"] += 1
            cls = oracle.classify(gs, rs)
            if cls:
                key = " | ".join(cls)
                fails[key] += 1
                if len(kept[key]) < args.keep:
                    argv, stdin, cwd, extra, mode = steps[k]
                    kept[key].append({"step": k, "steps": [s[0] for s in steps], "cwd": cwd, "mode": mode,
                                      "stdin": (stdin or b"").decode("utf-8", "replace"),
                                      "go": [gs[0], gs[1].decode("utf-8", "replace")[-2000:], gs[2].decode("utf-8", "replace")[-2000:]],
                                      "rust": [rs[0], rs[1].decode("utf-8", "replace")[-2000:], rs[2].decode("utf-8", "replace")[-2000:]],
                                      "filediff": sorted(x for x in set(gs[3]) | set(rs[3]) if gs[3].get(x) != rs[3].get(x))[:10]})
                    harnessfs.copytree(base, os.path.join(scratch, "fail-%d" % i), symlinks=True, dirs_exist_ok=True)
                break
    print(json.dumps({"cases": args.n, "steps": steps_total, "native_steps": native, "handed_to_go": handed, "handed_why": dict(handed_why),
                      "diffs": sum(fails.values()), "go_exit_codes": {str(k): v for k, v in codes.items()},
                      "classes": dict(fails)}, indent=1))
    with open(os.path.join(scratch, "failures.json"), "w") as f:
        json.dump(kept, f, indent=1)
    if handed:
        print("FAIL: %d step(s) handed to Go; every edit command is native" % handed)
    return 1 if fails or handed else 0
    # go-only-else
    # return golden_main(args, golden, gh)
    # go-only-end


if __name__ == "__main__":
    sys.exit(main())
