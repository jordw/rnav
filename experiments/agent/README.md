# Agent A/B: does rnav save an agent effort?

Each task goes to a fresh headless Claude Code session twice: once with rnav
(its cheatsheet, `AGENTS.md`, in the system prompt) and once without it (rnav
off PATH and blocked). Both start from the same clean worktree with no user or
project instructions, and the same check scores both. See `run.py` for the
details.

```sh
python3 experiments/agent/run.py --reps 3 --out experiments/agent/results-new
python3 experiments/agent/report.py experiments/agent/results-new
```

Tasks: `renames.txt` (plain renames, from the `scripts/eval` tuples) and
`tasks.json` (ambiguous renames and locate-and-edit tasks, each with a check).
The repos come from `scripts/eval/setup.sh`.

Runs so far (24 tasks × 2 arms × 3 reps, default model, permission checks off):

| Run | rnav | median wall, rnav / without | cost, rnav / without |
| --- | --- | --- | --- |
| `results` | before the index fixes | 21.6 s / 20.4 s | $6.36 / $7.42 |
| `results-v2` | index no longer rewrites itself; rename uses the index | 18.8 s / 19.2 s | $6.24 / $6.61 |
| `results-v3` | + `commit rename --code`, automatic search context, deferred index patches | 18.4 s / 20.0 s | $7.45 / $7.95 |
| `results-v4` | + the task's check in `.rnav/verify`, so `--verify` runs it | 15.6 s / 17.6 s | $6.20 / $6.94 |

Every run passed in both arms. In `results-v4` rnav was faster on 18 of the 24
tasks; per task it averaged 18% less time and 11% less cost (geometric mean of
the ratios), with one step fewer and about half the model output. The rnav arm
there has the check configured the way `rnav verify --save` sets it up; the
baseline gets the same check command in its prompt. Per-run diffs are written next to
`results.jsonl` but not committed.
