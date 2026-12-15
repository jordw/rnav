# Using rnav (agent cheatsheet)

Use rnav for navigation and editing in a Git repository. Input paths are
relative to the working directory. Output paths are repo-relative.

## Start with a name

```sh
rnav Fetch                                 # definitions, calls, imports and references
rnav Fetch --calls --import example/api    # all aliases of this Go import
rnav primary.Add --package app --set-arg 0 50000000 --apply
rnav Fetch --package api --include-callers --rename Lookup --doc --apply
rnav render --package app --prepend-param 'ctx context.Context' --default ctx --apply
rnav formatAge --package app --drop-param verbose --apply
```

Search once, then reuse the selection. Use `--apply` directly when clear.
Omit it to preview. Check the sample diff, counts and verification receipt.
If the requested check passed, skip repeating it. Failed checks leave edits in place.

- Names are lexical. Use `--defs`, `--calls`, `--receiver ID` or `--package DIR`
  to narrow results. `--expect N` counts selected code sites, including definitions.
- Argument indexes start at zero. Use `--insert-arg N TEXT` or `--drop-arg N`.
  Go parameter edits update the declaration and matching calls together.
  Combine `--add-param 'base int' --default 16` with `--replace-body OLD NEW`
  for one literal body change. `--doc` updates attached Go // comments on rename.
- Use `rnav query NAME` for reserved names, `rnav inspect NAME` for comments
  and strings, `rnav help query` for options and `rnav help transform` for
  multi-operation transactions. Fall back to voting for ambiguous renames.

More topics: `rnav help <topic>` — focus, search,
replace, rename, drop, set, changed, verify.

## Read

```
rnav orient <name>                  # symbols matching a name; --kind --lang --glob --in --grep filter
rnav focus <file>                   # outline (or the source, if short or symbol-less)
rnav focus <file>:<Symbol>          # one symbol; also <Class>:<method> or a bare <Symbol>
rnav focus <file>:<a>-<b>           # lines (<file>:<n>: the symbol around n); <Sym1>-<Sym2> spans
rnav focus <addr> <addr> …          # several regions in one call
rnav files <text> [<text2> …]       # literal fulltext; --regex '<re>' for a regex
rnav files <text> --context <n>     # hits with their neighbourhood (automatic for ≤8 hits); --in, --word
rnav files '**/*.go'                # path glob (auto on ** or */)
rnav refs <Symbol> [--in <scope>]   # code uses, role-tagged def/call/ref
rnav changed [--since <rev>]        # symbols added/removed/modified vs HEAD
```

- Every hit is an address, `path:line [Symbol]`: read on with
  `rnav focus path:Symbol`, not a line range or `sed -n`.
- Names match literally and word-bounded. Take the exact name from `orient` or
  an outline before `refs` or `rename`.
- `files` is literal: `a\|b` finds nothing (use two patterns, or `--regex`).
  A pattern starting with `-` goes after `--`.
- To count, filter or pipe results, add `--json` to `files`, `refs` or
  `changed` instead of falling back to grep.
- Another checkout: `cd <dir> && rnav …` in one command; rnav works in
  whichever repo it is run from.

## Replace exact text

```
rnav commit replace --in <file> --verify <<'EOF'
<<<<<<< old
<exact current text>
=======
<new text>
>>>>>>> new
EOF
```

- Any number of blocks; they apply in order, all-or-nothing. `<<<<<<< <path>`
  scopes one block to another file. Nothing inside needs escaping; if your
  text has a line that is exactly `EOF`, use another delimiter (`<<'MD'`).
- Each block's old text must match **exactly one** site. An ambiguous block is
  refused with the matches listed (widen it, or `--all`); zero matches is an
  error. An empty new section deletes.
- `plan replace` with the same input previews the diff. One-liner:
  `--old '<t>' --new '<t>'`.
- By symbol, nothing to quote: `commit replace --in <file>:<Symbol> --new @-`
  rewrites the whole symbol (its doc comment stays unless `--new` starts with
  one); add `--old` to match text only inside it.
  `commit insert --after|--before <file>:<Symbol> --content @-` adds code next
  to one (also `<file>:<n>`, or a bare `<file>` for its end).
- By lines: `commit replace --in <file>:<a>-<b> --new @-`, or
  `commit drop --in <file>:<a>-<b>`. New file: `commit create <path> --content @-`.
- Each commit reports what landed: the edited symbols (`now: <file>:<Symbol>`,
  fresh line numbers) and the changed lines; a rename says what of the old
  name is left. No need to re-read or grep to check.

## Edit: many sites, by vote

```
rnav commit rename Old --to New --code --verify   # one shot for a unique name
rnav plan   rename Old --to New [--in <scope>] [--substring]
rnav commit rename Old --to New <mask> --verify
```

- `--code` renames every code occurrence in one call, comments and strings
  untouched, no plan. If the name has more than one definition it applies
  nothing and prints the ballot: vote it (or `--force` if they are one symbol).

- The ballot numbers every textual occurrence, code first, with the match
  bracketed (`return «Old»()`); comment/string hits form a tail after it.
- The mask is one `1`/`0`/`?` (unsure: skipped) per candidate and must cover
  every code candidate; the tail may be left off. Blank accepts all. Repeat plan's `--in`/`--substring`.
- Commit refuses if the tree moved since `plan`: re-plan and re-vote.
- Same loop for deletions: `drop --match '<text>'`. JSON/YAML values:
  `commit set <file> <key.path> <value>`.

## Verify and exit codes

- Put `--verify` on every commit. It runs `.rnav/verify`, else
  `$RNAV_VERIFY_CMD`, else `go vet` in a Go module; a failure lists its errors
  as addresses. It doesn't undo the edit.
- It checks consistency, not intent: a consistent wrong rename still builds.
  The vote is what picks the right symbol.
- Exit 0 applied · 1 no match, refused (ambiguous, stale plan), or applied but
  the check failed · 2 bad input or unknown flag, nothing applied · 3 applied
  but no check to run (`rnav verify --save` once).
