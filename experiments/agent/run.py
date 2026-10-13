#!/usr/bin/env python3
"""A/B: does rnav save a coding agent effort?

Each task is given to a fresh headless Claude Code session twice: once with
rnav (its cheatsheet in the system prompt, as `rnav install` sets up) and once
without it (rnav off PATH and blocked). Both sessions start from the same
clean worktree with no user or project instructions (--setting-sources ""),
and the same check scores both. Results go to results.jsonl, one line per run.

    python3 experiments/agent/run.py                 # every task, both arms, once
    python3 experiments/agent/run.py --reps 2 --only k8s-
    python3 experiments/agent/report.py              # summarise results.jsonl

Tasks:
  tasks.json   ambiguous renames and locate-and-edit tasks, each with a check
  renames.txt  plain renames, taken from scripts/eval tuples by label
"""
import argparse, json, os, shutil, subprocess, threading, time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
CORPUS = Path(os.environ.get("RNAV_EVAL_CORPUS", Path.home() / ".cache/rnav-eval-corpus"))
WORK = Path(os.environ.get("AGENT_AB_WORK", Path.home() / ".cache/rnav-agent-ab"))  # not /tmp: macOS reaps it
TUPLES = REPO / "scripts/eval/tuples/correctness"
CHEATSHEET = REPO / "AGENTS.md"
RNAV_BIN = Path.home() / ".local/bin"


def rename_tasks():
    """Plain renames: one per label in renames.txt, from the eval tuples."""
    want = [l.strip() for l in (HERE / "renames.txt").read_text().splitlines()
            if l.strip() and not l.startswith("#")]
    tuples = {}
    for f in TUPLES.glob("*.txt"):
        for line in f.read_text().splitlines():
            if line and not line.startswith("#") and line.count("|") >= 4:
                label, repo, target, new, build = line.split("|", 4)
                tuples[label] = (repo, target, new, build)
    tasks = []
    for label in want:
        repo, target, new, build = tuples[label]
        path, old = target.rsplit(":", 1)
        tasks.append({
            "id": "rename-" + label.split(":", 1)[1], "repo": repo, "kind": "rename",
            "prompt": f"Rename `{old}` (defined in `{path}`) to `{new}` everywhere it is used.",
            # anywhere in the repo: a thorough agent may rename the file too
            "check": f"( {build} ) && git grep -qw -- {new}",
            "check_hint": build,
        })
    return tasks


def load_tasks(files):
    """files: task JSON files under experiments/agent; "renames" is renames.txt."""
    tasks = []
    for f in files:
        if f == "renames":
            tasks += rename_tasks()
        else:
            tasks += json.loads((HERE / f).read_text())
    return tasks


def sh(cmd, cwd, env=None, timeout=None):
    return subprocess.run(cmd, cwd=cwd, env=env, shell=isinstance(cmd, str), capture_output=True,
                          text=True, timeout=timeout, executable="/bin/bash" if isinstance(cmd, str) else None)


def worktree(repo):
    """One worktree per repo, reused and reset between runs, so rnav's index
    stays warm the way it would in everyday use."""
    wt = WORK / "wt" / repo
    if wt.exists() and sh("git rev-parse --is-inside-work-tree", cwd=wt).returncode != 0:
        shutil.rmtree(wt)  # unregistered from under us (e.g. a prune): rebuild it
        sh(["git", "-C", str(CORPUS / repo), "worktree", "prune"], cwd="/")
    if not wt.exists():
        wt.parent.mkdir(parents=True, exist_ok=True)
        sh(["git", "-C", str(CORPUS / repo), "worktree", "add", "--detach", str(wt), "HEAD"], cwd="/")
        # Warm up once: rnav's symbol index and the OS file cache (which the
        # baseline's searches benefit from too), so no run pays a cold start.
        sh("rnav orient >/dev/null 2>&1; rnav plan rename rnavWarmupZz --to x >/dev/null 2>&1", cwd=wt)
    # Back to the corpus commit, not HEAD: a task's setup commits its planted
    # state, which must not leak into the next task on this repo.
    base = sh(["git", "-C", str(CORPUS / repo), "rev-parse", "HEAD"], cwd="/").stdout.strip()
    reset = sh(f"git reset -q --hard {base} && git clean -qfd", cwd=wt)
    if reset.returncode != 0:
        raise RuntimeError(f"{repo}: can't reset worktree: {reset.stderr.strip()}")
    return wt


CLAUDE = shutil.which("claude")


BUDGET_USD = "5"  # per run; --budget


def agent_cmd(arm, prompt, model):
    cmd = [CLAUDE, "-p", prompt, "--output-format", "json", "--setting-sources", "",
           "--dangerously-skip-permissions", "--max-budget-usd", BUDGET_USD]
    if model:
        cmd += ["--model", model]
    env = dict(os.environ)
    if arm == "rnav":
        cmd += ["--append-system-prompt", CHEATSHEET.read_text()]
    else:
        # rnav shares ~/.local/bin with claude: drop that dir from PATH and
        # put back a dir holding only claude, so rnav can't be found at all.
        shim = WORK / "base-bin"
        shim.mkdir(parents=True, exist_ok=True)
        if not (shim / "claude").exists():
            (shim / "claude").symlink_to(CLAUDE)
        cmd += ["--disallowedTools", "Bash(rnav:*)"]
        env["PATH"] = os.pathsep.join([str(shim)] + [p for p in env["PATH"].split(os.pathsep)
                                                     if Path(p).resolve() != RNAV_BIN.resolve()])
    return cmd, env


