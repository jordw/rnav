# rnav `--json` output

For programmatic edits and snapshot-bearing queries, see
[`rnav batch --json`](batch.md).

The new `rnav query NAME --json` returns a `references` array for searches.
Edits return `applied`, `paths`, `count`, `definitions`, `calls`, `diff` and
`verification`. The diff is complete for previews and sampled after writes.
For a versioned interface use the batch protocol above.

`files`, `refs` and `changed` take `--json`. Their JSON is the part of rnav's
output that scripts and agents may parse: it is covered by the 1.x
compatibility promise ([STABILITY.md](../STABILITY.md)). The human-readable
output of every command is not, and changes whenever it can be made clearer.

## Versioning

Every JSON object rnav writes has a top-level `"schema"` field, an integer.
This document describes **schema 1**.

- Within a schema version, fields are only ever **added**. A reader must
  ignore fields it doesn't know.
- Removing, renaming or retyping a field, or changing what a value means,
  bumps the schema version. That happens only in a new major version of rnav
  (2.0), and is listed in [CHANGELOG.md](../CHANGELOG.md).
- A reader should check `schema` and refuse a version it doesn't know.

Common conventions:

- **Paths** (`file`, `old_file`, `moved`, `files[]`) are relative to the git
  repository root and use `/` on every platform, whatever directory rnav ran
  from. `rnav focus` accepts them from anywhere in the repo.
- **Lines** are 1-based; `col` is a 1-based byte column.
- **Optional fields** are left out when they don't apply (they're marked
  *optional* below); every other field is always present.
- The JSON goes to **stdout**. Summaries and warnings go to stderr and are not
  part of the schema.
- An empty result is a normal result: `"matches": []`, `"candidates": []`, or no
  lines at all for `changed`, with exit code 0.

## `rnav files <pattern>... --json`

One JSON object (one line) for the whole search.

### Fulltext and regex search

```json
{"files":1,"matches":[{"file":"pkg/store.go","line":7,"symbol":"Add","text":"func (s *Store) Add(item string) { s.items = append(s.items, item) }"},{"file":"pkg/store.go","line":11,"symbol":"Fill","loop":{"kind":"for","line":10,"depth":1},"text":"\t\ts.Add(x)"}],"mode":"fulltext","patterns":["Add"],"schema":1}
```

| field | type | meaning |
|---|---|---|
| `schema` | int | `1` |
| `mode` | string | starts with `fulltext` (literal patterns) or `regex` (`--regex`). Any qualifiers after it (`, word-bounded`, `, any of`, `, in <scope>`, `, in loops`) are descriptive and their wording is not part of the schema |
| `patterns` | string[] | the patterns, as given |
| `matches` | object[] | every matching line, in path then line order (no cap) |
| `files` | int | how many distinct files the matches are in |

Each match:

| field | type | meaning |
|---|---|---|
| `file` | string | repo-relative path |
| `line` | int | the matching line |
| `text` | string | the line's text, as in the file (leading whitespace kept, line ending removed) |
| `symbol` | string, optional | the innermost symbol enclosing the line, as `focus` names it |
| `loop` | object, optional | present when the line sits inside a loop or iterating block (see below) |

### Path glob (`rnav files 'pkg/**' --json`)

```json
{"files":["pkg/s2.go","pkg/store.go"],"mode":"glob","pattern":"pkg/**","schema":1}
```

| field | type | meaning |
|---|---|---|
| `schema` | int | `1` |
| `mode` | string | `glob` |
| `pattern` | string | the glob |
| `files` | string[] | matching repo-relative paths, sorted |

A reader tells the two shapes apart by `mode == "glob"`.

## `rnav refs <Symbol> --json`

One JSON object for the whole listing.

```json
{"candidates":[{"file":"pkg/store.go","line":7,"col":17,"symbol":"Add","role":"def","text":"func (s *Store) Add(item string) { s.items = append(s.items, item) }"},{"file":"pkg/store.go","line":11,"col":5,"symbol":"Fill","role":"call","loop":{"kind":"for","line":10,"depth":1},"text":"s.Add(x)"}],"filtered":{"comment":1,"string":0},"name":"Add","schema":1}
```

