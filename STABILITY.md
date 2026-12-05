# rnav 1.x compatibility promise

rnav follows [semantic versioning](https://semver.org). This page says what
"compatible" means for a command-line tool that agents and scripts drive: what
every 1.x release keeps working exactly as 1.0 does, and what may change in
any release. Breaking anything in the first list needs rnav 2.0.

## Stable across 1.x

**Commands and flags.** The command names (`orient`, `focus`, `files`, `refs`,
`changed`, `plan`, `commit`, `install`, `verify`, `version`), the plan/commit
intents (`rename`, `replace`, `insert`, `drop`, `set`, `create`), every flag
`rnav help <command>` lists, and whether a flag takes a value. A flag keeps its meaning.
Positional syntax is stable too: `rename Old --to New`, the vote mask after a
`commit rename` or `commit drop --match`, `set <file> <key.path> <value>`, and
the `@file` / `@-` (stdin) / `@@literal` forms of a value.

**Exit codes.**

| code | meaning |
|---|---|
| 0 | success. A read command printed its result, including an empty one (a search with no hits); an edit applied (and its `--verify` check, if any, passed) |
| 1 | the command ran but failed: an address that resolves to nothing, an old text with no match, a refusal (ambiguous match, stale plan, a file changed underneath), or an edit that applied but whose `--verify` check failed or couldn't run. stderr says which; nothing was written unless it says the edit applied |
| 2 | bad input: an unknown flag, a missing or malformed argument, a mask with other characters or of the wrong length. Nothing was written |
| 3 | `--verify` (or `rnav verify`) found no check to run; the edit was applied, unchecked |

**Addresses.** Every search hit starts with `path:line`, optionally followed by
` [Symbol]` naming its enclosing symbol (`internal/plan/plan.go:42 [Rename]`);
what follows that on the line is human-readable. Paths are repo-relative with
`/` separators on every OS. The address forms rnav accepts stay accepted:
`file`, `file:Symbol`, `Container:member`, a bare
`Symbol`, `file:N`, `file:a-b` and `file:Sym1-Sym2`, with `file` relative to
the current directory, repo-relative, or absolute.

**The vote mask.** One character per ballot candidate, in ballot order: `1`
accept, `0` reject, `?` unsure (rejected). It must cover every code candidate;
the comment/string tail may be left off (rejected). A blank mask accepts every
candidate. A partial mask applies only to the ballot it was voted on: `commit`
refuses (exit 1) when the tree moved since `plan`.

**Edit blocks.** The `replace --edits` / stdin format: blocks of
`<<<<<<< old` (or `<<<<<<< <path>`), `=======` and `>>>>>>> new`, applied in
order, all-or-nothing, each old text matching exactly one site unless `--all`.

**`--json` output** of `files`, `refs` and `changed`: schema 1, documented
field by field in [docs/json.md](docs/json.md). Every object carries
`"schema": 1`. New fields may be added within 1.x, so readers must ignore
fields they don't know; removing or changing a field is a 2.0 change.

**The build check contract.** `.rnav/verify` and `$RNAV_VERIFY_CMD` are run as
documented in `rnav help verify`, with `$RNAV_CHANGED_FILES` and
`$RNAV_RELATED_TESTS` set. `$RNAV_HOME` relocates rnav's data directory.

**The installed block.** `rnav install` manages the text between
`<!-- rnav-instructions hash:… -->` and `<!-- /rnav-instructions -->` and
leaves everything outside those markers alone; a newer rnav replaces the block
in place.

## Not stable — may change in any release

**Human-readable output.** Everything rnav prints without `--json`: listing
layout, summaries, headers, hints, warnings, error wording, help text and the
cheatsheet. It is written for agents to read, and it changes whenever it can
be made clearer. **Programs that parse rnav's output must use `--json`**;
otherwise rely only on exit codes and the leading `path:line [Symbol]` of a hit.

**Heuristics.** Which symbols each language's parser reports and where their
spans start and end, how comment/string classification and `refs` roles are
guessed, ballot ordering, loop detection, `verify --detect`'s guesses. These
improve between releases; an improvement can change a ballot's length or
order, which is why a mask only ever applies to the ballot it was voted on.

**Internal files.** The index and the plan cache under `~/.rnav/` (or
`$RNAV_HOME`) are caches in an internal format. An index or plan written by a
different rnav version is detected and rebuilt (or, for a plan, re-planned),
never misread; nothing needs migrating, and deleting `~/.rnav/repos/` is always
safe.

**Additions.** New commands, flags, intents, JSON fields, languages and
environment variables can appear in any minor release.

## Deprecation

A flag or form that 1.x accepted keeps working until 2.0, even once a better
one exists (`rename --include-text`, retired before 1.0, is still accepted as a
no-op). Deprecations and every change to the lists above are recorded in
[CHANGELOG.md](CHANGELOG.md).
