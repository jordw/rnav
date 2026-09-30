# Using rnav (agent cheatsheet)

rnav is an agent-first code tool: cheap retrieval + addressing + safe edits, no
binding/scope graph (the agent's vote recovers correctness). One loop —
**enumerate → render → vote → act** (DESIGN.md §4A). rnav is on PATH. Every
command works on the whole enclosing git repo, from any subdirectory; paths you
type are relative to where you stand, and output paths are repo-relative.

## Read / enumerate

```
rnav orient                         # all symbols in the repo
rnav orient <name>                  # symbols whose name matches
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

rnav refs <Symbol>                   # reference candidates, code-classified, role-tagged (def/decl/call/ref, test/view)
rnav refs <Symbol> --ballot          # §6.3 vote wire format
rnav refs <Symbol> --in <scope>      # only hits under a file or directory
rnav refs <file>:<Symbol>            # checks <Symbol> is defined in <file>; hits are still every lexical match

rnav files <text>                    # fulltext search — matching lines (file:line: text)
rnav files <text1> <text2>           # any of several literals (the alternation form)
rnav files --regex '<re>'            # RE2 regex; the default is LITERAL — `a\|b` finds nothing
rnav files '<glob>'                  # path glob — auto on ** or */ (e.g. '**/*.go')
rnav files <text> --context <n>      # ±n lines around each hit, merged per file
rnav files <text> --ballot           # numbered, for triage
rnav files <text> --word             # only word-bounded hits (->D, not ->Data)
rnav files -- <text>                 # end-of-flags: for a pattern starting with '-'
rnav files <text> --in-loop          # only hits that run per item (N+1 hunting); refs too
rnav files <text> --in <scope>       # only hits under a file or directory (globs too)

rnav changed                         # symbols +added / -removed / ~modified per file: HEAD vs working tree
rnav changed --since <rev>           # everything since <rev>, uncommitted + untracked included
rnav changed <rev>                   # one commit (<rev>^..<rev>) — review without `git show`
rnav changed <a>..<b>                # a range (<a>...<b>: from the merge base); --in <scope>, --json
```

`changed` is the catch-up read after someone else's commits: a deleted symbol
shows as `- function Foo  was <rev>:path:line` (not a surprise zero-hit `refs`),
a moved one says `(moved to …)`, and every `+`/`~` line ends in a focus address.
A pure line shift isn't a change; a class isn't `~` just because a method is.

`files`/`refs` take `--json` for scripts. A zero-hit literal search whose
pattern looks like a regex says so, and reports what `--regex` would find.

**Hits that run per item are tagged** — `app/x.rb:42 [index] [in loop: .each L38]`
(innermost loop, its opener line to `focus`; `, 2 deep` when nested). Ruby/ERB:
blocks on core iterating methods (`each`/`map`/`select`/`times`/…, `do…end` or
`{…}`, `map(&:x)`), `for`/`while`/`until`, `loop do`; `transaction do` /
`respond_to do` are not loops. Library iterators (`find_each`) and framework
iteration (collection renders) aren't lexical loops and aren't tagged — grep
for those. Brace languages: `for`/`while`/`do`
with braces, `.forEach(`/`.map(`…; Python: `for`/`while`. Lexical — the
receiver on the loop's own line (`@photos.each do`) is not in it. `--json`: `loop`.

`focus <file>` prints the outline, **except** when the outline would say less
than the file itself — a file rnav indexes no symbols in (Makefile, README,
config) or one under ~100 lines. Then it prints the source and says so.
So `focus` is the right first move on a build file or a small header too; there
is no case where it hands back an empty list and leaves you to guess a line
range.

**Ruby `declared` symbols**: a class-body call's leading symbol args
(`has_many :photos`, `delegate :url, to: :image`) are indexed as kind
`declared` — `orient`/`focus Watch:url` find them; `refs` tags the line `decl`,
not `def` (the same shape can reference: `before_action :auth`).

**YAML and ERB get path addresses** (file-scoped — not in `orient`/`refs`):
YAML keys by dotted path to depth 3, `name:`d list items in brackets; ERB
`content_for:<name>`, `render:<partial>`, and `do` blocks by their call. Any
unique trailing path resolves; quote anything with spaces or brackets:

```
rnav focus 'deploy.yml:jobs.deploy.steps[Verify rollout]'   # or steps["Verify rollout"]
rnav focus deploy.yml:jobs.deploy                            # or just deploy.yml:deploy
rnav focus show.html.erb:content_for:sidebar                 # or show.html.erb:sidebar
```

`refs`/`files`/`orient` filter comments and string literals out of code results
automatically (the classification precision filter, §4A.2).

**Every hit is an address, not a line number.** `files` and `refs` tag each hit
with its enclosing symbol — `core/vq_engine.c:616 [vq_engine_auto_gain_mode]` —
so the next command is `rnav focus core/vq_engine.c:vq_engine_auto_gain_mode`
and you never hold a raw number. Reach for a line-addressed read only when no
symbol was named.

**When you want a neighbourhood, not a definition** — "the 30 lines around this
match", spanning several functions and one train of thought — use `files
--context <n>` or `focus <addr> --pad <n>`, or name the endpoints with
`focus <file>:<Sym1>-<Sym2>`. All three print the symbols the region covers, so
you leave holding a durable handle. This is the case that otherwise turns into a
`sed -n '610,640p'`. `focus` also takes **several targets in one call**, which is
the batched-disjoint-regions case (`sed -n '980,1000p;1030,1080p'`); each renders
under its own address header, and one bad address costs you only that region.

## Edit / rename-by-vote

Renaming is a three-step loop. The candidate set is **every textual occurrence**
of the name, code first. Comment/string occurrences aren't dropped — they're
class-tagged and sorted into a tail you usually skip (classification *ranks*, it
doesn't filter, so nothing is silently excluded from the ballot). Use `rename Old
--to New` — **not** `Old->New`, whose `>` is shell redirection unless quoted.

```
rnav plan rename Old --to New                 # render the candidate hunks as a ballot
rnav plan rename Old --to New --in <scope>    # scope to a file or directory
rnav plan rename Old --to New --round tight|wide|widest   # locality rounds (default widest)
rnav plan rename Old --to New --expand <ids|all>          # full enclosing symbol for '?' hunks
rnav plan rename old --to new --substring                 # match INSIDE larger tokens, case-aware (edr→rnav, EDR→RNAV)

# read the ballot, decide which hunks are real, then commit a positional bit-vector
# (1 = rename here, 0 = skip). Pass the SAME --in/--round you planned with.
rnav commit rename Old --to New <mask> --verify           # apply the voted subset, then build
```

- `commit` re-derives the plan and applies only the accepted hunks via a
  hash-guarded splice. The bit-vector is *positional*, so it only aligns if
  commit's re-derived ballot matches the one you voted on. This is guarded
  automatically: `plan` records the ballot's fingerprint, and a partial-vote
  commit **refuses (applies nothing) if the tree moved since `plan`** — a new
  occurrence appeared, a file shifted, a hunk vanished. You pass nothing; if it
  refuses, just re-run `plan` and re-vote (a fresh plan re-records the
  fingerprint). An all-accept commit (blank mask) needs no plan on record —
  renaming every site is order-independent. Use `--force` to commit a partial
  vote with no matching plan (bypasses the freshness check).
- **Always `--verify` a rename** — it builds afterward and is the real correctness
  signal (catches a missed or wrong site). A blank/absent mask accepts all.
  Note: `--verify` confirms the result *compiles*; it does not confirm you renamed
  the *right* symbol — that's the vote's job.
- Each ballot line brackets its occurrence — `return «Foo»() + Foo()` — so two
  hits on one line are distinct votes. A mask is `0`/`1` (or `?`, which skips)
  per candidate and must cover **every code candidate**; commit refuses (exit 2,
  nothing applied) a mask with other characters, one longer than the ballot, or
  one that stops inside the code candidates.
- Comment/string occurrences are class-tagged in a tail after the code
  candidates. A mask that covers only the code prefix **auto-rejects the tail**
  (ids past the mask are skipped), so the common code-only vote stays short —
  yet nothing is dropped: to also rename a name in comments/strings (retiring a
  project-wide concept, or a string that's dynamic dispatch), just vote its tail
  id `1`. This is the safe replacement for a repo-wide literal `replace`: every
  hit is classified, voted, and hash-guarded. (Recall is total by construction —
  a real code site the classifier mistagged, e.g. a Rust lifetime `'a`, still
  shows up in the tail to vote up, rather than silently vanishing.)
