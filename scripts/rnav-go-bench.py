"""Use check, run (billable), then grade inside the sandbox."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
from pathlib import Path
import random
import runpy
import subprocess
import tempfile
import threading

from go_cases import cases, PIN, SOURCES

bench = runpy.run_path(str(Path(__file__).with_name("rnav-bench")))
ROOT = bench["ROOT"]
BIN = ROOT / "target/release/rnav"
CACHE = ROOT / "target/bench/go-cache"
stop = threading.Event()


def populate(root, files):
    for name, content in files.items():
        p = root / name
        if not p.resolve().is_relative_to(root.resolve()):
            raise ValueError(name)
        p.parent.mkdir(exist_ok=True, parents=True)
        p.write_text(content)


def formatted(files):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        populate(root, files)
        proc = subprocess.run(["gofmt", "-w", "."], cwd=root, capture_output=True)
        if proc.returncode:
            return files
        return {p: (root / p).read_text() for p in files}


def validate(files, test):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        populate(root, files)
        populate(root, {"app/migration_check_test.go": test})
        env = dict(os.environ, GOCACHE=str(CACHE), GOPROXY="off", GOTOOLCHAIN="local",
                   GOWORK="off", CGO_ENABLED="0", GOMAXPROCS="2")
        result = {}
        for stage, flags in [("build", []), ("vet", []), ("test", ["-count=1"])]:
            try:
                proc = subprocess.run(["go", stage, *flags, "./..."], cwd=root, env=env,
                                      timeout=90, capture_output=True, text=True)
                result[stage] = proc.returncode == 0
                if proc.returncode:
                    result[stage+"_log"] = (proc.stderr+proc.stdout)[:1200]
            except subprocess.TimeoutExpired:
                result[stage] = False
        return result


def prompt(profile, task, transform=False, query=False):
    guide = bench["PROFILES"][profile]
    if profile == "rnav":
        guide += bench["SHORT_GUIDE"] + """
rnav refs NAME --receiver ID --package DIR --import PATH filters immediate receivers,
direct Go package directories and exact import paths (including aliases). Filters optional.
rnav refs NAME --aliases --json lists import-qualified selectors.
rnav plan argument NAME --index N --replace TEXT previews all matching calls.
rnav commit argument NAME --index N --insert TEXT --verify applies edits.
Choose --insert TEXT, --drop or --replace TEXT. Zero-based. Same optional filters.
"""
        if transform:
            guide += """
Start with rnav inspect NAME [NAME ...] for all uses, comments and definition context.
For coordinated changes prefer one rnav commit transform --verify <<'JSON'
[{"op":"literal","path":"api.go","old":"Fetch(x int)","new":"Fetch(x int, y int)"},
 {"op":"argument","name":"Fetch","action":"insert","index":1,"new":"0","filter":{"package":"app"}},
 {"op":"rename","name":"Fetch","new":"Lookup","filter":{"import_path":"example/api"}}]
JSON
Use any subset or repeat operations. All address original source. Literal unique per file
unless "all":true. Rename code only, optional "role":"def" or "call" or "ref".
Argument action insert/replace/drop (omit new for drop), zero-based. Both accept
optional filter keys receiver, import_path, package, aliases and optional top-level
expect (number of sites). Preview with plan transform if uncertain. Here --verify
runs git diff --check, so a successful verified commit satisfies that step.
"""
        if query:
            guide = bench["PROFILES"][profile] + """
rnav NAME shows code definitions, uses and Go imports. Select with --calls or --defs,
--package DIR (direct only), --receiver ID, --import PATH (all aliases, uses only).
Add --package DIR --include-callers to include the package and its imported calls.
Reuse selectors with --rename NEW, --set-arg N TEXT, --insert-arg N TEXT or --drop-arg N.
For one simple Go function use --add-param 'limit int' --default 10,
--prepend-param 'req Request' --default req or --drop-param limit to edit declaration
and calls together. Use --replace-body OLD NEW on parameter changes for one exact body
replacement. Use --doc with --rename to update attached Go // documentation too.
Search once, reuse the selection and apply directly when clear. Indexes start at zero.
Use rnav Receiver.Method for a specific receiver. Optional --expect N counts code sites.
Edits preview unless --apply. Here --apply and --verify run git diff --check.
Review the receipt and stop if it confirms the requested edit and verification.
rnav inspect NAME includes comments and definition context. rnav focus FILE reads source.
rnav commit replace --in FILE --old TEXT --new TEXT --verify edits unique text.
For ambiguous renames use rnav plan rename OLD --to NEW and rnav commit rename OLD --to NEW MASK --verify.
"""
        guide = guide.replace("rnav ", str(BIN)+" ")
        guide += f"Use only the absolute path {BIN} for the rnav executable.\n"
    if profile == "sdk":
        guide += """
repo.refs(name, receiver='x', package='dir', import_path='sample/pkg') filters
by immediate receiver, Go directory and exact import including aliases. Filters optional.
Use aliases=True for all import-qualified selectors. ref.is_call, ref.kind, ref.scope,
ref.receiver, ref.arguments (byte spans or None) are lexical hints.
Use tx.replace_argument(ref, index, text), tx.insert_argument(ref, index, text)
or tx.drop_argument(ref, index) on calls. Indexes start at zero.
tx.replace(ref, text) changes just the identifier. Use path, old, new for larger text.
"""
    return guide + "\n" + task + """