| field | type | meaning |
|---|---|---|
| `schema` | int | `1` |
| `name` | string | the name searched for |
| `candidates` | object[] | every code occurrence, in path then line order |
| `filtered` | object | `{"comment": n, "string": n}`: occurrences in comments and strings, counted but not listed |

Each candidate:

| field | type | meaning |
|---|---|---|
| `file` | string | repo-relative path |
| `line`, `col` | int | where the name starts |
| `role` | string | `def` (a definition of the name), `decl` (a declaration-like site that isn't the definition), `call` (followed by `(`) or `ref` (anything else). A lexical guess, never a resolved binding |
| `text` | string | the line, trimmed |
| `symbol` | string, optional | the enclosing symbol |
| `where` | string, optional | `test` or `view` for test and template files |
| `loop` | object, optional | as in `files` (never set on `def`/`decl`) |

### Occurrence syntax

`rnav refs NAME --syntax` implies JSON and adds a `syntax` object to each candidate.
Ordinary `--json` output stays unchanged. The hints describe spelling and nearby
syntax. They cannot tell whether two occurrences refer to the same binding.

- `kind` is `definition`, `call`, `import`, `assignment` or `reference`.
- `scope` is the nearest enclosing parsed symbol, when known.
- `receiver` and `alias` describe simple member access and single-line import aliases.
- `arguments` contains pairs of zero-based byte offsets into the original file.
  Each range excludes its end. An empty list denotes a call without arguments.
  Unavailable information is null. Nested delimiters and quoted commas are
  handled lexically, so check complex language-specific expressions before editing.

### The `loop` object

| field | type | meaning |
|---|---|---|
| `kind` | string | the innermost loop: `for`, `while`, `.each`, `.map`, … (the keyword or iterator method as written) |
| `line` | int | the line the loop opens on |
| `depth` | int | how many loops enclose the hit |

## `rnav changed [...] --json`

**Line-delimited**: one JSON object per changed file, one per line, in path
order. No changes means no output lines. Each line carries `schema`.

```json
{"schema":1,"status":"M","file":"pkg/store.go","lines_added":3,"lines_deleted":1,"symbols_supported":true,"symbols":[{"change":"added","kind":"function","name":"Empty","address":"pkg/store.go:Empty","line":15},{"change":"modified","kind":"function","name":"Fill","address":"pkg/store.go:Fill","line":9,"old_line":9,"lines_added":1,"lines_deleted":1}]}
{"schema":1,"status":"R","file":"pkg/s2.go","old_file":"pkg/store.go","lines_added":0,"lines_deleted":0,"symbols_supported":true,"symbols":[]}
```

| field | type | meaning |
|---|---|---|
| `schema` | int | `1` |
| `status` | string | `A` added, `M` modified (including a type change), `D` deleted, `R` renamed |
| `file` | string | repo-relative path (the new path of a rename) |
| `old_file` | string, optional | a rename's old path |
| `lines_added`, `lines_deleted` | int | the file's diff stat |
| `binary` | bool, optional | `true` for a binary file |
| `untracked` | bool, optional | `true` for an untracked file (working-tree comparisons) |
| `symbols_supported` | bool | whether rnav parses this file's language; when `false`, `symbols` is empty |
| `symbols` | object[] | the symbols added, removed or modified (always an array) |

Each symbol:

| field | type | meaning |
|---|---|---|
| `change` | string | `added`, `removed` or `modified` |
| `kind` | string | `function`, `method`, `class`, `struct`, `interface`, `type`, `constant`, `variable`, `enum`, `field`, … as `orient` prints it |
| `name` | string | the qualified name (`Server.Start`) |
| `address` | string, optional | added/modified: a `file:Symbol` address for `rnav focus` |
| `line` | int, optional | added/modified: its line in the new version |
| `old_line` | int, optional | modified/removed: its line in the old version |
| `was` | string, optional | removed: where it was, as `<rev>:<file>:<line>` |
| `moved` | string, optional | a removed symbol that reappears in another file: that file; an added one: the file it came from |
| `lines_added`, `lines_deleted` | int, optional | modified: lines changed inside the symbol |
