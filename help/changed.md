# rnav help changed — what changed, by symbol

```
rnav changed                         # HEAD vs the working tree
rnav changed --since <rev>           # everything since <rev>, uncommitted + untracked included
rnav changed <rev>                   # one commit (<rev>^..<rev>) — review without `git show`
rnav changed <a>..<b>                # a range (<a>...<b>: from the merge base)
rnav changed … --in <scope> --json
```

Per file, symbols `+` added, `-` removed, `~` modified. It's the catch-up read
after someone else's commits: a deleted symbol shows as
`- function Foo  was <rev>:path:line` (rather than a surprise zero-hit `refs`),
a moved one says `(moved to …)`, and every `+`/`~` line ends in a focus
address. A pure line shift isn't a change; a class isn't `~` just because a
method is. Files rnav can't parse are listed with their line counts. Paths are
repo-relative, like every rnav command's output; `--in` is relative to where
you stand. `--json` prints one object per changed file, one per line
(https://github.com/jordw/rnav/blob/main/docs/json.md).
