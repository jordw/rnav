# rnav-bench

Compare four ways to use the same Codex model on 20 small, precisely graded tasks.
The SDK is opt-in. See [migration benchmarks](migrations.md) for the larger Go
and Python suites and [measured results](results.md) for all three comparisons.
Use this suite for source navigation and minimal edits. For build-based rename
correctness, see the [existing evaluation](../eval/README.md).

## Start offline

Run from the rnav repository on macOS or Linux with Python 3.10+, Git and
`rnav` on PATH. To benchmark a local build, run `cargo build --release -p rnav`
and prepend `$PWD/target/release` to PATH.

```sh
scripts/rnav-bench list
python3 scripts/bench/test_bench.py
```

The unit tests use a simulated Codex process and tiny local Git repository.
They deliberately produce two failed grades to test unwanted file detection.

The source corpus uses the same [revision pins](../eval/repos.json) and
`RNAV_EVAL_CORPUS` directory as the rename evaluation. The default directory
is `~/.cache/rnav-eval-corpus`. Skip setup if the four pinned commits are
already available. Otherwise the setup script requires jq, network access
and room for four large shallow clones. Use a dedicated cache directory.

```sh
scripts/eval/setup.sh tokio kubernetes pytorch vscode
scripts/rnav-bench check
```

Use `--task rust-guard` to check just one task with only Tokio installed.
Repeat the flag to select several. The check rejects a no-op, then uses
rnav search or literal edits to exercise each reference solution and grader
without model calls. It does not estimate agent performance.

## Run Codex

Live runs send source context to the configured model and can incur charges.
Use a signed-in Codex CLI with `exec --json`, `--ephemeral`,
`--ignore-user-config`, `--add-dir` and `--output-last-message` support.
Install ripgrep and ensure Codex shell commands can resolve rg and rnav.

Start with a three-trial pilot. Set `MODEL` to a model your account supports.

```sh
scripts/rnav-bench run --model "${MODEL:?set MODEL first}" --task rust-guard
```

A complete run with three repetitions starts **180 sessions**. Profile order
is shuffled within each task and repetition using the seed. Runs are serial.

```sh
scripts/rnav-bench run --model "${MODEL:?set MODEL first}" --repeat 3 --seed 1 \
  --timeout 300 --out target/bench/comparison
```

Each trial gets the same task text and grading rules. Select a subset with
repeated `--profile` flags.

| Workflow | Instructions |
|---|---|
| baseline | Ordinary file reads, basic shell and patch edits |
| optimized | Ripgrep, shell and patch edits |
| sdk | Opt-in Python scripts using the [rnav SDK](../../python/README.md) |
| rnav | Compact navigation, editing and verification instructions from `SHORT_GUIDE` |

Use `--guide full` to reproduce the original [agent guide](../../AGENTS.md)
treatment. The default is `--guide compact`. The two options produce identical
baseline and optimized prompts. Use separate output directories for each run.

The default three workflows still exclude the SDK. Run
`scripts/rnav-bench check --profile sdk` to exercise it offline. For a live
four-way comparison pass `--profile baseline --profile optimized --profile rnav --profile sdk`
(80 sessions per repetition). The SDK workflow sets PYTHONPATH to this checkout's
Python package and RNAV_BIN to the selected executable. SDK use counts commands
with Python imports. The rnav mention count can include those imports.

These are prompt treatments. All workflows have the same installed tools.
Codex runs with workspace-write sandboxing and project instruction loading
disabled. The rnav guide is included in its prompt and counts toward input.
Review command traces for compliance. The rg and rnav counts are heuristic
command mentions, so a quoted command or compound shell script can skew them.

## What gets graded

| Project | Source subset | Examples |
|---|---|---|
| Tokio | tokio/src/sync | Distinguish two NotifyGuard types, rename the MPSC capacity |
| Kubernetes | pkg/scheduler | Trace node scoring, change a divisor, migrate a method |
| PyTorch | torchgen | Trace namespace generation, update argument defaults |
| VS Code | src/vs/workbench/contrib/debug | Change the watch view only, repair a boundary comparison |

Only regular source files of the selected language are imported from each
pinned revision. Each attempt starts with its own detached Git worktree and
empty rnav cache. Original checkouts stay untouched. Worktrees and cache
directories are temporary. Source subsets omit dependencies, so verification
uses `git diff --check` and independent file comparisons. No upstream builds run.

Four trace tasks require a single correct repository-relative path and an
unchanged tree. Sixteen edit tasks require the exact prescribed substitutions
in every affected file. Other content and permissions must remain unchanged.
Extra paths include unexpected additions, deletions and modifications.
Alternative solutions with different formatting fail by design. There is no
credit for doing nothing. The suite measures these narrow operations and
does not establish correctness on open-ended engineering tasks.

## Reading results

See the [full and compact guide comparison](results/README.md) for the
first two runs and the measurements from all 120 trials.

The default output is a new directory under `target/bench/`. Keep it private.
Prompts and raw event logs can contain source code, command output and local
paths. A pre-existing output directory is refused.

- `config.json` records the model, options, tool versions, suite hash and revision pins.
- `results.jsonl` contains a row per trial. `report.md` is refreshed after each row.
- Per-trial folders include the prompt, Codex events, stderr, final answer and
  a patch of tracked changes. Untracked paths appear in the grade.

Pass rates include failed trials. First-attempt success counts only repetition
one, including any retries the agent made inside that session. Tool calls count
distinct tool item IDs. Elapsed time covers Codex startup through exit. Input
tokens include cached tokens. Provide `--prices INPUT CACHED OUTPUT` in USD per
million tokens to estimate total and mean costs. Uncached input is total input
minus cached input. Without rates the report leaves costs unavailable.

A completed comparison exits zero even if some tasks fail grading. Runner
errors produce a nonzero status. A failed launch or missing usage stops the
batch early to avoid repeated unsuccessful requests. Inspect the saved trial
logs before starting another run. Compare success rates and extra edits before
interpreting differences in mean tokens or latency.
