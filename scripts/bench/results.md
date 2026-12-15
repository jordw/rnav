# Agent benchmark results

The Python SDK workflow used the fewest calls on the Go migrations. The CLI used
the fewest on the small source tasks. Baseline and ripgrep completed all
Python migrations successfully. The suites differ in task design, release
and model. Compare workflows within a suite.

[Migration instructions](migrations.md) · [Small-task instructions](README.md)

Each table reports totals for calls and passes, median agent time in seconds,
and mean tokens per trial. Uncached input excludes cached tokens. All trials
count, including failures. Profiles are assigned by prompt. Baseline uses
ordinary shell and patch tools, ripgrep adds rg, CLI uses rnav, and SDK uses
Python scripts with rnav. One tool call can include multiple commands or edits.

## Go CLI follow-up

With the name-based CLI and the `--query` guide, gpt-6-luna passed 24/24
trials in 89 tool calls. Median time was 15.8 seconds. Ten trials took
two calls. Interface renames accounted for 24 calls across three trials.

This was a separate run on the same eight fixtures, with three repetitions
and the same grader. Both the binary and the prompt changed. The earlier
comparison below remains the four-way baseline. See the
[follow-up commands](migrations.md#go-cli-follow-up--24-sessions).

## Go migrations

[200cc7f](https://github.com/jordw/rnav/commit/200cc7f) · gpt-6-luna · 96 trials · 8 tasks × 3 repetitions per workflow

| Workflow | Passed | Calls | Median s | Input | Uncached | Output |
|---|---:|---:|---:|---:|---:|---:|
| Baseline | 24/24 | 98 | 47.3 | 94,020 | 11,704 | 1,537 |
| Ripgrep | 23/24 | 95 | 25.8 | 87,025 | 11,365 | 1,176 |
| rnav CLI | 24/24 | 152 | 25.4 | 128,933 | 10,951 | 843 |
| Python SDK | 24/24 | 78 | 21.0 | 78,930 | 11,112 | 839 |

The SDK used **20.4% fewer calls** than baseline, below the 25% target.
The CLI passed one more trial than ripgrep and used **60% more calls**.
The 0.4-second median difference is too small to draw a speed conclusion.
The single failed trial missed one caller in the selective migration while
reporting success. An independent Go test caught it.

### Tool calls across three repetitions

| Migration | Files | Baseline | Ripgrep | CLI | SDK |
|---|---:|---:|---:|---:|---:|
| Signature change | 17 | 12 | 13 | 26 | 13 |
| Aliased import | 17 | 15 | 14 | 16 | 13 |
| Receiver selection | 16 | 10 | 11 | 13 | 14 |
| Package rename | 17 | 10 | 10 | 17 | 7 |
| Context propagation | 17 | 16 | 15 | 24 | 10 |
| Argument removal | 17 | 11 | 12 | 22 | 7 |
| Interface change | 17 | 12 | 8 | 19 | 7 |
| Selective migration | 16 | 12 | 12 | 15 | 7 |

The CLI logs show 61 navigation calls (20 refs, 16 focus, 16 orient,
9 files), 24 plans, 38 commits, 26 diff checks and 3 help calls. These
categories use the last release-binary invocation in a compound command.
Six calls failed. The overhead includes separate discovery, preview and
application steps even when each succeeds.

Eight baseline trials mentioned rg or rnav. As a sensitivity check, retain
only task/repetition groups in which baseline avoided both, ripgrep used
rg without rnav, CLI invoked the pinned binary, and SDK imported rnav.
This leaves 16 matched groups. Baseline used 70 calls, ripgrep 64, CLI 97
and SDK 48. The SDK reduction rises to 31.4%. This subset changes the task
mix and relies on command-text heuristics, so the full table is primary.

The four workers used isolated Go modules containing files from
[Kubernetes e7967bb](https://github.com/kubernetes/kubernetes/tree/e7967bb9b76d43a6388abb7a4e90d2f899ef97ff),
including vendored Prometheus and etcd code, with 16 generated callers.
Grading required build, vet, tests, gofmt-normalized reference edits and no
unrelated changes. Repeated caller shapes make scripting effective. These
results do not establish performance on full upstream repositories.

## Python migrations

[b4f5828](https://github.com/jordw/rnav/commit/b4f5828) · gpt-6-luna · 60 trials · 5 tasks × 3 repetitions per workflow

| Workflow | Functional | Exact | Calls | Median s | Input | Uncached | Output |
|---|---:|---:|---:|---:|---:|---:|---:|
| Baseline | 15/15 | 14/15 | 64 | 46.7 | 93,206 | 18,232 | 1,627 |
| Ripgrep | 15/15 | 13/15 | 71 | 29.8 | 92,109 | 20,062 | 1,283 |
| rnav CLI | 13/15 | 11/15 | 152 | 35.3 | 151,952 | 26,768 | 1,486 |
| Python SDK | 14/15 | 14/15 | 79 | 37.7 | 117,134 | 21,671 | 1,660 |

The SDK and CLI each missed aliased callers once. The CLI also left one
module split incomplete. Functional grading used compilation and behavioral
tests. Exact grading also checked the source and unrelated files. Some
working module splits differed in blank lines and absolute versus relative
imports. These tasks use generated Python repositories.

Three repetitions ran concurrently. The original 15 CLI trials were excluded
after the shell selected an older executable. All 15 replacements used an
absolute release path and ran separately. None requested the optional
`--syntax` flag. Baseline logs included rg and rnav mentions. Treat timing
and tool attribution cautiously.

## Small source tasks

[9c85c92](https://github.com/jordw/rnav/commit/9c85c92) · gpt-6.3-astra · 80 trials · 20 tasks × 1 repetition per workflow

| Workflow | Passed | Calls | Median s | Input | Uncached | Output |
|---|---:|---:|---:|---:|---:|---:|
| Baseline | 20/20 | 66 | 14.2 | 55,281 | 6,833 | 264 |
| Ripgrep | 20/20 | 64 | 14.3 | 53,232 | 7,587 | 293 |
| rnav CLI | 20/20 | 48 | 11.7 | 55,347 | 7,545 | 210 |
| Python SDK | 20/20 | 51 | 13.8 | 57,034 | 7,095 | 312 |

The compact guide, seed 1 and all four profiles were used on pinned Tokio,
Kubernetes, PyTorch and VS Code subsets. One interrupted request without
usage was retried after a usage limit. The grader checked answers and file
changes. These small tasks did not require compiling the upstream projects.
A single trial per task gives limited evidence about variation.
