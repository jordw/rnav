# rnav design notes

[DESIGN.md](../../DESIGN.md) is the overview: what rnav is, the loop, the
command surface, the edit model and the code map. These pages hold the
decisions and invariants behind individual components, the "why" that code
comments point to.

| page | covers |
|---|---|
| [index.md](index.md) | the on-disk index: format, stamp and trust rule, full builds, ticks, patches, the dirty tracker, locks, parser panics, parser stack sizes, memchr |
| [walk-cache.md](walk-cache.md) | index-driven search: why a cached walk gives the same file set as a real one, and on which file systems |
| [edits.md](edits.md) | the edit engine: the transaction and its crash and concurrency rules, commit locks, TOCTOU, the plan cache, the spliced pieces around the generated core's close-gap path |
| [paths.md](paths.md) | paths as bytes (`bstr`), slash-form repo-relative paths (`gopath.rs`), the per-OS file system calls (`fsx.rs`), Windows specifics |
| [parsers.md](parsers.md) | the hand-written parsers and the comment/string classifier: deep recursion, known quirks |
| [commands.md](commands.md) | per-command notes: `orient`/`focus`, `refs`, `set`, `verify`/`changed` and their subprocesses, the front and `rnav version` |
| [known-issues.md](known-issues.md) | known limitations, documented and not fixed |

## Behaviour is pinned

rnav's output is pinned byte for byte by the goldens
([golden/README.md](../../golden/README.md)): stdout, stderr, exit codes,
files written and the index bytes. Several pages below list *quirks*:
behaviour that is arguably wrong but is what the goldens record. A quirk is
fixed like any other behaviour change: change it, re-record the goldens, and
say so in CHANGELOG.md.

Where rnav must match a reference behaviour byte for byte (Go's `regexp`
syntax for `--regex`, path cleaning, `%q`-style quoting, JSON encoding,
`text/tabwriter` columns, Unicode case tables), the module implementing it
names the reference in its doc comment, and tables generated from the
reference are checked in (`golower_table.rs`, `goupper_table.rs`,
`isprint_table.rs`).