Preserve unrelated files and source, including comments. Verify with git diff --check.
An independent grader runs Go build, vet and tests. Do not commit, access the network
or inspect anything outside this temporary repository. Give a brief result."""


def run(job):
    args, folder, rep, profile, case = job
    task, instruction, before, after, test = case
    record = folder/"trial.json"
    if stop.is_set() or record.exists():
        return
    if folder.exists():
        folder.rename(Path(tempfile.mkdtemp(dir=args.out, prefix="interrupted-")) / folder.name)
    folder.mkdir(mode=0o700)
    with tempfile.TemporaryDirectory() as tmp:
        parent = Path(tmp).resolve()
        work = parent/"repo"
        populate(work, before)
        git = bench["git"]
        git(work, "init", "-q")
        git(work, "add", ".")
        git(work, "-c", "user.name=Bench", "-c", "user.email=test@example.org",
            "-c", "commit.gpgsign=false", "commit", "-qm", "fixture")
        snapshot = bench["snapshot"]
        orig = snapshot(work)
        env = dict(os.environ, PWD=str(work), RNAV_HOME=str(parent/"cache"),
                   RNAV_VERIFY_CMD="git diff --check", PYTHONDONTWRITEBYTECODE="1",
                   GOTOOLCHAIN="local", GOPROXY="off", GOWORK="off")
        if profile=="sdk":
            env.update(PYTHONPATH=str(ROOT/"python"), RNAV_BIN=str(BIN))
        data, _ = bench["agent"](args, work, env, folder, prompt(profile,instruction,args.transform,args.query))
        if data["error"] and data["input"] is None and data["error"]!="timeout":
            stop.set()
            raise RuntimeError(f"Runner failed at {folder}")
        actual = snapshot(work)
        changed = {p for p in orig.keys()|actual.keys() if orig.get(p)!=actual.get(p)}
        targets = {p for p in before if before[p]!=after[p]}
        files = {p:v.decode(errors="replace") for p,(mode,v) in actual.items() if mode!="link"}
        (folder/"files.json").write_text(json.dumps(files))
        events = list(map(json.loads,(folder/"events.jsonl").open()))
        items = [e["item"] for e in events if e["type"]=="item.completed"]
        cmds = [i.get("command","") for i in items]
        data.update(task=task,profile=profile,repeat=rep,model=args.model,changed=sorted(changed),
                    targets=len(targets),extra=sorted(changed-targets),
                    failed_tools=sum(i.get("status")=="failed" for i in items),
                    pinned_calls=sum(str(BIN) in c for c in cmds))
        record.write_text(json.dumps(data))
        print(folder.name,data["calls"],len(changed),data["error"],flush=True)


def grade(job):
    _,folder,_,_,case=job
    if not (folder/"trial.json").exists():
        return None
    row=json.loads((folder/"trial.json").read_text())
    saved=folder/"grade.json"
    if saved.exists():
        return json.loads(saved.read_text())
    files=json.loads((folder/"files.json").read_text())
    _,_,before,after,test=case
    row.update(validate(files,test))
    actual=formatted(files)
    row["wrong"]=sorted(p for p in after if actual.get(p)!=after[p] and before[p]!=after[p])
    row["functional"]=all(row[k] for k in ["build","vet","test"]) and not row["error"]
    row["passed"]=row["functional"] and not row["wrong"] and not row["extra"]
    saved.write_text(json.dumps(row))
    return row


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["check","run","grade"])
    parser.add_argument("--model", default="gpt-6-luna")
    parser.add_argument("--out", type=Path, default=ROOT / "target/bench/go96")
    parser.set_defaults(prices=None, timeout=300)
    parser.add_argument("--profile", choices=sorted(bench["PROFILES"]))
    parser.add_argument("--transform", action="store_true", help="include CLI transaction guide")
    parser.add_argument("--query", action="store_true", help="use the short CLI query guide")
    args = parser.parse_args()
    if args.query and args.transform:
        parser.error("choose one CLI guide")
    args.out = args.out.resolve()
    DEST = args.out
    suite=[(t,p,formatted(b),formatted(a),checks) for t,p,b,a,checks in cases()]
    DEST.mkdir(mode=0o700,exist_ok=True,parents=True)
    meta=dict(model=args.model,pin=PIN,sources=SOURCES,sha256=hashlib.sha256(BIN.read_bytes()).hexdigest(),
              go=subprocess.check_output(["go","version"],text=True).strip(),
              version=subprocess.check_output([BIN,"version"],text=True).strip(),
              suite=hashlib.sha256(repr(suite).encode()).hexdigest(),
              guides={p:prompt(p,"",args.transform,args.query) for p in bench["PROFILES"] if not args.profile or p==args.profile})
    config=DEST/"config.json"
    if config.exists() and json.loads(config.read_text())!=meta:
        raise RuntimeError("configuration changed")
    if args.action=="check":
        for task,_,b,a,test in suite:
            ok=validate(a,test)
            assert ok==dict(build=True,vet=True,test=True),(task,ok)
            assert not validate(b,test)["test"],task
            print("OK",task,sum(b[p]!=a[p] for p in b),flush=True)
        config.write_text(json.dumps(meta,indent=2))
        return
    if not config.exists():
        parser.error("run check with the same --out and --model first")
    rng=random.Random(1)
    jobs=[]
    for rep in range(1,4):
        for case in suite:
            profiles=sorted(meta["guides"])
            rng.shuffle(profiles)
            for p in profiles:
                jobs.append((args,DEST/f"{case[0]}-{p}-{rep}",rep,p,case))
    with ThreadPoolExecutor(4) as pool:
        if args.action=="run":
            list(pool.map(run,jobs))
        else:
            rows=[r for r in pool.map(grade,jobs) if r]
            if rows:
                (DEST/"results.jsonl").write_text("".join(json.dumps(r)+"\n" for r in rows))
                bench["report"](rows,DEST/"report.md")
                print(len(rows),"graded",sum(r["passed"] for r in rows),"passed")


if __name__ == "__main__":
    main()
