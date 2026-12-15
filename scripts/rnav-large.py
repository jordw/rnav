"""Run check before run. Use grade inside the workspace sandbox after live trials."""
import argparse
import json
import os
from pathlib import Path
import random
import runpy
import subprocess
import sys
import tempfile

import large_cases
import large_select

bench = runpy.run_path(str(Path(__file__).with_name("rnav-bench")))
ROOT = bench["ROOT"]
git = bench["git"]


def populate(root, files):
    for path, content in files.items():
        dest = root / path
        if not dest.resolve().is_relative_to(root.resolve()):
            raise ValueError(path)
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_text(content)


def validate(files, checks):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        populate(root, files)
        populate(root, {"check.py": checks})
        results = {}
        for name, command in [
            ("compile", ["-m", "compileall", "-q", "."]),
            ("behavior", ["-B", "check.py"]),
        ]:
            try:
                proc = subprocess.run([sys.executable, *command], cwd=root, timeout=30,
                                      capture_output=True, text=True)
                results[name] = proc.returncode == 0
                if proc.returncode:
                    results[name + "_log"] = (proc.stdout + proc.stderr)[-1500:]
            except subprocess.TimeoutExpired:
                results[name] = False
        return results


def trial(args, folder, profile, prompt, before, after):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        work = root / "repo"
        work.mkdir()
        populate(work, before)
        git(work, "init", "-q")
        git(work, "add", ".")
        git(work, "-c", "user.name=Benchmark", "-c", "user.email=test@example.org",
            "-c", "commit.gpgsign=false", "commit", "-qm", "fixture")
        original = bench["snapshot"](work)
        env = dict(os.environ, PWD=str(work), RNAV_HOME=str(root / "cache"),
                   RNAV_VERIFY_CMD="git diff --check", PYTHONDONTWRITEBYTECODE="1")
        if profile == "sdk":
            env.update(PYTHONPATH=str(ROOT / "python"), RNAV_BIN=str((ROOT / "target/release/rnav").resolve(strict=True)))
        guide = bench["PROFILES"][profile]
        if profile == "rnav":
            guide += bench["SHORT_GUIDE"] + (
                "rnav refs NAME --syntax returns JSON. Each candidate's syntax has kind "
                "(definition, import, assignment, call, reference), receiver, scope, alias and arguments. "
                "Argument pairs are zero-based half-open byte offsets into the original file. "
                "Inspect import aliases and search those names separately. These are lexical hints.\n")
        elif profile == "sdk":
            guide += (
                "Each ref has ref.kind (definition/import/assignment/call/reference/noncode), "
                "ref.receiver (client in client.fetch), ref.scope (enclosing symbol), "
                "ref.alias (local import name) and ref.arguments (tuple of byte spans or None). "
                "For example, if ref.kind == 'call' and ref.arguments, use start,end = ref.arguments[0] "
                "and read original_bytes[start:end]. Search aliases separately. "
                "These are lexical hints. tx.replace(ref, new) replaces only the matched identifier. "
                "Use tx.replace(path, old, new) for larger text.\n")
        if profile == "rnav":
            binary = (ROOT / "target/release/rnav").resolve(strict=True)
            subprocess.run([binary, "refs", "probe", "--syntax"], cwd=work,
                           env=dict(env, RNAV_HOME=str(root / "probe-cache")),
                           check=True, stdout=subprocess.DEVNULL)
            guide = guide.replace("rnav ", f"{binary} ")
            guide += f"Always invoke the benchmark executable by its absolute path {binary}.\n"
        text = (guide + "\n" + prompt + "\nPreserve all unrelated bytes and files. "
                "Verify with git diff --check. Do not commit or access outside this tree.")
        data, _ = bench["agent"](args, work, env, folder, text)
        if data["error"] and data["input"] is None and data["error"] != "timeout":
            raise RuntimeError(f"Inspect {folder}/events.jsonl")
        actual = bench["snapshot"](work)
        expected = {p: (original.get(p, (0o644,))[0], v.encode()) for p, v in after.items()}
        changed = {p for p in original.keys() | actual.keys() if original.get(p) != actual.get(p)}
        targets = {p for p in original.keys() | expected.keys() if original.get(p) != expected.get(p)}
        wrong = sorted(p for p in targets if actual.get(p) != expected.get(p))
        (folder / "changes.patch").write_text(git(work, "diff", "HEAD"))
        files = {p: v.decode(errors="replace") for p, (mode, v) in actual.items() if mode != "link"}
        (folder / "files.json").write_text(json.dumps(files))
        events = [json.loads(line) for line in (folder / "events.jsonl").read_text().splitlines()]
        failed = sum(e.get("type") == "item.completed" and
                     e["item"].get("status") == "failed" for e in events)
        return dict(data, extra=sorted(changed - targets), wrong=wrong, changed=sorted(changed),
                    targets=len(targets), failed_tools=failed)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["check", "run", "grade"], help="run makes billable requests")
    parser.add_argument("--out", type=Path, default=ROOT / "target/bench/large-syntax")
    parser.add_argument("--rep", type=int, choices=range(1, 4), default=1)
    parser.add_argument("--profile", choices=bench["PROFILES"])
    parser.add_argument("--model", default="gpt-6-luna")
    parser.add_argument("--timeout", type=int, default=300)
    parser.set_defaults(prices=None)
    args = parser.parse_args()
    rng = random.Random(args.rep)
    args.out = args.out.resolve() / f"rep-{args.rep}"
    rows = []
    for name, prompt, before, after, checks in [*large_cases.cases(), *large_select.cases()]:
        if args.action == "check":
            result = validate(after, checks)
            count = sum(before.get(p) != after.get(p) for p in before.keys() | after.keys())
            print(name, count, result, flush=True)
            assert 20 <= count <= 50 and result["compile"] and result["behavior"]
            assert not validate(before, checks)["behavior"], name
            continue
        order = sorted(bench["PROFILES"])
        rng.shuffle(order)
        for profile in order:
            if args.profile and profile != args.profile:
                continue
            folder = args.out / f"{name}-{profile}"
            record = folder / "trial.json"
            if args.action == "run" and not record.exists():
                if folder.exists():
                    archive = Path(tempfile.mkdtemp(prefix="interrupted-", dir=args.out))
                    folder.rename(archive / folder.name)
                folder.mkdir(parents=True, mode=0o700)
                row = trial(args, folder, profile, prompt, before, after)
                row.update(task=name, profile=profile, model=args.model, repeat=args.rep)
                record.write_text(json.dumps(row))
                print(folder.name, row["calls"], row["seconds"], len(row["wrong"]),
                      len(row["extra"]), flush=True)
            if args.action == "grade" and record.exists():
                row = json.loads(record.read_text())
                files = json.loads((folder / "files.json").read_text())
                # New files have no original permissions to preserve.
                row["wrong"] = [p for p in row["wrong"] if p in before or files.get(p) != after[p]]
                row.update(validate(files, checks))
                row["functional"] = bool(row["behavior"] and row["compile"] and not row["error"])
                row["passed"] = row["functional"] and not row["extra"] and not row["wrong"]
                rows.append(row)
    if rows:
        (args.out / "results.jsonl").write_text("".join(json.dumps(r) + "\n" for r in rows))
        report = args.out / "report.md"
        bench["report"](rows, report)
        with report.open("a") as stream:
            print("\n## Large Python migrations\n", file=stream)
            print("Each trial starts in a fresh synthetic repository. Passing requires exact files, compilation and runtime checks. Failed tools count failed events, not necessarily retries.\n", file=stream)
            print("| Task | Workflow | Target files | Compiles | Behavior | Failed tools |", file=stream)
            print("|---|---|---|---|---|---|", file=stream)
            for row in rows:
                print("| {task} | {profile} | {targets} | {compile} | {behavior} | {failed_tools} |".format(**row), file=stream)


if __name__ == "__main__":
    main()