- Plain rename is **word-bounded** — `rename edr` does NOT touch `edrDir` /
  `EDR_HOME` (different tokens). To retire a *concept* that spans token forms and
  cases, add `--substring`: it matches the token *inside* larger identifiers and
  in all three case forms (`edr`→`rnav`, `Edr`→`Rnav`, `EDR`→`RNAV`), so one
  voted pass covers `edrDir`, `HomeEdrDir`, `EDR_HOME`, `.edr`, `EDRTRI`. Recall
  is broad (raw substring), so **vote** — a coincidental substring (`edr` inside
  an unrelated word) is rejected on the ballot. Combine with `--in <dir>` to
  sweep a scope in a single reviewed commit.

## Edit / content changes (non-rename)

For an ordinary edit — change a line, rewrite a region — use `replace` (a literal
find/replace; no vote, applied all-accept). **Default to the heredoc form**:
conflict-marker blocks on stdin, so neither side needs any quoting or escaping,
and one call carries any number of edits:

```
rnav commit replace --in deploy.yml --verify <<'EOF'
<<<<<<< old
      run: make
=======
      run: make build
>>>>>>> new
<<<<<<< old
make build
=======
make build test
>>>>>>> new
EOF
```

Edits apply **in order** (a later block may match what an earlier one wrote) and
**all-or-nothing**: every block must match before any file is written; a miss
names the block and exits 1. `plan replace` with the same stdin previews a
unified diff. A block's sections are taken verbatim minus the final newline, so a
one-line section matches mid-line. An **empty** new section (`=======` directly
followed by `>>>>>>>`) deletes the old lines outright. `<<<<<<< <path>` instead of
`<<<<<<< old` scopes that block to a file, so one batch can edit several files.
`--edits @file` reads blocks from a file.

