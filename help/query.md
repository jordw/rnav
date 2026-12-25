# rnav help query — name-first lexical search and edits

Start with a bare identifier (or `Receiver.Name`) to search code, then reuse
the exact same selectors with an edit flag:

```
rnav Fetch
rnav primary.Add --in src/app
rnav primary.Add --in src/app --set-arg 0 50000000 --apply
rnav stamp --in src/app --rename eventStamp --apply
```

Use `rnav query NAME` when `NAME` collides with a built-in command name.
`Receiver.Name` is shorthand for `Name --receiver Receiver`.

## Selectors

- `--calls` / `--defs`: keep only call sites or definitions/declarations.
- `--in <scope>`: restrict to a file or directory (repeatable, or comma-separated).
- `--receiver <id>`: match the immediate receiver (`api` in `api.Fetch()`).
- `--expect <n>`: fail if the selected count differs from `n`.
- `--json`: emit structured JSON output.

## Edits

Edits preview a unified diff by default. Add `--apply` to write all files
atomically and run the configured build check (`--verify` is implied by
`--apply`). Failed checks leave edits in place.

- `--rename <new>`: rename all selected code sites (refused when multiple
  definitions match; narrow with `--in` or use `rnav plan rename` to vote).
- `--set-arg <n> <text>`: replace zero-based argument `n` at matching calls.
- `--insert-arg <n> <text>`: insert before argument `n` (or append at arity).
- `--drop-arg <n>`: remove zero-based argument `n` at matching calls.

All matching is lexical. Review the diff when a name could refer to several
things, or use `rnav inspect NAME` to check comments and strings too.
