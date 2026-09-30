# rnav help focus — reading code by address

```
rnav orient                         # all symbols in the repo
rnav orient <name>                  # symbols whose name matches (exact case ranks first)
rnav orient <name> --address        # shortest unique handle(s) for <name>
rnav orient <name> --ballot         # numbered, for triage

rnav focus <file>:<Symbol>           # read a symbol's source
rnav focus <Class>:<method>          # a member, addressed by its container
rnav focus <file>                    # the file's outline (or its source, if short/unindexed)
rnav focus <file>:<a>-<b>            # a line range
rnav focus <file>:<Sym1>-<Sym2>      # the contiguous span across both symbols
rnav focus <addr> --pad <n>          # widen any of the above by n lines each side
rnav focus <Symbol>                  # resolve a bare name, then read it
rnav focus <addr> <addr> …           # several disjoint regions in one call
```

**Outline or source.** `focus <file>` prints the outline, except when the
outline would say less than the file: a file with no indexed symbols
(Makefile, README, config) or one under ~100 lines. Then it prints the source
and says so. So `focus` is the right first move on any file.

**Bare names.** `focus <Symbol>` resolves case-insensitively, but an exact-case
match wins: `focus FileHash` goes straight to `FileHash` even when a `fileHash`
exists. When several symbols share the name, it lists a handle for each.

**Neighbourhoods.** For "the 30 lines around this", spanning several functions,
use `files <text> --context <n>`, `focus <addr> --pad <n>`, or name the
endpoints with `focus <file>:<Sym1>-<Sym2>`. All three print the symbols the
region covers. Several targets in one call each render under their own header;
one bad address costs only that region. A line-range read tells you which
symbol it sits in, so you can re-address it durably (line numbers drift after
edits; `file:Symbol` doesn't).

**YAML and ERB get path addresses** (file-scoped, not in `orient`/`refs`). YAML
keys by dotted path to depth 3, `name:`d list items in brackets; ERB
`content_for:<name>`, `render:<partial>`, and `do` blocks by their call. Any
unique trailing path resolves; quote anything with spaces or brackets:

```
rnav focus 'deploy.yml:jobs.deploy.steps[Verify rollout]'   # or steps["Verify rollout"]
rnav focus deploy.yml:jobs.deploy                            # or just deploy.yml:deploy
rnav focus show.html.erb:content_for:sidebar                 # or show.html.erb:sidebar
```

**Ruby `declared` symbols.** A class-body call's leading symbol args
(`has_many :photos`, `delegate :url, to: :image`) are indexed as kind
`declared`: `orient` and `focus Watch:url` find them, and `refs` tags the line
`decl`, not `def`.

The first command in a repo builds an index under `~/.rnav/repos/`; later
commands reuse it. Everything also works with no index.
