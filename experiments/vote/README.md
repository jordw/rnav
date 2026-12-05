# vote: the acceptance-vote harness

This harness tests rnav's central bet (DESIGN.md §6, §11.1): that an agent can recover the correct set of sites for a rename by voting `1/0/?` over a list of candidate hunks, without a binding graph. It is not an rnav command. It shells out to `git` to find candidates and make a disposable worktree, and to the project's build to score the result.

```
cd experiments && go build -o /tmp/vote ./vote   # its own module (experiments/go.mod)
```

## The build is the oracle

`score` applies the accepted sites as a rename and compiles the project. This is the same check `commit --verify` runs.

- A clean build means the vote was complete and consistent: it missed no real site (which would leave an undefined name) and accepted no wrong one (which would cause a type error).
- A broken build means the vote dropped a real site or accepted a wrong one.

The build checks consistency, not intent. A rename that changes the wrong symbol everywhere still builds (DESIGN.md §10.2). The vote is what says which symbol was meant.

## Subcommands

- `prepare <file:symbol>` renders the widest-round candidates (every word-bounded `git grep` hit, deliberately noisy) in the §6.3 wire format, for a voter to read and answer with a bit-vector.
- `score <file:symbol> <bitstring>` applies the accepted (`1`) sites as a rename in a throwaway worktree and builds it. It prints the build result (`PASS`/`FAIL` and the first error) and the cost metrics: accept count, output tokens, tokens per hunk and `?` rate. `0` and `?` both reject.
- `survey` measures widest-round volume at file, directory and repo scope for `file:symbol` targets read from stdin. It needs no voter and no oracle, and measures input cost (§12.1 residual b).

All subcommands need `git`. `score` also needs a build command: an executable `.rnav/verify`, else `$RNAV_VERIFY_CMD`, else `go build ./...` in a Go module. Flags (`-root`, `-ctx`, `-hot`) go before the subcommand.

Whether the widest round contains every real site is a recall question. The accept-all build run in `scripts/eval/` answers it.

## Findings so far

See DESIGN.md §10.1–10.2 for the full write-up. Across about 85 real rename targets in Go, TypeScript and Ruby:

- **Widest-round recall was 100%.** Every real site was a textual occurrence of the name, with no misses in any of the three languages. Dropping the scope graph depends on this result.
- **Lexical search beat scope analysis on TypeScript barrel files.** The scope-based tool missed real re-exports and reported 7 false references in unrelated projects; the lexical round was exactly right. The feared aliasing cases are precision problems, which the vote handles, not recall problems.
- **Locality is not a recall filter.** Same-directory scope kept only 0.45–0.81 of the real sites (0.03 on `Rel`). Locality is useful for ordering candidates, not for dropping them.
- **Raw candidate precision was about 0.75.** Almost all the noise was comments, strings and non-source files, which classification can remove without losing recall.

## Still open

Vote accuracy at scale with a real model hasn't been measured; so far the targets were voted by hand. The experiment is: `prepare` a target, have a model vote, `score` the vote, then tally the build pass rate and the `?` cost across the `scripts/eval/` corpus. Names reached only through dynamic dispatch (`send(:x)`, reflection, macros) and the surfaced-vote triage idea (§4A.1) are also untested.
