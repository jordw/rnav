# Parsers and the classifier

Code: `crates/parsers` (one hand-written extractor per language, the lexer
toolkit `lexkit`, `symdump`), `crates/refs` (lexing and the comment/string
classifier), `crates/rnav/src/extract.rs` (how the index runs them),
`signature.rs`, `loops.rs`.

## What a parser is

Each language has a hand-written byte-level scanner that emits symbols
(name, kind, start and end line, container, receiver where the language has
one) and import spans. No parser generator, no grammar, no type
information ([DESIGN.md](../../DESIGN.md), "Finishable only"). YAML and ERB
are "file-scoped": the index does not store their symbols, but `focus` and
`orient` on a dirty file parse them live.

The language is chosen by extension, lower-cased with Unicode rules (so the
Kelvin sign K and U+0130 İ lower to ASCII: `x.\u{212A}t` is Kotlin).

## Output is pinned

A parser's output is behaviour: it decides addresses, outlines, `[Symbol]`
annotations and the index bytes. The goldens pin it on the frozen corpus
(`golden/corpus/`: every fixture of the parser tests plus mutants) and on
the repo corpora, and `crates/parsers/testdata` holds per-language fixtures
with expected output. Statement coverage of the parsers under that corpus
is near 100% (the uncovered blocks are defensive guards); seeded one-token
bugs in a parser change hundreds to thousands of golden files. Coverage is
not path coverage: the claim is "identical on every input tried, with every
statement exercised", not "proved".

So a parser fix is a behaviour change (re-record the goldens, bump
`EXTRACTOR_VERSION` in `index.rs` if stored symbols change). That is why
the quirks below are documented rather than silently fixed.

## Deep nesting and panics

The TS (template literals, JSX attributes), Ruby (string interpolation),
Kotlin (string interpolation), and classifier (JS templates, Python f-strings)
scanners use explicit heap stacks so deep nesting needs O(1) call stack.
A parser panic still costs at most one file's symbols, never the process
([index.md](index.md): "Parser panics").

## Speed

The scans use `memchr` (default feature `simd`, [index.md](index.md)).
Typical throughput is 250–320 MB/s per core on real corpora (C#, TS, Java,
Kotlin, Scala, Lua, Ruby, Go); the YAML outliner, line-based and
allocation-bound, is about 85–95 MB/s.

## Known parser quirks (pinned)

- **Statement-end spans**: a top-level variable (TS/JS `const`/`let`/`var`,
  Python and Ruby assignments and constants, Kotlin properties) spans its
  whole statement, found by a bracket- and string-aware lookahead
  (`Scanner::statement_end_line`, `lexkit.rs`). The lookahead is a heuristic:
  a regex literal or string it cannot see makes it give up and keep the
  first line; a heredoc, a Kotlin getter on the next line, a TS
  `type X = {…}` or `enum` are still one line. Replace and insert by symbol
  refuse a span that leaves a bracket open (edits.md), so a cut-short span
  cannot corrupt a file.
- **Lua**: a function inside a top-level block (`if jit then function f()
  … end end`) ends at the block's `end`; `require(` followed by a newline
  records no import; import paths keep their escapes raw.
- **ERB**: ERB tags end early on `%>` inside Ruby strings.
- **YAML** (matters for `rnav set` too): a tab counts as one indent column;
  a key line ending `:\r` that survives the CR trim is not a key; labels
  unescape only `''` and `\"`.

## The comment/string classifier

`crates/refs/src/classify.rs` has 17 language tables plus a generic guess,
chosen by base name. Classification **ranks, never filters**: a
mis-classified occurrence lands in the labelled tail, never disappears. It
is checked against a real tokenizer on Go sources
(`crates/refs/tests/go_scanner_diff.rs`, when a Go tree is on disk) and
pinned by fixed cases.

Known behaviour:

- **Interpolated strings are all string**, except JS/TS template fields and
  Python f-string fields, which are scanned as code. Code inside `"${x}"`
  (Kotlin), `"\(x)"` (Swift), `"#{x}"` (Ruby), `$"{x}"` (C#), `"{$x}"` (PHP)
  or `"$(x)"` (shell) counts as string.
- **JSX text is code**: `<p>Say "hi" to Widget</p>` makes `Widget` a code
  reference, and a `"`, backtick or `//` in JSX text opens a string or
  comment (there is no JSX grammar; `don't` after a name is handled).
- `refs`' `where` column looks at the absolute path (`/test/`, `/spec/`,
  `__tests__/` anywhere), so a repo cloned under a directory named `test`
  lists every candidate as test code.
- The `call` test splits lines on `\n` only; a CRLF file's `\r` never
  matters for `(`.
- Every occurrence carries its trimmed line, so memory is O(hits × line
  length): a name hitting many times on one huge line (minified JS) can need
  gigabytes. `--in` is applied before files are read, which bounds it to the
  scope.
- `refs` classifies each file only up to its last hit; a range starting at
  or before that byte is identical to the full scan's.