For a one-liner, `--old`/`--new` still work:

```
rnav commit replace --in <file> --old '<text>' --new '<text>' --verify
```

`--old`/`--new`/`--content` accept `@file` to load a value from a file, and `@-`
to read stdin — use a heredoc for multi-line edits and you dodge shell quoting
entirely (no `\n`-vs-`\\n` escaping, no fighting embedded quotes or Unicode):

```
rnav commit replace --in core/vq.c --old 'return 0;' --new @- --verify <<'EOF'
	printf("gain → %s\n", mode);   /* quotes, \n and Unicode all survive */
	return 0;
EOF
```

Only one flag can read stdin (a second `@-` gets the same payload, not a drained
pipe). A value that genuinely starts with `@` is written `@@x` (literal `@x`). An
unreadable `@file` is a **hard error** (exit 2), never a silent fallback to the
literal text. Bytes are taken exactly as given: a heredoc contributes a trailing
newline, so match it in `--old` or expect one in `--new`.

`replace` is *literal* (not word-bounded, not classified) — it changes exactly
the bytes you name. **`--old` (and each edit block) must match exactly one
site**: `commit` refuses an ambiguous one and lists the matches — widen the old
text, narrow `--in`, or pass `--all` to replace every match. A multi-line edit
written with LF line endings still matches a CRLF file (and keeps its CRLF).
**A zero-match `replace` is an error, not a no-op**: `plan`
and `commit` both refuse with `no occurrences of …` and exit 1, so a quoting bug
can't read as success; if the old text has backslash escapes (`\"`, `\$`) and
the unescaped form *does* occur, the error says so. The outcomes are distinct by
exit code — 2 couldn't read your input, 1 read it and matched nothing, 0
applied (3: applied, but `--verify` had no check to run).

After every commit rnav prints `now: <file>:<Symbol>  lines a-b` for the symbols
the edit landed in — fresh line numbers, no re-lookup needed.

**Range-addressed edits** — when you know the *lines*, address them directly with
`--in <file>:<lo>-<hi>` instead of reproducing their bytes as `--old` (the right
tool for deletions and rewriting a block):

```
rnav commit drop    --in <file>:<lo>-<hi> --verify              # delete those lines
rnav commit replace --in <file>:<lo>-<hi> --new '<text>'        # replace those lines (no --old)
```

`drop`/range-`replace` are line-oriented: drop closes the gap (a following blank
line collapses), and a range `replace` keeps whole lines (a trailing newline is
added if your `--new` lacks one). Both go through the same hash-guarded splice;
`plan` previews the affected lines. Note: line addresses drift after you edit —
prefer `file:Symbol` for anything you'll re-address later.

## Edit / delete-by-vote

To sweep every occurrence of something out of the codebase — debug prints, a
deprecated call, dead code — use `drop --match`: it ballots each occurrence's
enclosing line for the same plan → vote → commit loop as a rename. A line that
leaves brackets open extends downward to the end of its statement/block (a
multi-line call is one hunk; the ballot shows `… (+N lines)`), and overlapping
regions merge into one hunk. Comment/string occurrences rank into the votable
tail, as in rename.

```
rnav plan   drop --match '<text>' [--in <scope>]        # ballot the deletion candidates
rnav commit drop --match '<text>' <mask> --verify       # delete the voted subset, then build
```

The match is *literal* (like `replace --old`, not word-bounded) and the vote is
guarded by the same plan fingerprint as a rename: a partial-vote commit refuses
if the tree moved since `plan`. A blank mask deletes every match — vote unless
you mean that. Always `--verify`: a deletion can orphan a caller the ballot
never showed.

## Edit / JSON and YAML values by path

To change a config value, use `set` instead of a load/modify/dump script. It
splices only the value's bytes, so indentation, key order, quoting and comments
stay as they were. `plan set` prints the unified diff.

