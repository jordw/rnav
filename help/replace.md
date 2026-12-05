# rnav help replace — content edits

The heredoc form is the default: conflict-marker blocks on stdin, no quoting or
escaping on either side, any number of edits in one call.

```
rnav commit replace --in deploy.yml --verify <<'EOF'
<<<<<<< old
      run: make
=======
      run: make build
>>>>>>> new
<<<<<<< src/other.go
old text in another file
=======
new text
>>>>>>> new
EOF
```

- Blocks apply **in order** (a later block may match what an earlier one
  wrote) and **all-or-nothing**: every block must match before any file is
  written; a miss names the block and exits 1.
- **Each block's old text must match exactly one site.** Commit refuses an
  ambiguous one and lists the matches; widen the old text, narrow `--in`, or
  pass `--all` to replace every match. `plan replace` warns instead.
- A section is taken verbatim minus its final newline, so a one-line section
  matches mid-line. An empty new section deletes the old text.
- `<<<<<<< <path>` in place of `<<<<<<< old` scopes that block to a file.
- `--edits @file` reads the blocks from a file.
- `plan replace` with the same input previews a unified diff.
- A multi-line edit written with LF matches a CRLF file and keeps its CRLF.
- If the new text itself contains a line that is exactly `EOF`, pick another
  heredoc delimiter (`<<'MD'` … `MD`).

One-liners and values from files or stdin:

```
rnav commit replace --in <file> --old '<text>' --new '<text>' --verify
rnav commit replace --in core/vq.c --old 'return 0;' --new @- --verify <<'EOF'
	printf("gain → %s\n", mode);
	return 0;
EOF
```

`--old`/`--new`/`--content` accept `@file` and `@-` (stdin). Only one flag can
read stdin. A value that really starts with `@` is written `@@x`. An unreadable
`@file` is exit 2, never a fallback to the literal text. A heredoc adds a
trailing newline: match it in `--old` or expect it in `--new`.

`replace` is literal: not word-bounded, not classified. Zero matches is an error
(exit 1), and if the old text has backslash escapes whose unescaped form does
occur, the error says so.

**By symbol**, when the edit is a whole function, type or block — nothing of
the current code to quote:

```
rnav commit replace --in <file>:<Symbol> --new @- <<'EOF'      # rewrite the symbol (see below for its doc comment)
rnav commit replace --in <file>:<Symbol> --old 'x' --new 'y'   # the old text need only be unique inside it
rnav commit insert --after  <file>:<Symbol> --content @-       # below it, a blank line between
rnav commit insert --before <file>:<Symbol> --content @-       # above it and its doc comment/attributes
rnav commit insert --after  <file>:<n> --content 'import "x"'  # below line n (--before: above it)
rnav commit insert --after  <file> --content @-                # at the end of the file
```

The doc comment, decorators and attributes directly above a symbol are its
leading block. A whole-symbol rewrite keeps that block when `--new` is just
the code; when `--new` itself starts with a comment, decorator or attribute
line, it replaces the block too. So write the doc comment into `--new` to
change it, leave it out to keep it — it is never duplicated.

**By line range**, when you know the lines rather than the bytes:

```
rnav commit replace --in <file>:<lo>-<hi> --new @- <<'EOF'   # replace whole lines
rnav commit drop    --in <file>:<lo>-<hi>                    # delete lines, close the gap
```

A range replace keeps whole lines (a trailing newline is added if missing).
`drop` also collapses the blank line after the deleted lines.

**New file:** `rnav commit create <path> --content @- <<'EOF'` (atomic, makes
parent directories; the path is relative to where you stand).

After every commit rnav prints `now: <file>:<Symbol>  lines a-b` for each symbol
an edit landed in, with fresh line numbers. Past the cap it says how many it
left out. An edit addressed through a symlink lands in the link's target.

Exit codes: 0 applied; 1 matched nothing or refused, or applied but the
`--verify` check failed; 2 couldn't read the input or an unknown flag; 3
applied, but `--verify` had no check to run.
