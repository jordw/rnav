# Does a shorter guide preserve the tool-call advantage?

20 matched tasks per workflow, one attempt each per run. Codex gpt-6.3-astra, seed 1. Times and tokens are means per task. Input includes cached tokens.

| Run | Workflow | Pass | Input | Uncached | Output | Seconds | Calls |
|---|---|---:|---:|---:|---:|---:|---:|
| full | baseline | 20/20 | 53,209.75 | 7,276.95 | 252.40 | 12.83 | 3.10 |
| full | ripgrep | 19/20 | 54,981.95 | 7,961.15 | 296.20 | 14.42 | 3.40 |
| full | rnav | 20/20 | 53,395.95 | 9,581.55 | 203.00 | 11.78 | 2.05 |
| compact | baseline | 20/20 | 51,516.85 | 7,529.65 | 269.25 | 13.73 | 3.10 |
| compact | ripgrep | 20/20 | 53,296.05 | 7,644.85 | 265.90 | 13.16 | 3.50 |
| compact | rnav | 20/20 | 52,240.45 | 7,574.85 | 198.55 | 11.51 | 2.20 |

## Compact rnav compared with each alternative

The full rnav row below uses the first run. Baseline and ripgrep use the compact run.

Negative percentages indicate a reduction. Call counts measure tool invocations, which can each include multiple shell commands.

| Reference | Input | Uncached | Output | Seconds | Calls | Fewer / equal / more calls |
|---|---:|---:|---:|---:|---:|---:|
| Full rnav | -2.2% | -20.9% | -2.2% | -2.3% | +7.3% | 0 / 17 / 3 |
| Baseline | +1.4% | +0.6% | -26.3% | -16.2% | -29.0% | 14 / 6 / 0 |
| Ripgrep | -2.0% | -0.9% | -25.3% | -12.5% | -37.1% | 16 / 3 / 1 |

[All 120 trial measurements](paired.csv) · [Benchmark methodology](../README.md)

## Scope

The compact guide reduced the average rnav prompt from 5,330 to 1,024 bytes. Control prompts matched byte for byte. Workflow instructions were advisory. The two runs occurred at different times and baseline results also varied. The full run started while the release build was finishing, so its recorded rnav version differs from the compact run.

Grading checked exact paths and file contents on source subsets. No full upstream builds or billing measurements were performed. The original ripgrep failure was an additional documentation change.
