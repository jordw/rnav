# Reproducing the migration benchmarks

See [measured results](results.md) and the [small-task guide](README.md).
Run commands from the repository root with Python 3.10+, Git, Rust and Cargo.
The Go suite also needs Go with gofmt. The recorded Go run used Go 1.26.4.

## Local checks

```sh
cargo build --release --locked -p rnav
export PATH="$PWD/target/release:$PATH"
python3 -B scripts/rnav-large.py check
# Skip setup if the pinned Kubernetes commit is already cached.
scripts/eval/setup.sh kubernetes
python3 -B scripts/rnav-go-bench.py check --out target/bench/go-run
```

Setup needs jq, network access and space for a shallow checkout. Set
`RNAV_EVAL_CORPUS` to choose the parent of the Kubernetes checkout. The
[revision list](../eval/repos.json) pins the Git object used by
[go_cases.py](../go_cases.py). No model calls occur during checks. Each
reference migration must pass, and the unchanged input must fail the
migration test.

## Live runs

These commands start **billable Codex sessions** and send source context
to the configured model. Follow the [Codex prerequisites](README.md#run-codex).
Use a disposable, isolated environment without secrets. The grade steps
compile and execute agent-written code. Run them inside a sandbox with
network access disabled and a writable temporary directory and Go build cache.
Treat saved snapshots, logs and prompts as private.

The default model is `gpt-6-luna`. Set `--model` to an available model if
needed, consistently across check, run and grade. Use a fresh output directory
for a different configuration. Repeating a run skips saved trials.

### Go · 96 sessions

```sh
python3 -B scripts/rnav-go-bench.py run --out target/bench/go-run
python3 -B scripts/rnav-go-bench.py grade --out target/bench/go-run
```

Eight migrations × four workflows × three repetitions. Four workers use
fresh Git repositories, shuffling workflow order within each task with seed 1.
Each fixture uses upstream source files and 16 generated consumers. Tests
are withheld until grading. The grader runs `go build`, `go vet` and
`go test -count=1` across the temporary module. It compares the intended
files after gofmt and checks for edits to other files. The Go configuration
records the binary hash and suite fingerprint. Rebuilds may require a fresh run.

### Go CLI follow-up · 24 sessions

Use `--profile rnav` to run only the CLI and `--transform` to include the
inspect and transaction examples in its prompt. Keep both flags for each
step. To test the shorter search and edit interface, substitute `--query`
for `--transform` and choose a fresh output directory. The tasks,
repetitions and grading criteria stay the same.

```sh
python3 -B scripts/rnav-go-bench.py check --profile rnav --transform --out target/bench/cli-run
python3 -B scripts/rnav-go-bench.py run --profile rnav --transform --out target/bench/cli-run
python3 -B scripts/rnav-go-bench.py grade --profile rnav --transform --out target/bench/cli-run
```

### Python · 60 sessions

```sh
for rep in 1 2 3; do
  python3 -B scripts/rnav-large.py run --rep "$rep" --out target/bench/python-run &
done
wait
for rep in 1 2 3; do
  python3 -B scripts/rnav-large.py grade --rep "$rep" --out target/bench/python-run
done
```

Five synthetic migrations × four workflows × three repetitions. Each
repetition runs serially with the repetition number as the shuffle seed.
The [API and module](../large_cases.py) and [selection](../large_select.py)
fixtures change 23–29 files. The grader runs compileall and a hidden Python
check in a fresh directory. Functional passes require both checks and a
successful agent exit. Exact passes also require the reference edits and
no unrelated files. A valid alternative import style can fail exact grading.

## Reading results

Go writes `results.jsonl` and `report.md` under the requested directory.
Python writes them under each `rep-N` directory. Confirm 96 Go rows and 20
Python rows per repetition. The per-trial `passed` field is the strict grade.
Count `functional` separately. Group by profile, summing calls and taking
the median of seconds across trials, including failures. Token means use
the recorded usage, with uncached input equal to input minus cached input.

The [shared runner](../rnav-bench) supplies the four profiles and counts
distinct tool events. One event can batch many shell commands or Python
operations. Time covers the agent session and excludes independent grading.
Each trial has a 300-second deadline. The CLI guide uses the absolute release
path and the SDK uses RNAV_BIN. Check actual commands for tool use because
the profiles are instructions, and agents can deviate. Repeating the procedure
with newer builds, different models or concurrent load can change results.