def run_one(task, arm, rep, model, out, locks, write_lock):
    repo = task["repo"]
    with locks.setdefault(repo, threading.Lock()):
        wt = worktree(repo)
        env = dict(os.environ, EVAL_SRC=str(CORPUS / repo))
        if task.get("setup"):
            # The task's starting state (e.g. a planted bug), the same for both
            # arms; scored diffs and checks are relative to HEAD as usual.
            st = sh(task["setup"], cwd=wt, env=env, timeout=600)
            if st.returncode != 0:
                raise RuntimeError(f"{task['id']}: setup failed: {st.stderr.strip()[-300:]}")
            # Commit it, so a planted bug isn't one `git status` away.
            sh("git add -A && git -c user.name=eval -c user.email=eval@local commit -qm 'task setup'", cwd=wt)
        prompt = task["prompt"]
        if task.get("check_hint"):
            prompt += f"\n\nTo check your work, run this from the repository root:\n{task['check_hint']}"
            if arm == "rnav":
                # Set up the way a real user does once (`rnav verify --save`):
                # --verify on a commit runs the project's check, so the agent
                # needn't run it a second time by hand.
                verify = wt / ".rnav" / "verify"
                verify.parent.mkdir(exist_ok=True)
                verify.write_text("#!/usr/bin/env bash\ncd \"$(git rev-parse --show-toplevel)\" || exit 1\n"
                                  + task["check_hint"] + "\n")
                verify.chmod(0o755)
                prompt += "\n(`--verify` on an rnav commit runs this same check.)"
        cmd, aenv = agent_cmd(arm, prompt, model)
        aenv["EVAL_SRC"] = env["EVAL_SRC"]
        t0 = time.time()
        try:
            p = sh(cmd, cwd=wt, env=aenv, timeout=1800)
            res = json.loads(p.stdout or "{}")
        except (subprocess.TimeoutExpired, json.JSONDecodeError) as e:
            res = {"is_error": True, "result": f"runner: {type(e).__name__}"}
        wall = time.time() - t0
        diff = sh("git diff HEAD", cwd=wt).stdout
        chk = sh(task["check"], cwd=wt, env=env, timeout=900)
        u = res.get("usage", {})
        row = {
            "task": task["id"], "kind": task["kind"], "repo": repo, "arm": arm, "rep": rep,
            "ok": chk.returncode == 0, "agent_error": bool(res.get("is_error")),
            "turns": res.get("num_turns"), "cost_usd": res.get("total_cost_usd"),
            "wall_s": round(wall, 1), "api_s": round(res.get("duration_api_ms", 0) / 1000, 1),
            "input_tokens": u.get("input_tokens", 0) + u.get("cache_read_input_tokens", 0)
                            + u.get("cache_creation_input_tokens", 0),
            "output_tokens": u.get("output_tokens", 0),
            "files_changed": len([l for l in diff.splitlines() if l.startswith("diff --git")]),
            "check_tail": (chk.stdout + chk.stderr)[-300:], "result": str(res.get("result", ""))[:300],
            "session_id": res.get("session_id"),
        }
        (out / "diffs").mkdir(exist_ok=True)
        (out / "diffs" / f"{task['id']}.{arm}.{rep}.diff").write_text(diff)
        with write_lock, open(out / "results.jsonl", "a") as f:
            f.write(json.dumps(row) + "\n")
        print(f"{task['id']:40} {arm:5} rep{rep} {'PASS' if row['ok'] else 'FAIL'} "
              f"turns={row['turns']} cost=${row['cost_usd'] or 0:.2f} wall={row['wall_s']}s", flush=True)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--reps", type=int, default=1)
    ap.add_argument("--only", default="", help="run tasks whose id starts with this (comma-separated: any of them)")
    ap.add_argument("--model", default="", help="model for both arms (default: the CLI default)")
    ap.add_argument("--jobs", type=int, default=4, help="parallel runs (never two on one repo)")
    ap.add_argument("--out", default=str(HERE / "results"))
    ap.add_argument("--tasks", default="renames,tasks.json",
                    help="comma-separated task files (renames = renames.txt), e.g. tasks-long.json")
    ap.add_argument("--budget", default="5", help="max USD per agent run")
    a = ap.parse_args()
    global BUDGET_USD
    BUDGET_USD = a.budget
    out = Path(a.out); out.mkdir(parents=True, exist_ok=True)
    tasks = [t for t in load_tasks(a.tasks.split(",")) if t["id"].startswith(tuple(a.only.split(",")))]
    # interleave arms so drift over time (load, caches) hits both equally
    runs = [(t, arm, r) for r in range(a.reps) for t in tasks for arm in ("rnav", "base")]
    print(f"{len(tasks)} tasks x 2 arms x {a.reps} reps = {len(runs)} runs -> {out}", flush=True)
    locks, write_lock = {}, threading.Lock()
    with ThreadPoolExecutor(a.jobs) as ex:
        for f in [ex.submit(run_one, t, arm, r, a.model, out, locks, write_lock) for t, arm, r in runs]:
            f.result()


if __name__ == "__main__":
    main()