```
rnav plan   set cf.json DistributionConfig.HttpVersion http2and3     # diff only
rnav commit set cf.json DistributionConfig.HttpVersion http2and3 --verify
rnav commit set deploy.yml on.push.branches '[master]'               # block list → flow
rnav commit set deploy.yml 'jobs.deploy.steps[Verify rollout].run' 'make verify'
rnav commit set cf.json 'Origins.Items[0].Id' api                    # [n] index
rnav commit set cf.json 'a."b.c".d' 1                                # or a["b.c"].d
rnav commit set deploy.yml env.NEW_KEY x                             # missing final key: inserted
rnav commit set cf.json a.b.c 1 --create                             # …and missing parent maps
rnav commit set deploy.yml env.OLD --delete                          # remove a key / item
rnav commit set deploy.yml jobs.x.needs --value @- <<'EOF'           # multi-line YAML block
- build
- test
EOF
```

- **Paths** are dotted keys, `[n]` indices, and quoted keys for names with dots
  or spaces. A bracketed name selects a list item by its `name:`/`id:` value,
  the same `steps[Verify rollout]` address that `focus` prints. Always
  give the full path from the document root.
- **Values** are read as JSON/YAML literals: `http2and3` is a string, `true`,
  `42` and `null` keep their types, `[a, b]` and `{"k": 1}` are collections.
  Use `--string` to force a string (`--string 42` becomes `"42"`). In a JSON file,
  text that is already valid JSON is written as you typed it, and anything else
  is encoded. A YAML string that replaces a quoted one keeps the old quotes.
- A new key goes in after its last sibling, at the sibling's indent. If a path
  segment is missing, the command exits 1. The message names the deepest prefix
  that matched and lists the keys (or list bounds and item names) found there.


Create a file (atomic, makes parent dirs):

```
rnav commit create <path> --content '<text>'          # or --content @body.txt
```

## Notes

- First command in a repo builds a symbol index under `~/.rnav/repos/`; later
  commands reuse it (much faster). Everything also works with no index (on-demand).
- Unknown flags are an error (exit 2), never silently ignored — a typo'd
  `--verfy` would otherwise skip the build check. For a `files` pattern that
  starts with `-`, put it after `--`.
- Symlinked files are skipped by search and ballots (their target is listed
  under its own path); an edit addressed through a symlink lands in its target.
- rnav never resolves bindings/types. For a rename it shows you the lexical
  candidates; *you* judge which are real. That's the point — the tool addresses
  and applies; you decide.
- **rnav matches names literally and word-bounded** — no fuzzy/semantic lookup.
  `refs MarkDirty` finds nothing if the method is actually `Mark`. So get the
  *exact* name first: `orient <name>` (defs rank first) or `focus <file>` (the
  file's outline lists every symbol with its real name).
- When a name belongs to several symbols (e.g. a method on multiple types), the
  ballot mixes them — that's when the vote earns its keep: accept the target's
  refs, reject the rest, and `--verify` catches any mistake.
- `--verify` runs the project's build check after a splice: an executable
  `.rnav/verify` script if present, else `$RNAV_VERIFY_CMD` (run via `sh -c`),
  else `go vet ./...` for a Go module. With none of those it **exits 3** (edit
  applied, unchecked) and prints the check it detected (Rails, rspec, npm/pnpm/
  yarn, cargo, swift, pytest, `make test`, docker compose). Confirm it once with
  `rnav verify --save` (or `rnav verify --save '<cmd>'`); `rnav verify --detect`
  shows what would run.
- `--verify=related` also sets `$RNAV_RELATED_TESTS` to the existing tests mapped
  from the changed files (`app/x/foo.rb` → `test/x/foo_test.rb`, views → their
  controller test, `foo.ts` → `foo.test.ts`, …; Go: tests the changed packages).
  A saved `.rnav/verify` passes it to the runner, so it runs just those — cheap
  enough to verify every edit. `$RNAV_CHANGED_FILES` is always set.
- A **failed** verify ends with the failures as addresses — every first-party
  `file:line` in the log (compilers, go test, minitest, rspec, pytest, tsc)
  resolved to its enclosing symbol, with the source line and a `next: rnav focus
  …`. Long logs keep their tail; the full log is saved (path printed).
- Verify also **watches the working tree**: if the check itself writes tracked
  files (a test run re-dumping `db/structure.sql`, a formatter), it prints
  `WARNING — the check itself changed N tracked file(s)` with a `git checkout --`
  to discard them. Read it before you commit.
- plan/commit warn when an edit touches a **generated file** (lock files, schema
  dumps, `*.pb.go`, `DO NOT EDIT` headers) — regenerate those with their tool.
