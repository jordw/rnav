# rnav help search — files and refs

```
rnav files <text>                    # literal fulltext search — matching lines
rnav files <text1> <text2>           # any of several literals (the alternation form)
rnav files --regex '<re>'            # RE2 regex; the default is LITERAL — `a\|b` finds nothing
rnav files '<glob>'                  # path glob — auto on ** or */ (e.g. '**/*.go')
rnav files <text> --context <n>      # ±n lines around each hit, merged per file
                                     # (8 hits or fewer: ±3 by default; --context 0 for one line each)
rnav files <text> --in <scope>       # only hits under a file or directory (globs too)
rnav files <text> --word             # only word-bounded hits (->D, not ->Data)
rnav files <text> --in-loop          # only hits that run per item (N+1 hunting)
rnav files <text> --ballot           # numbered, for triage
rnav files -- <text>                 # a pattern that starts with '-'

rnav refs <Symbol>                   # code occurrences, role-tagged def/decl/call/ref, test/view
rnav refs <Symbol> --in <scope>      # only hits under a file or directory
rnav refs <file>:<Symbol>            # checks <Symbol> is defined in <file>; hits stay lexical
rnav refs <Symbol> --ballot          # the vote wire format
rnav refs <Symbol> --syntax          # JSON with per-candidate syntax hints
```

Both take `--json` for scripts: one JSON object with a `"schema"` version,
repo-relative paths like the text output (https://github.com/jordw/rnav/blob/main/docs/json.md has the fields).

**Every hit is an address.** Each line carries its enclosing symbol,
`core/vq.c:616 [vq_engine_auto_gain_mode]`, so the next command is
`rnav focus core/vq.c:vq_engine_auto_gain_mode`, never a line-number peek.

**refs is lexical.** It finds every word-bounded occurrence of the name and
filters comments and strings out by classification. It can't tell which
same-named symbol a use binds to: `refs Apply` lists every `Apply`. Narrow with
`--in`; a `file:` prefix only checks the definition exists there. Names match
exactly: `refs MarkDirty` finds nothing if the method is `Mark`, so take the
name from `orient` or an outline.

**Zero hits.** A zero-hit literal search whose pattern looks like a regex says
so, and reports what `--regex` would find.

**Loop tags.** Hits that run per item are tagged
`app/x.rb:42 [index] [in loop: .each L38]` (innermost loop and its opener line;
`, 2 deep` when nested). Ruby/ERB: blocks on core iterating methods
(`each`/`map`/`select`/`times`/…, `do…end` or `{…}`, `map(&:x)`),
`for`/`while`/`until`, `loop do`; `transaction do` / `respond_to do` are not
loops. Library iterators (`find_each`) and framework iteration aren't lexical
loops and aren't tagged. Brace languages: `for`/`while`/`do` with braces,
`.forEach(`/`.map(`…; Python: `for`/`while`. The receiver on the loop's own
line (`@photos.each do`) is not inside it. `--json` field: `loop`.

Symlinked files are skipped (their target is listed under its own path).
